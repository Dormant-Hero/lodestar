//! The button of a game that isn't here and that a paired PC has, and the one question before it is copied from there
//! ([`super::super::copies`] does that).
//!
//! Nothing here speaks up by itself: a PC that comes, goes or is off only changes what the button says.

use crate::addons::registry::intern;
use crate::app::AppState;
use crate::db::paired::Offer;
use crate::model::GameId;
use crate::sharing::lists;
use crate::sharing_app::copies::{Found, Plan, Row, Stands, Start, end_line};
use crate::sharing_app::games_page::{
    Help, Said, WINDOWS, WINDOWS_SHORT, help, needs_line, short_line, stays_lines, wants_folder,
};
use std::collections::HashMap;
use std::path::PathBuf;

/// The tick for the saves of a game that is about to be copied.
pub const SAVES_TOO: &str = "Get its saves too";
/// Where the player can say more than the question asks: the page "Games on <PC>".
pub const ELSEWHERE: &str = "Another folder…";
const GETS_READY: &str = "Getting ready";
/// What that is, while it goes on.
pub const MAKES_FOLDER: &str =
    "Making its Windows folder, so that its saves have a place. The first time, Proton's runtime may be downloaded.";
/// The player didn't want the saves the last time (kv).
const NO_SAVES: &str = "sharing_copies_without_saves";

/// What the button of such a game does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromPc {
    Copy(&'static str),
    /// The PC is off, or Lodestar isn't running there.
    Away(&'static str),
    /// It is being copied, or waits for that: so many percent are here.
    Coming(u8),
    Paused(u8),
    /// Something is in the way. (`fewer`: files are gone there, and the player may go on without them.)
    Stuck {
        percent: u8,
        fewer: bool,
    },
    /// It is here, but the player has to say what starts it.
    Asks,
    /// … or Proton is missing.
    NoProton,
    /// Nothing to press for a moment.
    Busy(&'static str),
}

impl FromPc {
    pub fn label(self) -> &'static str {
        match self {
            FromPc::Copy(pc) => intern(&format!("Copy from {pc}")),
            FromPc::Away(pc) => intern(&format!("{pc} isn't connected")),
            FromPc::Coming(_) => "Pause",
            FromPc::Paused(_) => "Go on",
            FromPc::Stuck { fewer: false, .. } => "Try again",
            FromPc::Stuck { fewer: true, .. } => "Copy it as it is now",
            FromPc::Asks => "Say what starts it",
            FromPc::NoProton => "Needs Proton",
            FromPc::Busy(what) => what,
        }
    }

    /// Something happens when it is pressed.
    pub fn works(self) -> bool {
        !matches!(self, FromPc::Away(_) | FromPc::Busy(_))
    }

    /// How far a copy is, in percent. None: there is none.
    pub fn percent(self) -> Option<u8> {
        match self {
            FromPc::Coming(n) | FromPc::Paused(n) | FromPc::Stuck { percent: n, .. } => Some(n),
            _ => None,
        }
    }

    /// How a copy stands, in short.
    pub fn stands(self) -> Option<String> {
        match self {
            FromPc::Coming(n) => Some(format!("Copying, {n} %")),
            FromPc::Paused(n) => Some(format!("Paused, {n} %")),
            FromPc::Stuck { .. } => Some("Not copied yet".into()),
            _ => None,
        }
    }

    pub fn tip(self) -> String {
        match self {
            FromPc::Copy(pc) => format!("The game is on {pc}. You see what comes before anything is copied."),
            FromPc::Away(pc) => {
                format!("The game is on {pc}. You can copy it when that PC is on, with Lodestar running.")
            }
            FromPc::Coming(_) => "What is here already stays".into(),
            FromPc::Paused(_) => "Goes on where it stopped".into(),
            FromPc::Stuck { .. } => "What is in the way is said below".into(),
            FromPc::Asks | FromPc::NoProton => "It is copied. Opens the page where you can finish it".into(),
            FromPc::Busy(GETS_READY) => MAKES_FOLDER.into(),
            FromPc::Busy(_) => "One moment".into(),
        }
    }
}

/// The player wants this game: what it consists of there is in [`crate::sharing_app::copies::Look`].
struct Asking {
    game: GameId,
    /// What it is called there, when only the player knows whether it is the same game.
    maybe: Option<String>,
}

/// What can be copied, and what the player is asked about it.
#[derive(Default)]
pub struct Offers {
    /// By the game here. (More than one PC may have it.)
    by_game: HashMap<GameId, Vec<Offer>>,
    /// By the PC and its number there.
    by_theirs: HashMap<(i64, GameId), GameId>,
    asking: Option<Asking>,
    /// The saves of what is looked at are wanted too.
    saves: bool,
    /// The game the player said yes to, until its copy is there.
    begun: Option<GameId>,
    /// Screenshot runs: the other PC is taken for one that is off.
    pub(super) gone: bool,
}

impl Offers {
    /// The entry here of the game `theirs` of the PC `pc`.
    pub(super) fn game_for(&self, pc: i64, theirs: GameId) -> Option<GameId> {
        self.by_theirs.get(&(pc, theirs)).copied()
    }
}

/// The one question before a game is copied, as both modes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub game: GameId,
    pub title: String,
    /// The other PC hasn't said yet what it consists of.
    pub busy: Option<String>,
    /// What this player has to know of this game; true: a warning.
    pub lines: Vec<Said>,
    /// What starts a Windows game, and what else could.
    pub proton: Option<(String, Vec<(String, PathBuf)>)>,
    /// The tick for its saves. None: no saves go between the two PCs, so there is nothing to ask.
    pub saves: Option<bool>,
    /// It can be copied.
    pub can: bool,
    /// Another folder would help ([`ELSEWHERE`]).
    pub elsewhere: bool,
}

impl AppState {
    /// The library was read: so were these.
    pub(crate) fn read_offers(&mut self) {
        let all = self.db.offers().unwrap_or_else(|e| {
            log::warn!("the other PCs' games: {e:#}");
            vec![]
        });
        let o = &mut self.sharing.in_library.offers;
        o.by_theirs = all.iter().map(|o| ((o.pc, o.theirs), o.game)).collect();
        o.by_game.clear();
        for offer in all {
            o.by_game.entry(offer.game).or_default().push(offer);
        }
        // (Switched off while its question was open: it isn't to come up again when it is back.)
        if o.asking.as_ref().is_some_and(|a| !o.by_game.contains_key(&a.game)) {
            o.asking = None;
            self.sharing.copies.look = None;
        }
    }

    fn coming(&self, o: &Offer) -> Option<&Row> {
        self.sharing.copies.rows.iter().find(|r| (r.about.pc, r.about.game) == (o.pc, o.theirs))
    }

    /// From which PC `game` comes: the one it is being copied from, else one that is connected.
    fn offer_of(&self, game: GameId) -> Option<Offer> {
        let all = self.sharing.in_library.offers.by_game.get(&game)?;
        let c = &self.sharing.copies;
        let begun = |o: &&Offer| self.coming(o).is_some() || c.is_adding(o.pc, o.theirs) || c.is_done(o.pc, o.theirs);
        let one = all.iter().find(begun).or_else(|| all.iter().find(|o| self.connected_to(o.pc)));
        one.or(all.first()).copied()
    }

    /// What the button of `game` does, when it isn't here and a paired PC has it.
    pub(crate) fn pc_button(&self, game: GameId) -> Option<FromPc> {
        let o = self.offer_of(game)?;
        if self.library.get(game).is_none_or(|g| g.installed) {
            return None;
        }
        let c = &self.sharing.copies;
        if let Some(r) = self.coming(&o) {
            let percent = self.copied_percent(r);
            return Some(match r.stands {
                Stands::Goes => FromPc::Busy("Being removed"),
                Stands::Stuck(_) => FromPc::Stuck { percent, fewer: help(r) == Some(Help::Fewer) },
                _ if r.paused => FromPc::Paused(percent),
                _ => FromPc::Coming(percent),
            });
        }
        if c.is_made_ready(o.pc, o.theirs) {
            return Some(FromPc::Busy(GETS_READY));
        }
        if c.is_adding(o.pc, o.theirs) {
            return Some(FromPc::Busy("Being added"));
        }
        match c.done.iter().find(|d| (d.pc, d.game) == (o.pc, o.theirs)).map(|d| &d.start) {
            Some(Start::Which(_)) => return Some(FromPc::Asks),
            Some(Start::NoProton) => return Some(FromPc::NoProton),
            Some(Start::Rom) if c.is_looked_for() || self.scan.running => return Some(FromPc::Busy("Being added")),
            _ => {}
        }
        if c.beginning() && self.sharing.in_library.offers.begun == Some(game) {
            return Some(FromPc::Busy("One moment…"));
        }
        let pc = intern(&self.sharing.pcs.iter().find(|p| p.id == o.pc)?.name);
        let there = self.connected_to(o.pc) && !self.sharing.in_library.offers.gone;
        Some(if there { FromPc::Copy(pc) } else { FromPc::Away(pc) })
    }

    /// The copy of `game` that is under way.
    pub(crate) fn copy_of(&self, game: GameId) -> Option<&Row> {
        self.sharing.in_library.offers.by_game.get(&game)?.iter().find_map(|o| self.coming(o))
    }

    /// `game` is here, and gets its Windows folder ([`MAKES_FOLDER`]).
    pub(crate) fn is_made_ready(&self, game: GameId) -> bool {
        self.pc_button(game) == Some(FromPc::Busy(GETS_READY))
    }

    /// How far a copy is, of 1.
    pub(crate) fn copied_part(&self, r: &Row) -> f32 {
        let (got, of) = self.sharing.copies.progress(&r.id).unwrap_or((r.got.unwrap_or(0), r.size));
        (got as f64 / of.max(1) as f64).clamp(0.0, 1.0) as f32
    }

    fn copied_percent(&self, r: &Row) -> u8 {
        (self.copied_part(r) * 100.0) as u8
    }

    /// The games here that are being copied, and how far each is (for their pictures).
    pub(crate) fn games_coming(&self) -> HashMap<GameId, f32> {
        let by_theirs = &self.sharing.in_library.offers.by_theirs;
        let of = |r: &Row| Some((*by_theirs.get(&(r.about.pc, r.about.game))?, self.copied_part(r)));
        self.sharing.copies.rows.iter().filter_map(of).collect()
    }

    /// The button of `game` was pressed: the question, or the copy that is under way pauses or goes on. The PC whose
    /// page ("Games on …") the player needs, if so.
    #[must_use]
    pub(crate) fn press_from_pc(&mut self, game: GameId) -> Option<i64> {
        let now = self.pc_button(game)?;
        let copy = self.copy_of(game).map(|r| r.id.clone());
        match (now, copy) {
            (FromPc::Copy(_), _) => self.ask_to_copy(game),
            (FromPc::Coming(_), Some(id)) => self.pause_copy(&id, true),
            (FromPc::Paused(_), Some(id)) => self.pause_copy(&id, false),
            (FromPc::Stuck { fewer, .. }, Some(id)) => self.copy_again(&id, fewer),
            (FromPc::Asks | FromPc::NoProton, _) => return self.offer_of(game).map(|o| o.pc),
            _ => {}
        }
        None
    }

    fn ask_to_copy(&mut self, game: GameId) {
        let Some(o) = self.offer_of(game) else { return };
        let Some(key) = self.sharing.pcs.iter().find(|p| p.id == o.pc).map(|p| p.key) else { return };
        let all = lists::of(&self.paths.data_dir, o.pc, &key).unwrap_or_default();
        let Some(shown) = all.into_iter().find(|g| g.told.id == o.theirs) else { return };
        let maybe = o.maybe.then(|| shown.told.name.clone());
        self.look_into(o.pc, vec![shown]);
        self.sharing.in_library.offers.asking = Some(Asking { game, maybe });
    }

    pub(crate) fn copy_question(&self) -> Option<Question> {
        let asking = self.sharing.in_library.offers.asking.as_ref()?;
        let look = self.sharing.copies.look.as_ref()?;
        let pc = &self.sharing.pcs.iter().find(|p| p.id == look.pc)?.name;
        let name = self.library.get(asking.game)?.display_name();
        let mut q = Question {
            game: asking.game,
            title: format!("Copy {name} from {pc}?"),
            busy: look.looking().then(|| format!("Asking {pc} for the game…")),
            lines: vec![],
            proton: None,
            saves: None,
            can: false,
            elsewhere: false,
        };
        match look.plans.first() {
            Some(Plan { found: Ok(f), .. }) => {
                let (line, full) = short_line(f, &self.paths.home);
                q.lines.push((line, full));
                q.lines.extend(asking.maybe.as_ref().map(|there| (maybe_line(there, pc), true)));
                q.lines.extend(needs_line(f).map(|n| (n, true)));
                q.lines.extend(short_lines(f, pc));
                (q.can, q.elsewhere) = (!full, full);
                let all = || look.protons.iter().map(|p| (p.name.clone(), p.path.clone())).collect();
                q.proton = look.starts_with().map(|p| (p.name.clone(), all()));
                q.saves = self.saves_too();
            }
            Some(Plan { found: Err(end), .. }) => {
                q.lines.push((end_line(end, pc), true));
                q.elsewhere = wants_folder(end);
            }
            None => {}
        }
        Some(q)
    }

    /// The files of the game that is asked about.
    pub(crate) fn files_in_question(&self) -> Option<&Found> {
        self.sharing.copies.look.as_ref()?.plans.first()?.found.as_ref().ok()
    }

    /// The PC that has it, by name.
    pub(crate) fn pc_in_question(&self) -> String {
        self.sharing.copies.look.as_ref().map_or("the other PC".into(), |l| self.pc_named(l.pc))
    }

    /// The tick for the saves of what is looked at. None: with none shared with that PC nothing is asked about them.
    pub(crate) fn saves_too(&self) -> Option<bool> {
        let look = self.sharing.copies.look.as_ref()?;
        (!self.saves_off_with(look.pc)).then_some(self.sharing.in_library.offers.saves)
    }

    pub(crate) fn copy_with_saves(&mut self, on: bool) {
        self.sharing.in_library.offers.saves = on;
    }

    /// Other games are looked at: the tick is as the player left it the last time.
    pub(in crate::sharing_app) fn saves_as_the_last_time(&mut self) {
        self.sharing.in_library.offers.saves = self.db.kv_get(NO_SAVES).is_none();
    }

    /// The player's answer. False: the copy can't begin just now, and the question stays.
    pub(crate) fn answer_copy(&mut self, copy: bool) -> bool {
        if copy {
            let saves = self.saves_too();
            if !self.copy_games_and(saves.unwrap_or_default()) {
                return false;
            }
            if let Some(saves) = saves {
                let kept = if saves { self.db.kv_delete(NO_SAVES) } else { self.db.kv_set(NO_SAVES, "1") };
                kept.unwrap_or_else(|e| log::warn!("sharing: an answer couldn't be kept: {e:#}"));
            }
            let o = &mut self.sharing.in_library.offers;
            o.begun = o.asking.as_ref().map(|a| a.game);
        }
        self.stop_asking_to_copy();
        self.sharing.copies.look = None;
        true
    }

    /// The library has games that no other PC has but `pc`.
    pub(in crate::sharing_app) fn has_games_only_on(&self, pc: i64) -> bool {
        let theirs = |id: &GameId| self.library.get(*id).is_some_and(|g| g.source == crate::model::Source::Paired);
        let of = &self.sharing.in_library.offers.by_game;
        of.iter().any(|(game, from)| theirs(game) && from.iter().all(|o| o.pc == pc))
    }

    /// The page "Games on <PC>" has what is looked at now.
    pub(crate) fn stop_asking_to_copy(&mut self) {
        self.sharing.in_library.offers.asking = None;
    }

    /// The player wants more than the question asks: that game on the page of the PC that has it, which is this one.
    pub(crate) fn ask_on_page(&mut self) -> Option<i64> {
        self.stop_asking_to_copy();
        self.sharing.copies.look.as_ref().map(|l| l.pc)
    }

    /// These couldn't begin. Who asked from the library doesn't see the page that says so.
    pub(in crate::sharing_app) fn copy_couldnt_begin(&mut self, pc: i64, why: &[(String, String)]) {
        if self.sharing.in_library.offers.begun.take().is_some() {
            for (name, why) in why {
                self.notify_error(format!("{name} isn't copied from {}: {why}", self.pc_named(pc)));
            }
        }
    }
}

fn maybe_line(there: &str, pc: &str) -> String {
    let there = crate::sharing_app::copies::fit_to_show(there);
    format!("Lodestar can't tell whether it is the same game. On {pc} it is called {there}.")
}

/// What doesn't come along, of what this player has to know: the rest is behind "Show the files".
fn short_lines(f: &Found, pc: &str) -> Vec<Said> {
    let warnings = stays_lines(f, pc).into_iter().filter(|(line, warns)| *warns && line != WINDOWS);
    let mut all: Vec<Said> = warnings.collect();
    all.extend(f.windows.then(|| (WINDOWS_SHORT.into(), false)));
    all
}

/// Screenshot runs (`LODESTAR_DESKTOP_OPEN=their-games-coming`, `-off`): the game `selected` is being copied, or the PCs
/// that have it are off.
pub(crate) fn pretend(st: &mut AppState, what: &str, selected: GameId) {
    match what {
        "-coming" => {
            let Some(o) = st.offer_of(selected) else { return };
            let of = st.library.get(selected);
            let of = of.map(|g| (g.display_name().to_string(), g.size_bytes.unwrap_or(650 << 20)));
            let (name, size) = of.unwrap_or_default();
            crate::sharing_app::copies::pretend_one(st, o.pc, o.theirs, &name, size);
        }
        "-question" => drop(st.press_from_pc(selected)),
        "-off" => st.sharing.in_library.offers.gone = true,
        _ => {}
    }
}

#[cfg(test)]
pub(in crate::sharing_app) mod tests;
