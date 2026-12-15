//! The keys file for desktops without a keyring: `secrets.toml` next to config.toml, readable
//! and writable by the user's account only (mode 0600), never part of config.toml itself.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const FILE_NAME: &str = "secrets.toml";

/// An empty file next to the keys file while the user keeps keys in it rather than the keyring
/// (Settings' "Keep keys in Lodestar's own file"). `Config::private_file_only` says so too, but
/// a config.toml that can't be read gives the defaults, and the keys file would then be moved
/// into the keyring the user turned away from.
const CHOSEN_NAME: &str = "secrets.chosen";

/// The empty file writers of the keys file lock (`KeysFile::changing`).
const LOCK_NAME: &str = ".secrets.lock";

const HEADER: &str = "# Lodestar's keys and passwords. Only your account can read this file.\n";

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Contents {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

pub struct KeysFile {
    pub path: PathBuf,
    /// Set once this writer has handed the file over (the secrets thread, when quitting stops
    /// waiting for it): a change it makes later would go over what the quitting app wrote.
    handed_over: Arc<AtomicBool>,
}

impl KeysFile {
    pub fn in_dir(config_dir: &Path) -> KeysFile {
        KeysFile { path: config_dir.join(FILE_NAME), handed_over: Default::default() }
    }

    /// This writer changes nothing more once `handed_over` is set.
    pub fn until(mut self, handed_over: Arc<AtomicBool>) -> KeysFile {
        self.handed_over = handed_over;
        self
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// The user chose to keep keys in this file (see [`CHOSEN_NAME`]).
    pub fn chosen(&self) -> bool {
        self.path.with_file_name(CHOSEN_NAME).exists()
    }

    /// Note (or forget) the choice to keep keys in this file.
    pub fn choose(&self, chosen: bool) -> Result<()> {
        let path = self.path.with_file_name(CHOSEN_NAME);
        let done = if chosen {
            crate::fsutil::write_atomic_private(&path, b"")
        } else {
            std::fs::remove_file(&path)
                .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        };
        done.with_context(|| format!("{} {}", if chosen { "writing" } else { "removing" }, path.display()))
    }

    /// Every value in the file (empty when there is no file). A file that others could read
    /// (copied in by hand, say) is made private first. A file that isn't valid is reported by
    /// the line it goes wrong on, never by what that line says: it may hold a key.
    pub fn read_all(&self) -> Result<BTreeMap<String, String>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", self.path.display())),
        };
        if let Ok(meta) = std::fs::metadata(&self.path)
            && meta.permissions().mode() & 0o077 != 0
        {
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        match toml::from_str::<Contents>(&text) {
            Ok(c) => Ok(c.keys),
            Err(e) => Err(anyhow!(self.invalid(&text, &e))),
        }
    }

    /// "line 4 of …/secrets.toml isn't valid". The parser's own message quotes the line (a
    /// duplicate key's line holds its value), so only its position is taken from it.
    fn invalid(&self, text: &str, e: &toml::de::Error) -> String {
        match e.span() {
            Some(span) => {
                let before = &text.as_bytes()[..span.start.min(text.len())];
                let line = before.iter().filter(|b| **b == b'\n').count() + 1;
                format!("line {line} of {} isn't valid", self.path.display())
            }
            None => format!("{} isn't valid", self.path.display()),
        }
    }

    fn write_all(&self, keys: BTreeMap<String, String>) -> Result<()> {
        #[cfg(test)]
        let keys = tests::as_the_disk_keeps_it(keys);
        let text = format!("{HEADER}{}", toml::to_string(&Contents { keys })?);
        crate::fsutil::write_atomic_private(&self.path, text.as_bytes())
            .with_context(|| format!("writing {}", self.path.display()))
    }

    /// Store `value` under `name` and read it back.
    pub fn put(&self, name: &str, value: &str) -> Result<()> {
        self.put_all(&BTreeMap::from([(name.to_string(), value.to_string())]))
    }

    /// Store `values` (replacing those names) and read them back.
    pub fn put_all(&self, values: &BTreeMap<String, String>) -> Result<()> {
        self.changing(|| {
            let mut keys = self.read_all()?;
            keys.extend(values.iter().map(|(n, v)| (n.clone(), v.clone())));
            self.write_all(keys)?;
            let back = self.read_all()?;
            if values.iter().any(|(n, v)| back.get(n) != Some(v)) {
                bail!("{} gave back something else than was written", self.path.display());
            }
            Ok(())
        })
    }

    /// Remove `name`; the file goes with its last key (so a keyring isn't asked to take in a
    /// file of nothing at the next start).
    pub fn delete(&self, name: &str) -> Result<()> {
        self.changing(|| {
            let mut keys = self.read_all()?;
            if keys.remove(name).is_none() {
                return Ok(());
            }
            if keys.is_empty() { self.remove() } else { self.write_all(keys) }
        })
    }

    /// Run `change` (read, change, write) holding a lock, so two writers (the secrets thread and
    /// the quitting app) never lose each other's keys.
    fn changing(&self, change: impl FnOnce() -> Result<()>) -> Result<()> {
        let dir = self.path.parent().ok_or_else(|| anyhow!("{} has no folder", self.path.display()))?;
        crate::fsutil::create_private_dir(dir).with_context(|| format!("creating {}", dir.display()))?;
        let _lock = lock_in(dir);
        if self.handed_over.load(Ordering::SeqCst) {
            bail!("Lodestar is closing, and the keys it hadn't stored yet are already kept");
        }
        change()
    }

    fn remove(&self) -> Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("removing {}", self.path.display()))
            }
            _ => Ok(()),
        }
    }
}

/// Lock the keys file's own lock file in `dir`, held until the file is dropped. It is opened
/// for writing: on an NFS home an exclusive lock needs that. Where locking doesn't work at all,
/// writers go ahead without it (said once in the log), so a key still has somewhere to go.
fn lock_in(dir: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = dir.join(LOCK_NAME);
    let locked = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .and_then(|f| {
            #[cfg(test)]
            if tests::LOCK_FAILS.take() {
                return Err(std::io::ErrorKind::Unsupported.into());
            }
            f.lock()?;
            Ok(f)
        });
    match locked {
        Ok(f) => Some(f),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                log::warn!("keys file: {} can't be locked ({e}), so writes go ahead without it", path.display());
            }
            None
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// The next write on this thread lands changed, as on a disk that doesn't keep what it
        /// was given.
        pub static CHANGE_NEXT_WRITE: Cell<bool> = const { Cell::new(false) };
        /// The next lock on this thread fails, as where the file system can't lock.
        pub static LOCK_FAILS: Cell<bool> = const { Cell::new(false) };
    }

    pub fn as_the_disk_keeps_it(mut keys: BTreeMap<String, String>) -> BTreeMap<String, String> {
        if CHANGE_NEXT_WRITE.take() {
            keys.values_mut().for_each(|v| v.push('?'));
        }
        keys
    }

    /// A key the file doesn't give back as written isn't counted as kept.
    #[test]
    fn a_write_that_lands_changed_is_caught() {
        let dir = tempfile::tempdir().unwrap();
        let f = KeysFile::in_dir(dir.path());
        CHANGE_NEXT_WRITE.set(true);
        let e = f.put("steam-web-api-key", "TESTKEY123").unwrap_err();
        assert!(format!("{e:#}").contains("gave back something else"), "{e:#}");
        assert!(!format!("{e:#}").contains("TESTKEY"), "{e:#}");
        f.put("steam-web-api-key", "TESTKEY123").unwrap();
    }

    /// Writers lock a private file of their own, opened for writing; where that can't be
    /// locked, the key is kept all the same.
    #[test]
    fn keys_are_kept_where_the_folder_cannot_be_locked() {
        let dir = tempfile::tempdir().unwrap();
        let f = KeysFile::in_dir(dir.path());
        f.put("steam-web-api-key", "TESTKEY123").unwrap();
        let lock = dir.path().join(LOCK_NAME);
        assert_eq!(std::fs::metadata(&lock).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&lock).unwrap(), b"");
        LOCK_FAILS.set(true);
        f.put("romm-token", "TESTKEY-rmm").unwrap();
        assert!(!LOCK_FAILS.get(), "the lock was tried");
        let keys = f.read_all().unwrap();
        assert_eq!(keys.get("romm-token").map(String::as_str), Some("TESTKEY-rmm"));
    }
}
