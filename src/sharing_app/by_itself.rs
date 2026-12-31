//! Saves that go between two paired PCs without a click, for each PC the player switched that on for
//! ([`PairedPc::by_itself`], off at first). Without it nothing here sends or asks anything.
//!
//! A PC only ever says that its saves of a game are other ones now ([`Asked::News`]). That is no permission for
//! anything: the PC that hears it keeps it until it has them, gets them as by a click ([`super::saves`]), and whose
//! are the newer ones is worked out from the files there, as always.
//!
//! What is still to be told and what was heard is in the database, so neither sleep nor Quit loses it.
//!
//! [`Asked::News`]: crate::sharing::service::Asked

use super::saves::{By, Pair, Todo, Went, Which, some_names};
use crate::app::AppState;
use crate::autostart::{self, OpenIn};
use crate::config::WhenClosing;
use crate::db::sharing::{News, PairedPc, SavesWith, Tell};
use crate::model::{Game, GameId, now_unix};
use crate::saves::archive::GameRef;
use crate::saves::changes::Seen;
use crate::saves::received::No;
use crate::saves::received::note::{Note, State};
use crate::saves::worker::pcs::What;
use crate::saves_app::can_back_up;
use crate::sharing::games::{Match, Told, matches, tell};
use crate::sharing::service::Not;
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

/// After a play, until the saves are looked at.
const CLOSED: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 5_000 });
/// … and again, while the game or its launcher still holds on to them.
const AGAIN: [Duration; 4] =
    [Duration::from_secs(60), Duration::from_secs(120), Duration::from_secs(300), Duration::from_secs(600)];
/// Between looks for saves that changed some other way than by a play.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// While a game runs here.
const WAIT: Duration = Duration::from_secs(60);
/// Saves that always change are told of once in this many seconds, unless the game was played.
const APART: i64 = 6 * 3_600;
/// Saves that couldn't be got are tried again after these, then only once in [`APART`]. (A connection that ended,
/// as when the player didn't wait for a transfer, is mostly back at once.)
const TRIES: [Duration; 4] = [
    Duration::from_secs(if cfg!(test) { 2 } else { 10 }),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(600),
];
/// More games than this in one message aren't listened to.
const HEAR_MOST: usize = 5_000;
/// … and this many go in one.
const TELL_MOST: usize = 1_000;
/// "Decide later" counts this many seconds.
const LATER: i64 = 24 * 3_600;
/// News this old (seconds) isn't pointed out any more: it was said when it came, or is from before the start.
const FRESH: i64 = 5 * 60;

/// Why the other PC doesn't want to hear of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Its Lodestar is older.
    Older,
    /// It isn't switched on there.
    ByHand,
    /// Save backups are off there.
    Off,
}

impl Refused {
    pub(super) fn of(not: &Not) -> Option<Refused> {
        match not {
            Not::Older => Some(Refused::Older),
            Not::No(No::ByHand | No::Other) => Some(Refused::ByHand),
            Not::No(No::Off) => Some(Refused::Off),
            _ => None,
        }
    }
}

/// Newer saves on another PC, in words.
pub(super) struct Newer {
    pub label: String,
    /// This PC's went on as well.
    pub both: bool,
    /// Why they didn't come by themselves.
    pub why: Option<String>,
}

/// News of a game that is here too.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Arrived {
    here: GameId,
    news: News,
}

/// Which saves a game has, and how they look from the outside. None: as they were.
type Looked = Result<Option<(State, Seen)>, No>;
/// The answer to what was told.
type Heard = Result<(), Not>;

/// With one PC.
#[derive(Default)]
struct With {
    connected: bool,
    /// It was told of all there was, and wants to hear more.
    agreed: bool,
    refused: Option<Refused>,
    /// Its games: which is which here. Asked for once, and when it tells of one that isn't known.
    listing: Option<Receiver<Result<Vec<Told>, Not>>>,
    there: Vec<Told>,
    pairs: Option<HashMap<GameId, GameId>>,
    list_at: Option<Instant>,

    // What it is told.
    tells: HashMap<String, Tell>,
    /// Played since their saves were last looked at (which may still be going on, or that PC being told).
    played: HashSet<String>,
    /// When all games are looked at for changes, and those that look different.
    all: Option<Instant>,
    differ: Option<Receiver<Vec<String>>>,
    /// The next look at those that are due, and how often that came to nothing.
    next: Option<Instant>,
    tries: usize,
    /// Games (by key) whose saves are looked at next, and the one that is.
    queue: VecDeque<String>,
    look: Option<(String, Receiver<Looked>)>,
    /// One couldn't be looked at yet.
    left: bool,
    /// What goes in the next message, and what is in the one under way.
    batch: Vec<(Tell, GameId, String)>,
    telling: Option<(Vec<Tell>, Receiver<Heard>)>,

    // What it told.
    /// To be sorted out: something came, or changed.
    unsorted: bool,
    news: Vec<Arrived>,
    /// By the game's number there: how often it was tried, and when it is again.
    tried: HashMap<GameId, (usize, Instant)>,
    /// By the same: the player saw a notice.
    said: HashSet<GameId>,
    /// By the same, which saves are dealt with once those are that were asked for last: the ones it had told of before
    /// that, and the ones that came. (What it tells of later may be newer.)
    dealt_with: HashMap<GameId, HashSet<String>>,
    /// By the game here: why its saves weren't got.
    stuck: HashMap<GameId, String>,
}

/// A PC wants to know which saves are here, unless they are those it knows.
struct Wonders {
    known: Option<String>,
    look: Receiver<Looked>,
    reply: Sender<Result<Option<State>, No>>,
}

/// A game here, on another PC.
pub(super) struct There {
    /// Its number there.
    pub there: GameId,
    /// The saves both had last, and those it told of since.
    pub known: Option<String>,
    pub heard: Option<String>,
    pub connected: bool,
    /// It is, and doesn't answer this.
    pub refused: Option<Refused>,
}

#[derive(Default)]
pub struct ByItself {
    with: HashMap<i64, With>,
    wonders: Vec<Wonders>,
}

impl ByItself {
    /// Sharing ends, or begins anew: what is kept is in the database.
    pub fn clear(&mut self) {
        *self = ByItself::default();
    }
}

/// It looks like a [`State::digest`].
fn is_digest(d: &str) -> bool {
    d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What is to be told, of `game`.
fn tell_of(game: &GameRef) -> Tell {
    Tell { game: game.key(), name: game.name.clone(), ..Default::default() }
}

/// The saves the note has for this PC, in short. (Of a file only its name and content count.)
pub(super) fn digest_of(note: &Note) -> String {
    State::of(note.mine.iter().map(|(name, m)| (name.as_str(), m.sha.as_str(), 0))).digest
}

/// The answer that came on `rx`; `gone` when none will. It is put back while there is none.
fn answer<A, T, E>(slot: &mut Option<(A, Receiver<Result<T, E>>)>, gone: E) -> Option<(A, Result<T, E>)> {
    let (a, rx) = slot.take()?;
    match rx.try_recv() {
        Err(TryRecvError::Empty) => {
            *slot = Some((a, rx));
            None
        }
        said => Some((a, said.unwrap_or(Err(gone)))),
    }
}

impl AppState {
    /// Whether saves go to and from the PC `pc`, and how: the player's choice. True: they are on now and save
    /// backups aren't, so the player is asked about those too ([`BACKUPS_TOO`]), once for all PCs.
    pub(crate) fn share_saves(&mut self, pc: i64, how: SavesWith) -> bool {
        let was = self.sharing.pcs.iter().find(|p| p.id == pc).map(|p| p.saves);
        if let Err(e) = self.db.share_saves(pc, how) {
            log::warn!("sharing: {e:#}");
        }
        self.sharing.by_itself.with.remove(&pc);
        if how == SavesWith::Off {
            // (What the player clicked for as well. Nothing found before is shown when it is on again.)
            self.sharing.exchanges.stop(Some(pc));
        }
        self.reload_sharing();
        let on = was == Some(SavesWith::Off) && how != SavesWith::Off;
        let asks = on && !self.config.save_backups.enabled && !self.config.sharing.backups_asked;
        if asks {
            self.config.sharing.backups_asked = true;
            self.save_config();
        }
        asks
    }

    /// "Turn on backups": what the switch in Settings does.
    pub(crate) fn turn_on_save_backups(&mut self) {
        self.config.save_backups.enabled = true;
        self.saves_switched();
    }

    /// The PCs that saves go to and come from without a click.
    pub(super) fn pcs_by_itself(&self) -> Vec<PairedPc> {
        if !self.config.sharing.enabled {
            return vec![];
        }
        self.sharing.pcs.iter().filter(|p| p.saves == SavesWith::Themselves).cloned().collect()
    }

    /// A game was played, or its saves came from the PC `from`: the others are told, once its files are settled.
    pub(crate) fn saves_to_tell(&mut self, id: GameId, from: Option<i64>) {
        self.changed_since_look(id);
        let pcs = self.pcs_by_itself();
        let Some(g) = self.library.get(id).filter(|g| !pcs.is_empty() && can_back_up(g) && !g.hidden) else { return };
        let game = self.game_info(g).game;
        for pc in pcs.iter().filter(|p| Some(p.id) != from) {
            let w = self.with(pc.id);
            let t = w.tells.entry(game.key()).or_insert_with(|| tell_of(&game));
            (t.due, t.name) = (true, game.name.clone());
            w.played.insert(game.key());
            (w.next, w.tries) = (Some(Instant::now() + CLOSED), 0);
            let t = t.clone();
            self.keep_tell(pc.id, &t);
        }
        self.ctx().request_repaint_after(CLOSED);
    }

    fn keep_tell(&self, pc: i64, t: &Tell) {
        if let Err(e) = self.db.keep_tell(pc, t) {
            log::warn!("sharing: what another PC is to be told couldn't be kept: {e:#}");
        }
    }

    fn with(&mut self, pc: i64) -> &mut With {
        let db = &self.db;
        self.sharing.by_itself.with.entry(pc).or_insert_with(|| {
            let tells = db.tells(pc).unwrap_or_default().into_iter().map(|t| (t.game.clone(), t)).collect();
            With { tells, unsorted: true, next: Some(Instant::now()), ..Default::default() }
        })
    }

    /// The game with this key, when it is still called that. (A launcher may give a number out again.)
    fn game_of(&self, key: &str, name: &str) -> Option<&Game> {
        let its = |g: &&Game| self.config.save_backups.key(g) == key;
        self.library.games.iter().find(its).filter(|g| self.game_info(g).game.name == name)
    }

    /// Where the game `id` is on the PC `pc`, and what is known of its saves there.
    pub(super) fn shared_with(&mut self, pc: &PairedPc, id: GameId) -> Option<There> {
        let shared = self.db.shared_game(pc.id, &self.save_ref(id)?).ok()?;
        self.with(pc.id);
        let w = self.sharing.by_itself.with.get(&pc.id)?;
        let there = match (shared.picked, &shared.note) {
            (Some(picked), _) => picked?.0,
            (None, Some(note)) => note.game,
            (None, None) => {
                let told = w.news.iter().find(|a| a.here == id).map(|a| a.news.theirs);
                // (Looked up anew: the game may be new here.)
                told.or_else(|| self.pairs_with(pc.id, &w.there).get(&id).copied())?
            }
        };
        let known = shared.note.filter(|n| n.game == there).map(|n| n.theirs.digest);
        let heard = w.news.iter().find(|a| a.news.theirs == there).map(|a| a.news.digest.clone());
        Some(There { there, known, heard, connected: w.connected, refused: w.refused.filter(|_| w.connected) })
    }

    /// The PC `pc` has the saves `digest` of its game `theirs`: news, if it isn't yet.
    pub(super) fn keep_found(&mut self, pc: i64, theirs: GameId, digest: &str) -> bool {
        let before = self.db.news(pc).unwrap_or_default();
        if !is_digest(digest) || before.iter().any(|n| n.theirs == theirs && n.digest == digest) {
            return false;
        }
        let news = News { theirs, digest: digest.to_string(), at: now_unix(), asked: 0 };
        if let Err(e) = self.db.keep_news(pc, &news) {
            log::warn!("sharing: {e:#}");
        }
        let w = self.with(pc);
        w.unsorted = true;
        // (Whoever found it tells the player.)
        w.said.insert(theirs);
        w.tried.remove(&theirs);
        true
    }

    /// Tell a PC which saves of `game` are here, unless they are the `known`.
    pub(super) fn say_which(&mut self, game: GameId, known: Option<String>, reply: Sender<Result<Option<State>, No>>) {
        let look = self.ask_worker(game, |reply| What::State { seen: None, reply });
        self.sharing.by_itself.wonders.push(Wonders { known, look, reply });
    }

    fn pass_on_which(&mut self) {
        self.sharing.by_itself.wonders.retain(|w| {
            let said = match w.look.try_recv() {
                Err(TryRecvError::Empty) => return true,
                said => said.unwrap_or(Err(No::Failed)),
            };
            let state = said.map(|s| s.map(|s| s.0).filter(|s| w.known.as_ref() != Some(&s.digest)));
            let _ = w.reply.send(state);
            false
        });
    }

    /// Each frame while sharing is on.
    pub(super) fn poll_by_itself(&mut self) {
        self.pass_on_which();
        let pcs = self.pcs_by_itself();
        self.sharing.by_itself.with.retain(|id, _| pcs.iter().any(|p| p.id == *id));
        if pcs.is_empty() {
            return;
        }
        let status = self.sharing.status();
        for pc in pcs {
            let connected = status.as_ref().is_some_and(|s| s.pcs.get(&pc.key).is_some_and(|p| p.connected));
            self.with(pc.id);
            // (Taken out, as what is done needs all of the app.)
            let Some(mut w) = self.sharing.by_itself.with.remove(&pc.id) else { continue };
            self.connection(&mut w, connected);
            if connected && w.refused.is_none() {
                // (Nothing is looked at for a PC that doesn't want to hear of it.)
                if w.agreed {
                    self.look_for_other_saves(&pc, &mut w);
                    self.look_at_saves_to_tell(&pc, &mut w);
                }
                self.tell_the_pc(&pc, &mut w);
            }
            if connected {
                self.hear_games(&pc, &mut w);
            }
            self.sort_news(&pc, &mut w);
            self.go_by_news(&pc, &mut w);
            let wakes = [w.next, w.all, w.list_at].into_iter().flatten().chain(w.tried.values().map(|t| t.1));
            if let Some(at) = wakes.filter(|_| w.connected).filter(|t| *t > Instant::now()).min() {
                self.ctx().request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
            self.sharing.by_itself.with.insert(pc.id, w);
        }
    }

    fn connection(&self, w: &mut With, connected: bool) {
        if w.connected == connected {
            return;
        }
        // (What was under way is still to be told, in the database too.)
        *w = With {
            connected,
            tells: std::mem::take(&mut w.tells),
            played: std::mem::take(&mut w.played),
            news: std::mem::take(&mut w.news),
            stuck: std::mem::take(&mut w.stuck),
            said: std::mem::take(&mut w.said),
            dealt_with: std::mem::take(&mut w.dealt_with),
            all: connected.then(Instant::now),
            next: connected.then(Instant::now),
            unsorted: connected,
            ..Default::default()
        };
    }

    /// Which of its games is which here.
    fn hear_games(&mut self, pc: &PairedPc, w: &mut With) {
        if let Some(rx) = &w.listing {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(there)) => {
                    w.pairs = Some(self.pairs_with(pc.id, &there));
                    (w.there, w.listing, w.unsorted) = (there, None, true);
                }
                _ => (w.listing, w.list_at) = (None, Some(Instant::now() + CLOSED)),
            }
        } else if w.list_at.is_some_and(|t| t <= Instant::now()) {
            w.list_at = None;
            w.listing = self.asker(pc.id).map(|a| a.games());
        }
    }

    /// Which game of the PC `pc` a game here is, by the player's word or the saves that went. (None: it isn't there.)
    pub(super) fn said_by_the_player(&self, pc: i64) -> Vec<(GameId, Option<GameId>)> {
        let all = self.db.shared_games(pc).unwrap_or_default();
        all.iter().filter_map(|s| Some((self.game_of(&s.game, &s.name)?.id, s.theirs))).collect()
    }

    /// By the player's word, else where there is no doubt.
    fn pairs_with(&self, pc: i64, there: &[Told]) -> HashMap<GameId, GameId> {
        let here: Vec<Told> = self.library.games.iter().filter(|g| can_back_up(g)).filter_map(tell).collect();
        let same = |(here, m)| match m {
            Match::Same(id) => Some((here, id)),
            _ => None,
        };
        let mut all: HashMap<GameId, GameId> = matches(&here, there).into_iter().filter_map(same).collect();
        for (id, theirs) in self.said_by_the_player(pc) {
            match theirs {
                None => drop(all.remove(&id)),
                Some(t) if there.iter().any(|g| g.id == t) => {
                    all.retain(|_, theirs| *theirs != t);
                    all.insert(id, t);
                }
                Some(_) => {}
            }
        }
        all
    }

    /// Saves may change without a play from here (started from Steam itself, a backup put back): now and then, all games
    /// both PCs have are looked at from the outside.
    fn look_for_other_saves(&mut self, pc: &PairedPc, w: &mut With) {
        if let Some(rx) = &w.differ {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                found => w.queue.extend(found.unwrap_or_default()),
            }
            (w.differ, w.all) = (None, Some(Instant::now() + EVERY));
        }
        if w.all.is_none_or(|t| t > Instant::now()) {
            return;
        }
        if !self.launcher.active_games().is_empty() {
            w.all = Some(Instant::now() + WAIT);
            return;
        }
        let noted = self.db.shared_games(pc.id).unwrap_or_default().into_iter().filter(|s| s.note.is_some());
        let mut all: HashMap<String, Option<Seen>> = noted.map(|s| (s.game, None)).collect();
        all.extend(w.tells.iter().map(|(k, t)| (k.clone(), t.seen.clone())));
        // (Those are looked at anyway.)
        all.retain(|k, _| !w.tells.get(k).is_some_and(|t| t.due));
        let (found, differ) = bounded(1);
        let ctx = self.ctx().clone();
        let look = move || {
            let differs = |s: &Option<Seen>| s.as_ref().is_none_or(Seen::differs);
            let _ = found.send(all.into_iter().filter(|(_, s)| differs(s)).map(|(k, _)| k).collect());
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("sharing-look".into()).spawn(look) {
            Ok(_) => w.differ = Some(differ),
            Err(_) => w.all = Some(Instant::now() + EVERY),
        }
    }

    /// Read what the saves are now, one game after the other.
    fn look_at_saves_to_tell(&mut self, pc: &PairedPc, w: &mut With) {
        if let Some((key, said)) = answer(&mut w.look, No::Failed) {
            self.looked_at_saves(pc, w, key, said);
        }
        let now = Instant::now();
        if w.queue.is_empty() && w.look.is_none() && w.next.is_some_and(|t| t <= now) {
            // (What goes in the message under way isn't looked at again.)
            let under_way = |k: &str| {
                w.batch.iter().any(|b| b.0.game == k)
                    || w.telling.as_ref().is_some_and(|(all, _)| all.iter().any(|t| t.game == k))
            };
            let due = w.tells.values().filter(|t| t.due && !under_way(&t.game)).map(|t| t.game.clone());
            w.queue = due.collect();
            (w.next, w.left) = (None, false);
        }
        while w.look.is_none()
            && let Some(key) = w.queue.pop_front()
        {
            w.played.remove(&key);
            let known = w.tells.get(&key);
            let name = known.map(|t| t.name.clone());
            let g = self.library.games.iter().find(|g| self.config.save_backups.key(g) == key);
            // Gone from the library, or hidden: that PC isn't told of it.
            let Some(g) = g.filter(|g| can_back_up(g) && !g.hidden) else {
                if known.is_some_and(|t| t.due) {
                    self.told(pc.id, w, &key, |t| t.due = false);
                }
                continue;
            };
            let game = self.game_info(g).game;
            let seen = known.filter(|_| name.as_ref() == Some(&game.name)).and_then(|t| t.seen.clone());
            let id = g.id;
            w.look = Some((key, self.ask_worker(id, |reply| What::State { seen, reply })));
        }
    }

    /// Change what is kept of telling the PC `pc` of the game `key`.
    fn told(&self, pc: i64, w: &mut With, key: &str, change: impl FnOnce(&mut Tell)) {
        if let Some(t) = w.tells.get_mut(key) {
            change(t);
            self.keep_tell(pc, t);
        }
    }

    fn looked_at_saves(&mut self, pc: &PairedPc, w: &mut With, key: String, said: Looked) {
        let Some(g) = self.library.games.iter().find(|g| self.config.save_backups.key(g) == key) else { return };
        let (id, game) = (g.id, self.game_info(g).game);
        let t = w.tells.entry(key.clone()).or_insert_with(|| tell_of(&game)).clone();
        let again = w.played.contains(&key);
        match said {
            // As they were when that PC was told of them last, or got them.
            Ok(None) => self.told(pc.id, w, &key, |t| t.due = again),
            Ok(Some((state, seen))) => {
                let note = self.db.shared_game(pc.id, &game).ok().and_then(|s| s.note);
                if note.is_some_and(|n| !n.apart && digest_of(&n) == state.digest) {
                    return self.told(pc.id, w, &key, |t| (t.due, t.seen) = (again, Some(seen)));
                }
                let now = now_unix();
                if !t.due && (0..APART).contains(&(now - t.told)) {
                    return;
                }
                // (Until that PC has heard it.)
                self.told(pc.id, w, &key, |t| t.due = true);
                let name = game.name;
                w.batch.push((Tell { game: key, name, due: false, told: now, seen: Some(seen) }, id, state.digest));
            }
            // Played, or written, right now.
            Err(No::Running | No::JustChanged | No::Busy | No::Failed | No::Unread) => {
                self.told(pc.id, w, &key, |t| t.due = true);
                w.left = true;
            }
            // Nothing that could be sent.
            Err(_) => self.told(pc.id, w, &key, |t| t.due = again),
        }
    }

    fn tell_the_pc(&mut self, pc: &PairedPc, w: &mut With) {
        if let Some((all, said)) = answer(&mut w.telling, Not::Connected) {
            match said {
                Ok(()) => {
                    // (What was due before is looked at now.)
                    if !std::mem::replace(&mut w.agreed, true) {
                        (w.next, w.tries, w.list_at) = (Some(Instant::now()), 0, Some(Instant::now()));
                    }
                    if !all.is_empty() {
                        w.tries = 0;
                    }
                    for mut t in all {
                        t.due = w.played.contains(&t.game);
                        if t.due {
                            w.next.get_or_insert_with(Instant::now);
                        }
                        self.keep_tell(pc.id, &t);
                        w.tells.insert(t.game.clone(), t);
                    }
                }
                Err(not) => {
                    w.refused = Refused::of(&not);
                    w.left = true;
                }
            }
        }
        if w.telling.is_some() || w.look.is_some() || !w.queue.is_empty() {
            return;
        }
        if w.left {
            let wait = AGAIN[w.tries.min(AGAIN.len() - 1)];
            // (The very first word: the way to ask may open a moment after the other.)
            let wait = if w.agreed || w.tries > 5 { wait } else { CLOSED };
            (w.next, w.tries, w.left) = (Some(Instant::now() + wait), w.tries + 1, false);
        }
        let first = !w.agreed && w.next.is_none_or(|t| t <= Instant::now());
        if !w.batch.is_empty() || first {
            let Some(asker) = self.asker(pc.id) else { return };
            let rest = w.batch.split_off(w.batch.len().min(TELL_MOST));
            let batch = std::mem::replace(&mut w.batch, rest);
            let games = batch.iter().map(|(_, id, digest)| (*id, digest.clone())).collect();
            w.telling = Some((batch.into_iter().map(|b| b.0).collect(), asker.news(games)));
        }
    }

    /// The PC `pc` has other saves of `games` now.
    pub(super) fn heard_news(&mut self, pc: &PairedPc, games: Vec<(GameId, String)>) -> Result<(), No> {
        match pc.saves {
            SavesWith::Off => return Err(No::Off),
            SavesWith::Ask => return Err(No::ByHand),
            SavesWith::Themselves => {}
        }
        let before = self.db.news(pc.id).unwrap_or_default();
        let mut room = HEAR_MOST.saturating_sub(before.len());
        let mut new = vec![];
        for (theirs, digest) in games.into_iter().take(HEAR_MOST).filter(|(id, d)| *id > 0 && is_digest(d)) {
            match before.iter().find(|n| n.theirs == theirs) {
                Some(n) if n.digest == digest => continue,
                Some(_) => {}
                None if room == 0 => continue,
                None => room -= 1,
            }
            new.push(News { theirs, digest, at: now_unix(), asked: 0 });
        }
        // (Once for all of them: the window waits for it.)
        self.db.keep_all_news(pc.id, &new).map_err(|e| {
            log::warn!("sharing: what another PC said couldn't be kept: {e:#}");
            No::Failed
        })?;
        let w = self.with(pc.id);
        for theirs in new.into_iter().map(|n| n.theirs) {
            w.tried.remove(&theirs);
            w.said.remove(&theirs);
            // Perhaps it is new there.
            if w.pairs.as_ref().is_some_and(|p| !p.values().any(|t| *t == theirs)) {
                w.pairs = None;
            }
        }
        let w = self.with(pc.id);
        w.unsorted = true;
        // It was switched on there meanwhile: tell it what it didn't want to hear before.
        if w.refused.take().is_some() {
            (w.next, w.tries) = (Some(Instant::now()), 0);
        }
        Ok(())
    }

    /// Which games the news is of, and what became of it.
    fn sort_news(&mut self, pc: &PairedPc, w: &mut With) {
        if !std::mem::take(&mut w.unsorted) {
            return;
        }
        let shared = self.db.shared_games(pc.id).unwrap_or_default();
        w.news.clear();
        let mut over = vec![];
        for news in self.db.news(pc.id).unwrap_or_default() {
            let its = shared.iter().find(|s| s.theirs == Some(news.theirs));
            let known = its.and_then(|s| Some((self.game_of(&s.game, &s.name)?.id, s.note.as_ref())));
            let paired = || w.pairs.as_ref()?.iter().find(|p| *p.1 == news.theirs).map(|p| *p.0);
            let here = known.map(|k| k.0).or_else(paired);
            let had = known.and_then(|k| k.1).is_some_and(|n| n.theirs.digest == news.digest);
            match here {
                Some(here) if !had => w.news.push(Arrived { here, news }),
                // (Which one it is there may still be on its way.)
                None if w.pairs.is_none() => {
                    if w.listing.is_none() {
                        w.list_at.get_or_insert_with(Instant::now);
                    }
                }
                _ => over.push(news.theirs),
            }
        }
        if !over.is_empty()
            && let Err(e) = self.db.drop_news(pc.id, &over)
        {
            log::warn!("sharing: {e:#}");
        }
        w.stuck.retain(|id, _| w.news.iter().any(|a| a.here == *id));
        for a in w.news.iter().filter(|a| !pc.takes && now_unix() - a.news.at < FRESH && a.news.asked == 0) {
            // (Once: from then on it is on the game's page.)
            if w.said.insert(a.news.theirs) {
                self.notify_long(format!(
                    "{} has new saves of {}. Get them on its page.",
                    pc.name,
                    self.name_of(a.here)
                ));
            }
        }
    }

    pub(super) fn drop_news(&self, pc: i64, theirs: GameId) {
        if let Err(e) = self.db.drop_news(pc, &[theirs]) {
            log::warn!("sharing: {e:#}");
        }
    }

    /// Get what is new there, when the player said "Always".
    fn go_by_news(&mut self, pc: &PairedPc, w: &mut With) {
        if !pc.takes || !w.connected || w.news.is_empty() || !self.launcher.active_games().is_empty() {
            return;
        }
        let (now, today) = (Instant::now(), now_unix());
        for a in &w.news {
            let (tries, at) = w.tried.get(&a.news.theirs).copied().unwrap_or((0, now));
            let put_off = (0..LATER).contains(&(today - a.news.asked));
            let here = self.library.get(a.here).is_some_and(|g| g.installed);
            if at > now || put_off || !here || self.sharing.exchanges.has(pc.id, a.here) {
                continue;
            }
            // (As above, but in a Lodestar of its own: that is no try.)
            if crate::saves::turn::a_game_plays(&self.paths.data_dir.join("save-backups")) {
                w.tried.insert(a.news.theirs, (tries, now + TRIES[0]));
                continue;
            }
            let wait = TRIES.get(tries).copied().unwrap_or(Duration::from_secs(APART as u64));
            w.tried.insert(a.news.theirs, (tries + 1, now + wait));
            self.sharing.exchanges.add(Todo::Get(Pair {
                pc: pc.id,
                here: a.here,
                there: a.news.theirs,
                one: false,
                by: By::News,
                again: 0,
            }));
        }
    }

    /// Getting the saves of a game came to this, by a click (`click`) or without one.
    pub(super) fn saves_went(&mut self, pc: i64, game: GameId, went: &Went, click: bool) {
        let news = self.sharing.by_itself.with.get(&pc);
        let theirs = news.and_then(|w| w.news.iter().find(|a| a.here == game)).map(|a| a.news.theirs);
        let (name, from) = (self.name_of(game), self.pc_named(pc));
        if matches!(went, Went::Got | Went::InStep | Went::NothingNewer) {
            self.drop_dealt_with(pc, theirs);
        }
        match went {
            Went::Got => {
                self.saves_to_tell(game, Some(pc));
                if !click {
                    self.notify(format!("{name}: got the saves from {from}."));
                }
            }
            Went::Asked if !click => {
                self.notify_long(format!("{name}: whose saves to use? Your answer is needed on its page."));
            }
            _ => {}
        }
        if let Some(w) = self.sharing.by_itself.with.get_mut(&pc) {
            w.unsorted = true;
            match went {
                Went::Not(why) if !click => drop(w.stuck.insert(game, why.clone())),
                Went::Got => {
                    w.stuck.remove(&game);
                    theirs.map(|t| w.tried.remove(&t));
                }
                _ => drop(w.stuck.remove(&game)),
            }
        }
    }

    /// The saves of the PC `pc`'s game `theirs` are asked for now.
    pub(super) fn asked_for(&mut self, pc: i64, theirs: GameId) {
        let Some(w) = self.sharing.by_itself.with.get_mut(&pc) else { return };
        let told = self.db.news(pc).unwrap_or_default().into_iter().filter(|n| n.theirs == theirs);
        w.dealt_with.insert(theirs, told.map(|n| n.digest).collect());
    }

    /// … and these came.
    pub(super) fn came_from(&mut self, pc: i64, theirs: GameId, digest: &str) {
        if let Some(w) = self.sharing.by_itself.with.get_mut(&pc) {
            w.dealt_with.entry(theirs).or_default().insert(digest.to_string());
        }
    }

    /// What it told of that game is over, unless it told of others since.
    fn drop_dealt_with(&mut self, pc: i64, theirs: Option<GameId>) {
        let (Some(w), Some(theirs)) = (self.sharing.by_itself.with.get(&pc), theirs) else { return };
        let done = w.dealt_with.get(&theirs);
        let news = self.db.news(pc).unwrap_or_default();
        if news.iter().any(|n| n.theirs == theirs && done.is_some_and(|d| d.contains(&n.digest))) {
            self.drop_news(pc, theirs);
        }
    }

    /// The PC `pc` has the saves of its game `theirs` from here now: what it said of them before is over.
    pub(super) fn in_step_by_that_pc(&mut self, pc: i64, theirs: GameId) {
        if let Some(w) = self.sharing.by_itself.with.get_mut(&pc) {
            w.unsorted = true;
            self.drop_news(pc, theirs);
        }
    }

    /// The player doesn't want to decide about the saves of `game` now, or to wait for them.
    pub(super) fn put_off_news(&mut self, pc: i64, game: GameId) {
        let Some(w) = self.sharing.by_itself.with.get_mut(&pc) else { return };
        for a in w.news.iter_mut().filter(|a| a.here == game) {
            a.news.asked = now_unix();
            if let Err(e) = self.db.keep_news(pc, &a.news) {
                log::warn!("sharing: {e:#}");
            }
        }
    }

    /// The PC `pc` is known to have newer saves of `game`: from what it told, a question that is open about them, or the
    /// last look.
    pub(super) fn newer_there(&self, pc: &PairedPc, game: GameId) -> Option<Newer> {
        let said = |both: bool, why| {
            let label = if both { "Played on both PCs".into() } else { format!("Newer saves on {}", pc.name) };
            Some(Newer { label, both, why })
        };
        if pc.saves == SavesWith::Off {
            return None;
        }
        let asks = |o: &&super::saves::Open| (o.pc(), o.game()) == (pc.id, game) && o.both_went_on();
        if self.sharing.exchanges.open.iter().any(|o| asks(&o)) {
            return said(true, None);
        }
        // (A look read both. What that PC told says nothing of the saves here.)
        if self.seen_there(pc.id, game) == Some(Known::Both) {
            return said(true, None);
        }
        let w = self.sharing.by_itself.with.get(&pc.id).filter(|_| pc.saves == SavesWith::Themselves);
        let Some(w) = w.filter(|w| w.news.iter().any(|a| a.here == game)) else {
            return self.seen_there(pc.id, game).and_then(|k| said(k == Known::Both, None));
        };
        // (This PC told of new ones too, since both had the same.)
        let own = self.save_ref(game)?;
        let note = self.db.shared_game(pc.id, &own).ok().and_then(|s| s.note);
        // (A look read the saves here too. Only started since, they aren't new: that is found out after the game closed.)
        let both = match self.seen_there(pc.id, game) {
            Some(_) => Self::told_since(w, &own, note.as_ref()),
            None => !Self::has_heard(w, &own, note.as_ref()),
        };
        said(both, w.stuck.get(&game).cloned())
    }

    /// What is known without a look, for the button that opens one.
    pub(crate) fn known_there(&self, pc: &PairedPc, game: GameId) -> Option<Known> {
        self.newer_there(pc, game).map(|n| if n.both { Known::Both } else { Known::Newer })
    }

    /// How the saves of `game` stand with the PC `pc`, for the game's page; true: that PC has others.
    pub(crate) fn by_itself_line(&self, pc: &PairedPc, game: GameId) -> Option<(String, bool)> {
        if let Some(n) = self.newer_there(pc, game) {
            return Some((n.why.map_or(n.label.clone(), |why| format!("{}. {why}", n.label)), true));
        }
        let w = self.sharing.by_itself.with.get(&pc.id).filter(|_| pc.saves == SavesWith::Themselves)?;
        let own = self.game_info(self.library.get(game)?).game;
        let note = self.db.shared_game(pc.id, &own).ok().and_then(|s| s.note);
        if !Self::has_heard(w, &own, note.as_ref()) {
            return Some((format!("{} doesn't have this PC's newest saves yet.", pc.name), false));
        }
        let note = note.filter(|n| !n.apart)?;
        let when = crate::model::format_last_played(Some(note.at)).to_lowercase();
        Some((format!("In step with {} ({when}).", pc.name), false))
    }

    /// The other PC has these saves: nothing was told it since both had the same.
    fn has_heard(w: &With, own: &GameRef, note: Option<&Note>) -> bool {
        let told = w.tells.get(&own.key()).filter(|t| t.name == own.name);
        !told.is_some_and(|t| t.due) && !Self::told_since(w, own, note)
    }

    /// It was told of new ones here since both had the same.
    fn told_since(w: &With, own: &GameRef, note: Option<&Note>) -> bool {
        let told = w.tells.get(&own.key()).filter(|t| t.name == own.name);
        told.is_some_and(|t| t.told > note.map_or(0, |n| n.at))
    }

    pub(super) fn told_all(&self, pc: &PairedPc, game: GameId, note: &Note) -> bool {
        let w = self.sharing.by_itself.with.get(&pc.id);
        w.zip(self.save_ref(game)).is_some_and(|(w, own)| Self::has_heard(w, &own, Some(note)))
    }

    /// The new saves on the PC `pc` that wait for the player's word: the games' numbers there, and in words.
    pub(crate) fn new_saves_of(&self, pc: &PairedPc) -> Option<(Vec<GameId>, String)> {
        let w = self.sharing.by_itself.with.get(&pc.id).filter(|_| pc.saves == SavesWith::Themselves && !pc.takes)?;
        let today = now_unix();
        let waits =
            |a: &&Arrived| !(0..LATER).contains(&(today - a.news.asked)) && !self.sharing.exchanges.has(pc.id, a.here);
        let (names, theirs): (Vec<String>, Vec<GameId>) =
            w.news.iter().filter(waits).map(|a| (self.name_of(a.here), a.news.theirs)).unzip();
        (!names.is_empty()).then(|| (theirs, format!("{} has new saves of {}", pc.name, some_names(&names))))
    }

    /// The player's word about them: get them, and always.
    pub(crate) fn answer_new_saves(&mut self, pc: &PairedPc, get: bool, always: bool) {
        let Some((theirs, _)) = self.new_saves_of(pc) else { return };
        if always {
            self.take_from(pc.id, true);
        }
        if get {
            return self.get_saves(pc.id, Which::Offered(theirs));
        }
        let news = self.sharing.by_itself.with.get(&pc.id).map(|w| w.news.clone()).unwrap_or_default();
        for a in news.iter().filter(|a| theirs.contains(&a.news.theirs)) {
            self.put_off_news(pc.id, a.here);
        }
    }

    /// Saves only come and go while Lodestar runs: what keeps it running. None: it does already, or none go by
    /// themselves.
    pub(crate) fn could_keep_running(&self) -> Option<&'static str> {
        if self.pcs_by_itself().is_empty() || self.keeps_running() {
            return None;
        }
        Some(if self.config.tray_icon && !self.tray_shown() { NO_TRAY } else { KEEP_NOTE })
    }

    fn keeps_running(&self) -> bool {
        self.config.tray_icon
            && self.config.when_closing == Some(WhenClosing::TrayAlways)
            && self.autostart() == autostart::State::On(OpenIn::Tray)
    }

    /// The player's click on "Keep it running".
    pub(crate) fn keep_running(&mut self) {
        self.config.tray_icon = true;
        self.config.when_closing = Some(WhenClosing::TrayAlways);
        self.save_config();
        self.apply_tray_setting();
        self.set_autostart(Some(OpenIn::Tray), false);
        if self.keeps_running() {
            self.notify_long("Lodestar stays in the tray from now on. You can change that in Settings, General.");
        }
    }

    /// Why nothing goes to the PC `pc` by itself although it is switched on here.
    pub(crate) fn by_itself_trouble(&self, pc: &PairedPc) -> Option<String> {
        let name = &pc.name;
        Some(match self.sharing.by_itself.with.get(&pc.id)?.refused? {
            Refused::Older => format!("Update Lodestar on {name}, then saves can go there by themselves."),
            Refused::ByHand => format!("Choose \"{BY_ITSELF}\" for saves on {name} too."),
            Refused::Off => format!("{name} doesn't share saves now. Look there in Settings, Share between PCs."),
        })
    }
}

/// What this PC knows of a game's saves on another one, without a look at them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    Newer,
    /// Played on both since they had the same.
    Both,
}

/// Look at the saves of all games, both modes.
pub const SYNC_ALL: &str = "Sync all games…";
/// The choice whether saves go to and from a PC, the same in both modes.
pub const SHARE_SAVES: &str = "Share saves";
pub const BY_ITSELF: &str = "By themselves";
pub const CHOICES: [(SavesWith, &str); 3] =
    [(SavesWith::Off, "Off"), (SavesWith::Ask, "When I ask"), (SavesWith::Themselves, BY_ITSELF)];

pub const KEEP: &str = "Keep Lodestar running";
// (One line each: the page cuts what is longer.)
const KEEP_NOTE: &str = "It starts in the tray when you log in, and closing its window keeps it there.";
const NO_TRAY: &str = "There is no system tray now. Without one its window opens when you log in.";

/// Asked under that choice, while save backups are off: "Turn on backups" or "No thanks".
pub const BACKUPS_TOO: &str = "Back up your saves on this PC too?";
/// … whatever the answer.
pub const EITHER_WAY: &str = "A sync keeps a copy of what it replaces either way.";

/// What the one in use does.
pub fn saves_note(pc: &PairedPc) -> String {
    match pc.saves {
        SavesWith::Off => format!("Go on in a game where you left off on {}.", pc.name),
        // (Short: a button and the choice are beside it.)
        SavesWith::Ask => "Both ways, only when you ask for it.".into(),
        SavesWith::Themselves => "Both ways, after you play, while both are open.".into(),
    }
}

/// The switch for "Always".
pub fn takes_label(pc: &str) -> String {
    format!("Get {pc}'s newer saves without asking")
}

/// What it does for `pc`, as it is now.
pub fn takes_note(pc: &PairedPc) -> String {
    if !pc.takes {
        format!("Lodestar tells you when {} has new saves. You get them with a click.", pc.name)
    } else if pc.saves == SavesWith::Themselves {
        format!("Newer saves from {} are got without asking, once no game runs here.", pc.name)
    } else {
        format!("Saves that {} sends are got without asking.", pc.name)
    }
}

#[cfg(test)]
pub(crate) mod tests;
