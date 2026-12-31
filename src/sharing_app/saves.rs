//! Getting and sending saves between two paired PCs, by the player's click: one game after the other, the
//! question when it isn't certain whose saves are the newer ones, and what came of it.
//!
//! The PC that gets saves does everything to its own ([`crate::saves::worker::pcs`]); "Send" only asks the other
//! PC to get them. So one game's saves are never replaced on both PCs at once: whatever a PC is asked waits until
//! it is done putting saves in their place. When both do that and each waits for the other, one gives way and
//! tries again after ([`AppState::gives_way`]).

use super::by_itself;
use crate::app::AppState;
use crate::db::sharing::{PairedPc, SavesWith};
use crate::model::{GameId, format_last_played, now_unix};
use crate::saves::archive::GameRef;
use crate::saves::changes::Seen;
use crate::saves::received::No;
use crate::saves::received::note::{Doubt, Mine, Note, Stand, State};
use crate::saves::size_label;
use crate::saves::worker::Job;
use crate::saves::worker::pcs::{Ask, Came, Cant, Compared, Made, Ready, Side, Taken, What};
use crate::saves_app::can_back_up;
use crate::sharing::games::{Match, Told, matches, tell};
use crate::sharing::service::{Asked, Asker, Got, Not, Progress, Question};
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed, Ordering::SeqCst};
use std::time::{Duration, Instant};

pub(crate) mod card;

/// Which games' saves to get.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    /// A game of this PC.
    Game(GameId),
    /// Those that the other PC wants to send (its numbers; none: all).
    Offered(Vec<GameId>),
    /// The one game of those: also when its saves aren't newer, which is asked then.
    Sent(GameId),
    /// Only look at a game of this PC, or at all ([`card`]).
    Look(GameId),
    LookAll,
}

impl Which {
    fn looks(&self) -> bool {
        matches!(self, Which::Look(_) | Which::LookAll)
    }
}

/// One game, here and on the PC `pc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pair {
    pub pc: i64,
    pub here: GameId,
    pub there: GameId,
    /// Asked for by itself: what the other PC has is shown also when it isn't newer.
    pub one: bool,
    pub by: By,
    /// How often it was begun anew: something changed meanwhile, or the other PC was at it.
    pub again: u8,
}

/// What asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    Click,
    /// A click too, but only to see how they stand.
    Look,
    /// The other PC's news ([`super::by_itself`]). It waits while a game runs.
    News,
    /// A start that waits for it ([`super::before_play`]).
    Play,
}

const AGAIN_MOST: u8 = 5;
/// A connection that ended comes back within this, or that PC is gone.
const BACK: Duration = Duration::from_secs(20);

pub(super) enum Todo {
    Get(Pair),
    /// Compared already (as the saves here were then); true: the player chose the other PC's.
    Take(Pair, Box<Came>, String, bool),
}

enum Stage {
    Look(Receiver<Result<usize, No>>),
    /// … with how many files are here.
    Fetch(Receiver<Result<Option<Got>, Not>>, Progress, usize),
    /// A look: that PC's are those of the note. Which these are.
    Mine(Receiver<Result<Option<(State, Seen)>, No>>),
    Compare(Receiver<Result<Compared, Cant>>, Came),
    Take(Receiver<Result<Taken, Cant>>, Taking),
}

struct Taking {
    came: Came,
    shown: String,
    asked: bool,
    /// The other PC was putting saves in their place too.
    busy: Arc<AtomicBool>,
    swap: Swap,
    /// The player wants no more of it: it isn't begun anew.
    last: bool,
}

/// Until the other PC has said that its saves are still the same, nothing here is replaced, and the player needn't
/// wait for it: either the swap begins, or it never does.
#[derive(Clone, Default)]
struct Swap(Arc<AtomicU8>);

impl Swap {
    const BEGUN: u8 = 1;
    const NEVER: u8 = 2;

    /// It is `to` from now on, unless it is the other already.
    fn settle(&self, to: u8) -> bool {
        self.0.compare_exchange(0, to, SeqCst, SeqCst).map_or_else(|is| is == to, |_| true)
    }

    fn begin(&self) -> bool {
        self.settle(Swap::BEGUN)
    }

    /// It isn't wanted any more. False: it has begun, and goes on to its end.
    fn never(&self) -> bool {
        self.settle(Swap::NEVER)
    }

    fn begun(&self) -> bool {
        self.0.load(SeqCst) == Swap::BEGUN
    }

    fn wanted(&self) -> bool {
        self.0.load(SeqCst) != Swap::NEVER
    }
}

/// How a game's went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    Got,
    InStep,
    /// The other PC has nothing newer.
    NothingNewer,
    /// It waits for the player's answer.
    Asked,
    /// Nothing was changed, and why.
    Not(String),
}

/// What came of the last click for a PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The click was about this game alone.
    pub of: Option<GameId>,
    /// Why nothing was done at all, or that something was asked of the other PC.
    pub said: Option<(String, bool)>,
    pub went: Vec<(GameId, String, Went)>,
    /// How many are still to come.
    pub left: usize,
}

/// A question about a game's saves.
#[derive(Clone, Debug)]
pub enum Open {
    /// Whose saves to use.
    Whose { pc: i64, game: GameId, there: GameId, came: Box<Came>, compared: Box<Compared> },
    /// Which of the other PC's games it is: their numbers and names. `look`: only a look was asked for.
    Which { pc: i64, game: GameId, there: Vec<(GameId, String)>, look: bool, one: bool },
}

impl Open {
    pub fn pc(&self) -> i64 {
        match self {
            Open::Whose { pc, .. } | Open::Which { pc, .. } => *pc,
        }
    }

    pub fn game(&self) -> GameId {
        match self {
            Open::Whose { game, .. } | Open::Which { game, .. } => *game,
        }
    }

    /// Whether getting the saves of `which` asks it anew, if it still is a question then.
    fn is_of(&self, which: &Which) -> bool {
        match (which, self) {
            (Which::LookAll, _) => true,
            (Which::Sent(g), Open::Whose { there, .. }) => g == there,
            (Which::Sent(g), Open::Which { there, .. }) => there.iter().any(|t| t.0 == *g),
            (Which::Game(g) | Which::Look(g), _) => *g == self.game(),
            (Which::Offered(games), _) if games.is_empty() => true,
            (Which::Offered(games), Open::Whose { there, .. }) => games.contains(there),
            (Which::Offered(games), Open::Which { there, .. }) => there.iter().any(|t| games.contains(&t.0)),
        }
    }
}

/// The player's answer to an [`Open`] question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answered {
    Theirs,
    Ours,
    Later,
    /// It is this one there.
    Is(GameId),
    /// None of them.
    NoneOfThem,
}

/// A zip that is being made for another PC: what the worker says goes on to it.
struct Packing {
    pc: i64,
    game: GameId,
    made: Receiver<Result<Option<Made>, No>>,
    reply: Sender<Result<Option<Made>, No>>,
}

type Listing = Receiver<Result<Vec<Told>, Not>>;

#[derive(Default)]
pub struct Exchanges {
    /// The games of a PC, asked for a click.
    listing: Vec<(i64, Which, Listing)>,
    todo: VecDeque<Todo>,
    /// Since when the next one waits for its PC to be connected again.
    waits: Option<Instant>,
    now: Option<(Pair, Stage)>,
    /// The game of `now`, for what may be tidied away meanwhile (kept through each step).
    pub(crate) under_way: Option<GameId>,
    /// Zips nobody waits for any more, but that may still come.
    unwanted: Vec<Receiver<Result<Option<Got>, Not>>>,
    /// Asked whether the other PC wants them.
    offering: Vec<(i64, Receiver<Result<(), Not>>)>,
    pub open: Vec<Open>,
    /// PCs that want to send their saves, and which.
    pub offered: Vec<(i64, Vec<GameId>)>,
    pub reports: HashMap<i64, Report>,
    /// What "Sync with …" found: of one game, and of all games of a PC.
    card: Option<card::Card>,
    sums: HashMap<i64, card::Sum>,
    /// What the last look found of a game.
    seen: HashMap<(i64, GameId), card::Seen>,
    /// To be offered once what comes from that PC is here.
    then_send: Vec<(i64, Vec<GameId>)>,
    packing: Vec<Packing>,
    /// What was sent last: the state, and the note's list for it.
    sent: HashMap<(i64, GameId), (String, BTreeMap<String, Mine>)>,
}

impl Exchanges {
    /// Something is under way with the PC `pc`. (What nobody clicked for and only waits doesn't keep a click out.)
    pub fn busy(&self, pc: i64) -> bool {
        self.listing.iter().any(|l| l.0 == pc)
            || self.now.as_ref().is_some_and(|(p, _)| p.pc == pc)
            || self.todo.iter().any(|t| t.pair().pc == pc && t.pair().by != By::News)
    }

    /// Whether the player has a question to answer about saves of that PC.
    pub fn asks(&self, pc: i64) -> bool {
        self.open.iter().any(|o| o.pc() == pc)
    }

    /// Where everything stands, for a test that failed.
    #[cfg(test)]
    pub(super) fn stands(&self) -> String {
        let now = self.now.as_ref().map(|(p, s)| {
            let s = match s {
                Stage::Look(_) => "look",
                Stage::Fetch(..) => "fetch",
                Stage::Mine(..) => "mine",
                Stage::Compare(..) => "compare",
                Stage::Take(..) => "take",
            };
            (p.clone(), s)
        });
        let todo: Vec<&Pair> = self.todo.iter().map(Todo::pair).collect();
        let (listing, packing, open) = (self.listing.len(), self.packing.len(), self.open.len());
        format!("now {now:?}, to do {todo:?}, {listing} listing, {packing} packing, {open} open")
    }

    /// The game whose saves are being got from `pc` now without a click.
    pub(super) fn by_itself_now(&self, pc: i64) -> Option<GameId> {
        self.now.as_ref().filter(|(p, _)| p.pc == pc && !matches!(p.by, By::Click | By::Look)).map(|(p, _)| p.here)
    }

    /// The saves of `game` are being got from `pc`, or a question about them is open.
    pub(super) fn has(&self, pc: i64, game: GameId) -> bool {
        let its = |p: &Pair| (p.pc, p.here) == (pc, game);
        self.now.as_ref().is_some_and(|(p, _)| its(p))
            || self.todo.iter().any(|t| its(t.pair()))
            || self.open.iter().any(|o| (o.pc(), o.game()) == (pc, game))
    }

    pub(super) fn add(&mut self, todo: Todo) {
        self.todo.push_back(todo);
    }

    /// Before the others that wait: a game's start needs it.
    pub(super) fn add_first(&mut self, todo: Todo) {
        self.todo.push_front(todo);
    }

    /// The saves of `game` that come from `pc` already are for its start from now on. False: none do.
    pub(super) fn now_for_play(&mut self, pc: i64, game: GameId) -> bool {
        let its = |p: &Pair| (p.pc, p.here) == (pc, game);
        // (One that waits is begun anew, before the others.)
        self.drop_todo(its);
        let Some((pair, _)) = self.now.as_mut().filter(|(p, _)| its(p)) else { return false };
        pair.by = By::Play;
        true
    }

    /// The start of `game` doesn't wait for its saves any more. Those that are being put in their place are, in full.
    pub(super) fn stop_for_play(&mut self, game: GameId) {
        let its = |p: &Pair| p.here == game && p.by == By::Play;
        self.drop_todo(its);
        self.stop_now(its);
    }

    /// The saves of `game` aren't replaced from now on, whatever the other PC says. False: they are being replaced.
    pub(super) fn keep_from_swapping(&self, game: GameId) -> bool {
        match &self.now {
            Some((p, Stage::Take(_, taking))) if p.here == game => taking.swap.never(),
            _ => true,
        }
    }

    /// The game whose saves are here whole and wait for the other PC's word, or are being put in their place.
    #[cfg(test)]
    pub(super) fn now_taking(&self) -> Option<GameId> {
        self.now.as_ref().filter(|(_, s)| matches!(s, Stage::Take(..))).map(|(p, _)| p.here)
    }

    /// The other PC has said that its saves are still the same.
    #[cfg(test)]
    pub(super) fn swap_begins(&self) -> bool {
        matches!(&self.now, Some((_, Stage::Take(_, taking))) if taking.swap.begin())
    }

    /// Whether it is asked whose saves of `game` to use, this PC's or those of `pc`.
    pub(super) fn asks_whose(&self, pc: i64, game: GameId) -> bool {
        self.open.iter().any(|o| matches!(o, Open::Whose { .. }) && (o.pc(), o.game()) == (pc, game))
    }

    /// The game on `pc` whose saves for `game` are on their way, or wait to be.
    pub(super) fn coming_for(&self, pc: i64, game: GameId) -> Option<GameId> {
        let all = self.now.iter().map(|(p, _)| p).chain(self.todo.iter().map(Todo::pair));
        all.filter(|p| (p.pc, p.here) == (pc, game)).map(|p| p.there).next()
    }

    /// The game whose saves `pc` is sending: until it has, it answers nothing else.
    pub(super) fn sent_by(&self, pc: i64) -> Option<GameId> {
        self.now.as_ref().filter(|(p, s)| p.pc == pc && matches!(s, Stage::Fetch(..))).map(|(p, _)| p.here)
    }

    /// Whether saves of `game` may still come from `pc`, or it is asked whose to use.
    pub(super) fn may_come(&self, pc: i64, game: GameId) -> bool {
        self.listing.iter().any(|l| l.0 == pc) || self.coming_for(pc, game).is_some() || self.asks_whose(pc, game)
    }

    /// Why those of `game` don't come from `pc`, as far as it was said.
    pub(super) fn why_none(&self, pc: i64, game: GameId) -> Option<String> {
        let r = self.reports.get(&pc)?;
        let its = r.went.iter().find(|w| w.0 == game).and_then(|w| match &w.2 {
            Went::Not(why) => Some(why.clone()),
            _ => None,
        });
        its.or_else(|| r.said.clone().filter(|s| s.1).map(|s| s.0))
    }

    /// How much of the saves of `game` has come.
    pub(super) fn progress_of(&self, game: GameId) -> Option<(u64, u64)> {
        let (pair, _) = self.now.as_ref().filter(|(p, _)| p.here == game)?;
        self.now(pair.pc)?.1
    }

    /// The saves of the game `id` are being replaced here, by those of this PC.
    pub fn taking_for(&self, id: GameId) -> Option<i64> {
        let swaps = |s: &Stage| matches!(s, Stage::Take(_, taking) if taking.swap.begun());
        self.now.as_ref().filter(|(p, s)| p.here == id && swaps(s)).map(|(p, _)| p.pc)
    }

    /// The game whose saves are being replaced here.
    fn replacing(&self) -> Option<GameId> {
        self.now.as_ref().map(|(p, _)| p.here).filter(|id| self.taking_for(*id).is_some())
    }

    /// Saves are being replaced here, or will be once the other PC has said that its own are still the same.
    fn taking(&self) -> bool {
        matches!(&self.now, Some((_, Stage::Take(..))))
    }

    /// The game under way with `pc`, and how much of its saves is here.
    pub fn now(&self, pc: i64) -> Option<(GameId, Option<(u64, u64)>)> {
        let (pair, stage) = self.now.as_ref().filter(|(p, _)| p.pc == pc)?;
        let progress = match stage {
            Stage::Fetch(_, p, _) => Some(p.now()).filter(|(_, of)| *of > 0),
            _ => None,
        };
        Some((pair.here, progress))
    }

    /// The player doesn't want to wait for `pc` any longer. Saves that are being put in their place now are, in full.
    pub fn stop_getting(&mut self, pc: i64) {
        self.sums.remove(&pc);
        self.then_send.retain(|t| t.0 != pc);
        self.listing.retain(|l| l.0 != pc);
        self.drop_todo(|p| p.pc == pc);
        let ends = self.stop_now(|p| p.pc == pc);
        let r = self.reports.entry(pc).or_default();
        // (Else the one that is put in its place tells how it went.)
        if ends && r.went.is_empty() {
            r.said = Some(("Stopped. Nothing was changed.".into(), false));
        }
    }

    /// What is still to come and `it` names isn't done, and its zips go.
    fn drop_todo(&mut self, it: impl Fn(&Pair) -> bool) {
        self.todo.retain(|t| {
            let goes = it(t.pair());
            if let (true, Todo::Take(_, came, ..)) = (goes, t) {
                remove(came);
            }
            !goes
        });
    }

    /// End what is under way, if `it` names it. False: saves are being put in their place, which goes on to its end.
    fn stop_now(&mut self, it: impl Fn(&Pair) -> bool) -> bool {
        match self.now.take_if(|(p, _)| it(p)) {
            // (Not begun: its worker changes nothing any more.)
            Some((_, Stage::Take(_, taking))) if taking.swap.never() => remove(&taking.came),
            Some((pair, Stage::Take(rx, taking))) => {
                self.now = Some((pair, Stage::Take(rx, Taking { last: true, ..taking })));
                return false;
            }
            Some((_, Stage::Fetch(rx, progress, _))) => {
                progress.stop();
                self.unwanted.push(rx);
            }
            Some((_, Stage::Compare(_, came))) => remove(&came),
            Some((_, Stage::Look(_) | Stage::Mine(_))) | None => {}
        }
        true
    }

    /// Remove the zips that came after nobody waited for them any more.
    fn clear_unwanted(&mut self) {
        self.unwanted.retain(|rx| match rx.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(Ok(Some(got))) => {
                let _ = std::fs::remove_file(got.zip);
                false
            }
            _ => false,
        });
    }

    /// Nothing more is done with `pc` (None: with any). Saves that are being put in their place now are, in full.
    pub fn stop(&mut self, pc: Option<i64>) {
        let it = |p: i64| pc.is_none_or(|pc| pc == p);
        self.listing.retain(|l| !it(l.0));
        self.drop_todo(|p| it(p.pc));
        self.offering.retain(|o| !it(o.0));
        for o in self.open.extract_if(.., |o| it(o.pc())) {
            if let Open::Whose { came, .. } = o {
                remove(&came);
            }
        }
        self.offered.retain(|o| !it(o.0));
        self.reports.retain(|p, _| !it(*p));
        self.sent.retain(|(p, _), _| !it(*p));
        self.sums.retain(|p, _| !it(*p));
        self.seen.retain(|(p, _), _| !it(*p));
        self.then_send.retain(|t| !it(t.0));
        self.drop_card(|c| it(c.pc));
        self.stop_now(|p| it(p.pc));
    }
}

impl Todo {
    fn pair(&self) -> &Pair {
        match self {
            Todo::Get(p) | Todo::Take(p, ..) => p,
        }
    }
}

/// `<data>/sharing`: zips on their way, never anything that is kept.
fn folder(data: &Path) -> PathBuf {
    data.join("sharing")
}

/// Zips of before Lodestar was closed: nobody asks for them any more.
pub(super) fn clean(data: &Path) {
    let dirs = std::fs::read_dir(folder(data).join("from")).into_iter().flatten().flatten().map(|e| e.path());
    for d in dirs.chain([folder(data).join("to")]) {
        for f in std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|e| e == "zip" || e == "part") {
                let _ = std::fs::remove_file(f);
            }
        }
        let _ = std::fs::remove_dir(&d);
    }
}

fn remove(came: &Came) {
    let _ = std::fs::remove_file(&came.zip);
}

/// Said of games that save on a memory card, which holds other games' saves too.
pub const CARDS: &str = "Saves on memory cards can't be shared between your PCs yet.";

/// Saves with the PC `name` are switched off here.
fn off_here(name: &str) -> String {
    format!("Saves with {name} are off. Choose \"When I ask\" for it in Settings, Share between PCs.")
}

/// Why the saves on the PC `pc` ("this PC" when they are here) can't be used now.
fn why_not(no: No, pc: Option<&str>) -> String {
    let on = pc.map_or("this PC".to_string(), str::to_string);
    match no {
        No::Off => format!("{on} doesn't share saves now. Look there in Settings, Share between PCs."),
        No::NotThere => format!("It isn't on {on}."),
        No::Online => "It is an online game: its servers keep the progress.".into(),
        No::Cloud => "Its store's cloud keeps its saves already.".into(),
        No::Empty => format!("There are no saves of it on {on}."),
        No::NotSure => format!(
            "It isn't certain yet that its save folder on {on} is the right one. Look at the game's Save folders and choices there."
        ),
        No::Unread => format!("Not all of its save folders on {on} can be read."),
        No::WholeGame => "Its save is a copy of the whole game.".into(),
        No::OnCard => format!("It saves on a memory card on {on}. {CARDS}"),
        No::NotYet => "Saves the way its emulator keeps them can't be shared between your PCs yet.".into(),
        No::Program => "There is a program among its saves, and programs are never sent.".into(),
        No::Running => format!("Close it on {on} first."),
        No::JustChanged => format!("It saved on {on} just now. Try again in a minute."),
        No::Busy => format!("Its saves are being changed on {on} right now. Try again in a moment."),
        No::ByHand => format!("On {on}, saves only go by hand."),
        No::Failed => format!("Its saves on {on} couldn't be prepared."),
        No::Other
        | No::Installed
        | No::Private
        | No::FolderUnclear
        | No::FolderWide
        | No::FolderPrefix
        | No::FolderBesideStore
        | No::FolderShared
        | No::FolderStore
        | No::Java
        | No::Another => format!("{on} doesn't send them. Update Lodestar on both PCs."),
    }
}

fn not_line(not: &Not, pc: &str) -> String {
    match not {
        Not::Connected => format!("{pc} isn't connected any more."),
        Not::Older => format!("Update Lodestar on {pc} first."),
        Not::No(no) => why_not(*no, Some(pc)),
        Not::Room(need, free) => {
            format!("Not enough room on this PC: {} needed, {} free.", size_label(*need), size_label(*free))
        }
        Not::Failed(why) => format!("The saves of {pc} didn't arrive whole: {why}."),
    }
}

fn cant_line(cant: &Cant, game: &str, pc: &str) -> String {
    match cant {
        Cant::Here(no) => why_not(*no, None),
        Cant::Bad(why) => format!("The saves of {pc} can't be used: {why}."),
        Cant::StartFirst => format!("Start {game} once on this PC and close it, then get its saves."),
        Cant::Where => {
            "It isn't clear where its saves go on this PC. Add the folder in the game's Save folders and choices, then \
                        try again."
                .into()
        }
        Cant::Changed => "Its saves changed meanwhile. Try again.".into(),
        Cant::Failed(why) => why.clone(),
    }
}

/// "today, 3 files, 2.1 MB".
fn side_line(s: &Side) -> String {
    if s.files == 0 {
        return "no saves".into();
    }
    let files = if s.files == 1 { "1 file".to_string() } else { format!("{} files", s.files) };
    let when = s.newest.map(|t| format!("{}, ", format_last_played(Some(t)).to_lowercase())).unwrap_or_default();
    format!("{when}{files}, {}", size_label(s.bytes))
}

/// What the player should know before they choose, `pc`'s saves being the odd ones.
fn doubt_line(d: Doubt, pc: &str) -> Option<String> {
    Some(match d {
        Doubt::NeverInStep | Doubt::BothChanged => return None,
        Doubt::GoneHere => "This PC had saves of it before, and has none now.".into(),
        Doubt::FarLess => format!("{pc}'s saves are much smaller than before. Was the game started anew there?"),
        Doubt::Older => format!("{pc}'s saves are the same as at an earlier time."),
        Doubt::PutBack => format!("A backup was restored on {pc}."),
        Doubt::PutBackHere => "You restored a backup on this PC.".into(),
        Doubt::NewPlace => format!("The game was set up anew on {pc}."),
        Doubt::MostGo => format!("Most of the save files on this PC aren't on {pc} any more."),
        Doubt::OnlyHere => "It would replace a file that only this PC has.".into(),
    })
}

/// A question as both modes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    pub lines: Vec<String>,
    pub answers: Vec<(String, Answered)>,
}

/// At most this many names in a sentence.
const NAMES: usize = 6;

pub(crate) fn some_names(names: &[String]) -> String {
    let shown = names.iter().take(NAMES).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > NAMES { format!("{shown} and {} more", names.len() - NAMES) } else { shown }
}

impl AppState {
    pub(super) fn pc_named(&self, id: i64) -> String {
        self.sharing.pcs.iter().find(|p| p.id == id).map_or("the other PC".into(), |p| p.name.clone())
    }

    pub(super) fn asker(&self, pc: i64) -> Option<Asker> {
        let key = self.sharing.pcs.iter().find(|p| p.id == pc)?.key;
        Some(self.sharing.service.as_ref()?.asker(key))
    }

    pub(super) fn save_ref(&self, id: GameId) -> Option<GameRef> {
        Some(self.game_info(self.library.get(id)?).game)
    }

    pub(super) fn name_of(&self, id: GameId) -> String {
        self.library.get(id).map_or("A game".into(), |g| g.display_name().to_string())
    }

    /// The game whose saves are being replaced here by another PC's.
    pub(crate) fn replaced_from_a_pc(&self) -> Option<GameId> {
        self.sharing.exchanges.replacing()
    }

    /// A start of the game `id` waits for its saves from another PC, which are being put in their place.
    pub(crate) fn start_waits_for_a_pc(&self, id: GameId) -> bool {
        self.sharing.exchanges.taking_for(id).is_some_and(|pc| self.sharing.before_play.waits(pc, id))
    }

    /// The game `id` starts now: saves that wait to be put in their place aren't. False: they are being put there, which
    /// is said.
    pub(crate) fn starts_with_these_saves(&mut self, id: GameId, action: Option<usize>) -> bool {
        if !self.sharing.exchanges.keep_from_swapping(id) {
            return self.saves_gate(id, action);
        }
        let its = |(p, s): &mut (Pair, Stage)| p.here == id && matches!(s, Stage::Take(..));
        if let Some((pair, Stage::Take(_, taking))) = self.sharing.exchanges.now.take_if(its) {
            remove(&taking.came);
            self.went(&pair, Went::Not(why_not(No::Running, None)));
        }
        true
    }

    /// What both had of the game `id`, as long as it is still the game `there` on that PC.
    pub(super) fn game_note(&self, pc: i64, id: GameId, there: GameId) -> Option<Note> {
        self.db.shared_game(pc, &self.save_ref(id)?).ok()?.note.filter(|n| n.game == there)
    }

    /// `apart`: the player keeps both PCs' saves as they are.
    fn note_game(&self, pc: i64, ids: (GameId, GameId), mine: BTreeMap<String, Mine>, theirs: State, apart: bool) {
        let (id, there) = ids;
        let Some(game) = self.save_ref(id).filter(|_| self.sharing.pcs.iter().any(|p| p.id == pc)) else { return };
        let before = self.game_note(pc, id, there);
        let note = Note { apart, ..Note::next(before.as_ref(), mine, theirs, there, now_unix()) };
        if let Err(e) = self.db.keep_note(pc, &game, &note) {
            log::warn!("sharing: what is in step couldn't be noted: {e:#}");
        }
    }

    /// Saves go to another PC, or may. With save backups off as well: a sync finds a game's saves itself, and keeps a
    /// copy of what it replaces.
    pub(crate) fn syncs_saves(&self) -> bool {
        self.config.sharing.enabled && self.sharing.pcs.iter().any(|p| p.saves != SavesWith::Off)
    }

    pub(super) fn saves_off_with(&self, pc: i64) -> bool {
        self.sharing.pcs.iter().any(|p| p.id == pc && p.saves == SavesWith::Off)
    }

    /// Get saves from the PC `pc`.
    pub(crate) fn get_saves(&mut self, pc: i64, which: Which) {
        if self.sharing.exchanges.busy(pc) {
            return;
        }
        let name = self.pc_named(pc);
        let said = if self.saves_off_with(pc) {
            Some(off_here(&name))
        } else {
            self.asker(pc).is_none().then(|| not_line(&Not::Connected, &name))
        };
        let ex = &mut self.sharing.exchanges;
        ex.sums.remove(&pc);
        ex.drop_card(|c| c.pc == pc);
        if which == Which::LookAll {
            // (Else what the player chose to send still is, after this.)
            ex.then_send.retain(|t| t.0 != pc);
            if said.is_none() {
                ex.sums.insert(pc, card::Sum::default());
            }
        }
        // (What waits to be got without a click is part of this one, or is tried again later.)
        ex.drop_todo(|p| p.pc == pc && p.by == By::News);
        // (Nothing is asked anew where nothing is got.)
        for o in ex.open.extract_if(.., |o| said.is_none() && o.pc() == pc && o.is_of(&which)) {
            if let Open::Whose { came, .. } = o {
                remove(&came);
            }
        }
        ex.offered.retain(|o| o.0 != pc);
        let of = match which {
            Which::Game(g) | Which::Look(g) => Some(g),
            _ => None,
        };
        ex.reports.insert(pc, Report { of, said: said.clone().map(|s| (s, true)), ..Default::default() });
        if said.is_none()
            && let Some(asker) = self.asker(pc)
        {
            self.sharing.exchanges.listing.push((pc, which, asker.games()));
        }
    }

    /// What the player has to know of the saves that were got from `pc` just now. None: all is well, or there are none.
    pub(super) fn saves_need_the_player(&self, pc: i64) -> Option<String> {
        let (r, name) = (self.sharing.exchanges.reports.get(&pc)?, self.pc_named(pc));
        if let Some((said, true)) = &r.said {
            return Some(format!("The saves didn't come. {said}"));
        }
        let none = [No::Empty, No::NotThere, No::Online, No::Cloud];
        let fine: Vec<String> = none.iter().flat_map(|n| [why_not(*n, None), why_not(*n, Some(&name))]).collect();
        let needs = |w: &&(GameId, String, Went)| match &w.2 {
            Went::Asked => true,
            Went::Not(why) => !fine.contains(why),
            _ => false,
        };
        match r.went.iter().filter(needs).collect::<Vec<_>>()[..] {
            [] => None,
            [(_, game, Went::Not(why))] => Some(format!("The saves of {game}: {why}")),
            [(_, game, _)] => Some(format!("The saves of {game} need your answer: page Share between PCs.")),
            ref some => {
                let games: Vec<String> = some.iter().map(|w| w.1.clone()).collect();
                Some(format!("Not all saves came: {}. Why is on the page Games on {name}.", some_names(&games)))
            }
        }
    }

    /// Ask the PC `pc` to get this one's saves (of one game, or all).
    pub(crate) fn send_saves(&mut self, pc: i64, game: Option<GameId>) {
        let name = self.pc_named(pc);
        let said = match self.asker(pc) {
            _ if self.saves_off_with(pc) => (off_here(&name), true),
            None => (not_line(&Not::Connected, &name), true),
            Some(asker) => {
                let answer = asker.offer(game.into_iter().collect());
                self.sharing.exchanges.offering.push((pc, answer));
                (format!("Asking {name}…"), false)
            }
        };
        self.sharing.exchanges.drop_card(|c| c.pc == pc);
        self.sharing.exchanges.sums.remove(&pc);
        self.sharing.exchanges.reports.insert(pc, Report { of: game, said: Some(said), ..Default::default() });
    }

    /// The answer to a PC that wants to send its saves: get them; `always`: from now on without asking.
    pub(crate) fn answer_offer(&mut self, pc: i64, get: bool, always: bool) {
        let offered = self.sharing.exchanges.offered.extract_if(.., |o| o.0 == pc).next();
        if always {
            self.take_from(pc, true);
        }
        if let Some((_, games)) = offered.filter(|_| get) {
            self.get_saves(pc, sent(games));
        }
    }

    /// The player's click on "Stop".
    pub(crate) fn stop_getting_saves(&mut self, pc: i64) {
        if let Some(game) = self.sharing.exchanges.by_itself_now(pc) {
            self.put_off_news(pc, game);
        }
        self.sharing.exchanges.stop_getting(pc);
    }

    /// … or to be asked again.
    pub(crate) fn ask_before_taking(&mut self, pc: i64) {
        self.take_from(pc, false);
    }

    /// Whether saves of the PC `pc` that are newer are got without asking.
    pub(crate) fn take_from(&mut self, pc: i64, always: bool) {
        if let Err(e) = self.db.take_from(pc, always) {
            log::warn!("sharing: {e:#}");
        }
        self.reload_sharing();
    }

    /// The player answered the question about `game` and `pc`.
    pub(crate) fn answer_saves(&mut self, pc: i64, game: GameId, answer: &Answered) {
        let open = &mut self.sharing.exchanges.open;
        let Some(o) = open.extract_if(.., |o| (o.pc(), o.game()) == (pc, game)).next() else { return };
        let waits = self.sharing.before_play.waits(pc, game);
        let went = match (o, answer) {
            (Open::Whose { there, came, compared, .. }, Answered::Theirs) => {
                let by = if waits { By::Play } else { By::Click };
                let pair = Pair { pc, here: game, there, one: true, by, again: 0 };
                let todo = Todo::Take(pair, came, compared.shown, true);
                self.sharing.exchanges.todo.push_front(todo);
                self.sharing.exchanges.reports.entry(pc).or_default().went.retain(|w| w.0 != game);
                return;
            }
            (Open::Whose { there, came, compared, .. }, Answered::Ours) => {
                remove(&came);
                // (Not asked again until something changes there. What wasn't newer needs no word.)
                if matches!(compared.stand, Stand::Ask(_)) {
                    self.note_game(pc, (game, there), compared.mine, compared.theirs, true);
                    self.saves_to_tell(game, None);
                }
                Went::NothingNewer
            }
            (Open::Whose { came, .. }, _) => {
                remove(&came);
                self.put_off_news(pc, game);
                Went::Not("Not decided yet. Nothing was changed.".into())
            }
            (Open::Which { there, look, one, .. }, Answered::Is(id)) => {
                if let Some((id, name)) = there.iter().find(|t| t.0 == *id) {
                    self.pick_game(pc, game, Some((*id, name)));
                    self.sharing.exchanges.reports.entry(pc).or_default().went.retain(|w| w.0 != game);
                    self.sharing.exchanges.todo.push_back(Todo::Get(Pair {
                        pc,
                        here: game,
                        there: *id,
                        // (One of a look at all games is summed up.)
                        one: one || !look,
                        by: if look { By::Look } else { By::Click },
                        again: 0,
                    }));
                }
                return;
            }
            (Open::Which { .. }, Answered::NoneOfThem) => {
                self.pick_game(pc, game, None);
                Went::Not(why_not(No::NotThere, Some(&self.pc_named(pc))))
            }
            (Open::Which { .. }, _) => Went::Not("Not decided yet.".into()),
        };
        if waits {
            self.got_before_play(pc, game, &went);
        }
        self.report(pc, game, went);
        // (Of a look at all games, the sum says it.)
        let ex = &mut self.sharing.exchanges;
        if let (Some(sum), Answered::Ours | Answered::Later) = (ex.sums.get_mut(&pc), answer) {
            *(if *answer == Answered::Ours { &mut sum.apart } else { &mut sum.later }) += 1;
            if let Some(r) = ex.reports.get_mut(&pc) {
                r.went.retain(|w| w.0 != game);
            }
        }
    }

    pub(crate) fn pick_game(&self, pc: i64, game: GameId, there: Option<(GameId, &str)>) {
        if let Some(g) = self.save_ref(game)
            && let Err(e) = self.db.pick_game(pc, &g, there)
        {
            log::warn!("sharing: which game it is couldn't be kept: {e:#}");
        }
    }

    /// How it went with `pair`.
    fn went(&mut self, pair: &Pair, went: Went) {
        let Pair { pc, here, by, .. } = *pair;
        if matches!(went, Went::InStep | Went::NothingNewer) {
            // (What a look found before is over.)
            self.sharing.exchanges.seen.remove(&(pc, here));
        }
        // (A start that waits for them says it itself.)
        let waits = self.sharing.before_play.waits(pc, here);
        if by == By::Look {
            // (That they are the same is on the card, or in the sum, by now.)
            let known = self.sharing.exchanges.card.as_ref().is_some_and(|c| (c.pc, c.game) == (pc, here));
            match went {
                Went::InStep => self.saves_went(pc, here, &went, true),
                Went::Not(_) | Went::Asked if !known => self.tell(pc, here, went),
                _ => {}
            }
            return;
        }
        if by == By::Click {
            self.report(pc, here, went.clone());
            if waits {
                self.got_before_play(pc, here, &went);
            }
            return;
        }
        if let Went::Not(why) = &went {
            log::info!("sharing: new saves not taken by itself ({} characters of reason)", why.len());
        }
        self.saves_went(pc, here, &went, waits);
        if waits {
            self.got_before_play(pc, here, &went);
        }
    }

    fn report(&mut self, pc: i64, game: GameId, went: Went) {
        self.saves_went(pc, game, &went, true);
        let name = self.name_of(game);
        if let Went::Not(why) = &went {
            self.saves_didnt_come(pc, game);
            // (Not why: it may name a folder.)
            log::info!("sharing: saves of {name} not taken ({} characters of reason)", why.len());
        }
        self.tell(pc, game, went);
    }

    fn tell(&mut self, pc: i64, game: GameId, went: Went) {
        let name = self.name_of(game);
        let left = self.sharing.exchanges.todo.iter().filter(|t| t.pair().pc == pc).count();
        let r = self.sharing.exchanges.reports.entry(pc).or_default();
        r.went.retain(|w| w.0 != game);
        r.went.push((game, name, went));
        r.left = left;
    }

    /// Each frame while sharing is off: saves that were being put in their place are, in full, and what came of it is
    /// noted. Until then their game can't be started.
    pub(super) fn finish_taking(&mut self) {
        if self.sharing.exchanges.now.is_some() {
            self.step();
            self.note_under_way();
        }
    }

    /// The player switched off that saves come without a click, for a PC or all: what waits or is on its way doesn't.
    /// Those that are being put in their place are, in full.
    fn drop_what_isnt_wanted(&mut self) {
        let pcs = &self.sharing.pcs;
        let wanted = |pc: i64| pcs.iter().any(|p| p.id == pc && p.saves == SavesWith::Themselves && p.takes);
        let goes = |p: &Pair| p.by == By::News && !wanted(p.pc);
        self.sharing.exchanges.drop_todo(goes);
        self.sharing.exchanges.stop_now(goes);
    }

    /// Each frame while sharing is on.
    pub(super) fn poll_exchanges(&mut self) {
        while let Some(q) = self.sharing.service.as_ref().and_then(|s| s.next_question()) {
            self.answer_question(q);
        }
        self.pass_on_packed();
        self.sharing.exchanges.clear_unwanted();
        for (pc, said) in take_ready(&mut self.sharing.exchanges.offering) {
            let name = self.pc_named(pc);
            let said = match said.unwrap_or(Err(Not::Connected)) {
                Ok(()) => (format!("{name} was asked. If it doesn't get them by itself, say yes there."), false),
                Err(not) => (not_line(&not, &name), true),
            };
            self.sharing.exchanges.reports.entry(pc).or_default().said = Some(said);
        }
        self.games_told();
        self.send_what_waits();
        self.drop_what_isnt_wanted();
        self.poll_by_itself();
        self.poll_before_play();
        self.look_after_play();
        // (Many small steps may be done already.)
        for _ in 0..64 {
            if !self.step() {
                break;
            }
        }
        self.note_under_way();
    }

    /// Which game's saves are on their way, for the limits of a job that runs now.
    pub(super) fn note_under_way(&mut self) {
        let ex = &mut self.sharing.exchanges;
        let now = ex.now.as_ref().map(|(p, _)| p.here);
        if ex.under_way != now {
            ex.under_way = now;
            self.saves_limits_changed();
        }
    }

    /// What another PC wants of this one.
    fn answer_question(&mut self, q: Question) {
        let Some(pc) = self.sharing.pcs.iter().find(|p| p.key == q.from).cloned() else { return };
        let off = pc.saves == SavesWith::Off;
        // (Games of the library only: a memory card, an item of the save backups too, isn't one.)
        let there = |st: &AppState, id| st.library.get(id).is_some_and(|g| can_back_up(g) && !g.hidden);
        // (Whoever asked may be gone: then a reply goes nowhere.)
        match q.what {
            Asked::Games { reply } => {
                let games = self.library.games.iter().filter(|g| can_back_up(g) && !g.hidden);
                let _ = reply.send(games.filter_map(tell).collect());
            }
            Asked::Saves { game, known, reply } => {
                let no = match () {
                    _ if off => Some(No::Off),
                    _ if !there(self, game) => Some(No::NotThere),
                    _ => None,
                };
                if let Some(no) = no {
                    let _ = reply.send(Err(no));
                    return;
                }
                let dir = folder(&self.paths.data_dir).join("to");
                let made = self.ask_worker(game, |reply| What::Make { dir, known, reply });
                self.sharing.exchanges.packing.push(Packing { pc: pc.id, game, made, reply });
            }
            Asked::Still { game, digest, reply } => {
                if off || self.gives_way(&pc) {
                    let _ = reply.send(Err(No::Busy));
                } else if !there(self, game) {
                    let _ = reply.send(Err(No::NotThere));
                } else {
                    self.send_ask(game, What::Still { digest, reply });
                }
            }
            Asked::Settled { game, theirs, digest, state } => {
                let sent = self.sharing.exchanges.sent.remove(&(pc.id, game));
                if let Some((_, mine)) = sent.filter(|(d, _)| *d == digest) {
                    self.note_game(pc.id, (game, theirs), mine, state, false);
                    self.in_step_by_that_pc(pc.id, theirs);
                }
            }
            Asked::Offer { games, reply } => {
                let no = if off { Some(No::Off) } else { self.sharing.exchanges.busy(pc.id).then_some(No::Busy) };
                let _ = reply.send(no.map_or(Ok(()), Err));
                if no.is_some() {
                    return;
                }
                if pc.takes {
                    return self.get_saves(pc.id, sent(games));
                }
                self.sharing.exchanges.offered.retain(|o| o.0 != pc.id);
                self.sharing.exchanges.offered.push((pc.id, games));
                let place = "Settings, Share between PCs";
                self.notify_long(format!("{} wants to send its saves to this PC. Say yes or no in {place}.", pc.name));
            }
            Asked::Newer { game, known, reply } => {
                let no = match () {
                    _ if off => No::Off,
                    _ if pc.saves != SavesWith::Themselves => No::ByHand,
                    _ if !there(self, game) => No::NotThere,
                    _ => return self.say_which(game, known, reply),
                };
                let _ = reply.send(Err(no));
            }
            Asked::Installed { reply } => {
                let _ = reply.send(self.games_to_show(&pc));
            }
            // (It isn't on yet.)
            Asked::InStep { reply } => drop(reply.send(Err(No::Off))),
            Asked::Files { game, reply } => self.give_files(&pc, game, reply),
            Asked::News { games, reply } => {
                let _ = reply.send(self.heard_news(&pc, games));
            }
        }
    }

    /// Both PCs may be putting saves in their place, each waiting to hear from the other that its own are still the
    /// same. This one says "not now" then, or (the other of the two) answers once it is done.
    fn gives_way(&self, pc: &PairedPc) -> bool {
        self.sharing.exchanges.taking() && self.db.sharing_key().ok().flatten().is_none_or(|me| me < pc.key)
    }

    fn send_ask(&mut self, game: GameId, what: What) {
        if let Some(g) = self.library.get(game) {
            let game = self.game_info_adopting(g);
            self.saves_send(Job::ForPc(Box::new(Ask { game, what })));
        }
    }

    pub(super) fn ask_worker<T>(&mut self, game: GameId, what: impl FnOnce(Sender<T>) -> What) -> Receiver<T> {
        let (reply, answer) = bounded(1);
        self.send_ask(game, what(reply));
        answer
    }

    /// Zips that are made go on to the PC that wants them, and are remembered for the note.
    fn pass_on_packed(&mut self) {
        let ex = &mut self.sharing.exchanges;
        let mut waiting = vec![];
        for p in std::mem::take(&mut ex.packing) {
            match p.made.try_recv() {
                Err(TryRecvError::Empty) => waiting.push(p),
                Err(TryRecvError::Disconnected) => drop(p.reply.send(Err(No::Failed))),
                Ok(made) => {
                    if let Ok(Some(m)) = &made {
                        ex.sent.insert((p.pc, p.game), (m.state.digest.clone(), m.mine.clone()));
                    }
                    if let Err(crossbeam_channel::SendError(Ok(Some(m)))) = p.reply.send(made) {
                        let _ = std::fs::remove_file(&m.zip);
                    }
                }
            }
        }
        ex.packing.extend(waiting);
    }

    /// The other PC said which games it has: those that are meant are next.
    fn games_told(&mut self) {
        let listing = std::mem::take(&mut self.sharing.exchanges.listing);
        for (pc, which, said) in listing {
            let there = match said.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.sharing.exchanges.listing.push((pc, which, said));
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err(Not::Connected),
                Ok(there) => there,
            };
            match there {
                Ok(there) => self.pair_games(pc, &which, &there),
                Err(not) => {
                    let said = Some((not_line(&not, &self.pc_named(pc)), true));
                    self.sharing.exchanges.reports.entry(pc).or_default().said = said;
                }
            }
        }
    }

    fn pair_games(&mut self, pc: i64, which: &Which, there: &[Told]) {
        let here: Vec<Told> = self.library.games.iter().filter(|g| can_back_up(g)).filter_map(tell).collect();
        let found = matches(&here, there);
        let wanted = |id: GameId| match which {
            Which::Offered(v) => v.is_empty() || v.contains(&id),
            Which::Sent(it) => *it == id,
            _ => true,
        };
        let (look, by) = (which.looks(), if which.looks() { By::Look } else { By::Click });
        let name = |id: GameId| there.iter().find(|t| t.id == id).map(|t| t.name.clone()).unwrap_or_default();
        let pc_name = self.pc_named(pc);
        let mut taken: Vec<GameId> = vec![];
        let mut todo = vec![];
        for t in &here {
            let one = [Which::Game(t.id), Which::Look(t.id)].contains(which);
            if !one && (matches!(which, Which::Game(_) | Which::Look(_)) || !t.installed) {
                continue;
            }
            if !t.installed {
                self.report(pc, t.id, Went::Not("Install it on this PC first, then get its saves.".into()));
                continue;
            }
            // What the player said counts, while that game is still there. Said "none" for this one game now: asked
            // again. (Nothing was asked where nothing is like it.)
            let few = matches!(which, Which::Offered(v) if !v.is_empty());
            let like = one || few || found.contains_key(&t.id);
            let picked = self.save_ref(t.id).filter(|_| like).and_then(|g| self.db.shared_game(pc, &g).ok()?.picked);
            let found = match picked {
                Some(Some((id, n))) if there.iter().any(|t| t.id == id && t.name == n) => Some(Match::Same(id)),
                Some(None) if !one => None,
                _ => found.get(&t.id).cloned(),
            };
            match found {
                Some(Match::Same(id)) if wanted(id) && !taken.contains(&id) => {
                    taken.push(id);
                    let one = one || matches!(which, Which::Sent(_));
                    todo.push(Todo::Get(Pair { pc, here: t.id, there: id, one, by, again: 0 }));
                }
                Some(Match::OtherVersion(id)) if wanted(id) => {
                    let why =
                        format!("{pc_name} has its other version (Linux or Windows). The two keep their saves apart.");
                    self.report(pc, t.id, Went::Not(why));
                }
                Some(Match::Ask(ids)) if ids.iter().any(|id| wanted(*id)) => {
                    let there = ids.iter().map(|id| (*id, name(*id))).collect();
                    self.sharing.exchanges.open.push(Open::Which { pc, game: t.id, there, look, one });
                    self.report(pc, t.id, Went::Asked);
                }
                _ if one => self.report(pc, t.id, Went::Not(why_not(No::NotThere, Some(&pc_name)))),
                _ => {}
            }
        }
        let none = todo.is_empty();
        self.sharing.exchanges.todo.extend(todo);
        let left = self.sharing.exchanges.todo.iter().filter(|t| t.pair().pc == pc).count();
        let r = self.sharing.exchanges.reports.entry(pc).or_default();
        r.left = left;
        if none && r.went.is_empty() {
            r.said = Some((format!("None of {pc_name}'s games is installed on this PC."), false));
        }
    }

    /// One step of what is under way. False: it waits, or nothing is.
    fn step(&mut self) -> bool {
        let Some((pair, stage)) = self.sharing.exchanges.now.take() else {
            if self.waits_for_the_next() {
                return false;
            }
            let Some(todo) = self.next_todo() else { return false };
            self.begin(todo);
            return true;
        };
        /// What came, or the stage as it is while nothing did.
        macro_rules! came {
            ($rx:expr, $stage:expr, $gone:expr) => {
                match $rx.try_recv() {
                    Ok(said) => said,
                    Err(TryRecvError::Disconnected) => Err($gone),
                    Err(TryRecvError::Empty) => {
                        self.sharing.exchanges.now = Some((pair, $stage));
                        return false;
                    }
                }
            };
        }
        match stage {
            Stage::Look(rx) => match came!(rx, Stage::Look(rx), No::Failed) {
                Ok(files) => self.fetch(pair, files),
                Err(no) => self.went(&pair, Went::Not(why_not(no, None))),
            },
            Stage::Fetch(rx, progress, files) => match came!(rx, Stage::Fetch(rx, progress, files), Not::Connected) {
                Ok(Some(got)) => {
                    self.came_from(pair.pc, pair.there, &got.state.digest);
                    let note = self.game_note(pair.pc, pair.here, pair.there);
                    let came = Came { zip: got.zip, state: got.state, held: got.held, note };
                    let theirs = came.clone();
                    let rx = self.ask_worker(pair.here, |reply| What::Compare { came: theirs, reply });
                    self.sharing.exchanges.now = Some((pair, Stage::Compare(rx, came)));
                }
                Ok(None) if pair.by == By::Look => {
                    let rx = self.ask_worker(pair.here, |reply| What::State { seen: None, reply });
                    self.sharing.exchanges.now = Some((pair, Stage::Mine(rx)));
                }
                Ok(None) => self.went(&pair, Went::NothingNewer),
                Err(Not::No(No::Empty)) if pair.by == By::Look => self.looked(&pair, |ex, p| {
                    if p.one {
                        ex.show_card(card::Card { pc: p.pc, game: p.here, found: card::Found::NoneThere(files) });
                    } else if files > 0 {
                        ex.sums.entry(p.pc).or_default().here.push(p.here);
                    }
                }),
                // (Of all games, those never played there need no word each.)
                Err(Not::No(No::Empty)) if !pair.one => self.went(&pair, Went::NothingNewer),
                // (Cut off on its way: from the start, once the PC is back.)
                Err(Not::Connected) if pair.again < 2 => {
                    let again = pair.again + 1;
                    self.sharing.exchanges.todo.push_front(Todo::Get(Pair { again, ..pair }));
                }
                Err(not) => {
                    let why = not_line(&not, &self.pc_named(pair.pc));
                    self.went(&pair, Went::Not(why));
                }
            },
            Stage::Mine(rx) => match came!(rx, Stage::Mine(rx), No::Failed) {
                Ok(Some((state, _))) => self.look_here(&pair, &state),
                Ok(None) => self.went(&pair, Went::Not(why_not(No::Failed, None))),
                Err(no) => self.went(&pair, Went::Not(why_not(no, None))),
            },
            Stage::Compare(rx, came) => {
                let said = came!(rx, Stage::Compare(rx, came), Cant::Here(No::Failed));
                self.compared(pair, came, said);
            }
            Stage::Take(rx, taking) => {
                let said = came!(rx, Stage::Take(rx, taking), Cant::Here(No::Failed));
                self.taken(pair, taking, said);
            }
        }
        true
    }

    /// The place of the next one. What nobody clicked for waits until no game runs.
    fn next_place(&self) -> Option<usize> {
        let playing = !self.launcher.active_games().is_empty();
        self.sharing.exchanges.todo.iter().position(|t| !(playing && t.pair().by == By::News))
    }

    fn next_todo(&mut self) -> Option<Todo> {
        let place = self.next_place()?;
        self.sharing.exchanges.todo.remove(place)
    }

    /// The connection ended meanwhile: often it is back in a moment.
    fn waits_for_the_next(&mut self) -> bool {
        let next = self.next_place().map(|n| self.sharing.exchanges.todo[n].pair().pc);
        let Some(pc) = next else { return false };
        let key = self.sharing.pcs.iter().find(|p| p.id == pc).map(|p| p.key);
        let status = self.sharing.status();
        let connected = key.and_then(|k| status?.pcs.get(&k).map(|p| p.connected));
        if connected != Some(false) {
            self.sharing.exchanges.waits = None;
            return false;
        }
        let waits = self.sharing.exchanges.waits.get_or_insert_with(Instant::now).elapsed() < BACK;
        if waits {
            self.ctx().request_repaint_after(Duration::from_secs(1));
        }
        waits
    }

    fn begin(&mut self, todo: Todo) {
        match todo {
            Todo::Get(pair) => {
                let rx = self.ask_worker(pair.here, |reply| What::Look { reply });
                self.sharing.exchanges.now = Some((pair, Stage::Look(rx)));
            }
            Todo::Take(pair, came, shown, asked) => self.take(pair, *came, shown, asked),
        }
    }

    fn fetch(&mut self, pair: Pair, files: usize) {
        let Some(asker) = self.asker(pair.pc) else {
            let why = not_line(&Not::Connected, &self.pc_named(pair.pc));
            return self.went(&pair, Went::Not(why));
        };
        // (Gone here: they are wanted also when that PC has nothing new.)
        let note = self.game_note(pair.pc, pair.here, pair.there).filter(|_| files > 0 && !pair.one);
        let known = note.map(|n| n.theirs.digest);
        let dir = folder(&self.paths.data_dir).join("from").join(pair.pc.to_string());
        let progress = Progress::default();
        self.asked_for(pair.pc, pair.there);
        let rx = asker.saves(pair.there, known, dir, progress.clone());
        self.sharing.exchanges.now = Some((pair, Stage::Fetch(rx, progress, files)));
    }

    fn compared(&mut self, pair: Pair, came: Came, said: Result<Compared, Cant>) {
        let went = match said {
            Ok(c) if pair.by == By::Look => return self.look_compared(pair, came, c),
            Ok(c) => match c.stand {
                Stand::Equal | Stand::Newer => return self.take(pair, came, c.shown, false),
                Stand::NothingNewer(ours) if !(ours && pair.one) => Went::NothingNewer,
                // (Asked for by itself: perhaps the older ones are wanted.)
                Stand::NothingNewer(_) | Stand::Ask(_) => {
                    // (What an earlier look found isn't so any more.)
                    self.sharing.exchanges.seen.remove(&(pair.pc, pair.here));
                    self.keep_seen(&pair, &c.stand, &c.shown, &c.theirs.digest);
                    let Pair { pc, here: game, there, .. } = pair.clone();
                    self.sharing.exchanges.open.push(Open::Whose {
                        pc,
                        game,
                        there,
                        came: Box::new(came),
                        compared: Box::new(c),
                    });
                    return self.went(&pair, Went::Asked);
                }
            },
            Err(cant) => Went::Not(cant_line(&cant, &self.name_of(pair.here), &self.pc_named(pair.pc))),
        };
        remove(&came);
        self.went(&pair, went);
    }

    /// Put `came` in its place, once the other PC says that its saves are still those.
    fn take(&mut self, pair: Pair, came: Came, shown: String, asked: bool) {
        let name = self.pc_named(pair.pc);
        let Some(asker) = self.asker(pair.pc) else {
            remove(&came);
            return self.went(&pair, Went::Not(not_line(&Not::Connected, &name)));
        };
        // (They would go to where it had its saves so far.)
        if self.itch_copying(pair.here) {
            remove(&came);
            let why = "Its saves are being copied for its first start with Proton. Try again in a moment.";
            return self.went(&pair, Went::Not(why.into()));
        }
        let (there, digest) = (pair.there, came.state.digest.clone());
        let busy = Arc::new(AtomicBool::new(false));
        let swap = Swap::default();
        let taking = Taking {
            came: came.clone(),
            shown: shown.clone(),
            asked,
            busy: busy.clone(),
            swap: swap.clone(),
            last: false,
        };
        let ready: Ready = Arc::new(move || {
            asker.still(there, &digest, &|| swap.wanted()).map_err(|not| {
                busy.store(not == Not::No(No::Busy), Relaxed);
                not_line(&not, &name)
            })?;
            if swap.begin() { Ok(()) } else { Err("It isn't wanted any more.".into()) }
        });
        let rx = self.ask_worker(pair.here, |reply| What::Take { came, shown, asked, ready, reply });
        self.sharing.exchanges.now = Some((pair, Stage::Take(rx, taking)));
    }

    fn taken(&mut self, mut pair: Pair, taking: Taking, said: Result<Taken, Cant>) {
        if pair.by == By::Look && said.is_err() {
            // (They were the same a moment ago, which was said. It isn't noted then.)
            return remove(&taking.came);
        }
        pair.again += 1;
        let Taking { came, shown, asked, busy, last, .. } = taking;
        let again = !last && pair.again <= AGAIN_MOST;
        if said.is_err() && busy.load(Relaxed) && again {
            return self.sharing.exchanges.todo.push_back(Todo::Take(pair, Box::new(came), shown, asked));
        }
        remove(&came);
        let went = match said {
            Ok(t) => {
                self.note_game(pair.pc, (pair.here, pair.there), t.mine, t.theirs, false);
                if let Some(asker) = self.asker(pair.pc) {
                    asker.settled(pair.there, pair.here, came.state.digest, t.state);
                }
                self.saves_tidied(t.tidy, false);
                if t.restored.same {
                    Went::InStep
                } else {
                    self.count_saves();
                    self.look_at_saves(pair.here);
                    Went::Got
                }
            }
            // Asked, or compared, anew.
            Err(Cant::Changed) if again => {
                return self.sharing.exchanges.todo.push_front(Todo::Get(pair));
            }
            Err(cant) => Went::Not(cant_line(&cant, &self.name_of(pair.here), &self.pc_named(pair.pc))),
        };
        let wrong = matches!(went, Went::Not(_));
        self.went(&pair, went);
        if wrong {
            self.no_start_without();
        }
    }

    /// The question whose saves of `game` to use, in words.
    pub(super) fn whose_shown(&self, pc: i64, game: GameId) -> Option<Shown> {
        let its = |o: &&Open| matches!(o, Open::Whose { .. }) && (o.pc(), o.game()) == (pc, game);
        self.sharing.exchanges.open.iter().find(its).map(|o| self.open_shown(o))
    }

    /// The question `o` in words.
    pub(crate) fn open_shown(&self, o: &Open) -> Shown {
        let (game, pc) = (self.name_of(o.game()), self.pc_named(o.pc()));
        match o {
            Open::Which { there, .. } => {
                let mut answers: Vec<(String, Answered)> =
                    there.iter().map(|(id, name)| (name.clone(), Answered::Is(*id))).collect();
                answers.push(("None of these".into(), Answered::NoneOfThem));
                answers.push(("Decide later".into(), Answered::Later));
                let title = match &there[..] {
                    [(_, name)] => format!("Is {game} the same game as {name} on {pc}?"),
                    _ => format!("Which game on {pc} is {game}?"),
                };
                Shown { title, lines: vec![], answers }
            }
            Open::Whose { compared: c, .. } => {
                let doubts = match &c.stand {
                    Stand::Ask(d) => d.clone(),
                    _ => vec![],
                };
                let title = match () {
                    _ if doubts.is_empty() => format!("{pc} has nothing newer of {game}"),
                    _ if doubts.contains(&Doubt::BothChanged) => format!("{game} was played on both PCs"),
                    _ if doubts.contains(&Doubt::NeverInStep) => format!("Both PCs have saves of {game}"),
                    _ => format!("Get the saves of {game} from {pc}?"),
                };
                let mut lines =
                    vec![format!("This PC: {}", side_line(&c.here)), format!("{pc}: {}", side_line(&c.there))];
                lines.extend(doubts.iter().copied().filter_map(|d| doubt_line(d, &pc)));
                if !c.go.is_empty() {
                    lines.push(format!("With {pc}'s saves, these go from this PC: {}.", some_names(&c.go)));
                }
                if c.here.files > 0 {
                    lines.push(
                        "This PC's saves are backed up before they are replaced. You find them in Save backups.".into(),
                    );
                }
                let ours = if c.here.files > 0 { "Keep this PC's" } else { "Don't get them" };
                let answers = vec![
                    (format!("Use {pc}'s{}", if doubts.is_empty() { " anyway" } else { "" }), Answered::Theirs),
                    (ours.into(), Answered::Ours),
                    ("Decide later".into(), Answered::Later),
                ];
                Shown { title, lines, answers }
            }
        }
    }
}

/// What to get when another PC sends `games`.
fn sent(games: Vec<GameId>) -> Which {
    if let [one] = games[..] { Which::Sent(one) } else { Which::Offered(games) }
}

/// Those that have an answer (None: there won't be one), taken out of `waiting`.
fn take_ready<T>(waiting: &mut Vec<(i64, Receiver<T>)>) -> Vec<(i64, Option<T>)> {
    let mut ready = vec![];
    waiting.retain(|(pc, rx)| match rx.try_recv() {
        Err(TryRecvError::Empty) => true,
        said => {
            ready.push((*pc, said.ok()));
            false
        }
    });
    ready
}

/// The line about the last click for `pc`, and whether it is a warning. None: there was none.
pub fn exchange_line(st: &AppState, pc: &PairedPc) -> Option<(String, bool)> {
    let ex = &st.sharing.exchanges;
    if let Some(game) = ex.by_itself_now(pc.id) {
        return Some((format!("Getting saves: {}", st.name_of(game)), false));
    }
    let r = ex.reports.get(&pc.id)?;
    let went = went_line(r, pc);
    if let Some((said, warn)) = &r.said {
        // (What was got before the rest was offered.)
        let before = went.map(|w| w.0 + " ").unwrap_or_default();
        return Some((format!("{before}{said}"), *warn));
    }
    if ex.busy(pc.id) {
        let Some((game, progress)) = ex.now(pc.id) else { return Some((format!("Asking {}…", pc.name), false)) };
        let looked = ex.sums.get(&pc.id).map_or(0, card::Sum::games);
        let (done, name) = (r.went.len() + looked + 1, st.name_of(game));
        let of = done + ex.todo.iter().filter(|t| t.pair().pc == pc.id).count();
        let size = progress.map(|(n, of)| format!(", {} of {}", size_label(n), size_label(of))).unwrap_or_default();
        let what = if ex.looks(pc.id) { "Comparing saves" } else { "Getting saves" };
        return Some((format!("{what}: {name} ({done} of {of}{size})"), false));
    }
    if let Some(sum) = card::sum_line(ex, pc) {
        return Some((sum, false));
    }
    went
}

/// How it went with the games of a click.
fn went_line(r: &Report, pc: &PairedPc) -> Option<(String, bool)> {
    if r.went.is_empty() {
        return None;
    }
    if let [(_, name, went)] = &r.went[..] {
        return Some(match went {
            Went::Got => (format!("{name}: got the saves from {}.", pc.name), false),
            Went::InStep => (format!("{name}: both PCs have the same saves."), false),
            Went::NothingNewer => (format!("{name}: {} has nothing newer.", pc.name), false),
            Went::Asked => (format!("{name}: your answer is needed."), true),
            Went::Not(why) => (format!("{name}: {why}"), true),
        });
    }
    let count = |f: &dyn Fn(&Went) -> bool| r.went.iter().filter(|w| f(&w.2)).count();
    let games = |n: usize| if n == 1 { "1 game".to_string() } else { format!("{n} games") };
    let (got, asked) = (count(&|w| *w == Went::Got), count(&|w| *w == Went::Asked));
    let (same, not) =
        (count(&|w| matches!(w, Went::InStep | Went::NothingNewer)), count(&|w| matches!(w, Went::Not(_))));
    let mut said = vec![];
    if got > 0 {
        said.push(format!("Got the saves of {}.", games(got)));
    }
    if same > 0 {
        said.push(format!("Nothing newer for {}.", games(same)));
    }
    if asked > 0 {
        said.push(format!("Your answer is needed for {}.", games(asked)));
    }
    if not > 0 {
        said.push(format!("Not for {}.", games(not)));
    }
    Some((said.join(" "), asked > 0))
}

/// What the copies take that were made here when another PC's saves came. None: there are none.
pub fn copies_line(t: &crate::saves::worker::Totals) -> Option<String> {
    let (n, bytes) = t.of_other_pcs();
    let copies = if n == 1 { "1 copy".to_string() } else { format!("{n} copies") };
    let most = size_label(crate::saves::store::FROM_PCS_MOST);
    (n > 0).then(|| {
        format!(
            "Of that, {} are {copies} from before saves of your other PCs came. They don't count towards the space you \
             set. Old ones go by themselves, and sooner when those of one game take more than {most}: its last 5 and \
             the newest of each week stay.",
            size_label(bytes)
        )
    })
}

/// So many of them are named.
const MISSES: usize = 8;

/// The games of the last click that didn't get saves, or weren't compared, with why; when there were several.
pub fn exchange_misses(st: &AppState, pc: i64) -> Vec<(String, String)> {
    let Some(r) = st.sharing.exchanges.reports.get(&pc) else { return vec![] };
    // (Of one alone its own line says it, but not of a look at all games.)
    if r.went.len() < 2 && !st.sharing.exchanges.sums.contains_key(&pc) {
        return vec![];
    }
    let not = |w: &(GameId, String, Went)| match &w.2 {
        Went::Not(why) => Some((w.1.clone(), why.clone())),
        _ => None,
    };
    let mut misses: Vec<_> = r.went.iter().filter_map(not).collect();
    let more = misses.len().saturating_sub(MISSES);
    if more > 1 {
        misses.truncate(MISSES);
        misses.push((format!("{more} more games"), "Get a game's saves on its own page to see why not.".into()));
    }
    misses
}

#[cfg(test)]
pub(crate) mod tests;
