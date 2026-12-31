//! Favourites, collections and the like, the same on this PC and another one. There is a switch for it per PC
//! ([`PairedPc::in_step`]), off at first, and it has to be on at both: with it off here nothing is asked, told or
//! written.
//!
//! Each PC asks the other for all it has, now and then ([`Asker::in_step`](crate::sharing::service::Asker)), and
//! takes in what changed. That is done beside the window, never while a game runs, and without a word.

use super::copies::{aside, came};
use crate::app::AppState;
use crate::db::Db;
use crate::db::sharing::PairedPc;
use crate::db::steps::{Came, Changed};
use crate::model::{GameId, now_unix};
use crate::saves::received::No;
use crate::sharing::identity::PublicKey;
use crate::sharing::in_step::{Here, Part, hear, say};
use crate::sharing::service::{Not, Said};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A connected PC is asked again after this. (That is one short message, unless something changed there.)
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 60_000 });
/// … when a game runs there, or it couldn't answer.
const LATER: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2 * 60_000 });
/// A PC that asked within this time has it switched on.
const ASKED: Duration = Duration::from_secs(3 * 60);

/// So long what is ready to be written waits for the window, which can't write meanwhile …
const WAITS: Duration = Duration::from_millis(150);
/// … when it is out of sight, where it has nothing to write: then it is only looked after once the desktop hasn't asked
/// for a picture of it for a quarter of a second …
const WAITS_HIDDEN: Duration = Duration::from_millis(800);
/// … which shows by how long it takes to say that it may be now, before anything is begun.
const IN_SIGHT: Duration = Duration::from_millis(120);
const MOST_WAIT: Duration = Duration::from_secs(3);
/// … and the window for it to be written.
const WRITTEN: Duration = Duration::from_secs(1);

/// What is worked out beside the window, or on its way from the other PC.
type Coming<T> = Receiver<Option<T>>;
type Heard = Receiver<Result<Option<Said>, Not>>;
type Reply = Sender<Result<Arc<Said>, No>>;

#[derive(Default)]
pub struct InStep {
    asks: HashMap<i64, Ask>,
    /// What came, the last of each PC.
    heard: Vec<(i64, PublicKey, Arc<Said>, u64)>,
    taking: Option<Taking>,
    /// The library was looked at for changes, which have their time from then: what it was like, and when.
    settled: Option<((i64, i64), Instant)>,
    settling: Option<Receiver<()>>,
    /// PCs that this one was in step with already.
    met: HashSet<i64>,
    /// What each PC was told, and of which state of the library.
    told: HashMap<i64, (State, Arc<Said>)>,
    telling: Vec<(i64, State, Coming<Arc<Said>>)>,
    /// PCs that have it on, while it is off here: when they asked last.
    wanted: HashMap<i64, Instant>,
    /// What came first from each PC, while that can be taken back.
    first: HashMap<i64, Came>,
    /// … and hasn't been said yet: which PC.
    news: Vec<i64>,
    /// The player is changing something (a game's details, a collection), or can still undo it: nothing comes in
    /// between. The window says so each time it is drawn, and it stays so while it is out of sight.
    pub changing: bool,
    /// … and until then it can be undone.
    pub undo_until: Option<Instant>,
}

/// A list is taken in: from which PC, which one, and for which library.
struct Taking {
    pc: i64,
    tag: String,
    games: u64,
    /// It waits for a word from here: before it is begun (false), and with all of it ready to be written (true). So
    /// nothing changes under the player's hands.
    ready: Receiver<bool>,
    go: Sender<bool>,
    done: Coming<Taken>,
}

/// What the library was like: `Db::version`, and the games that are left out.
type State = ((i64, i64), u64);

#[derive(Default)]
struct Ask {
    /// None: at once, when it is connected.
    next: Option<Instant>,
    /// The list that was taken in last, and what games were here then: another one may be meant now.
    known: Option<(String, u64)>,
    coming: Option<(u64, Heard)>,
    says: Option<Says>,
}

/// What the other PC said last, with the switch on here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    Yes,
    /// It is off there.
    Off,
    Older,
}

/// The switch.
pub fn steps_label(pc: &str) -> String {
    format!("Share favourites and collections with {pc}")
}

/// All there is to it.
pub const STEPS_HELP: &str = "Favourites, collections, notes, tags, scores, completion status and play time are the same \
     on both PCs once this is on at both. What each has is put together first; after that, the later change counts. \
     Games you hide are left out. Deleting a whole collection only deletes it on that PC.";

/// "5 favourites and 2 collections".
fn came_words(c: &Came) -> String {
    let some = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
    let games = some(c.games, "game", "games").map(|g| format!("changes to {g}"));
    let names = some(c.names, "collection", "collections");
    let names = names.map(|n| format!("{} for {n}", if c.names == 1 { "a new name" } else { "new names" }));
    let favourites = some(c.favourites, "favourite", "favourites");
    let all = [favourites, some(c.collections, "collection", "collections"), games, names];
    let mut all: Vec<String> = all.into_iter().flatten().collect();
    let last = all.pop().unwrap_or_default();
    if all.is_empty() { last } else { format!("{} and {last}", all.join(", ")) }
}

fn upper(s: String) -> String {
    let mut rest = s.chars();
    rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect()
}

/// How it is with one PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    /// Off here. `wanted`: it is on there.
    Off {
        wanted: bool,
    },
    /// On here, off there.
    Waits,
    /// Its Lodestar doesn't know it.
    Older,
    /// On here. The two haven't spoken since, and never did before.
    NotYet,
    On,
}

fn sum(what: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    h.finish()
}

/// What came with one list.
#[derive(Debug, PartialEq, Eq)]
struct Taken {
    changed: Changed,
    /// The other PC counted more.
    hours: bool,
}

/// What this PC tells the PC `to`. `out`: games the player marked as none.
fn tell(db: &Path, to: &PublicKey, out: &HashSet<GameId>) -> anyhow::Result<Said> {
    let db = Db::open(db)?;
    db.settle_steps(now_unix())?;
    let mut games = db.load_all()?;
    games.retain(|g| !out.contains(&g.id));
    let mut parts = say(&games, &db.steps()?, &db.shared_collections()?, to);
    if db.has_met(to)? {
        parts.insert(0, Part::Met);
    }
    Ok(Said::new(parts))
}

/// Take in what the PC `from` said. None: it was switched off meanwhile, or it may not be now.
fn take(
    db: &Path,
    (pc, from): (i64, &PublicKey),
    said: &Said,
    picked: &[(GameId, Option<GameId>)],
    out: &HashSet<GameId>,
    may: impl FnOnce() -> bool,
) -> anyhow::Result<Option<Taken>> {
    let db = Db::open(db)?;
    if !db.paired_pcs()?.iter().any(|p| p.in_step && (p.id, &p.key) == (pc, from)) {
        return Ok(None);
    }
    let games = db.load_all()?;
    let mut heard = hear(&said.parts, &Here { games: &games, from, picked });
    heard.theirs.values.retain(|v| !out.contains(&v.0));
    let taken = db.take_steps_when(Some(pc), &heard.theirs, Some((from, &heard.played)), now_unix(), may)?;
    Ok(taken.map(|(changed, hours)| Taken { changed, hours }))
}

impl AppState {
    /// The player switched it on or off for the PC `pc`.
    pub(crate) fn keep_in_step(&mut self, pc: i64, on: bool) {
        if let Err(e) = self.db.keep_in_step(pc, on) {
            self.notify_error(format!("Couldn't keep that: {e:#}"));
        }
        // (What the player changes from now on has its time, also while the other PC doesn't have it on yet.)
        if on && let Err(e) = self.db.settle_steps(now_unix()) {
            log::warn!("in step: {e:#}");
        }
        self.reload_sharing();
        // (Its hours count now, or not any more.)
        self.reload_library();
    }

    /// The line under the switch, and whether something is up to the player.
    pub(crate) fn in_step_says(&self, pc: &PairedPc) -> (String, bool) {
        let name = &pc.name;
        match self.in_step_with(pc) {
            With::Off { wanted: true } => (format!("{name} has this on already and waits for this PC."), true),
            With::Off { wanted: false } => {
                ("Nothing is lost: lists, play time and notes are put together. Both PCs need this on.".into(), false)
            }
            With::Waits => (format!("Waiting for {name}: turn this on there too, in Share between PCs."), true),
            With::Older => (format!("{name} needs a newer Lodestar for this."), true),
            With::NotYet => (format!("Starts once {name} is running and has this on too."), false),
            With::On => match self.sharing.in_step.first.get(&pc.id) {
                Some(c) => {
                    (format!("{} came. Undo removes them here and turns this off.", upper(came_words(c))), false)
                }
                None => ("Both ways, automatically, with play time and notes.".into(), false),
            },
        }
    }

    /// What came first from `pc` can still be taken back.
    pub(crate) fn can_take_back(&self, pc: &PairedPc) -> bool {
        pc.in_step && self.sharing.in_step.first.contains_key(&pc.id)
    }

    /// … and the player wants that. It is switched off with it.
    pub(crate) fn undo_in_step(&mut self, pc: i64) {
        let there = match self.db.take_back(pc, now_unix()) {
            Ok(there) => there,
            Err(e) => return self.notify_error(format!("Couldn't undo that: {e:#}")),
        };
        self.reload_sharing();
        self.reload_library();
        let name = self.sharing.pcs.iter().find(|p| p.id == pc).map(|p| p.name.clone());
        if let Some(name) = name.filter(|_| there) {
            self.notify(format!("Undone. Favourites and collections are no longer shared with {name}"));
        }
    }

    /// Something came for the first time from a PC (its number), once: "12 favourites and 2 collections came from
    /// Laptop." Not while a game runs.
    pub(crate) fn came_in_step(&mut self) -> Option<(i64, String)> {
        if self.sharing.in_step.news.is_empty() || !self.launcher.active_games().is_empty() {
            return None;
        }
        let pc = self.sharing.in_step.news.remove(0);
        let name = &self.sharing.pcs.iter().find(|p| p.id == pc)?.name;
        let came = self.sharing.in_step.first.get(&pc)?;
        Some((pc, format!("{} came from {name}.", upper(came_words(came)))))
    }

    /// Favourites, collections and so on are shared with a PC: what the player deletes here stays there.
    pub(crate) fn shares_collections(&self) -> bool {
        self.sharing.pcs.iter().any(|p| p.in_step)
    }

    /// Hours that were played on `pc` count here. (Also when it is off for it: the player had kept them before.)
    pub(crate) fn has_hours_of(&self, pc: &PairedPc) -> bool {
        self.db.counts_played(&pc.key).unwrap_or(false)
    }

    /// `pc` is about to be removed: its hours that count here stay all the same, or not.
    pub(crate) fn keep_hours_of(&mut self, pc: &PairedPc, keep: bool) {
        if let Err(e) = self.db.keep_played(&pc.key, keep.then_some(&pc.name)) {
            log::warn!("in step: {e:#}");
        }
    }

    fn read_what_came_first(&mut self) {
        let now = now_unix();
        let on = self.sharing.pcs.iter().filter(|p| p.in_step);
        let of = |p: &PairedPc| Some((p.id, self.db.came_first(p.id, now).ok()??));
        self.sharing.in_step.first = on.clone().filter_map(of).collect();
        self.sharing.in_step.met = on.filter(|p| self.db.has_met(&p.key).unwrap_or(false)).map(|p| p.id).collect();
    }

    /// The paired PCs were read anew.
    pub(super) fn say_who_is_in_step(&mut self) {
        let on: Vec<_> = self.sharing.pcs.iter().filter(|p| p.in_step).map(|p| (p.id, p.key)).collect();
        if let Some(s) = &self.sharing.service {
            s.set_in_step(on.iter().map(|p| p.1).collect());
        }
        let s = &mut self.sharing.in_step;
        let is_on = |pc: &i64| on.iter().any(|p| p.0 == *pc);
        s.asks.retain(|pc, _| is_on(pc));
        s.told.retain(|pc, _| is_on(pc));
        s.heard.retain(|h| is_on(&h.0));
        s.wanted.retain(|pc, _| !is_on(pc));
        self.read_what_came_first();
    }

    /// How it is with the PC `pc`, for its line on the page.
    pub fn in_step_with(&self, pc: &PairedPc) -> With {
        let s = &self.sharing.in_step;
        if !pc.in_step {
            return With::Off { wanted: s.wanted.get(&pc.id).is_some_and(|at| at.elapsed() < ASKED) };
        }
        match s.asks.get(&pc.id).and_then(|a| a.says) {
            Some(Says::Off) => With::Waits,
            Some(Says::Older) => With::Older,
            None if !s.met.contains(&pc.id) => With::NotYet,
            Some(Says::Yes) | None => With::On,
        }
    }

    /// Games the player marked as none: they are neither told of nor changed.
    fn left_out(&self) -> HashSet<GameId> {
        self.excl.games.iter().map(|g| g.id).collect()
    }

    /// `pc` wants to know what is here.
    pub(super) fn say_what_is_here(&mut self, pc: &PairedPc, reply: Reply) {
        if !pc.in_step {
            self.sharing.in_step.wanted.insert(pc.id, Instant::now());
            return drop(reply.send(Err(No::Off)));
        }
        if !self.launcher.active_games().is_empty() {
            return drop(reply.send(Err(No::Running)));
        }
        let out = self.left_out();
        let mut left: Vec<GameId> = out.iter().copied().collect();
        left.sort_unstable();
        // (Read before the library is: what is written meanwhile makes it another one.)
        let state = self.db.version().map(|v| (v, sum(left)));
        let s = &mut self.sharing.in_step;
        if let (Some((of, said)), Ok(state)) = (s.told.get(&pc.id), &state)
            && of == state
        {
            return drop(reply.send(Ok(said.clone())));
        }
        let (db, key) = (self.paths.db_file(), pc.key);
        let made = aside(self.ctx(), move || {
            let said = tell(&db, &key, &out).map(Arc::new).map_err(|e| log::warn!("in step: {e:#}")).ok();
            let _ = reply.send(said.clone().ok_or(No::Failed));
            said
        });
        if let Ok(state) = state {
            self.sharing.in_step.telling.push((pc.id, state, made));
        }
    }

    /// Ask the connected PCs now and then, and take in what came. Never while a game runs.
    pub(super) fn poll_in_step(&mut self) {
        let s = &self.sharing.in_step;
        let changing = s.changing || s.undo_until.is_some_and(|t| Instant::now() < t);
        let on: Vec<(i64, PublicKey)> = self.sharing.pcs.iter().filter(|p| p.in_step).map(|p| (p.id, p.key)).collect();
        if on.is_empty() && self.sharing.in_step.taking.is_none() {
            return;
        }
        self.keep_what_was_told(&on);
        let plays = !self.launcher.active_games().is_empty();
        self.taken_in(!changing && !plays);
        if plays {
            return;
        }
        let now = Instant::now();
        self.give_changes_their_time(now);
        for (pc, key) in on {
            let mut ask = self.sharing.in_step.asks.remove(&pc).unwrap_or_default();
            self.ask_what_is_there(pc, key, &mut ask, now);
            self.sharing.in_step.asks.insert(pc, ask);
        }
        let s = &mut self.sharing.in_step;
        if !changing && s.taking.is_none() && !s.heard.is_empty() {
            let (pc, key, said, games) = s.heard.remove(0);
            let (db, out, picked) = (self.paths.db_file(), self.left_out(), self.said_by_the_player(pc));
            let tag = said.tag.clone();
            let ((is_ready, ready), (go, may), ctx) = (bounded(1), bounded(1), self.ctx().clone());
            let may = move |written, most| {
                let _ = is_ready.send(written);
                ctx.request_repaint();
                may.recv_timeout(most).unwrap_or(false)
            };
            let done = aside(self.ctx(), move || {
                let asked = Instant::now();
                if !may(false, MOST_WAIT) {
                    return None;
                }
                let waits = if asked.elapsed() < IN_SIGHT { WAITS } else { WAITS_HIDDEN };
                let may = || may(true, waits);
                let changed = take(&db, (pc, &key), &said, &picked, &out, may);
                changed.map_err(|e| log::warn!("in step: {e:#}")).ok().flatten()
            });
            self.sharing.in_step.taking = Some(Taking { pc, tag, games, ready, go, done });
        }
    }

    /// What the player changed has the time it is noticed, so it is looked for now and then: also while the other PC is
    /// off, which may be changed too meanwhile. (Beside the window, and only when anything was written.)
    fn give_changes_their_time(&mut self, now: Instant) {
        let s = &mut self.sharing.in_step;
        if s.settling.as_ref().is_some_and(|rx| came(rx).is_none()) {
            return;
        }
        s.settling = None;
        let Ok(is) = self.db.version() else { return };
        let after = match self.sharing.in_step.settled {
            Some((was, _)) if was == is => return,
            Some((_, at)) => (at + EVERY).saturating_duration_since(now),
            None => Duration::ZERO,
        };
        if !after.is_zero() {
            return self.ctx().request_repaint_after(after);
        }
        let db = self.paths.db_file();
        let settling = aside(self.ctx(), move || {
            if let Err(e) = Db::open(&db).and_then(|db| db.settle_steps(now_unix())) {
                log::warn!("in step: {e:#}");
            }
        });
        self.sharing.in_step.settled = Some((is, now));
        self.sharing.in_step.settling = Some(settling);
    }

    /// Lodestar closes: what was changed last has its time too.
    pub(crate) fn leave_in_step(&mut self) {
        if self.shares_collections()
            && let Err(e) = self.db.settle_steps(now_unix())
        {
            log::warn!("in step: {e:#}");
        }
    }

    fn keep_what_was_told(&mut self, on: &[(i64, PublicKey)]) {
        let s = &mut self.sharing.in_step;
        for (pc, state, made) in std::mem::take(&mut s.telling) {
            match came(&made) {
                None => s.telling.push((pc, state, made)),
                Some(Some(Some(said))) if on.iter().any(|p| p.0 == pc) => drop(s.told.insert(pc, (state, said))),
                Some(_) => {}
            }
        }
    }

    /// `may`: nothing is in its way now.
    fn taken_in(&mut self, may: bool) {
        let s = &mut self.sharing.in_step;
        let done = |t: &Taking| {
            let Ok(written) = t.ready.try_recv() else { return came(&t.done) };
            let _ = t.go.send(may);
            if !written {
                return None;
            }
            // (The window has the library as it is then before anything else is done with it.)
            match t.done.recv_timeout(WRITTEN) {
                Ok(taken) => Some(Some(taken)),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(None),
            }
        };
        let Some(changed) = s.taking.as_ref().and_then(done) else { return };
        let Some(Taking { pc, tag, games, .. }) = s.taking.take() else { return };
        // (Not taken in: it is asked for again.)
        let Some(taken) = changed.flatten() else { return };
        if let Some(ask) = s.asks.get_mut(&pc) {
            ask.known = Some((tag, games));
        }
        s.met.insert(pc);
        if !taken.changed.is_empty() {
            let had = s.first.contains_key(&pc);
            self.read_what_came_first();
            if !had && self.sharing.in_step.first.contains_key(&pc) {
                self.sharing.in_step.news.push(pc);
            }
        }
        if taken.hours || !taken.changed.is_empty() {
            self.reload_library();
        }
    }

    /// Which games are here, as far as it matters for whose a value is.
    fn which_games(&self, pc: i64) -> u64 {
        let one = |g: &crate::model::Game| sum((g.id, &g.name, g.hidden, g.installed, &g.platform));
        let games: Vec<u64> = self.library.games.iter().map(one).collect();
        sum((games, self.said_by_the_player(pc)))
    }

    fn ask_what_is_there(&mut self, pc: i64, key: PublicKey, ask: &mut Ask, now: Instant) {
        if let Some((games, said)) = ask.coming.as_ref().and_then(|(games, rx)| Some((*games, came(rx)?))) {
            ask.coming = None;
            let (says, after) = match said.unwrap_or(Err(Not::Connected)) {
                Ok(said) => {
                    if let Some(said) = said {
                        let heard = &mut self.sharing.in_step.heard;
                        heard.retain(|h| h.0 != pc);
                        heard.push((pc, key, Arc::new(said), games));
                    }
                    (Some(Says::Yes), EVERY)
                }
                Err(Not::No(No::Off)) => (Some(Says::Off), EVERY),
                Err(Not::Older) => (Some(Says::Older), LATER),
                Err(_) => (ask.says, LATER),
            };
            (ask.says, ask.next) = (says, Some(now + after));
        }
        if !self.connected_to(pc) {
            // (Back again, it is asked at once.)
            ask.next = None;
            return;
        }
        match ask.next.and_then(|at| at.checked_duration_since(now)).filter(|d| !d.is_zero()) {
            Some(after) => self.ctx().request_repaint_after(after),
            // (Not again while the last one waits to be taken in.)
            None if ask.coming.is_none() && !self.is_heard(pc) => {
                let games = self.which_games(pc);
                let known = ask.known.as_ref().filter(|k| k.1 == games).map(|k| k.0.clone());
                ask.coming = self.asker(pc).map(|a| (games, a.in_step(known)));
            }
            None => {}
        }
    }

    fn is_heard(&self, pc: i64) -> bool {
        let s = &self.sharing.in_step;
        s.heard.iter().any(|h| h.0 == pc) || s.taking.as_ref().is_some_and(|t| t.pc == pc)
    }
}

#[cfg(test)]
mod tests;
