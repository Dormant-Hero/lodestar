//! The open connections of the service: counted, so a stranger can't take up everything, and
//! known by key, so a removed PC's can be ended at once.
//!
//! On a connection between paired PCs one side asks and the other answers, never both. Either PC
//! may be the only one that can call (a firewall), so the caller says which way round it is, and
//! opens one of each when both are missing ([`Way`]).

use super::super::copy::give::Kept;
use super::super::copy::list::Entry;
use super::super::games::{Shown, Told};
use super::super::identity::PublicKey;
use super::super::in_step::Part;
use super::super::link::{self, HangUp, Link};
use super::super::pair::clean_name;
use super::super::wire;
use super::saves::{Answering, LIST};
use super::{Event, Inner};
use crate::model::GameId;
use crate::saves::received::No;
use crate::saves::received::note::State;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The version of what is said between paired PCs.
const VERSION: u32 = 1;
/// The most connections, in all and with one address.
const MOST: usize = 24;
const MOST_EACH: usize = 8;
/// Of those, kept for calls this PC makes.
const KEPT: usize = 8;
/// How long a call may take until both have said hello.
pub(super) const HELLO: Duration = Duration::from_secs(5);
/// A quiet connection is tried this often; the answering side hangs up after three times that (so
/// a pulled cable shows within half a minute).
const PING: Duration = Duration::from_secs(10);
/// How often the asking side looks whether the other PC hung up.
const LOOK: Duration = Duration::from_secs(2);

/// Which way round a connection is, seen from its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Way {
    /// The caller asks.
    Ask,
    /// The caller answers what the called PC asks.
    Answer,
}

#[derive(Serialize, Deserialize)]
struct Hello {
    version: u32,
    name: String,
    /// Where it answers calls itself (0: nowhere).
    port: u16,
    way: Way,
    /// The called PC has such a connection already; this one ends.
    #[serde(default)]
    enough: bool,
}

/// What a paired PC may ask for.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Request {
    /// Are you there?
    Ping,
    /// What games are there, from the one at this place on?
    Games { from: usize },
    /// `game`'s saves, unless they are `known`.
    Saves {
        game: GameId,
        #[serde(default)]
        known: Option<String>,
    },
    /// Are its saves still these, with nobody changing them? They are put in their place now.
    Still { game: GameId, digest: String },
    /// They are.
    Settled { game: GameId, theirs: GameId, digest: String, state: State },
    /// Would you like to have the saves of these?
    Offer { games: Vec<GameId> },
    /// The saves of these are other ones now: the game's number, and which they are (`State::digest`). None: only
    /// whether that is wanted.
    News { games: Vec<(GameId, String)> },
    /// Are `game`'s saves other ones than the `known`?
    Newer {
        game: GameId,
        #[serde(default)]
        known: Option<String>,
    },
    /// What games are installed there, from the one at this place on? They may be copied.
    /// `known`: the list that PC has of an earlier time ([`Answer::Installed::tag`]).
    Installed {
        from: usize,
        #[serde(default)]
        known: Option<String>,
    },
    /// What files does `game` have? `now`: to copy them right away, which waits while a game runs there. Else the
    /// player only looks.
    Files {
        game: GameId,
        #[serde(default)]
        now: bool,
    },
    /// … the rest of that list, from the file at this place on.
    More { list: String, from: usize },
    /// What of the library is to be the same on both PCs, from the entry at this place on?
    /// `known`: the list that PC has of an earlier time ([`Answer::Step::tag`]).
    Step {
        from: usize,
        #[serde(default)]
        known: Option<String>,
    },
    /// `size` bytes of a file of that list, from `from` on.
    Piece { list: String, file: usize, from: u64, size: usize },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Answer {
    Pong,
    /// This Lodestar doesn't know the question (it is an older one).
    Unknown,
    /// Still at it.
    Wait,
    Yes,
    No(No),
    Games {
        games: Vec<Told>,
        more: bool,
    },
    /// The zip comes next, `size` bytes. `held`: what isn't in it (`saves::worker::pcs::Made`).
    Saves {
        size: u64,
        sha: String,
        state: State,
        held: Vec<(usize, String)>,
    },
    /// Those that are known.
    Same,
    /// Others: these.
    Now(State),
    Installed {
        games: Vec<Shown>,
        more: bool,
        /// Which list it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// … the known one: no games are told.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        same: bool,
        /// Not all games were looked at yet ([`Shown::ready`]): more of the list comes soon.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        looking: bool,
    },
    /// `list`: a name for exactly this list, on this connection. `left`: the names of files that aren't told of, as
    /// they never leave a PC.
    Files {
        list: String,
        entries: Vec<Entry>,
        main: String,
        left: Vec<String>,
        /// … of a PC game, and why.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kept: Vec<Kept>,
        /// Files of the list that may be saves.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        maybe_saves: Vec<String>,
        /// So many names of these three didn't fit.
        #[serde(default)]
        unnamed: usize,
        /// The processor a PC game's program is made for, and whether it is started with options there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made_for: Option<String>,
        #[serde(default)]
        options: bool,
        more: bool,
    },
    Step {
        parts: Vec<Part>,
        more: bool,
        /// Which list it is, with its first message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        /// … the known one: nothing is told.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        same: bool,
    },
    /// The bytes come next, as many as were asked for.
    Piece,
    /// The file isn't the one of the list any more.
    Changed,
}

/// What an open connection is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Not known yet.
    New,
    Asking,
    Answering,
    Pairing,
}

struct Open {
    id: u64,
    ip: IpAddr,
    kind: Kind,
    key: Option<PublicKey>,
    end: Option<HangUp>,
}

/// Something to do on a connection this PC asks on.
pub(super) type Job = Box<dyn FnOnce(&mut Link) -> Result<(), wire::Error> + Send>;

#[derive(Default)]
pub(super) struct Links {
    next: u64,
    /// Counts up whenever all connections are closed: one that was being made then is too late.
    round: u64,
    open: Vec<Open>,
    askers: BTreeMap<PublicKey, (u64, Sender<Job>)>,
}

impl Links {
    pub fn has(&self, key: &PublicKey, kind: Kind) -> bool {
        self.open.iter().any(|o| o.key.as_ref() == Some(key) && o.kind == kind)
    }

    pub fn connected(&self, key: &PublicKey) -> bool {
        self.has(key, Kind::Asking) || self.has(key, Kind::Answering)
    }

    fn end(&mut self, which: impl Fn(&Open) -> bool) {
        for o in self.open.iter().filter(|o| which(o)) {
            if let Some(end) = &o.end {
                end.now();
            }
        }
    }

    pub fn round(&self) -> u64 {
        self.round
    }

    pub fn end_all(&mut self) {
        self.round += 1;
        self.askers.clear();
        self.end(|_| true);
    }

    pub fn end_of(&mut self, key: &PublicKey) {
        self.askers.remove(key);
        self.end(|o| o.key.as_ref() == Some(key));
    }

    pub fn end_pairing(&mut self) {
        self.end(|o| o.kind == Kind::Pairing);
    }

    /// Give `key`'s PC something to do. False: this PC can't ask it now.
    pub fn ask(&self, key: &PublicKey, job: Job) -> bool {
        self.askers.get(key).is_some_and(|(_, jobs)| jobs.send(job).is_ok())
    }
}

/// One connection's place among the open ones, given back when dropped.
pub(super) struct Slot {
    inner: Arc<Inner>,
    id: u64,
    round: u64,
}

impl Slot {
    /// For someone who called. None: there are too many, or sharing ends.
    pub fn take(inner: &Arc<Inner>, ip: IpAddr) -> Option<Slot> {
        let l = inner.links.lock();
        let full = l.open.len() >= MOST - KEPT || l.open.iter().filter(|o| o.ip == ip).count() >= MOST_EACH;
        let round = l.round;
        drop(l);
        if full { None } else { Slot::to_call(inner, ip, round) }
    }

    /// To call someone, which was decided in `round` ([`Inner::round`]). None: all connections
    /// were closed since.
    pub fn to_call(inner: &Arc<Inner>, ip: IpAddr, round: u64) -> Option<Slot> {
        let mut l = inner.links.lock();
        if l.open.len() >= MOST || l.round != round || inner.is_stopped() {
            return None;
        }
        l.next += 1;
        let id = l.next;
        l.open.push(Open { id, ip, kind: Kind::New, key: None, end: None });
        Some(Slot { inner: inner.clone(), id, round })
    }

    /// From now on the connection can be ended from outside. False: it should be, now.
    pub fn end_with(&self, end: std::io::Result<HangUp>) -> bool {
        let Ok(end) = end else { return false };
        self.change(|o| o.end = Some(end))
    }

    /// It is known whose it is and what for. False: it isn't wanted any more (all were closed, or
    /// that PC was removed, since).
    pub fn is(&self, key: PublicKey, kind: Kind) -> bool {
        // Written down first, then looked whether the PC is still paired: a removal in between
        // finds it here.
        self.change(|o| (o.key, o.kind) = (Some(key), kind))
            && (kind == Kind::Pairing || self.inner.paired.read().contains(&key))
    }

    fn change(&self, with: impl FnOnce(&mut Open)) -> bool {
        let mut l = self.inner.links.lock();
        let current = l.round == self.round && !self.inner.is_stopped();
        if let Some(o) = l.open.iter_mut().find(|o| o.id == self.id) {
            with(o);
        }
        current
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut l = self.inner.links.lock();
        let gone = l.open.iter().position(|o| o.id == self.id).map(|n| l.open.swap_remove(n));
        l.askers.retain(|_, (id, _)| *id != self.id);
        if let Some((key, kind)) = gone.and_then(|o| Some((o.key?, o.kind)))
            && kind != Kind::Pairing
        {
            // The answering side hears at once when the other PC is gone, the asking one only when
            // it asks: so it does (once what is being asked is done). It isn't just ended, as it may
            // be a new connection, made since the other PC came back.
            if kind == Kind::Answering {
                l.ask(&key, Box::new(ping));
            }
            drop(l);
            self.inner.lost(&key);
        } else {
            drop(l);
        }
        self.inner.connections_changed();
    }
}

/// Why a call to a paired PC came to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Nothing answered.
    NoAnswer,
    /// Something answered that isn't this PC.
    Another,
    /// It doesn't know this PC (any more).
    NotKnown,
    /// It has this PC's own key.
    Own,
    /// Its Lodestar speaks a newer version (true) or an older one.
    Version(bool),
}

impl From<link::Error> for Trouble {
    fn from(e: link::Error) -> Self {
        match e {
            link::Error::Unknown => Trouble::Another,
            link::Error::Refused => Trouble::NotKnown,
            link::Error::Own => Trouble::Own,
            link::Error::Io(_) | link::Error::Handshake(_) | link::Error::Closed => Trouble::NoAnswer,
        }
    }
}

/// What reading failed with: a refusal by the other side comes only with the first message.
fn trouble(e: wire::Error) -> Trouble {
    match e {
        wire::Error::Io(e) => link::Error::from(e).into(),
        wire::Error::TooLong(_) | wire::Error::Unknown => Trouble::NoAnswer,
    }
}

/// Call the paired PC `key` at `at`, for `way`. Ok: the connection runs, in a thread of its own.
pub(super) fn call(inner: &Arc<Inner>, round: u64, key: PublicKey, at: SocketAddr, way: Way) -> Result<(), Trouble> {
    let slot = Slot::to_call(inner, at.ip(), round).ok_or(Trouble::NoAnswer)?;
    let mut link = Link::call(at, &inner.me, key, HELLO)?;
    let kind = if way == Way::Ask { Kind::Asking } else { Kind::Answering };
    if !slot.end_with(link.hang_up()) {
        return Err(Trouble::NoAnswer);
    }
    wire::send(&mut link, &inner.hello(way, false)).map_err(trouble)?;
    let hello: Hello = wire::receive(&mut link, wire::SMALL).map_err(trouble)?;
    if hello.version != VERSION {
        return Err(Trouble::Version(hello.version > VERSION));
    }
    inner.seen(key, &hello.name, Some(at));
    if hello.enough {
        return Ok(());
    }
    if !slot.is(key, kind) {
        return Err(Trouble::NoAnswer);
    }
    inner.connections_changed();
    run(slot, link, key, kind);
    Ok(())
}

/// A paired PC called: say hello and do what it called for, until the connection ends.
pub(super) fn called(inner: &Arc<Inner>, slot: Slot, mut link: Link, from: IpAddr) -> Result<(), wire::Error> {
    let key = link.peer();
    link.within(HELLO);
    let hello: Hello = wire::receive(&mut link, wire::SMALL)?;
    let kind = if hello.way == Way::Ask { Kind::Answering } else { Kind::Asking };
    let enough = kind == Kind::Asking && inner.links.lock().has(&key, kind);
    wire::send(&mut link, &inner.hello(hello.way, enough))?;
    if hello.version != VERSION {
        inner.trouble(key, Trouble::Version(hello.version > VERSION));
        return Ok(());
    }
    inner.seen(key, &hello.name, (hello.port > 0).then(|| SocketAddr::new(from, hello.port)));
    if enough || !slot.is(key, kind) {
        link.close();
        return Ok(());
    }
    inner.connections_changed();
    run(slot, link, key, kind);
    Ok(())
}

fn run(slot: Slot, link: Link, key: PublicKey, kind: Kind) {
    let inner = slot.inner.clone();
    let jobs = (kind == Kind::Asking).then(|| {
        let (to, jobs) = unbounded();
        inner.links.lock().askers.insert(key, (slot.id, to));
        jobs
    });
    let name = if jobs.is_some() { "sharing-ask" } else { "sharing-answer" };
    let done = std::thread::Builder::new().name(name.into()).spawn(move || {
        let end = match jobs {
            Some(jobs) => ask(link, &jobs),
            None => answer(
                link,
                Answering {
                    inner: &slot.inner,
                    from: key,
                    told: vec![],
                    shown: Default::default(),
                    said: None,
                    lists: vec![],
                },
            ),
        };
        if let Err(e) = end {
            log::debug!("sharing: a connection ended: {e}");
        }
        drop(slot);
    });
    if let Err(e) = done {
        log::warn!("sharing: no thread for a connection: {e}");
    }
}

/// Do what this PC wants to ask, and see now and then that the other one is still there.
fn ask(mut link: Link, jobs: &Receiver<Job>) -> Result<(), wire::Error> {
    let mut said = Instant::now();
    loop {
        match jobs.recv_timeout(LOOK) {
            Ok(job) => {
                job(&mut link)?;
                said = Instant::now();
            }
            Err(RecvTimeoutError::Timeout) if link.ended() => return Ok(()),
            Err(RecvTimeoutError::Timeout) if said.elapsed() < PING => {}
            Err(RecvTimeoutError::Timeout) => {
                said = Instant::now();
                ping(&mut link)?;
            }
            Err(RecvTimeoutError::Disconnected) => {
                link.close();
                return Ok(());
            }
        }
    }
}

/// Whether the other PC is still there.
fn ping(link: &mut Link) -> Result<(), wire::Error> {
    link.within(HELLO);
    wire::send(link, &Request::Ping)?;
    wire::receive::<Answer>(link, wire::SMALL).map(drop)
}

/// Answer what the other PC asks.
fn answer(mut link: Link, mut with: Answering) -> Result<(), wire::Error> {
    loop {
        link.within(3 * PING);
        let asked: serde_json::Value = wire::receive(&mut link, LIST)?;
        link.within(HELLO);
        match serde_json::from_value(asked) {
            Ok(asked) => with.answer(&mut link, asked)?,
            Err(_) => wire::send(&mut link, &Answer::Unknown)?,
        }
    }
}

impl Inner {
    fn hello(&self, way: Way, enough: bool) -> Hello {
        Hello { version: VERSION, name: self.name.lock().clone(), port: self.port(), way, enough }
    }

    fn seen(&self, key: PublicKey, name: &str, at: Option<SocketAddr>) {
        let name = clean_name(name).unwrap_or_else(|| "PC".into());
        if at.is_some() {
            self.calls.lock().entry(key).or_default().at = at;
        }
        self.tell(Event::Seen { key, name, at });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, home, id, start, until};
    use super::*;

    /// The end of one connection says nothing about the other: that one may be newer.
    #[test]
    fn a_connection_that_ends_leaves_the_one_to_ask_on() {
        let (a, b) = (id(), id());
        let desk = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
        let lap = start(&b, "Laptop", vec![(a.public(), Some(at(&desk)))], vec![home()]);
        let (links, key) = (&lap.inner.links, a.public());
        assert!(until(|| links.lock().has(&key, Kind::Answering) && links.lock().askers.contains_key(&key)));
        let asker = || links.lock().askers.get(&key).map(|(id, _)| *id);
        let before = asker();
        let old = links.lock().open.iter().find(|o| o.kind == Kind::Answering).unwrap().id;
        links.lock().end(|o| o.id == old);
        assert!(until(|| !links.lock().open.iter().any(|o| o.id == old)));
        assert_eq!(asker(), before);
        let (said, heard) = unbounded();
        links.lock().ask(&key, Box::new(move |link| ping(link).inspect(|()| said.send(()).unwrap())));
        assert!(heard.recv_timeout(Duration::from_secs(8)).is_ok(), "the other PC still answers");
        assert_eq!(asker(), before);
    }
}
