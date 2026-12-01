//! The secrets thread (`Keeper`): finds the store, reads it, moves keys into it and keeps it in
//! step with the settings.

use super::file::KeysFile;
use super::service::{self, Answer, Keyring};
use super::{Job, Place, Report, Start, is_ours, label};
use crossbeam_channel::{Receiver, Sender};
use std::collections::BTreeMap;

enum Store {
    Keyring(Keyring),
    File,
}

struct Worker {
    /// None: a keyring is there but couldn't be opened (`problem` says why).
    store: Option<Store>,
    file: KeysFile,
    /// What the store holds, once read (None while the keyring is locked).
    values: Option<BTreeMap<String, String>>,
    /// Secrets config.toml still holds that aren't in the store yet.
    to_move: BTreeMap<String, String>,
    /// Why the store can't be used, when it can't.
    broken: Option<String>,
    reports: Sender<Report>,
    wake: Box<dyn Fn() + Send>,
}

pub(super) fn run(start: Start, jobs: &Receiver<Job>, reports: &Sender<Report>) {
    let file = KeysFile::in_dir(&start.config_dir);
    let (store, broken) = match &start.bus {
        None => (Some(Store::File), None),
        Some(bus) => match service::connect(bus) {
            // No bus at all, or nothing on it keeps secrets: the keys file.
            Err(e) => {
                log::info!("no session bus for a keyring ({e:#}); keys go to {}", file.path.display());
                (Some(Store::File), None)
            }
            Ok(None) => (Some(Store::File), None),
            Ok(Some(conn)) => match Keyring::open(conn, &start.application) {
                Ok(k) => (Some(Store::Keyring(k)), None),
                Err(e) => {
                    log::warn!("keyring: {e:#}");
                    (None, Some(format!("Lodestar couldn't open your desktop's keyring ({e:#})")))
                }
            },
        },
    };
    let mut w = Worker {
        store,
        file,
        values: None,
        to_move: start.from_config,
        broken,
        reports: reports.clone(),
        wake: start.wake,
    };
    w.load();
    for job in jobs {
        match job {
            Job::Sync(wanted) => w.sync(wanted),
            Job::Unlock => w.load(),
        }
    }
}

impl Worker {
    fn place(&self) -> Option<Place> {
        match self.store.as_ref()? {
            Store::Keyring(k) => Some(Place::Keyring(k.provider.clone())),
            Store::File => Some(Place::File(self.file.path.clone())),
        }
    }

    fn send(&self, mut r: Report) {
        r.place = self.place();
        if r.problem.is_none() {
            r.problem.clone_from(&self.broken);
        }
        let _ = self.reports.send(r);
        (self.wake)();
    }

    /// Read the store (unlocking a locked keyring first when there is something to read or
    /// move), then move what the keys file and config.toml still hold.
    fn load(&mut self) {
        let mut problems = vec![];
        let values = match &self.store {
            None => {
                self.send(Report::default());
                return;
            }
            Some(Store::File) => self.file.read_all().map_err(|e| unreadable(&e)),
            Some(Store::Keyring(k)) => {
                let locked = k.locked().unwrap_or(true);
                let needed = || k.has_items().unwrap_or(true) || !self.to_move.is_empty() || self.file.exists();
                if locked && needed() {
                    // Said first, so the app carries on while the desktop asks for the password.
                    self.send(Report { locked: true, ..Default::default() });
                    match k.unlock() {
                        Ok(Answer::Done) => {}
                        Ok(Answer::Declined) => {
                            self.send(Report {
                                locked: true,
                                problem: Some(STAYED_LOCKED.into()),
                                ..Default::default()
                            });
                            return;
                        }
                        Err(e) => {
                            let problem = Some(format!("Your keyring couldn't be unlocked ({e:#})"));
                            self.send(Report { locked: true, problem, ..Default::default() });
                            return;
                        }
                    }
                }
                if locked && !needed() {
                    // Nothing of Lodestar's in it: no password asked for now (saving a key asks).
                    Ok(BTreeMap::new())
                } else {
                    k.read_all().map_err(|e| {
                        log::warn!("keyring: reading: {e:#}");
                        "Lodestar couldn't read your keys from your desktop's keyring".to_string()
                    })
                }
            }
        };
        let mut values = match values {
            Ok(v) => v,
            Err(problem) => {
                log::warn!("{problem}");
                self.send(Report { problem: Some(problem), ..Default::default() });
                return;
            }
        };
        // A keyring that has appeared since the keys went to the file: they move there.
        if matches!(self.store, Some(Store::Keyring(_))) && self.file.exists() {
            match self.file.read_all() {
                Ok(in_file) => {
                    let mut all_moved = true;
                    for (name, v) in in_file {
                        match self.put(&name, &v) {
                            Ok(()) => {
                                values.insert(name, v);
                            }
                            Err(e) => {
                                all_moved = false;
                                problems.push(format!(
                                    "{} stayed in {} ({e:#})",
                                    label(&name),
                                    self.file.path.display()
                                ));
                            }
                        }
                    }
                    if all_moved && let Err(e) = self.file.remove() {
                        problems.push(format!("{e:#}"));
                    }
                }
                Err(e) => problems.push(unreadable(&e)),
            }
        }
        let mut moved = vec![];
        for (name, v) in std::mem::take(&mut self.to_move) {
            if values.get(&name) == Some(&v) {
                moved.push(name);
                continue;
            }
            match self.put(&name, &v) {
                Ok(()) => {
                    values.insert(name.clone(), v);
                    moved.push(name);
                }
                Err(e) => {
                    problems.push(format!("{} stays in config.toml for now ({e:#})", label(&name)));
                    self.to_move.insert(name, v);
                }
            }
        }
        self.values = Some(values.clone());
        let problem = (!problems.is_empty()).then(|| problems.join("; "));
        self.send(Report { loaded: Some(values), moved, problem, ..Default::default() });
    }

    /// Store `value` and read it back (a locked keyring is unlocked first).
    fn put(&self, name: &str, value: &str) -> anyhow::Result<()> {
        match &self.store {
            Some(Store::Keyring(k)) => {
                if k.locked()? && k.unlock()? == Answer::Declined {
                    anyhow::bail!("the keyring stayed locked");
                }
                k.put(name, &label(name), value)
            }
            Some(Store::File) => self.file.put(name, value),
            None => anyhow::bail!("no place to keep it"),
        }
    }

    fn delete(&self, name: &str) -> anyhow::Result<()> {
        match &self.store {
            Some(Store::Keyring(k)) => {
                if k.locked()? && k.unlock()? == Answer::Declined {
                    anyhow::bail!("the keyring stayed locked");
                }
                k.delete(name)
            }
            Some(Store::File) => self.file.delete(name),
            None => anyhow::bail!("no place to keep it"),
        }
    }

    fn sync(&mut self, wanted: BTreeMap<String, String>) {
        let Some(mut values) = self.values.take() else {
            // Locked (the user said no) or unusable: the change lasts until Lodestar closes.
            let problem = Some(match self.store {
                Some(Store::Keyring(_)) => format!("{STAYED_LOCKED}. Changed keys are used only until Lodestar closes"),
                _ => "Changed keys are used only until Lodestar closes".to_string(),
            });
            self.send(Report { locked: matches!(self.store, Some(Store::Keyring(_))), problem, ..Default::default() });
            return;
        };
        // A key changed before it was moved: the new one goes in instead.
        self.to_move.retain(|n, v| wanted.get(n) == Some(v));
        let mut problems = vec![];
        for (name, v) in &wanted {
            if values.get(name) != Some(v) {
                match self.put(name, v) {
                    Ok(()) => {
                        values.insert(name.clone(), v.clone());
                    }
                    Err(e) => problems.push(format!("{} wasn't saved ({e:#})", label(name))),
                }
            }
        }
        let cleared: Vec<String> = values.keys().filter(|n| is_ours(n) && !wanted.contains_key(*n)).cloned().collect();
        for name in cleared {
            match self.delete(&name) {
                Ok(()) => {
                    values.remove(&name);
                }
                Err(e) => problems.push(format!("{} wasn't removed ({e:#})", label(&name))),
            }
        }
        self.values = Some(values);
        if !problems.is_empty() {
            log::warn!("keys: {}", problems.join("; "));
        }
        // Each sync reports (also when all went well, which clears an earlier problem).
        self.send(Report { problem: (!problems.is_empty()).then(|| problems.join("; ")), ..Default::default() });
    }
}

const STAYED_LOCKED: &str = "Your keyring stayed locked, so Lodestar can't use the keys kept there";

/// The keys file couldn't be read: where it went wrong (never what the file says there).
fn unreadable(e: &anyhow::Error) -> String {
    log::warn!("reading the keys file: {e:#}");
    format!(
        "Lodestar couldn't read its keys file: {e:#}. Until it is fixed, keys you change are used only until Lodestar closes"
    )
}
