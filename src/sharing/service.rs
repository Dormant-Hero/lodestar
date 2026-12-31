//! What runs while sharing is on. One thread looks after everything: which network this PC is on,
//! listening there and nowhere else, finding the other PCs, calling the paired ones that aren't
//! connected, and the pairing window. Every connection has a thread of its own (`links`).
//!
//! Dropping the [`Service`] ends it all. While it isn't there nothing listens and nothing is sent.
//!
//! The app hears of what it has to keep by [`Event`]s, and shows [`Status`].

mod games;
mod links;
mod pairing;
mod saves;
#[allow(dead_code)] // (Until the app uses it.)
mod steps;

pub use super::identity::PublicKey;
pub use games::{List, Listed, Piece};
pub use links::Trouble;
#[cfg(test)]
pub use pairing::Other;
pub use pairing::{Pairing, Step, typed_address};
pub use saves::{Asked, Asker, Got, Installed, Not, Progress, Question};
#[allow(unused_imports)] // (Until the app uses it.)
pub use steps::Said;

use super::find::Finder;
use super::home::{Network, NoNetwork};
use super::identity::Identity;
use super::link::{Link, Paired, Purpose};
use super::pair::{Side, TypedCodes};
use crate::db::sharing::SharedNetwork;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use links::{HELLO, Links, Slot, Way};
use pairing::Window;
use parking_lot::Mutex;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Where Lodestar answers: a number, so that a firewall can have a rule for it. Not taken in
/// IANA's list, and below those Linux uses for calls.
pub const PORT: u16 = 28757;
/// When another program has it, the next ones are tried.
const PORTS: u16 = 5;
/// How often the network is looked at, and how often while a PC is being paired.
const TICK: Duration = Duration::from_secs(3);
const TICK_PAIRING: Duration = Duration::from_millis(500);
/// How long a router may be silent before the network counts as gone.
const SILENT_ROUTER: Duration = Duration::from_secs(20);
/// Between two calls to a PC that doesn't answer: at first, and at most.
const CALL_AGAIN: Duration = Duration::from_secs(5);
/// … and after a connection was lost.
const LOST: Duration = Duration::from_secs(1);
const CALL_AGAIN_MOST: Duration = Duration::from_secs(60);
/// Between two starts of looking for the others, when that ended or failed.
const FIND_AGAIN: Duration = Duration::from_secs(20);
/// The clock on the wall went on this much longer than the PC ran: it slept.
const SLEPT: Duration = Duration::from_secs(5);

/// What the service starts with.
pub struct Start {
    pub me: Identity,
    /// What the other PCs call this one.
    pub name: String,
    /// Where to answer (0: anywhere, in tests).
    pub port: u16,
    /// The paired PCs, with the address each answered at last.
    pub paired: Vec<(PublicKey, Option<SocketAddr>)>,
    pub networks: Vec<SharedNetwork>,
    /// Which network this PC is on (`home::now`).
    pub network: Box<dyn FnMut() -> Result<Network, NoNetwork> + Send>,
    /// Something changed: the app looks ([`Service::status`], [`Service::events`]).
    pub wake: Box<dyn Fn() + Send + Sync>,
}

/// Something the app keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A new paired PC.
    Paired { key: PublicKey, name: String, at: Option<SocketAddr> },
    /// A paired PC is connected.
    Seen { key: PublicKey, name: String, at: Option<SocketAddr> },
}

/// Where sharing runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Looking at the network.
    #[default]
    Starting,
    /// On this network, answering at this address.
    On(Network, SocketAddr),
    /// On a network the player doesn't share on: paused.
    Elsewhere(Network),
    /// On none that is fit for it.
    Nowhere(NoNetwork),
    /// It can't listen on this network, with the reason.
    Failed(Network, String),
}

/// A paired PC, as the page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pc {
    pub connected: bool,
    /// Why not, as of the last call.
    pub trouble: Option<Trouble>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub place: Place,
    pub pcs: BTreeMap<PublicKey, Pc>,
    pub pairing: Option<Pairing>,
    /// Lodestars on the network that aren't connected: one may be a paired PC behind a firewall.
    pub others_seen: usize,
    /// Another PC on this network has this one's own key.
    pub copy: bool,
}

enum Command {
    Pair(Side),
    StopPairing,
    Type(SocketAddr, String),
    Remove(PublicKey),
    Networks(Vec<SharedNetwork>),
    /// Look at everything now (a call ended, a PC was paired).
    Look,
}

/// What all threads share.
struct Inner {
    me: Identity,
    name: Mutex<String>,
    port: AtomicU16,
    paired: Paired,
    links: Mutex<Links>,
    window: Mutex<Option<Window>>,
    typed: Mutex<TypedCodes>,
    status: Mutex<Status>,
    /// Paired PCs: how the last call ended, when the next one is due, where they answered.
    calls: Mutex<BTreeMap<PublicKey, Calls>>,
    events: Sender<Event>,
    questions: Sender<Question>,
    /// The PCs that may copy games from here.
    gives: Mutex<BTreeSet<PublicKey>>,
    /// … PC games too.
    gives_pc: Mutex<BTreeSet<PublicKey>>,
    /// The PCs this one's library is kept in step with.
    in_step: Mutex<BTreeSet<PublicKey>>,
    /// A game runs here: copying one waits.
    playing: AtomicBool,
    commands: Sender<Command>,
    wake: Box<dyn Fn() + Send + Sync>,
    stopped: AtomicBool,
    /// How many pairing windows there were.
    windows: AtomicU64,
}

#[derive(Clone, Debug, Default)]
struct Calls {
    at: Option<SocketAddr>,
    /// What it was announced as when it answered.
    announced: Option<String>,
    running: bool,
    next: Option<Instant>,
    wait: Duration,
    trouble: Option<Trouble>,
}

pub struct Service {
    inner: Arc<Inner>,
    events: Receiver<Event>,
    questions: Receiver<Question>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        log::warn!("sharing: no thread for {name}: {e}");
    }
}

impl Service {
    pub fn start(s: Start) -> Service {
        let (events, heard) = unbounded();
        let (questions, asked) = unbounded();
        let (commands, orders) = unbounded();
        let paired: BTreeSet<PublicKey> = s.paired.iter().map(|(k, _)| *k).collect();
        let calls = s.paired.into_iter().map(|(k, at)| (k, Calls { at, ..Default::default() })).collect();
        let inner = Arc::new(Inner {
            me: s.me,
            name: Mutex::new(s.name),
            port: AtomicU16::new(0),
            paired: Arc::new(parking_lot::RwLock::new(paired)),
            links: Mutex::default(),
            window: Mutex::default(),
            typed: Mutex::default(),
            status: Mutex::default(),
            calls: Mutex::new(calls),
            events,
            questions,
            gives: Mutex::default(),
            gives_pc: Mutex::default(),
            in_step: Mutex::default(),
            playing: AtomicBool::new(false),
            commands,
            wake: s.wake,
            stopped: AtomicBool::new(false),
            windows: AtomicU64::new(0),
        });
        let mut keeper = Keeper {
            inner: inner.clone(),
            port: s.port,
            network: s.network,
            networks: s.networks,
            on: None,
            announced: String::new(),
            finder: None,
            finding: Instant::now(),
            heard: Instant::now(),
            announced_pairing: false,
            clocks: Clocks { ran: Instant::now(), wall: SystemTime::now() },
        };
        let thread = std::thread::Builder::new().name("sharing".into()).spawn(move || keeper.run(&orders));
        let thread = thread.map_err(|e| log::warn!("sharing: no thread: {e}")).ok();
        Service { inner, events: heard, questions: asked, thread }
    }

    fn send(&self, c: Command) {
        let _ = self.inner.commands.send(c);
    }

    /// Open the pairing window (a new one, with a new code).
    pub fn pair(&self, side: Side) {
        self.send(Command::Pair(side));
    }

    pub fn stop_pairing(&self) {
        self.send(Command::StopPairing);
    }

    /// The player typed `digits` (`pair::digits_of`) for the PC at `at`.
    pub fn type_code(&self, at: SocketAddr, digits: String) {
        self.send(Command::Type(at, digits));
    }

    /// `key`'s PC isn't paired any more: from now on it can't connect, and what is open ends.
    pub fn remove(&self, key: PublicKey) {
        self.inner.forget(&key);
        self.send(Command::Remove(key));
    }

    /// The networks to share on changed.
    pub fn set_networks(&self, networks: Vec<SharedNetwork>) {
        self.send(Command::Networks(networks));
    }

    /// Which paired PCs may copy games from this one: none before this is called.
    pub fn set_gives(&self, to: BTreeSet<PublicKey>) {
        *self.inner.gives.lock() = to;
    }

    /// … and which of them PC games too: none before this is called.
    pub fn set_gives_pc(&self, to: BTreeSet<PublicKey>) {
        *self.inner.gives_pc.lock() = to;
    }

    /// Which paired PCs hear of favourites, collections and the like: none before this is called.
    #[allow(dead_code)] // (Until the app uses it.)
    pub fn set_in_step(&self, with: BTreeSet<PublicKey>) {
        *self.inner.in_step.lock() = with;
    }

    /// A game runs on this PC, or none does any more.
    pub fn set_playing(&self, playing: bool) {
        self.inner.playing.store(playing, Ordering::Relaxed);
    }

    pub fn set_name(&self, name: String) {
        *self.inner.name.lock() = name;
    }

    pub fn status(&self) -> Status {
        self.inner.status.lock().clone()
    }

    /// The next thing to keep.
    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// The next thing a paired PC wants of this one.
    pub fn next_question(&self) -> Option<Question> {
        self.questions.try_recv().ok()
    }

    /// To ask `key`'s PC.
    pub fn asker(&self, key: PublicKey) -> Asker {
        Asker { inner: self.inner.clone(), key }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.paired.write().clear();
        // (Now: the thread may be waiting for what the system says of the network.)
        self.inner.links.lock().end_all();
        let _ = self.inner.commands.send(Command::Look);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Inner {
    fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Counts up whenever all connections are closed.
    fn round(&self) -> u64 {
        self.links.lock().round()
    }

    fn tell(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
        let _ = self.commands.send(Command::Look);
    }

    /// Something the page shows changed (what, is looked at here).
    fn changed(&self) {
        let pairing = self.window.lock().as_ref().map(Window::shown);
        let paired: Vec<PublicKey> = self.paired.read().iter().copied().collect();
        let connected: BTreeSet<PublicKey> = {
            let links = self.links.lock();
            paired.iter().filter(|k| links.connected(k)).copied().collect()
        };
        let pcs = {
            let calls = self.calls.lock();
            let pc = |k: &PublicKey| {
                let connected = connected.contains(k);
                let trouble = calls.get(k).and_then(|c| c.trouble).filter(|_| !connected);
                (*k, Pc { connected, trouble })
            };
            paired.iter().map(pc).collect()
        };
        let mut status = self.status.lock();
        let before = status.clone();
        (status.pairing, status.pcs) = (pairing, pcs);
        let news = *status != before;
        drop(status);
        if news {
            (self.wake)();
        }
    }

    fn set_status(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock();
        let before = status.clone();
        change(&mut status);
        let news = *status != before;
        drop(status);
        if news {
            (self.wake)();
        }
    }

    fn connections_changed(&self) {
        self.changed();
        let _ = self.commands.send(Command::Look);
    }

    /// A connection with `key`'s PC ended: call it again soon.
    fn lost(&self, key: &PublicKey) {
        if let Some(c) = self.calls.lock().get_mut(key) {
            c.next = Some(Instant::now() + LOST);
        }
    }

    /// When the next paired PC has to be called.
    fn next_call(&self) -> Option<Instant> {
        self.calls.lock().values().filter(|c| !c.running).filter_map(|c| c.next).min()
    }

    fn trouble(&self, key: PublicKey, trouble: Trouble) {
        self.calls.lock().entry(key).or_default().trouble = Some(trouble);
        self.changed();
    }

    /// First out of the list, then its connections: one that is being made finds itself unwanted
    /// (`Slot::is`).
    fn forget(&self, key: &PublicKey) {
        self.paired.write().remove(key);
        self.gives.lock().remove(key);
        self.gives_pc.lock().remove(key);
        self.in_step.lock().remove(key);
        self.links.lock().end_of(key);
        self.calls.lock().remove(key);
        self.changed();
    }

    /// Someone called.
    fn called(self: &Arc<Self>, tcp: std::net::TcpStream, from: IpAddr) {
        let Some(slot) = Slot::take(self, from) else { return };
        let inner = self.clone();
        thread("sharing-called", move || {
            if !slot.end_with(tcp.try_clone().map(super::link::HangUp::of)) {
                return;
            }
            let pairing = inner.pairing_now().is_some();
            match Link::answer(tcp, &inner.me, &inner.paired, pairing, HELLO) {
                Ok((link, Purpose::Share)) => {
                    if let Err(e) = links::called(&inner, slot, link, from) {
                        log::debug!("sharing: a call ended: {e}");
                    }
                }
                Ok((link, Purpose::Pair)) => {
                    if let Err(e) = inner.pair_on(slot, link, from) {
                        log::debug!("sharing: a call to pair ended: {e:?}");
                    }
                }
                Err(super::link::Error::Own) => inner.set_status(|s| s.copy = true),
                Err(e) => log::debug!("sharing: a call was turned away: {e}"),
            }
        });
    }
}

/// Listening on one address, until dropped.
struct Listening {
    at: SocketAddr,
    listener: Arc<TcpListener>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listening {
    /// On `network`'s own address only, and only for calls out of that network.
    fn start(inner: &Arc<Inner>, network: &Network, port: u16) -> Result<Listening, String> {
        let ports = if port == 0 { 0..1 } else { port..port + PORTS };
        let mut failed = String::new();
        for port in ports {
            match TcpListener::bind((network.address, port)) {
                Ok(l) => {
                    let at = l.local_addr().map_err(|e| e.to_string())?;
                    let listener = Arc::new(l);
                    let (heard, inner, network) = (listener.clone(), inner.clone(), network.clone());
                    let thread = std::thread::Builder::new()
                        .name("sharing-listen".into())
                        .spawn(move || listen(&heard, &inner, &network))
                        .map_err(|e| e.to_string())?;
                    return Ok(Listening { at, listener, thread: Some(thread) });
                }
                Err(e) => failed = e.to_string(),
            }
        }
        Err(failed)
    }
}

fn listen(listener: &TcpListener, inner: &Arc<Inner>, network: &Network) {
    loop {
        match listener.accept() {
            Ok((tcp, from)) if network.has(from.ip()) => inner.called(tcp, from.ip()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => return, // It was shut down.
            Err(e) => {
                log::debug!("sharing: no call taken: {e}");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: the listener is open for as long as `self` has it. This wakes the thread that
        // waits in accept, which then finds nothing to listen on (EINVAL) and ends.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The thread that looks after it all.
struct Keeper {
    inner: Arc<Inner>,
    port: u16,
    network: Box<dyn FnMut() -> Result<Network, NoNetwork> + Send>,
    networks: Vec<SharedNetwork>,
    /// Where it runs now.
    on: Option<(Network, Listening)>,
    /// What this PC is announced as there.
    announced: String,
    finder: Option<Finder>,
    /// When finding was started.
    finding: Instant,
    /// When the network was last recognised.
    heard: Instant,
    /// The name is announced, for pairing.
    announced_pairing: bool,
    clocks: Clocks,
}

/// Both clocks when the PC was last known to be awake.
struct Clocks {
    /// Stands still while the PC sleeps.
    ran: Instant,
    /// Goes on.
    wall: SystemTime,
}

impl Clocks {
    /// The PC slept since last asked, as it is `now` on both clocks. (One that was set forward looks the same: then
    /// the PCs only connect anew.)
    fn slept(&mut self, now: Clocks) -> bool {
        let ran = now.ran.saturating_duration_since(self.ran);
        let wall = now.wall.duration_since(self.wall).unwrap_or_default();
        *self = now;
        wall > ran + SLEPT
    }
}

impl Keeper {
    fn run(&mut self, orders: &Receiver<Command>) {
        let mut look_at_network = Instant::now();
        while !self.inner.is_stopped() {
            if self.clocks.slept(Clocks { ran: Instant::now(), wall: SystemTime::now() }) {
                // Every connection is stale, and the PC may be somewhere else.
                self.leave();
                look_at_network = Instant::now();
            }
            if look_at_network <= Instant::now() {
                self.look_at_network();
                look_at_network = Instant::now() + TICK;
            }
            self.look_at_others();
            let tick = if self.inner.pairing_now().is_some() { TICK_PAIRING } else { TICK };
            // (Not less than a moment, for calls that are due and can't be made.)
            let due = self.inner.next_call().map(|t| t.saturating_duration_since(Instant::now()));
            let tick = due.map_or(tick, |d| tick.min(d.max(TICK_PAIRING)));
            match orders.recv_timeout(tick) {
                Ok(c) => {
                    if self.order(c) {
                        look_at_network = Instant::now();
                    }
                    // (Many come at once when connections open and close.)
                    for c in orders.try_iter().collect::<Vec<_>>() {
                        if self.order(c) {
                            look_at_network = Instant::now();
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.inner.close_window();
        self.leave();
    }

    /// Do `c`. True: look at the network again.
    fn order(&mut self, c: Command) -> bool {
        match c {
            Command::Pair(side) => {
                self.inner.close_window();
                match Window::open(side, self.inner.windows.fetch_add(1, Ordering::Relaxed)) {
                    Ok(w) => *self.inner.window.lock() = Some(w),
                    Err(e) => log::warn!("sharing: no pairing: {e}"),
                }
                self.inner.changed();
            }
            Command::StopPairing => self.inner.close_window(),
            Command::Type(at, digits) => self.inner.type_code(at, digits),
            Command::Remove(key) => self.inner.forget(&key),
            Command::Networks(all) => {
                self.networks = all;
                return true;
            }
            Command::Look => {}
        }
        false
    }

    /// Stop listening and end all connections.
    fn leave(&mut self) {
        self.finder = None;
        self.announced_pairing = false;
        if self.on.take().is_some() {
            log::info!("sharing: stopped listening");
        }
        self.inner.port.store(0, Ordering::Relaxed);
        self.inner.links.lock().end_all();
    }

    fn look_at_network(&mut self) {
        let now = (self.network)();
        let known = |n: &Network| self.networks.iter().find(|s| s.profile == n.profile && s.gateway == n.gateway);
        let place = match now {
            Ok(n) => {
                self.heard = Instant::now();
                match known(&n).map(|s| s.announced.clone()) {
                    Some(announced) => {
                        if self.on.as_ref().is_some_and(|(on, _)| *on == n) {
                            return;
                        }
                        // (All that was open belongs to the network before.)
                        self.leave();
                        self.arrive(n, &announced)
                    }
                    None => {
                        self.leave();
                        Place::Elsewhere(n)
                    }
                }
            }
            // The same network with a router that is silent for a moment.
            Err(NoNetwork::NotYet) if self.on.is_some() && self.heard.elapsed() < SILENT_ROUTER => return,
            Err(e) => {
                self.leave();
                Place::Nowhere(e)
            }
        };
        self.inner.set_status(|s| s.place = place);
    }

    /// Listen on `network`, and look for the others there.
    fn arrive(&mut self, network: Network, announced: &str) -> Place {
        let listening = match Listening::start(&self.inner, &network, self.port) {
            Ok(l) => l,
            Err(e) => return Place::Failed(network, e),
        };
        let at = listening.at;
        self.inner.set_status(|s| s.copy = false);
        self.inner.port.store(at.port(), Ordering::Relaxed);
        log::info!("sharing: listening on port {} of {}", at.port(), network.interface);
        for c in self.inner.calls.lock().values_mut() {
            (c.next, c.wait) = (None, Duration::ZERO);
        }
        self.on = Some((network.clone(), listening));
        self.announced = announced.to_string();
        self.find();
        Place::On(network, at)
    }

    /// Start looking for the others on the network.
    fn find(&mut self) {
        let Some((network, listening)) = &self.on else { return };
        (self.finder, self.announced_pairing, self.finding) = (None, false, Instant::now());
        // (No multicast on this computer alone: tests give the address.)
        if network.address.is_loopback() {
            return;
        }
        match Finder::start(network, &self.announced, listening.at.port()) {
            Ok(f) => self.finder = Some(f),
            // The addresses the PCs had last, or a typed one, still work.
            Err(e) => log::warn!("sharing: can't look for other PCs: {e}"),
        }
    }

    /// Who is there, who should be called, and the pairing window.
    fn look_at_others(&mut self) {
        let pairing = self.inner.pairing_now().is_some();
        // (It ends by itself when it hears too much at once.)
        if self.finder.as_ref().is_none_or(Finder::is_over) && self.finding.elapsed() > FIND_AGAIN {
            self.find();
        }
        let mut found = vec![];
        if let Some(f) = &mut self.finder {
            if f.look() {
                // Someone came: no reason to wait longer.
                self.inner.calls.lock().values_mut().for_each(|c| c.next = None);
            }
            if pairing != self.announced_pairing {
                let name = self.inner.name.lock().clone();
                match f.announce(pairing.then_some(name.as_str())) {
                    Ok(()) => self.announced_pairing = pairing,
                    Err(e) => log::debug!("sharing: not announced: {e}"),
                }
            }
            found = f.found().cloned().collect();
            let copy = f.copy_seen();
            self.inner.set_status(|s| s.copy |= copy);
        }
        let pairs = |f: &super::find::Found| f.pairing.clone().map(|name| (f.at.ip(), (name, f.at)));
        self.inner.look_after_window(found.iter().filter_map(pairs).collect());
        self.inner.changed();
        self.call_paired(&found);
    }

    /// Call the paired PCs that aren't connected both ways round.
    fn call_paired(&self, found: &[super::find::Found]) {
        let Some((network, listening)) = &self.on else { return };
        let paired: Vec<PublicKey> = self.inner.paired.read().iter().copied().collect();
        let mut connected = 0;
        for key in &paired {
            let ways: Vec<Way> = {
                let links = self.inner.links.lock();
                connected += usize::from(links.connected(key));
                let missing = [(Way::Ask, links::Kind::Asking), (Way::Answer, links::Kind::Answering)];
                missing.into_iter().filter(|(_, kind)| !links.has(key, *kind)).map(|(way, _)| way).collect()
            };
            let mut calls = self.inner.calls.lock();
            let c = calls.entry(*key).or_default();
            if ways.is_empty() {
                (c.trouble, c.wait, c.next) = (None, Duration::ZERO, None);
                continue;
            }
            if c.running || c.next.is_some_and(|t| t > Instant::now()) {
                continue;
            }
            // Where it is announced as before, where it was, and then anyone it might be.
            let same = found.iter().filter(|f| c.announced.as_ref() == Some(&f.announced)).map(|f| f.at);
            let mut at: Vec<SocketAddr> = same.chain(c.at.filter(|a| network.has(a.ip()))).collect();
            at.extend(found.iter().map(|f| f.at));
            // (Not this PC: the router may have given it the address that one had.)
            let mut seen = BTreeSet::from([listening.at]);
            at.retain(|a| seen.insert(*a));
            c.wait = (c.wait * 2).clamp(CALL_AGAIN, CALL_AGAIN_MOST);
            c.next = Some(Instant::now() + c.wait);
            if at.is_empty() {
                c.trouble = Some(Trouble::NoAnswer);
                continue;
            }
            c.running = true;
            drop(calls);
            let (inner, key, round) = (self.inner.clone(), *key, self.inner.round());
            let announced: BTreeMap<SocketAddr, String> = found.iter().map(|f| (f.at, f.announced.clone())).collect();
            thread("sharing-call", move || inner.call_at(round, key, &at, &ways, &announced));
        }
        self.inner.set_status(|s| s.others_seen = found.len().saturating_sub(connected));
    }
}

impl Inner {
    /// Call `key`'s PC at the first address where it answers.
    fn call_at(
        self: &Arc<Self>,
        round: u64,
        key: PublicKey,
        at: &[SocketAddr],
        ways: &[Way],
        announced: &BTreeMap<SocketAddr, String>,
    ) {
        let mut trouble = None;
        for a in at {
            let ended = ways.iter().map(|way| links::call(self, round, key, *a, *way)).find_map(Result::err);
            match ended {
                None => {
                    trouble = None;
                    if let Some(c) = self.calls.lock().get_mut(&key) {
                        (c.at, c.announced) = (Some(*a), announced.get(a).cloned());
                    }
                    break;
                }
                // What a PC that has the right key says counts most.
                Some(t @ (Trouble::NotKnown | Trouble::Version(_))) => {
                    trouble = Some(t);
                    break;
                }
                Some(t) => {
                    if t == Trouble::Own {
                        self.set_status(|s| s.copy = true);
                    }
                    trouble = trouble.or(Some(t));
                }
            }
        }
        if let Some(c) = self.calls.lock().get_mut(&key) {
            (c.running, c.trouble) = (false, trouble);
        }
        self.connections_changed();
    }
}

#[cfg(test)]
mod tests;
