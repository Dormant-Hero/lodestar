//! The keys file for desktops without a keyring: `secrets.toml` next to config.toml, readable
//! and writable by the user's account only (mode 0600), never part of config.toml itself.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "secrets.toml";

const HEADER: &str = "# Lodestar's keys and passwords. Only your account can read this file.\n";

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Contents {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

pub struct KeysFile {
    pub path: PathBuf,
}

impl KeysFile {
    pub fn in_dir(config_dir: &Path) -> KeysFile {
        KeysFile { path: config_dir.join(FILE_NAME) }
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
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
        let mut keys = self.read_all()?;
        keys.extend(values.iter().map(|(n, v)| (n.clone(), v.clone())));
        self.write_all(keys)?;
        let back = self.read_all()?;
        if values.iter().any(|(n, v)| back.get(n) != Some(v)) {
            bail!("{} gave back something else than was written", self.path.display());
        }
        Ok(())
    }

    /// Remove `name`; the file goes with its last key (so a keyring isn't asked to take in a
    /// file of nothing at the next start).
    pub fn delete(&self, name: &str) -> Result<()> {
        let mut keys = self.read_all()?;
        if keys.remove(name).is_none() {
            return Ok(());
        }
        if keys.is_empty() { self.remove() } else { self.write_all(keys) }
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
