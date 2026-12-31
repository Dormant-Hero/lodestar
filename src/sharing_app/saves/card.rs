//! "Sync with …": a look at a game's saves on both PCs, and what the player may do then. The look replaces nothing and
//! offers nothing. It gets the other PC's saves and compares them as getting them does, so who is ahead comes from
//! what both had when they were last the same, and an older Lodestar on the other PC is asked nothing new.

use super::*;
use crate::saves::store::when_in_text;
use crate::sharing_app::by_itself::Known;

/// What a look at one game found. It is gone once the player closes it.
#[derive(Clone, Debug)]
pub struct Card {
    pub pc: i64,
    pub game: GameId,
    pub(super) found: Found,
}

#[derive(Clone, Debug)]
pub(super) enum Found {
    Both {
        there: GameId,
        came: Box<Came>,
        compared: Box<Compared>,
    },
    Same {
        here: Side,
        there: Side,
    },
    /// The other PC has none; so many files are here.
    NoneThere(usize),
}

/// What a look at all games found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    /// Those that are newer there, with their numbers there, and those that are newer here.
    pub there: Vec<(GameId, GameId)>,
    pub here: Vec<GameId>,
    /// Those of them that the player leaves as they are.
    pub left: BTreeSet<GameId>,
    pub same: usize,
    /// The player keeps both PCs' as they are.
    pub apart: usize,
    /// The player wants to choose another time.
    pub later: usize,
}

impl Sum {
    pub(super) fn games(&self) -> usize {
        self.there.len() + self.here.len() + self.same + self.apart
    }

    /// There is something a click may do for all of them.
    pub fn clear(&self) -> bool {
        !(self.there.is_empty() && self.here.is_empty())
    }

    /// What that click does.
    pub fn does(&self, pc: &str) -> String {
        let (get, send) = self.goes();
        match (get.len(), send.len()) {
            (0, 0) => "None picked".into(),
            (n, 0) => format!("Get {n} from {pc}"),
            (0, n) => format!("Send {n} to {pc}"),
            (get, send) => format!("Get {get}, send {send}"),
        }
    }
}

impl Sum {
    /// What the click gets (their numbers there) and sends.
    fn goes(&self) -> (Vec<GameId>, Vec<GameId>) {
        let stays = |id: &GameId| self.left.contains(id);
        let get = self.there.iter().filter(|g| !stays(&g.0)).map(|g| g.1).collect();
        (get, self.here.iter().copied().filter(|g| !stays(g)).collect())
    }

    /// Nothing is left for the click.
    pub fn none_picked(&self) -> bool {
        self.goes() == (vec![], vec![])
    }
}

/// A game that the one click for all of them would get or send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clear {
    pub game: GameId,
    pub name: String,
    /// It is got; else sent.
    pub get: bool,
    /// Not left out by the player.
    pub picked: bool,
}

const LOOK_FIRST: &str = "Not sure? Start the game on each PC and look. Nothing changes until you choose.";
/// Said wherever saves may be replaced.
pub const BACKED_UP_FIRST: &str = "Whatever is replaced gets backed up first.";

/// Who has the latest saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ahead {
    Here,
    There,
    Same,
    /// Both went on.
    Both,
    /// Only the dates say so.
    SeemsHere,
    SeemsThere,
    /// There are others there, and something speaks against them: that is said, not whose are newer.
    Others,
    Unknown,
}

impl Card {
    fn ahead(&self) -> Ahead {
        let Found::Both { came, compared: c, .. } = &self.found else {
            return if matches!(self.found, Found::NoneThere(n) if n > 0) { Ahead::Here } else { Ahead::Same };
        };
        // (A date that is still to come is of a clock that was wrong: then the dates say nothing.)
        let to_come = |s: &Side| s.newest.is_some_and(|t| t > now_unix() + CLOCKS_APART);
        let by_dates = match (c.here.newest, c.there.newest) {
            _ if to_come(&c.here) || to_come(&c.there) => Ahead::Unknown,
            (Some(here), Some(there)) if here > there => Ahead::SeemsHere,
            (Some(here), Some(there)) if here == there => Ahead::Unknown,
            (_, Some(_)) => Ahead::SeemsThere,
            (Some(_), None) => Ahead::SeemsHere,
            (None, None) => Ahead::Unknown,
        };
        match &c.stand {
            Stand::Newer => Ahead::There,
            Stand::Equal | Stand::NothingNewer(false) => Ahead::Same,
            // (Which of them went on isn't known, only that the player kept both.)
            Stand::NothingNewer(true) if came.note.as_ref().is_some_and(|n| n.apart) => by_dates,
            Stand::NothingNewer(true) => Ahead::Here,
            Stand::Ask(d) if d.contains(&Doubt::BothChanged) => Ahead::Both,
            Stand::Ask(d) if d.contains(&Doubt::NeverInStep) => by_dates,
            Stand::Ask(_) => Ahead::Others,
        }
    }
}

/// What the last look at a game's saves found, for its page: also while the card is open, and after "Not now".
#[derive(Clone, Debug)]
pub(in crate::sharing_app) struct Seen {
    pub known: Known,
    /// What the look itself found: so again once the saves here are as they were then.
    found: Known,
    /// What both had when they were last the same then. Once that is another, saves went between them.
    since: Option<Note>,
    /// This PC's saves then.
    here: String,
    /// … and that PC's: with the same ones here nothing is newer there.
    there: String,
    after_play: Option<AfterPlay>,
}

/// The game was played here since: whether its saves changed is looked at once it is closed.
#[derive(Clone, Debug)]
enum AfterPlay {
    /// When, and how often they couldn't be read.
    At(Instant, u8),
    Reads(u8, Receiver<Result<Option<(State, crate::saves::changes::Seen)>, No>>),
}

/// After a play, until the saves are looked at: the game may still be writing.
const CLOSED: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 5_000 });
/// Until they are looked at again, when they can't be now.
const LATER: Duration = Duration::from_secs(60);
/// So often. After that the next play has to come.
const TRIES: u8 = 10;

/// How a game's saves stand with the player's other PCs, for the mark on its page while save backups are off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncMark {
    pub label: String,
    pub says: String,
    pub how: Marked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Marked {
    /// The player has something to do.
    Wants,
    /// Neither: nothing tells whether they are the same now.
    Plain,
    InStep,
}

/// What the player can do on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Get,
    Send,
    /// To the question that came up instead.
    Answer(Answered),
    /// It is still looked, or got.
    Stop,
    Close,
}

/// One PC's line: whose, when its saves last changed, and whether they are the latest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideShown {
    pub name: String,
    pub when: String,
    pub latest: bool,
}

/// The card as both modes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardShown {
    pub title: String,
    pub sides: Vec<SideShown>,
    pub lines: Vec<String>,
    pub choices: Vec<(String, Choice)>,
    /// The sensible one of them, when there is one.
    pub main: Option<Choice>,
    /// Something is under way.
    pub works: bool,
}

/// How far a right clock may be ahead of this PC's (seconds).
const CLOCKS_APART: i64 = 600;

fn when_line(s: &Side) -> String {
    if s.files == 0 {
        return "No saves yet".into();
    }
    let files = if s.files == 1 { "1 file".to_string() } else { format!("{} files", s.files) };
    let size = format!("{files}, {}", size_label(s.bytes));
    s.newest.map_or(size.clone(), |t| format!("Last changed {} · {size}", when_in_text(t)))
}

impl Open {
    /// It asks because the game was played on both PCs.
    pub(in crate::sharing_app) fn both_went_on(&self) -> bool {
        let both = |s: &Stand| matches!(s, Stand::Ask(d) if d.contains(&Doubt::BothChanged));
        matches!(self, Open::Whose { compared, .. } if both(&compared.stand))
    }
}

impl Exchanges {
    /// The card goes, and what came for it.
    pub(super) fn drop_card(&mut self, it: impl Fn(&Card) -> bool) {
        if let Some(Card { found: Found::Both { came, .. }, .. }) = self.card.take_if(|c| it(c)) {
            remove(&came);
        }
    }

    pub(super) fn show_card(&mut self, card: Card) {
        self.drop_card(|_| true);
        self.card = Some(card);
    }

    /// What the last look at all games found, once it is over.
    pub fn sum(&self, pc: i64) -> Option<&Sum> {
        self.sums.get(&pc).filter(|_| !self.busy(pc))
    }

    /// Games of the PC `pc` whose saves are only looked at now.
    pub(super) fn looks(&self, pc: i64) -> bool {
        self.now.as_ref().is_some_and(|(p, _)| p.pc == pc && p.by == By::Look)
    }
}

impl AppState {
    /// "Sync with …" on the game `game`: look at both PCs' saves.
    pub(crate) fn look_with(&mut self, pc: i64, game: GameId) {
        self.get_saves(pc, Which::Look(game));
    }

    /// The card of `game` with the PC `pc`: what was found, or how far it is.
    pub(crate) fn sync_card(&self, pc: i64, game: GameId) -> CardShown {
        let ex = &self.sharing.exchanges;
        let its = (pc, game);
        let name = self.pc_named(pc);
        if let Some(c) = ex.card.as_ref().filter(|c| (c.pc, c.game) == its) {
            return self.card_shown(c, &name);
        }
        let plain = |lines, choices, works| {
            let title = format!("Sync with {name}");
            CardShown { title, sides: vec![], lines, choices, main: None, works }
        };
        if let Some(o) = ex.open.iter().find(|o| (o.pc(), o.game()) == its) {
            let q = self.open_shown(o);
            let choices = q.answers.into_iter().map(|(l, a)| (l, Choice::Answer(a))).collect();
            return CardShown { title: q.title, lines: q.lines, ..plain(vec![], choices, false) };
        }
        let of = ex.reports.get(&pc).is_some_and(|r| r.of == Some(game));
        let pc_of = self.sharing.pcs.iter().find(|p| p.id == pc);
        let line = pc_of.filter(|_| of || ex.busy(pc)).and_then(|p| exchange_line(self, p)).map(|l| l.0);
        if ex.busy(pc) {
            return plain(line.into_iter().collect(), vec![("Stop".into(), Choice::Stop)], true);
        }
        let line = line.unwrap_or_else(|| "Nothing was changed.".into());
        plain(vec![line], vec![("Close".into(), Choice::Close)], false)
    }

    fn card_shown(&self, card: &Card, pc: &str) -> CardShown {
        let ahead = card.ahead();
        let sides = |here: String, there: String| {
            let of = |name: &str, when, latest| SideShown { name: name.into(), when, latest };
            vec![of("This PC", here, ahead == Ahead::Here), of(pc, there, ahead == Ahead::There)]
        };
        let (get, send) = ((format!("Get from {pc}"), Choice::Get), (format!("Send to {pc}"), Choice::Send));
        let (not_now, close) = (("Not now".to_string(), Choice::Close), ("Close".to_string(), Choice::Close));
        let none = "No saves yet".to_string();
        let (title, sides, lines, choices, main) = match &card.found {
            Found::NoneThere(0) => {
                ("Neither PC has saves of it yet".into(), sides(none.clone(), none), vec![], vec![close], None)
            }
            Found::NoneThere(n) => {
                let files = if *n == 1 { "1 file".into() } else { format!("{n} files") };
                let title = format!("{pc} has no saves of it yet");
                (title, sides(files, none), vec![], vec![send, not_now], Some(Choice::Send))
            }
            Found::Same { here, there } => {
                let title = "Both have the same saves".to_string();
                (title, sides(when_line(here), when_line(there)), vec![], vec![close], None)
            }
            Found::Both { compared: c, .. } => {
                let sides = sides(when_line(&c.here), when_line(&c.there));
                let title = match ahead {
                    Ahead::Here => "This PC has the latest saves".into(),
                    Ahead::There => format!("{pc} has the latest saves"),
                    Ahead::Same => "Both have the same saves".into(),
                    Ahead::Both => "Played on both since they were last the same".into(),
                    Ahead::SeemsHere => "This PC's saves seem newer".into(),
                    Ahead::SeemsThere => format!("{pc}'s saves seem newer"),
                    Ahead::Others => format!("{pc} has other saves of it"),
                    Ahead::Unknown => "Both PCs have saves of it".into(),
                };
                let mut lines = vec![];
                if let Stand::Ask(doubts) = &c.stand {
                    lines.extend(doubts.iter().filter_map(|d| doubt_line(*d, pc)));
                }
                if ahead == Ahead::Same {
                    (title, sides, lines, vec![close], None)
                } else {
                    let some_here = c.here.files > 0;
                    if some_here && !c.go.is_empty() {
                        lines.push(format!("With {pc}'s saves, these go from this PC: {}.", some_names(&c.go)));
                    }
                    if some_here {
                        lines.push(BACKED_UP_FIRST.into());
                        match ahead {
                            Ahead::Both => lines.push(LOOK_FIRST.into()),
                            Ahead::Here => lines.push("Getting would replace this PC's newer saves.".into()),
                            Ahead::There => lines.push(format!("Sending would replace {pc}'s newer saves.")),
                            _ => {}
                        }
                    }
                    let main = match ahead {
                        Ahead::Here => Some(Choice::Send),
                        Ahead::There => Some(Choice::Get),
                        _ => None,
                    };
                    // (Neither is the newer one: the question is whose to go on with, not which way they go.)
                    let (get, send) = match ahead {
                        Ahead::Both => {
                            ((format!("Use {pc}'s on both"), get.1), ("Use this PC's on both".into(), send.1))
                        }
                        _ => (get, send),
                    };
                    let choices = [Some(get), some_here.then_some(send), Some(not_now)];
                    (title, sides, lines, choices.into_iter().flatten().collect(), main)
                }
            }
        };
        CardShown { title, sides, lines, choices, main, works: false }
    }

    /// The player's choice on the card.
    pub(crate) fn choose_on_card(&mut self, pc: i64, game: GameId, choice: &Choice) {
        match choice {
            Choice::Get => {
                let its = |c: &mut Card| (c.pc, c.game) == (pc, game);
                match self.sharing.exchanges.card.take_if(its) {
                    Some(Card { found: Found::Both { there, came, compared }, .. }) => {
                        let pair = Pair { pc, here: game, there, one: true, by: By::Click, again: 0 };
                        // (Nothing speaks against newer ones: then they are taken as without a question.)
                        let asked = compared.stand != Stand::Newer;
                        let ex = &mut self.sharing.exchanges;
                        ex.reports.insert(pc, Report { of: Some(game), ..Default::default() });
                        ex.todo.push_front(Todo::Take(pair, came, compared.shown, asked));
                    }
                    other => self.sharing.exchanges.card = other,
                }
            }
            Choice::Send => self.send_saves(pc, Some(game)),
            Choice::Answer(a) => self.answer_saves(pc, game, a),
            Choice::Stop => self.stop_getting_saves(pc),
            Choice::Close => self.sharing.exchanges.drop_card(|c| (c.pc, c.game) == (pc, game)),
        }
    }

    /// A PC that is known to have newer saves of `game`.
    pub(crate) fn newer_on(&self, game: GameId) -> Option<i64> {
        self.sharing.pcs.iter().find(|pc| self.newer_there(pc, game).is_some()).map(|p| p.id)
    }

    /// For the game's page, a line for each PC that is known to have newer saves; nothing where they can't be got.
    pub(crate) fn newer_lines(&self, game: GameId) -> Vec<String> {
        if self.newer_on(game).is_none() || self.backup_folder_away(Some(game)).is_some() {
            return vec![];
        }
        let menu = self.saves_menu(game);
        let can =
            |pc: &&PairedPc| menu.groups.iter().flatten().any(|e| e.what == crate::saves_app::menu::Do::Sync(pc.id));
        let line = |pc: &PairedPc| self.by_itself_line(pc, game).filter(|l| l.1).map(|l| l.0);
        self.sharing.pcs.iter().filter(can).filter_map(line).collect()
    }

    /// The mark on the game's page while that is so, whatever its backups say.
    pub(crate) fn newer_mark(&self, game: GameId) -> Option<SyncMark> {
        let shown = !self.newer_lines(game).is_empty();
        self.sync_mark(game).filter(|m| shown && m.how == Marked::Wants)
    }

    /// The games one click would get or send, by name.
    pub(crate) fn clear_games(&self, pc: i64) -> Vec<Clear> {
        let Some(sum) = self.sharing.exchanges.sum(pc) else { return vec![] };
        let one = |game: GameId, get| Clear { game, name: self.name_of(game), get, picked: !sum.left.contains(&game) };
        let (get, send) = (sum.there.iter().map(|g| one(g.0, true)), sum.here.iter().map(|g| one(*g, false)));
        let mut all: Vec<Clear> = get.chain(send).collect();
        all.sort_by_key(|c| (!c.get, c.name.to_lowercase()));
        all
    }

    /// Leave this one out of that click, or don't.
    pub(crate) fn pick_clear(&mut self, pc: i64, game: GameId, picked: bool) {
        let Some(sum) = self.sharing.exchanges.sums.get_mut(&pc) else { return };
        if picked {
            sum.left.remove(&game)
        } else {
            sum.left.insert(game)
        };
    }

    /// None: nothing is known of it yet. Of several PCs, the one that wants the player most. (From what the PCs have told
    /// each other: with "When I ask" that is only when both were last the same.)
    pub(crate) fn sync_mark(&self, game: GameId) -> Option<SyncMark> {
        let its = self.save_ref(game)?;
        let of = |pc: &PairedPc| {
            let name = &pc.name;
            let note = self.db.shared_game(pc.id, &its).ok().and_then(|s| s.note).filter(|n| !n.apart);
            if let Some(n) = self.newer_there(pc, game) {
                let says = match n.both {
                    true => "Both went on since they were last the same.".into(),
                    false => format!("{name} has new saves."),
                };
                return Some(SyncMark { label: n.label, says, how: Marked::Wants });
            }
            let (label, how, says) = match (self.by_itself_line(pc, game), note) {
                (Some((says, _)), Some(n)) if self.told_all(pc, game, &n) => {
                    (format!("In step with {name}"), Marked::InStep, says)
                }
                (Some((says, _)), _) => (format!("Not on {name} yet"), Marked::Plain, says),
                (None, Some(n)) => {
                    let says = format!("Both PCs had the same saves on {}.", when_in_text(n.at));
                    (format!("Synced with {name}"), Marked::Plain, says)
                }
                (None, None) => return None,
            };
            Some(SyncMark { label, says, how })
        };
        let pcs = self.sharing.pcs.iter().filter(|p| p.saves != SavesWith::Off);
        pcs.filter_map(of).min_by_key(|m| m.how)
    }

    /// The card is closed, however: a look that isn't over ends, and what is being got goes on.
    pub(crate) fn close_card(&mut self, pc: i64, game: GameId) {
        let ex = &self.sharing.exchanges;
        let waits = |t: &Todo| (t.pair().pc, t.pair().here, t.pair().by) == (pc, game, By::Look);
        let looks = ex.looks(pc)
            || ex.listing.iter().any(|l| l.0 == pc && l.1 == Which::Look(game))
            || ex.todo.iter().any(waits);
        if looks {
            self.sharing.exchanges.stop_getting(pc);
            self.sharing.exchanges.reports.remove(&pc);
        }
        self.sharing.exchanges.drop_card(|c| (c.pc, c.game) == (pc, game));
    }

    /// The one click for all games where it is clear who is ahead: the newer ones are got, then this PC's are offered.
    /// (Each is compared anew. Where it isn't clear any more it is asked.)
    pub(crate) fn sync_the_clear(&mut self, pc: i64) {
        let Some((get, send)) = self.sharing.exchanges.sum(pc).map(Sum::goes) else { return };
        // (An empty list would mean all games, there as here.)
        match (get.is_empty(), send.is_empty()) {
            (true, true) => return,
            (true, false) => {
                self.sharing.exchanges.sums.remove(&pc);
                return self.offer_saves(pc, send);
            }
            _ => {}
        }
        // (The questions that are open stay.)
        self.get_saves(pc, Which::Offered(get));
        if !send.is_empty() {
            self.sharing.exchanges.then_send.push((pc, send));
        }
    }

    /// … or not.
    pub(crate) fn leave_the_clear(&mut self, pc: i64) {
        self.sharing.exchanges.sums.remove(&pc);
    }

    pub(super) fn send_what_waits(&mut self) {
        let ex = &mut self.sharing.exchanges;
        let waiting = std::mem::take(&mut ex.then_send);
        let (wait, go): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(pc, _)| ex.busy(*pc));
        ex.then_send = wait;
        for (pc, games) in go {
            self.offer_saves(pc, games);
        }
    }

    /// Ask the PC `pc` to get this one's saves of `games`. What was got before is still said.
    fn offer_saves(&mut self, pc: i64, games: Vec<GameId>) {
        let before = self.sharing.exchanges.reports.remove(&pc);
        let name = self.pc_named(pc);
        let said = match self.asker(pc) {
            None => (not_line(&Not::Connected, &name), true),
            Some(asker) => {
                self.sharing.exchanges.offering.push((pc, asker.offer(games)));
                (format!("Asking {name}…"), false)
            }
        };
        self.sharing.exchanges.reports.insert(pc, Report { said: Some(said), ..before.unwrap_or_default() });
    }

    /// One game of a look is over: `found` for the card or the sum.
    pub(super) fn looked(&mut self, pair: &Pair, found: impl FnOnce(&mut Exchanges, &Pair)) {
        self.sharing.exchanges.seen.remove(&(pair.pc, pair.here));
        found(&mut self.sharing.exchanges, pair);
        let left = self.sharing.exchanges.todo.iter().filter(|t| t.pair().pc == pair.pc).count();
        self.sharing.exchanges.reports.entry(pair.pc).or_default().left = left;
    }

    /// Keep for the game's page that the other PC has newer saves, or that both went on, where that is sure.
    pub(super) fn keep_seen(&mut self, pair: &Pair, stand: &Stand, here: &str, there: &str) {
        let known = match stand {
            Stand::Newer => Known::Newer,
            Stand::Ask(d) if d.contains(&Doubt::BothChanged) => Known::Both,
            _ => return,
        };
        let since = self.note_with(pair.pc, pair.here);
        let seen = Seen { known, found: known, since, here: here.into(), there: there.into(), after_play: None };
        self.sharing.exchanges.seen.insert((pair.pc, pair.here), seen);
    }

    fn note_with(&self, pc: i64, game: GameId) -> Option<Note> {
        self.db.shared_game(pc, &self.save_ref(game)?).ok()?.note
    }

    /// What the last look found of `game`, while that still is so.
    pub(in crate::sharing_app) fn seen_there(&self, pc: i64, game: GameId) -> Option<Known> {
        let seen = self.sharing.exchanges.seen.get(&(pc, game))?;
        (self.note_with(pc, game) == seen.since).then_some(seen.known)
    }

    /// The game was played here, or got other saves: where another PC's were newer, both went on if this PC's changed.
    pub(crate) fn changed_since_look(&mut self, game: GameId) {
        let ctx = self.ctx().clone();
        let seen = &mut self.sharing.exchanges.seen;
        for (_, s) in seen.iter_mut().filter(|((_, g), _)| *g == game) {
            s.after_play = Some(AfterPlay::At(Instant::now() + CLOSED, 0));
            ctx.request_repaint_after(CLOSED);
        }
    }

    pub(super) fn look_after_play(&mut self) {
        let waits = |(k, s): (&(i64, GameId), &Seen)| s.after_play.is_some().then_some(*k);
        let played: Vec<(i64, GameId)> = self.sharing.exchanges.seen.iter().filter_map(waits).collect();
        for k in played {
            let Some(after) = self.sharing.exchanges.seen.get_mut(&k).and_then(|s| s.after_play.take()) else {
                continue;
            };
            let next = match after {
                AfterPlay::At(t, n) if t > Instant::now() => Some(AfterPlay::At(t, n)),
                AfterPlay::At(_, n) => {
                    Some(AfterPlay::Reads(n, self.ask_worker(k.1, |reply| What::State { seen: None, reply })))
                }
                AfterPlay::Reads(n, rx) => match rx.try_recv() {
                    Err(TryRecvError::Empty) => Some(AfterPlay::Reads(n, rx)),
                    Ok(Ok(Some((now, _)))) => {
                        let seen = &mut self.sharing.exchanges.seen;
                        seen.retain(|its, s| *its != k || s.there != now.digest);
                        if let Some(s) = seen.get_mut(&k) {
                            s.known = if s.here == now.digest { s.found } else { Known::Both };
                        }
                        None
                    }
                    Ok(Err(no @ (No::JustChanged | No::Running | No::Busy | No::Failed | No::Unread))) => {
                        let wait = if no == No::JustChanged { CLOSED } else { LATER };
                        self.ctx().request_repaint_after(wait);
                        (n < TRIES).then(|| AfterPlay::At(Instant::now() + wait, n + 1))
                    }
                    // Nothing that could be compared: what the look found stays.
                    _ => None,
                },
            };
            if let Some(s) = self.sharing.exchanges.seen.get_mut(&k) {
                s.after_play = next;
            }
        }
    }

    /// The other PC's saves came for a look and are compared. That they are the same is noted on both, as after getting.
    pub(super) fn look_compared(&mut self, pair: Pair, came: Came, c: Compared) {
        let same = c.stand == Stand::Equal;
        let (there, shown, theirs) = (pair.there, c.shown.clone(), c.theirs.digest.clone());
        let stand = c.stand.clone();
        if pair.one {
            let found = match c.stand {
                Stand::Equal | Stand::NothingNewer(false) => Found::Same { here: c.here, there: c.there },
                _ => Found::Both { there, came: Box::new(came.clone()), compared: Box::new(c) },
            };
            let keeps = matches!(found, Found::Both { .. });
            let card = Card { pc: pair.pc, game: pair.here, found };
            self.looked(&pair, |ex, _| ex.show_card(card));
            self.keep_seen(&pair, &stand, &shown, &theirs);
            if keeps {
                return;
            }
        } else {
            let apart = came.note.as_ref().is_some_and(|n| n.apart);
            if matches!(c.stand, Stand::Ask(_)) {
                let (pc, game) = (pair.pc, pair.here);
                let open = Open::Whose { pc, game, there, came: Box::new(came), compared: Box::new(c) };
                self.sharing.exchanges.open.push(open);
                self.sharing.exchanges.seen.remove(&(pair.pc, pair.here));
                self.keep_seen(&pair, &stand, &shown, &theirs);
                return self.went(&pair, Went::Asked);
            }
            self.sum_up(&pair, |sum, p| match c.stand {
                Stand::Newer => sum.there.push((p.here, p.there)),
                Stand::NothingNewer(true) if apart => sum.apart += 1,
                Stand::NothingNewer(true) => sum.here.push(p.here),
                _ => sum.same += 1,
            });
            self.keep_seen(&pair, &stand, &shown, &theirs);
        }
        if same {
            return self.take(pair, came, shown, false);
        }
        remove(&came);
    }

    /// One of a look at all games is over. The sum may be gone by now, when the player first had to say which game it is
    /// there: with the same saves on both, only that is said then, of this game.
    fn sum_up(&mut self, pair: &Pair, add: impl FnOnce(&mut Sum, &Pair)) {
        let alone = !self.sharing.exchanges.sums.contains_key(&pair.pc);
        self.looked(pair, |ex, p| add(ex.sums.entry(p.pc).or_default(), p));
        if alone && self.sharing.exchanges.sums.get(&pair.pc).is_some_and(|s| s.same > 0) {
            self.sharing.exchanges.sums.remove(&pair.pc);
            self.tell(pair.pc, pair.here, Went::InStep);
        }
    }

    /// The other PC's saves of a game are those of the note: whether this PC's went on from it.
    pub(super) fn look_here(&mut self, pair: &Pair, state: &State) {
        let Some(note) = self.game_note(pair.pc, pair.here, pair.there) else { return };
        let as_noted = by_itself::digest_of(&note) == state.digest;
        self.sum_up(pair, |sum, p| match () {
            _ if note.apart => sum.apart += 1,
            _ if as_noted => sum.same += 1,
            _ => sum.here.push(p.here),
        });
    }
}

/// What the look at all games found, in short.
pub(super) fn sum_line(ex: &Exchanges, pc: &PairedPc) -> Option<String> {
    let sum = ex.sums.get(&pc.id)?;
    let open: Vec<&Open> = ex.open.iter().filter(|o| o.pc() == pc.id).collect();
    let both = open.iter().filter(|o| o.both_went_on()).count();
    let not = ex.reports.get(&pc.id).map_or(0, |r| r.went.iter().filter(|w| matches!(w.2, Went::Not(_))).count());
    let parts = [
        (sum.there.len(), format!("newer on {}", pc.name)),
        (sum.here.len(), "newer here".into()),
        (both, "played on both".into()),
        (open.len() - both, "for you to look at".into()),
        (sum.apart, "kept apart".into()),
        (sum.later, "not decided yet".into()),
        (not, "not compared".into()),
    ];
    let parts: Vec<String> = parts.into_iter().filter(|p| p.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
    if parts.is_empty() {
        let went = ex.reports.get(&pc.id).is_some_and(|r| !r.went.is_empty());
        return match sum.same {
            // (What was got since says how that went.)
            0 if went => None,
            0 => Some("There are no saves to compare yet.".into()),
            _ => Some("Both PCs have the same saves.".into()),
        };
    }
    let choose = match open.len() {
        0 => "",
        1 => " The one for you to choose is listed here. It stays as it is until then.",
        _ => " Those for you to choose are listed here. They stay as they are until then.",
    };
    Some(format!("{}.{choose}", parts.join(", ")))
}

#[cfg(test)]
mod tests;
