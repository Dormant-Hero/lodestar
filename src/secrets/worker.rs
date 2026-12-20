//! The secrets thread (`Keeper`): finds the store, reads it, moves keys into it and keeps it in
//! step with the settings.
//!
//! Keys go to the desktop's keyring when there is one Lodestar can use, and to the private keys
//! file when the desktop has none. When it has one that can't be used now (the user left it
//! locked, it doesn't answer, or it was never set up), they go to the keys file too, for now:
//! the next start, or Settings' button, moves them into the keyring. So a key always has
//! somewhere to go, and nothing asks the user anything at start except to unlock a keyring
//! that holds Lodestar's keys (or should take some).
//!
//! A keyring that isn't on the bus at start, or turns Lodestar away at once, may only be
//! starting (one that doesn't answer at all is set aside for the run instead): Lodestar
//! and the keyring are often both started at login, and a bus that can't start the keyring
//! itself leaves Lodestar first. So for a while after the start ([`Start::watch_for`]) the
//! thread waits for the keyring to come up, and reads it then as the next start would.
//!
//! Keys config.toml says the keyring holds that it doesn't give back are never taken for
//! deleted: they are said to be missing ([`Missing`]), their names stay recorded, and nothing is
//! written over them.

use super::file::KeysFile;
use super::service::{self, Answer, Bus, Keyring, Removed};
use super::{Fallback, Job, Missing, MissingWhy, Place, Report, Start, is_ours, label, said};
use crossbeam_channel::{Receiver, Sender};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// After a keyring came up but couldn't be used yet, how soon to look again.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

struct Worker {
    bus: Option<Bus>,
    application: String,
    /// The desktop's keyring, when the bus has one (whether or not it can be used now).
    keyring: Option<Keyring>,
    /// Why the keyring isn't used now (None: it is, when there is one).
    fallback: Option<Fallback>,
    file: KeysFile,
    /// What the store holds, once read: the keyring's keys and those the keys file still has.
    values: Option<BTreeMap<String, String>>,
    /// Lodestar's names in the keyring (None until it was read).
    in_keyring: Option<BTreeSet<String>>,
    /// Secrets config.toml still holds that aren't in the store yet.
    to_move: BTreeMap<String, String>,
    /// The names config.toml says the keyring holds.
    recorded: BTreeSet<String>,
    /// Keys the user cleared while a copy of them stayed in the keyring (in a collection left
    /// locked, or while the keyring couldn't be used): such a copy is never read back into use,
    /// and is removed once it can be. Kept in config.toml (`Config::keys_cleared`).
    cleared: BTreeSet<String>,
    /// Recorded keys the user doesn't want asked for (Settings, "Dismiss"): never said missing,
    /// but still recorded, since a copy may be in the keyring.
    dismissed: BTreeSet<String>,
    /// The user chose to keep keys in the keys file: the keyring isn't looked for.
    own_file: bool,
    /// Waiting for a keyring that wasn't there at start, or turned Lodestar away, to come up:
    /// what is missing isn't said meanwhile.
    watching: bool,
    /// Another collection than the default was left locked: keys in it aren't missing.
    left_locked: bool,
    /// The wait after the start ran out with no keyring, and none was looked for since.
    waited_out: bool,
    /// The last look for the keyring reached a session bus: without one no keyring was asked,
    /// and none is said not to have given keys back.
    bus_seen: bool,
    /// How the keyring last refused to open: one still starting refuses the same way each time
    /// it is looked at again during the wait, which is logged as a warning once.
    refusal: Option<String>,
    /// The fallback the last report went out with.
    said: Cell<Option<Fallback>>,
    /// The problems the last report said: a report of a change of state alone says them again
    /// (they still stand; the app shows those of the last report).
    problems: RefCell<Vec<String>>,
    /// Reads of the store reported (`Report::loaded`).
    loads: u64,
    /// The last trouble with the keys file that was logged (each said once).
    file_trouble: RefCell<Option<String>>,
    reports: Sender<Report>,
    wake: Box<dyn Fn() + Send>,
}

pub(super) fn run(start: Start, file: KeysFile, jobs: &Receiver<Job>, reports: &Sender<Report>) {
    // Also when config.toml lost the choice (one that couldn't be read gives the defaults).
    let own_file = start.own_file || file.chosen();
    let mut w = Worker {
        file,
        bus: start.bus,
        application: start.application,
        keyring: None,
        fallback: None,
        values: None,
        in_keyring: None,
        to_move: start.from_config,
        recorded: start.recorded,
        cleared: start.cleared,
        dismissed: start.dismissed,
        own_file,
        watching: false,
        left_locked: false,
        waited_out: false,
        bus_seen: false,
        refusal: None,
        said: Cell::new(None),
        problems: RefCell::default(),
        loads: 0,
        file_trouble: RefCell::new(None),
        reports: reports.clone(),
        wake: start.wake,
    };
    let looked = Instant::now();
    w.find_keyring();
    // One that ran out of time hangs rather than starts: set aside for the run, not waited for.
    let mut late = if looked.elapsed() < service::CALL_TIMEOUT { w.watch(start.watch_for) } else { None };
    w.load();
    loop {
        let job = match &mut late {
            None => match jobs.recv() {
                Ok(job) => job,
                Err(_) => break,
            },
            Some(l) => {
                let wake_at = l.again.map_or(l.until, |a| a.min(l.until));
                crossbeam_channel::select! {
                    recv(jobs) -> job => match job {
                        Ok(job) => job,
                        Err(_) => break,
                    },
                    recv(l.appeared) -> _ => {
                        // Heard once: from now on only the clock.
                        l.appeared = crossbeam_channel::never();
                        if !w.look_again(l) {
                            late = None;
                        }
                        continue;
                    },
                    recv(crossbeam_channel::at(wake_at)) -> _ => {
                        if Instant::now() < l.until {
                            if !w.look_again(l) {
                                late = None;
                            }
                        } else {
                            late = None;
                            w.stop_watching();
                        }
                        continue;
                    },
                }
            }
        };
        match job {
            Job::Sync(wanted, loads_seen) => w.sync(wanted, loads_seen),
            Job::UseKeyring => {
                late = None;
                w.watching = false;
                w.use_keyring();
            }
            Job::KeepInFile => {
                late = None;
                w.watching = false;
                w.keep_in_file();
            }
            Job::ForgetMissing(names) => w.forget_missing(&names),
        }
    }
}

/// Waiting for a keyring to come up (see the top of this file).
struct Late {
    _watch: service::Watch,
    /// Hears once when the keyring comes up.
    appeared: Receiver<()>,
    /// When to stop waiting.
    until: Instant,
    /// When to look again: it came up but couldn't be used yet.
    again: Option<Instant>,
}

impl Worker {
    /// Look for the desktop's keyring on the bus.
    fn find_keyring(&mut self) {
        self.keyring = None;
        self.fallback = None;
        self.left_locked = false;
        self.waited_out = false;
        self.bus_seen = false;
        if self.own_file {
            return;
        }
        let Some(bus) = &self.bus else { return };
        let found = service::connect(bus);
        self.bus_seen = found.is_ok();
        match found {
            // No bus at all, or nothing on it keeps secrets: the keys file.
            Err(e) => log::info!("no session bus for a keyring ({e:#}); keys go to {}", self.file.path.display()),
            Ok(None) => {}
            Ok(Some(conn)) => match Keyring::open(conn, &self.application) {
                Ok(k) => {
                    // Setting one up asks the user: only when they ask for it (Settings).
                    if !k.is_set_up() {
                        self.fallback = Some(Fallback::NotSetUp);
                    }
                    self.keyring = Some(k);
                    self.refusal = None;
                }
                Err(e) => {
                    let said = format!("{e:#}");
                    if self.watching && self.refusal.as_ref() == Some(&said) {
                        log::debug!("keyring: opening it, again: {said}");
                        self.fallback = Some(Fallback::Failed);
                    } else {
                        self.fallback = Some(failed("opening it", &e));
                    }
                    self.refusal = Some(said);
                }
            },
        }
    }

    /// The keyring can't be reached now: it isn't on the bus, or it didn't answer. (Left locked
    /// and not set up are the user's to change.)
    fn unreachable(&self) -> bool {
        !self.own_file && (self.keyring.is_none() || self.fallback == Some(Fallback::Failed))
    }

    /// At start, when the keyring found (`find_keyring`) can't be reached: wait up to `watch_for`
    /// for it to come up. None: no waiting (it is reachable, the user keeps keys in the file,
    /// there is no bus at all, or `watch_for` is zero).
    fn watch(&mut self, watch_for: Duration) -> Option<Late> {
        if watch_for.is_zero() || !self.unreachable() {
            return None;
        }
        let bus = self.bus.as_ref()?;
        let (tx, appeared) = crossbeam_channel::bounded(1);
        match service::watch(bus, tx) {
            Ok(watch) => {
                log::log!(self.wait_log(), "waiting up to {}s for the desktop's keyring to start", watch_for.as_secs());
                self.watching = true;
                Some(Late { _watch: watch, appeared, until: Instant::now() + watch_for, again: None })
            }
            // No bus to watch: nothing will come up (logged when looking for the keyring).
            Err(e) => {
                log::debug!("not waiting for a keyring: {e:#}");
                None
            }
        }
    }

    /// The keyring came up (or it is time to look again): read it as the next start would.
    /// True: still waiting (it can't be used yet, so look again a little later).
    fn look_again(&mut self, late: &mut Late) -> bool {
        late.again = None;
        let looked = Instant::now();
        self.find_keyring();
        if self.unreachable() && looked.elapsed() >= service::CALL_TIMEOUT {
            // It came up but hangs: set aside for the run, as at the start.
            log::log!(self.wait_log(), "the desktop's keyring came up but didn't answer: set aside for this run");
            self.watching = false;
            self.send_state();
            return false;
        }
        if self.unreachable() {
            late.again = Some(Instant::now() + LOOK_AGAIN);
            return true;
        }
        log::log!(self.wait_log(), "the desktop's keyring came up after the start: reading it");
        self.watching = false;
        // A keyring that doesn't answer now is said as at any start.
        self.said.set(None);
        self.load();
        false
    }

    /// How the wait for a keyring is logged: as news when keys were kept in one before, else
    /// only for debugging (most desktops without a keyring never had one).
    fn wait_log(&self) -> log::Level {
        if self.recorded.is_empty() { log::Level::Debug } else { log::Level::Info }
    }

    /// The keyring didn't come up in time: what that leaves missing is said now.
    fn stop_watching(&mut self) {
        if self.fallback == Some(Fallback::Failed) {
            log::log!(self.wait_log(), "the desktop's keyring still turned Lodestar away when the wait ran out");
        } else {
            log::log!(self.wait_log(), "the desktop's keyring didn't come up after the start");
        }
        self.watching = false;
        self.waited_out = true;
        self.send_state();
    }

    /// Keys config.toml says the keyring holds that it didn't give back, and why. None while
    /// waiting for it, when no session bus could be asked, when the user keeps keys in the file,
    /// or when the user left it (or another collection) locked or never set it up: those are the
    /// user's own answers.
    fn missing(&self) -> Option<Missing> {
        if self.watching || self.own_file || self.left_locked {
            return None;
        }
        let why = match (&self.keyring, self.fallback) {
            (_, Some(Fallback::Locked | Fallback::NotSetUp)) => return None,
            // A read this run answered without them, whatever went wrong since.
            (_, Some(Fallback::Failed)) if self.in_keyring.is_some() => MissingWhy::WithoutThem,
            (_, Some(Fallback::Failed)) => MissingWhy::NoAnswer,
            (None, None) if !self.bus_seen => return None,
            (None, None) if self.waited_out => MissingWhy::NeverCame,
            (None, None) => MissingWhy::NotThere,
            (Some(_), None) => MissingWhy::WithoutThem,
        };
        let held = self.values.as_ref();
        let names: BTreeSet<String> = self
            .recorded
            .iter()
            .filter(|n| !self.cleared.contains(*n) && !self.dismissed.contains(*n))
            .filter(|n| !held.is_some_and(|v| v.contains_key(*n)))
            // Nor one the keyring gave back this run (a read of the file alone, after it stopped
            // answering, doesn't hold it).
            .filter(|n| !self.in_keyring.as_ref().is_some_and(|k| k.contains(*n)))
            .cloned()
            .collect();
        (!names.is_empty()).then_some(Missing { names, why })
    }

    /// Settings' "Keep keys in Lodestar's own file": from now on keys go to the keys file, and
    /// the keyring isn't looked for. What the keyring gave back is copied there first; its own
    /// copies stay where they are, untouched.
    fn keep_in_file(&mut self) {
        // What the file holds already isn't written again: without a keyring read, that is all
        // of it. A keyring that stopped answering since still gave back what it gave.
        let read = self.file.read_all();
        let on_file = read.as_ref().cloned().unwrap_or_default();
        let copy: BTreeMap<String, String> = (self.values.iter().flatten())
            .filter(|(n, v)| on_file.get(*n) != Some(*v))
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect();
        // What else went wrong still stands (but an earlier try at this).
        let mut problems: Vec<String> =
            self.problems.borrow().iter().filter(|p| !p.starts_with(NOT_COPIED)).cloned().collect();
        if !copy.is_empty()
            && let Err(e) = self.file.put_all(&copy)
        {
            log::warn!("keys file: {e:#}");
            // Said by where keys go now: a keyring that stopped answering isn't in use.
            let then = if self.keyring().is_some() { "it keeps using the keyring" } else { "nothing changed" };
            problems.push(format!("{NOT_COPIED} ({e:#}), so {then}"));
            self.send(Report { problems, ..Default::default() });
            return;
        }
        log::info!("keys are kept in {} from now on, as the user chose", self.file.path.display());
        if let Err(e) = self.file.choose(true) {
            // config.toml keeps the choice all the same.
            log::warn!("keys file: {e:#}");
        }
        self.own_file = true;
        self.keyring = None;
        self.fallback = None;
        // A keys file that can't be read is said for where keys go now: not the keyring.
        if let Err(e) = &read {
            for p in problems.iter_mut().filter(|p| p.starts_with(UNREADABLE)) {
                *p = unreadable_said(e, false);
            }
        }
        self.send(Report { holds: self.values.clone(), problems, ..Default::default() });
    }

    /// Settings' "Dismiss" under the keys the keyring didn't give back: stop asking for them.
    /// They stay recorded: their copies in the keyring, if any, are left alone and read again if
    /// it gives them back, and a key cleared later still has its copy removed.
    fn forget_missing(&mut self, names: &BTreeSet<String>) {
        self.dismissed.extend(names.iter().cloned());
        self.send_state();
    }

    /// The keyring, when keys go there now.
    fn keyring(&self) -> Option<&Keyring> {
        self.keyring.as_ref().filter(|_| self.fallback.is_none())
    }

    fn place(&self) -> Place {
        let path = self.file.path.clone();
        if self.own_file {
            return Place::OwnFile(path);
        }
        match (&self.keyring, self.fallback) {
            (_, Some(why)) => Place::FileForNow { path, why },
            (Some(k), None) => Place::Keyring(k.provider.clone()),
            (None, None) => Place::File(path),
        }
    }

    /// A report of what changed in the worker's state alone, with the problems that still stand.
    fn send_state(&self) {
        let problems = self.problems.borrow().clone();
        self.send(Report { problems, ..Default::default() });
    }

    fn send(&self, mut r: Report) {
        self.problems.replace(r.problems.clone());
        r.place = Some(self.place());
        r.watching = self.watching;
        r.no_bus = !self.own_file && !self.bus_seen;
        let missing = self.missing();
        if self.keyring().is_some() {
            // The names it didn't give back stay recorded: they may still be in it. Also while
            // it asks to be unlocked (if the user declines, no later report says them again),
            // those the user doesn't want asked for, and, while another collection is left
            // locked, those that weren't read (they may be in it).
            let dismissed = self.dismissed.iter().filter(|n| self.recorded.contains(*n));
            let behind_lock = self.recorded.iter().filter(|n| self.left_locked && !self.cleared.contains(*n));
            r.in_keyring = self.in_keyring.clone().map(|mut n| {
                n.extend(missing.iter().flat_map(|l| l.names.iter()).chain(dismissed).chain(behind_lock).cloned());
                n
            });
        }
        // Not said while the desktop asks to unlock the keyring: it hasn't been read yet.
        r.missing = missing.filter(|_| !r.waiting);
        r.cleared = Some(self.cleared.clone());
        // A keyring that stopped answering is said once (leaving it locked was the user's own
        // answer); not while waiting for it to come up, and not next to the notice about the
        // keys it didn't give back, which says more.
        if !self.watching {
            if self.fallback == Some(Fallback::Failed) && self.said.get() != self.fallback && r.missing.is_none() {
                r.notice = Some(NOT_ANSWERING.into());
            }
            self.said.set(self.fallback);
        }
        let _ = self.reports.send(r);
        (self.wake)();
    }

    /// Settings' button: try the keyring again (unlocking it, setting it up, or looking for it
    /// again after it didn't answer), and move the keys kept in the file meanwhile into it.
    fn use_keyring(&mut self) {
        if self.own_file {
            self.own_file = false;
            if let Err(e) = self.file.choose(false) {
                log::warn!("keys file: {e:#}");
            }
            self.find_keyring();
        } else if self.keyring.is_none() || self.fallback == Some(Fallback::Failed) {
            // Not there, or it stopped answering: looked for again (a keyring program started
            // again has a new session; the old one went with it).
            self.find_keyring();
        } else if self.fallback == Some(Fallback::NotSetUp) {
            self.set_up();
        } else {
            self.fallback = None;
        }
        // Asked for: a keyring that still doesn't answer is said again.
        self.said.set(None);
        self.load();
    }

    /// Set up a keyring that has no default collection yet (the desktop asks the user).
    fn set_up(&mut self) {
        self.send(Report { waiting: true, ..Default::default() });
        let Some(k) = self.keyring.as_mut() else { return };
        match k.set_up() {
            Ok(Answer::Done) => self.fallback = None,
            Ok(Answer::Declined) => {}
            Err(e) => self.fallback = Some(failed("setting it up", &e)),
        }
    }

    /// Read the store, then move into it what the keys file (when the keyring is used) and
    /// config.toml still hold.
    fn load(&mut self) {
        let mut problems = vec![];
        let from_keyring = if self.keyring().is_some() {
            match self.read_keyring() {
                Ok(values) => Some(values),
                Err(why) => {
                    self.fallback = Some(why);
                    None
                }
            }
        } else {
            None
        };
        let in_file = if from_keyring.is_none() || self.file.exists() {
            match self.file.read_all() {
                Ok(v) => v,
                Err(e) => {
                    problems.push(unreadable(&e, from_keyring.is_some()));
                    *self.file_trouble.borrow_mut() = Some(format!("{e:#}"));
                    if from_keyring.is_none() {
                        // Nothing written over a file the user may still mend.
                        self.values = None;
                        self.send(Report { problems, ..Default::default() });
                        return;
                    }
                    BTreeMap::new()
                }
            }
        } else {
            BTreeMap::new()
        };
        let mut values = match from_keyring {
            Some(mut values) => {
                // Kept in the file while the keyring couldn't be used, so newer than its own.
                for (name, v) in in_file {
                    if self.put_in_keyring(&name, &v) {
                        self.forget_in_file(&name);
                    }
                    values.insert(name, v);
                }
                values
            }
            None => in_file,
        };
        let mut moved = vec![];
        for (name, v) in std::mem::take(&mut self.to_move) {
            if values.get(&name) != Some(&v)
                && let Err(e) = self.keep(&name, &v)
            {
                problems.push(stays_in_config(&name, &e));
                self.to_move.insert(name, v);
                continue;
            }
            values.insert(name.clone(), v);
            moved.push(name);
        }
        // A key kept again since it was cleared is the user's newer one.
        self.cleared.retain(|n| !values.contains_key(n));
        self.values = Some(values.clone());
        self.loads += 1;
        self.send(Report { loaded: true, holds: Some(values), moved, problems, ..Default::default() });
    }

    /// Lodestar's keys in the keyring. A locked keyring is unlocked first when there is
    /// something of Lodestar's to read or move; one without any is left alone (saving a key
    /// asks). Lodestar's items locked in another collection are unlocked with it.
    fn read_keyring(&mut self) -> Result<BTreeMap<String, String>, Fallback> {
        // The field itself (not `keyring()`), so `cleared` can change while it is borrowed.
        let Some(k) = self.keyring.as_ref().filter(|_| self.fallback.is_none()) else { return Ok(BTreeMap::new()) };
        let locked = |e: anyhow::Error| failed("asking whether it is locked", &e);
        let items = k.locked_items().map_err(locked)?;
        if !items.is_empty() || k.locked().map_err(locked)? {
            // What config.toml remembers counts too: a locked keyring may hide its items.
            let needed = !self.recorded.is_empty()
                || !self.to_move.is_empty()
                || self.file.exists()
                || k.has_items().unwrap_or(true);
            if !needed {
                self.in_keyring = Some(BTreeSet::new());
                return Ok(BTreeMap::new());
            }
            match self.unlock(k, items) {
                Ok(()) => {}
                // Only another collection stays locked: keys go to the default one all the same.
                Err(Fallback::Locked) if !k.locked().map_err(locked)? => {
                    log::info!("keyring: keys in a collection left locked stay there, unread");
                    self.left_locked = true;
                }
                Err(why) => return Err(why),
            }
        }
        let mut values = k.read_all().map_err(|e| failed("reading it", &e))?;
        forget_cleared(k, &mut self.cleared, &mut self.recorded, &mut values);
        move_to_default(k, &values);
        self.in_keyring = Some(values.keys().cloned().collect());
        Ok(values)
    }

    /// Ask the desktop to unlock the keyring (it shows its own password dialog). Said first, so
    /// the app carries on while the user answers.
    fn unlock(&self, k: &Keyring, items: Vec<zbus::zvariant::OwnedObjectPath>) -> Result<(), Fallback> {
        self.send(Report { waiting: true, ..Default::default() });
        match k.unlock(items) {
            Ok(Answer::Done) => Ok(()),
            Ok(Answer::Declined) => Err(Fallback::Locked),
            Err(e) => Err(failed("unlocking it", &e)),
        }
    }

    /// The keyring is ready for a change: its default collection unlocked (asking when it is
    /// locked).
    fn unlocked(&self, k: &Keyring) -> Result<(), Fallback> {
        match k.locked() {
            Ok(false) => Ok(()),
            Ok(true) => self.unlock(k, vec![]),
            Err(e) => Err(failed("asking whether it is locked", &e)),
        }
    }

    /// Store `value` in the keyring when keys go there now. When it can't take it, keys go to
    /// the file from now on (`fallback`).
    fn put_in_keyring(&mut self, name: &str, value: &str) -> bool {
        let Some(k) = self.keyring() else { return false };
        let stored = self.unlocked(k).and_then(|()| match k.put(name, &label(name), value) {
            Ok(Answer::Done) => Ok(()),
            Ok(Answer::Declined) => Err(Fallback::Locked),
            Err(e) => Err(failed(&format!("storing {name}"), &e)),
        });
        match stored {
            Ok(()) => {
                self.in_keyring.get_or_insert_default().insert(name.to_string());
                true
            }
            Err(why) => {
                self.fallback = Some(why);
                false
            }
        }
    }

    /// Keep `value`: in the keyring when keys go there now, else in the keys file.
    fn keep(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        if self.put_in_keyring(name, value) {
            self.forget_in_file(name);
            return Ok(());
        }
        self.file.put(name, value)
    }

    /// A key the keyring has now leaves the keys file (which goes once it is empty). A file that
    /// can't be read fails the same way for every key: logged once.
    fn forget_in_file(&self, name: &str) {
        if self.file.exists()
            && let Err(e) = self.file.delete(name)
        {
            let e = format!("{e:#}");
            if self.file_trouble.borrow().as_ref() != Some(&e) {
                log::warn!("keys file: {e}");
                *self.file_trouble.borrow_mut() = Some(e);
            }
        }
    }

    /// Remove `name` wherever it is kept. Err: the keys file still has it. Ok(Some): it is out
    /// of use, but a copy stays in the keyring, and these words say so.
    fn remove(&mut self, name: &str) -> Result<Option<String>, String> {
        if self.file.exists() {
            self.file.delete(name).map_err(|e| not_removed(name, &e))?;
        }
        // One a read found is in it; one recorded there may be, even when a read didn't give it
        // back (the notice says so).
        let found = self.in_keyring.as_ref().is_some_and(|n| n.contains(name));
        let in_keyring = found || self.recorded.contains(name);
        // Out of use, as the user chose: no longer one the keyring should give back.
        self.recorded.remove(name);
        if !in_keyring {
            return Ok(None);
        }
        // The keyring is left alone, as the user chose, or there is none to ask and no copy was
        // seen in it this run: a copy, if there is one, is never read back into use, and is
        // removed at a start that reaches the keyring. Nothing went wrong to tell.
        if self.own_file || (self.keyring().is_none() && !found) {
            self.cleared.insert(name.to_string());
            return Ok(None);
        }
        let removed = match self.keyring() {
            Some(k) => self.unlocked(k).and_then(|()| match k.delete(name) {
                Ok(Removed::All) => Ok(true),
                Ok(Removed::CopyLeft) => Ok(false),
                Ok(Removed::Declined) => Err(Fallback::Locked),
                Err(e) => Err(failed(&format!("removing {name}"), &e)),
            }),
            None => Err(self.fallback.unwrap_or(Fallback::Failed)),
        };
        match removed {
            Ok(all) => {
                // The default collection's copy is gone.
                if let Some(n) = &mut self.in_keyring {
                    n.remove(name);
                }
                if all {
                    return Ok(None);
                }
            }
            // Only a keyring that is there can stop answering (without one, or when the user keeps
            // keys in the file, there is nothing to fall back from).
            Err(why) if self.keyring.is_some() => self.fallback = Some(why),
            Err(_) => {}
        }
        // Never read back into use; removed at a start that can reach it.
        self.cleared.insert(name.to_string());
        Ok(Some(still_in_keyring(name)))
    }

    /// Store what changed in `wanted` (every secret the config holds), remove what was cleared.
    /// Settings sent before the app took the last read (`loads_seen`) lack the keys it found, so
    /// nothing is removed for them: only a key the user typed is stored.
    fn sync(&mut self, wanted: BTreeMap<String, String>, loads_seen: u64) {
        let Some(mut values) = self.values.take() else {
            // The keys file couldn't be read: nothing is written over it.
            self.send(Report { problems: vec![super::NOT_KEPT.into()], ..Default::default() });
            return;
        };
        // A key changed before it was moved: the new one goes in instead.
        self.to_move.retain(|n, v| wanted.get(n) == Some(v));
        let mut problems = vec![];
        let mut moved = vec![];
        for (name, v) in &wanted {
            let unmoved = self.to_move.contains_key(name);
            if values.get(name) != Some(v) {
                if let Err(e) = self.keep(name, v) {
                    // The same words as when the start tried, so it is said once.
                    problems.push(if unmoved { stays_in_config(name, &e) } else { not_kept(name, &e) });
                    continue;
                }
                values.insert(name.clone(), v.clone());
            }
            if unmoved {
                self.to_move.remove(name);
                moved.push(name.clone());
            }
        }
        let cleared: Vec<String> = if loads_seen < self.loads {
            log::info!("keys: settings sent before the last read of the store; nothing removed");
            vec![]
        } else {
            values.keys().filter(|n| is_ours(n) && !wanted.contains_key(*n)).cloned().collect()
        };
        for name in cleared {
            match self.remove(&name) {
                Ok(said) => {
                    problems.extend(said);
                    values.remove(&name);
                }
                Err(p) => problems.push(p),
            }
        }
        self.cleared.retain(|n| !values.contains_key(n));
        self.values = Some(values.clone());
        // Each sync reports (also when all went well, which clears an earlier problem).
        self.send(Report { holds: Some(values), moved, problems, ..Default::default() });
    }
}

/// Keys the user cleared (`cleared`) that the keyring still had are left out of `values`, and
/// removed where that needs no prompt. A name stays in `cleared` until no copy is left.
fn forget_cleared(
    k: &Keyring,
    cleared: &mut BTreeSet<String>,
    recorded: &mut BTreeSet<String>,
    values: &mut BTreeMap<String, String>,
) {
    cleared.retain(|name| {
        values.remove(name);
        match k.delete_quietly(name) {
            Ok(gone) => {
                if gone {
                    log::info!("keyring: removed a copy of {name}, which was cleared");
                    // Not one the keyring should give back any more (config.toml's record
                    // loses it with the next report).
                    recorded.remove(name);
                }
                !gone
            }
            Err(e) => {
                log::warn!("keyring: removing a cleared copy of {name} failed ({e:#})");
                true
            }
        }
    });
}

/// Keys found in a collection that is no longer the default move into the default one (storing
/// there removes the other copy), so a collection that locks at each login isn't asked about at
/// every start. When that fails the copy where it is still counts: logged only.
fn move_to_default(k: &Keyring, values: &BTreeMap<String, String>) {
    let names = match k.elsewhere() {
        Ok(names) => names,
        Err(e) => {
            log::warn!("keyring: looking for keys in other collections: {e:#}");
            return;
        }
    };
    for name in names {
        let Some(v) = values.get(&name) else { continue };
        match k.put(&name, &label(&name), v) {
            Ok(Answer::Done) => log::info!("keyring: moved {name} into the default collection"),
            Ok(Answer::Declined) => log::info!("keyring: {name} stays in another collection"),
            Err(e) => log::warn!("keyring: moving {name} into the default collection: {e:#}"),
        }
    }
}

/// The keyring failed at `what`: logged in its own words (which never hold a key), and keys go
/// to the file for now.
fn failed(what: &str, e: &anyhow::Error) -> Fallback {
    log::warn!("keyring: {what}: {e:#}");
    Fallback::Failed
}

const NOT_ANSWERING: &str = "Your desktop's keyring didn't respond, so Lodestar keeps its keys in a private file for \
                             now. They move to the keyring on a later start";

/// How the problem of a "Keep keys in Lodestar's own file" that couldn't copy the keys starts.
const NOT_COPIED: &str = "Lodestar couldn't copy the keys into its keys file";

/// How the problem of a keys file that couldn't be read starts.
const UNREADABLE: &str = "Lodestar couldn't read its keys file";

/// The keys file couldn't be read: where it went wrong (never what the file says there). Keys
/// changed meanwhile go to the keyring when it is used (`to_keyring`); without it they can't be
/// kept.
fn unreadable(e: &anyhow::Error, to_keyring: bool) -> String {
    log::warn!("reading the keys file: {e:#}");
    unreadable_said(e, to_keyring)
}

/// [`unreadable`]'s words, without logging.
fn unreadable_said(e: &anyhow::Error, to_keyring: bool) -> String {
    if to_keyring {
        format!(
            "{UNREADABLE}: {e:#}. The keys in it can't be used until it is fixed; keys you change are kept in your \
             desktop's keyring"
        )
    } else {
        format!("{UNREADABLE}: {e:#}. Until it is fixed, keys you change are used only until Lodestar closes")
    }
}

fn stays_in_config(name: &str, e: &anyhow::Error) -> String {
    log::warn!("keeping {name} failed ({e:#})");
    format!("Lodestar couldn't save {} in its keys file ({e:#}), so it stays in config.toml for now", said(name))
}

fn not_kept(name: &str, e: &anyhow::Error) -> String {
    log::warn!("keeping {name} failed ({e:#})");
    format!("Lodestar couldn't save {} in its keys file ({e:#}), so it is used only until Lodestar closes", said(name))
}

fn not_removed(name: &str, e: &anyhow::Error) -> String {
    log::warn!("removing {name} failed ({e:#})");
    format!("Lodestar couldn't remove {} from its keys file ({e:#})", said(name))
}

fn still_in_keyring(name: &str) -> String {
    format!(
        "Lodestar couldn't remove {} from your desktop's keyring, so an old copy is still there. Lodestar won't \
         use it again, and you can remove it with the keyring's own program",
        said(name)
    )
}
