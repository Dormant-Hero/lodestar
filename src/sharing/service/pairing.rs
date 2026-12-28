//! The pairing window of the service: open for three minutes after a click, on both PCs. One
//! shows a code (and calls every PC that pairs too, as it may be the only one that can call), the
//! other lists the PCs it hears of and tries the code typed for one of them.

use super::super::home::Network;
use super::super::link::{self, Link};
use super::super::pair::{self, ShownCode, Side, TRIES, WINDOW, greet, try_code};
use super::links::{HELLO, Kind, Slot};
use super::{Event, Inner};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Before a PC that didn't take a call is called again.
const SHOW_AGAIN: Duration = Duration::from_secs(3);

/// How far the pairing is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Waiting for the other PC, or for the player.
    Waiting,
    /// Trying the code.
    Trying,
    /// It was wrong; so many tries are left.
    Wrong(u8),
    /// The code is used up or its time is over.
    Over,
    /// The PC the code was typed for can't be reached.
    NoAnswer,
    /// It isn't pairing, or has the same part as this one.
    SameSide,
    /// Its Lodestar pairs in another way: newer (true) or older.
    Version(bool),
    /// It has this PC's own key: a copy of this Lodestar.
    Own,
    /// It didn't have the code it should have shown.
    Faked,
    /// Paired with the PC of this name.
    Done(String),
}

/// A PC that pairs too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    pub name: String,
    pub ip: IpAddr,
}

/// What the page shows of an open pairing window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    pub side: Side,
    /// The code shown here.
    pub digits: Option<String>,
    pub until: Instant,
    pub others: Vec<Other>,
    pub step: Step,
}

/// A connection of a PC that shows a code, waiting for the player to type it here.
struct Waiting {
    link: Link,
    /// (Its place among the open ones, for as long as it waits.)
    _slot: Slot,
    name: String,
}

/// The window itself.
pub(super) struct Window {
    /// Which one it is: what was begun in a window that is closed since must not go on in the next.
    number: u64,
    pub side: Side,
    code: Option<Arc<ShownCode>>,
    pub until: Instant,
    tries: u8,
    waiting: BTreeMap<IpAddr, Waiting>,
    /// PCs announced as pairing, by address.
    announced: BTreeMap<IpAddr, (String, SocketAddr)>,
    /// Those the showing side called: None while it is connected or calling, else when it may
    /// call again.
    calling: BTreeMap<SocketAddr, Option<Instant>>,
    step: Step,
}

impl Window {
    pub fn open(side: Side, number: u64) -> Result<Window, String> {
        let code = if side == Side::Shows { Some(Arc::new(ShownCode::new()?)) } else { None };
        Ok(Window {
            number,
            side,
            code,
            until: Instant::now() + WINDOW,
            tries: 0,
            waiting: BTreeMap::new(),
            announced: BTreeMap::new(),
            calling: BTreeMap::new(),
            step: Step::Waiting,
        })
    }

    /// A PC may still be paired in it.
    pub fn is_open(&self) -> bool {
        !matches!(self.step, Step::Over | Step::Done(_))
    }

    pub fn shown(&self) -> Pairing {
        let mut others: Vec<Other> =
            self.waiting.iter().map(|(ip, w)| Other { name: w.name.clone(), ip: *ip }).collect();
        others.extend(
            self.announced
                .iter()
                .filter(|(ip, _)| !self.waiting.contains_key(ip))
                .map(|(ip, (name, _))| Other { name: name.clone(), ip: *ip }),
        );
        others.sort_by_key(|o| o.ip);
        Pairing {
            side: self.side,
            digits: self.code.as_ref().filter(|_| self.is_open()).map(|c| c.digits().to_string()),
            until: self.until,
            others,
            step: self.step.clone(),
        }
    }
}

impl Inner {
    /// Change window `number`, and what the page shows of it. None: it is closed.
    fn with_window<T>(&self, number: u64, f: impl FnOnce(&mut Window) -> T) -> Option<T> {
        // (What `f` has with it may be a connection, and when one ends it looks at the window: so
        // an `f` that isn't used is dropped only when the window isn't locked any more.)
        let mut f = Some(f);
        let done = {
            let mut window = self.window.lock();
            window.as_mut().filter(|w| w.number == number).and_then(|w| Some(f.take()?(w)))
        };
        drop(f);
        self.changed();
        done
    }

    fn pairing_step(&self, number: u64, step: Step) {
        self.with_window(number, |w| {
            // (A code that just paired a PC is used up too: that says more.)
            if w.is_open() || matches!(step, Step::Done(_)) {
                w.step = step;
            }
        });
    }

    /// The window's number, part and code, while a PC may be paired.
    pub(super) fn pairing_now(&self) -> Option<(u64, Side, Option<Arc<ShownCode>>)> {
        self.window.lock().as_ref().filter(|w| w.is_open()).map(|w| (w.number, w.side, w.code.clone()))
    }

    /// Window `number` still pairs.
    fn still_pairs(&self, number: u64) -> bool {
        self.pairing_now().is_some_and(|(n, ..)| n == number)
    }

    pub(super) fn close_window(&self) {
        let w = self.window.lock().take();
        // (Its waiting connections end with it; not while the lock is held.)
        drop(w);
        self.links.lock().end_pairing();
        self.changed();
    }

    /// Called now and then: the time of the window, and who else pairs.
    pub(super) fn look_after_window(self: &Arc<Self>, announced: BTreeMap<IpAddr, (String, SocketAddr)>) {
        let mut call = vec![];
        let mut ended = vec![];
        let number;
        let over = {
            let mut window = self.window.lock();
            let Some(w) = window.as_mut() else { return };
            // (A code that is being tried, or was right and its PC is just being told, isn't over.)
            let over = match &w.code {
                Some(code) => code.dead(),
                None => w.until <= Instant::now() && w.step != Step::Trying,
            };
            if w.is_open() && over {
                w.step = Step::Over;
            }
            w.announced = announced;
            if w.side == Side::Shows && w.is_open() {
                let due = |at: &SocketAddr| match w.calling.get(at) {
                    None => true,
                    Some(next) => next.is_some_and(|t| t <= Instant::now()),
                };
                call = w.announced.values().map(|(_, at)| *at).filter(due).collect();
                w.calling.extend(call.iter().map(|at| (*at, None)));
            }
            // Those that hung up, or all.
            let open = w.is_open();
            let gone = |w: &Waiting| !open || w.link.ended();
            let gone: Vec<IpAddr> = w.waiting.iter().filter(|(_, w)| gone(w)).map(|(ip, _)| *ip).collect();
            ended.extend(gone.iter().filter_map(|ip| w.waiting.remove(ip)));
            number = w.number;
            !open
        };
        drop(ended);
        if over {
            self.links.lock().end_pairing();
        }
        let round = self.round();
        for at in call {
            let inner = self.clone();
            super::thread("sharing-pair", move || {
                if let Err(e) = inner.call_to_show(at, round) {
                    log::debug!("sharing: no pairing with a PC that was called: {e:?}");
                }
                inner.with_window(number, |w| w.calling.insert(at, Some(Instant::now() + SHOW_AGAIN)));
            });
        }
    }

    /// The code is shown here: call a PC that pairs, which can try it on this connection.
    fn call_to_show(self: &Arc<Self>, at: SocketAddr, round: u64) -> Result<(), Step> {
        let slot = Slot::to_call(self, at.ip(), round).ok_or(Step::NoAnswer)?;
        let link = Link::call_to_pair(at, &self.me, HELLO).map_err(unreachable)?;
        self.pair_on(slot, link, at.ip())
    }

    /// A pairing connection, whoever called: greet, and go on by this PC's part.
    pub(super) fn pair_on(self: &Arc<Self>, slot: Slot, mut link: Link, ip: IpAddr) -> Result<(), Step> {
        let (number, side, code) = self.pairing_now().ok_or(Step::Over)?;
        let key = link.peer();
        // (Both may call at the same moment. Neither call is turned away for that, else both would
        // be; the tries count for the code, whatever connection they come over.)
        if !slot.end_with(link.hang_up()) || !slot.is(key, Kind::Pairing) || !self.still_pairs(number) {
            return Err(Step::NoAnswer);
        }
        link.within(HELLO);
        // (Not within the call: the name would be locked until the other side has answered.)
        let mine = self.name.lock().clone();
        let name = greet(&mut link, side, &mine).map_err(step_of)?;
        let Some(code) = code else {
            // Typed here: it waits until the player picks it and types.
            let waiting = Waiting { link, _slot: slot, name };
            let before = self.with_window(number, |w| match w.side == Side::Types && w.is_open() {
                true => w.waiting.insert(ip, waiting),
                false => Some(waiting),
            });
            drop(before);
            return Ok(());
        };
        loop {
            let right = || self.paired_with(number, key, &name, None);
            match code.answer(&mut link, &self.me.public(), right) {
                Ok(()) => {
                    self.pairing_step(number, Step::Done(name));
                    link.close();
                    return Ok(());
                }
                Err(pair::Error::Wrong(left)) => self.pairing_step(number, Step::Wrong(left)),
                Err(e) => {
                    if code.dead() {
                        self.pairing_step(number, Step::Over);
                    }
                    return Err(step_of(e));
                }
            }
        }
    }

    /// The player typed `digits` for the PC at `at`.
    pub(super) fn type_code(self: &Arc<Self>, at: SocketAddr, digits: String) {
        let Some((number, ..)) = self.pairing_now() else { return };
        let round = self.round();
        let ready = self.with_window(number, |w| {
            if w.side != Side::Types || !w.is_open() || w.step == Step::Trying {
                return None;
            }
            if w.tries >= TRIES {
                w.step = Step::Over;
                return None;
            }
            w.step = Step::Trying;
            let announced = w.announced.get(&at.ip()).map(|(_, at)| *at);
            Some((w.waiting.remove(&at.ip()), announced.unwrap_or(at)))
        });
        let Some(Some((waiting, at))) = ready else { return };
        let inner = self.clone();
        super::thread("sharing-type", move || {
            let step = inner.try_typed(number, round, waiting, at, &digits).unwrap_or_else(|e| e);
            inner.pairing_step(number, step);
        });
    }

    /// Call the PC that shows the code.
    fn call_to_type(self: &Arc<Self>, at: SocketAddr, round: u64) -> Result<Waiting, Step> {
        let slot = Slot::to_call(self, at.ip(), round).ok_or(Step::NoAnswer)?;
        let mut link = Link::call_to_pair(at, &self.me, HELLO).map_err(unreachable)?;
        if !slot.end_with(link.hang_up()) || !slot.is(link.peer(), Kind::Pairing) {
            return Err(Step::NoAnswer);
        }
        let mine = self.name.lock().clone();
        let name = greet(&mut link, Side::Types, &mine).map_err(step_of)?;
        Ok(Waiting { link, _slot: slot, name })
    }

    fn try_typed(
        self: &Arc<Self>,
        number: u64,
        round: u64,
        waiting: Option<Waiting>,
        at: SocketAddr,
        digits: &str,
    ) -> Result<Step, Step> {
        let mut w = match waiting {
            Some(w) => w,
            // (Its firewall may drop calls, and its own call have come only since.)
            None => match self.call_to_type(at, round) {
                Ok(w) => w,
                Err(e) => self.with_window(number, |w| w.waiting.remove(&at.ip())).flatten().ok_or(e)?,
            },
        };
        // From here on the other side gets its one guess: a try of this window, if it is still open.
        self.with_window(number, |w| w.tries += 1).ok_or(Step::Over)?;
        match try_code(&mut w.link, &self.me.public(), digits, &self.typed) {
            Ok(()) => {
                if !self.paired_with(number, w.link.peer(), &w.name, Some(at)) {
                    return Err(Step::Over);
                }
                w.link.close();
                Ok(Step::Done(w.name))
            }
            Err(pair::Error::Wrong(left)) => {
                let left = self.with_window(number, |win| left.min(TRIES.saturating_sub(win.tries))).unwrap_or(0);
                if left == 0 {
                    return Err(Step::Over);
                }
                // The next try goes over the same connection.
                drop(self.with_window(number, |win| win.waiting.insert(at.ip(), w)));
                Err(Step::Wrong(left))
            }
            Err(e) => Err(step_of(e)),
        }
    }

    /// The code was right: that PC may connect from now on. False: the player closed the window
    /// (`number`) meanwhile, and it isn't paired.
    fn paired_with(&self, number: u64, key: super::PublicKey, name: &str, at: Option<SocketAddr>) -> bool {
        let wanted = self.with_window(number, |_| {
            let wanted = !self.is_stopped();
            if wanted {
                self.paired.write().insert(key);
            }
            wanted
        });
        if wanted != Some(true) {
            return false;
        }
        self.calls.lock().entry(key).or_default().at = at;
        self.tell(Event::Paired { key, name: name.to_string(), at });
        true
    }
}

fn unreachable(e: link::Error) -> Step {
    if matches!(e, link::Error::Own) { Step::Own } else { Step::NoAnswer }
}

fn step_of(e: pair::Error) -> Step {
    match e {
        pair::Error::Lost | pair::Error::Nonsense => Step::NoAnswer,
        pair::Error::Version(v) => Step::Version(v > pair::VERSION),
        pair::Error::SameSide => Step::SameSide,
        pair::Error::Wrong(left) => Step::Wrong(left),
        pair::Error::Over => Step::Over,
        pair::Error::Faked => Step::Faked,
    }
}

/// The address typed by the player, for a PC on `network`: `192.168.1.20`, with a port when the
/// other PC shows one.
pub fn typed_address(text: &str, network: &Network, port: u16) -> Result<SocketAddr, String> {
    let text = text.trim();
    let at = text.parse().or_else(|_| text.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, port)));
    let at = at.map_err(|_| "That isn't an address like 192.168.1.20".to_string())?;
    if !network.has(at.ip()) {
        return Err("That address isn't on this network".into());
    }
    Ok(at)
}
