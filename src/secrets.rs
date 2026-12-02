//! Keys, tokens and passwords (API keys for artwork and metadata, the Steam Web API key,
//! RetroAchievements, the RomM server, add-on secrets) are kept out of config.toml: in the
//! desktop's keyring (`service`, the Secret Service API that KDE Wallet and GNOME Keyring
//! provide) or, on a desktop without one, in a private keys file (`file`).
//!
//! In memory the values stay where the rest of Lodestar reads them (`Config`'s fields), so every
//! user works as before; they are never written to config.toml (`#[serde(skip_serializing)]`).
//! A [`Keeper`] thread does every keyring call (an unlock waits for the user), and reports back:
//!
//! - At start it reads what is stored, moves the keys a keys file still holds to a keyring it
//!   can use now, and moves the keys an older config.toml still holds. A key leaves config.toml
//!   only once the store has it and gave it back (`Report::moved`); until then `Config::save`
//!   writes it back where it was.
//! - After that the app hands it every secret the config has whenever the settings are saved
//!   (`Keeper::sync`), and it stores what changed and removes what was cleared.
//! - A keyring that can't be used now (left locked, not answering) never leaves a key without a
//!   place: the keys file takes it until the keyring can (see worker.rs).

mod file;
mod service;
mod worker;

pub use service::Bus;

use crate::config::Config;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Changed keys that no store can take (the keys file couldn't be read).
pub const NOT_KEPT: &str = "Lodestar can't save keys right now, so keys you change are used only until Lodestar closes";

/// One of Lodestar's own secrets: its name in the keyring and keys file, what the keyring shows
/// for it, and where it sat in config.toml before (the config field has the same name).
pub struct Known {
    pub name: &'static str,
    pub label: &'static str,
    pub path: [&'static str; 2],
    get: fn(&Config) -> &Option<String>,
    slot: fn(&mut Config) -> &mut Option<String>,
}

macro_rules! known {
    ($name:literal, $label:literal, $section:ident . $field:ident) => {
        Known {
            name: $name,
            label: $label,
            path: [stringify!($section), stringify!($field)],
            get: |c| &c.$section.$field,
            slot: |c| &mut c.$section.$field,
        }
    };
}

pub const KNOWN: &[Known] = &[
    known!("steamgriddb-key", "SteamGridDB API key", metadata.steamgriddb_key),
    known!("igdb-client-id", "IGDB client ID", metadata.igdb_client_id),
    known!("igdb-client-secret", "IGDB client secret", metadata.igdb_client_secret),
    known!("thegamesdb-key", "TheGamesDB API key", metadata.thegamesdb_key),
    known!("steam-web-api-key", "Steam Web API key", achievements.steam_web_api_key),
    known!("retroachievements-api-key", "RetroAchievements Web API key", achievements.ra_api_key),
    known!("romm-token", "RomM API token", romm.token),
    known!("romm-username", "RomM username", romm.username),
    known!("romm-password", "RomM password", romm.password),
];

const ADDON_PREFIX: &str = "addon/";

/// The name of add-on `id`'s secret setting `key`.
pub fn addon_name(id: &str, key: &str) -> String {
    format!("{ADDON_PREFIX}{id}/{key}")
}

fn split_addon_name(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix(ADDON_PREFIX)?.split_once('/')
}

/// A name this Lodestar keeps (a newer version's secrets are left alone).
fn is_ours(name: &str) -> bool {
    KNOWN.iter().any(|k| k.name == name) || split_addon_name(name).is_some()
}

/// How a notice names secret `name`: "your Steam Web API key", "the foo add-on's token".
pub fn said(name: &str) -> String {
    match (KNOWN.iter().find(|k| k.name == name), split_addon_name(name)) {
        (Some(k), _) => format!("your {}", k.label),
        (None, Some((id, key))) => format!("the {id} add-on's {key}"),
        _ => name.to_string(),
    }
}

/// What the keyring shows for `name`.
pub fn label(name: &str) -> String {
    match (KNOWN.iter().find(|k| k.name == name), split_addon_name(name)) {
        (Some(k), _) => format!("Lodestar: {}", k.label),
        (None, Some((id, key))) => format!("Lodestar: {id} add-on, {key}"),
        _ => format!("Lodestar: {name}"),
    }
}

fn set(v: &str) -> bool {
    !v.trim().is_empty()
}

/// Every secret `c` holds, by name (blank ones left out).
pub fn in_config(c: &Config) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = KNOWN
        .iter()
        .filter_map(|k| (k.get)(c).as_ref().filter(|v| set(v)).map(|v| (k.name.to_string(), v.clone())))
        .collect();
    for (id, values) in &c.addons.secrets {
        for (key, v) in values.iter().filter(|(_, v)| set(v)) {
            out.insert(addon_name(id, key), v.clone());
        }
    }
    out
}

/// Put the stored `values` into `c` where it has nothing yet (a key typed in the meantime wins).
pub fn fill_config(c: &mut Config, values: &BTreeMap<String, String>) {
    for (name, v) in values {
        if let Some(k) = KNOWN.iter().find(|k| k.name == name) {
            let slot = (k.slot)(c);
            if slot.as_deref().is_none_or(|s| !set(s)) {
                *slot = Some(v.clone());
            }
        } else if let Some((id, key)) = split_addon_name(name) {
            let m = c.addons.secrets.entry(id.to_string()).or_default();
            if m.get(key).is_none_or(|s| !set(s)) {
                m.insert(key.to_string(), v.clone());
            }
        }
    }
}

/// Where secret `name` sat in config.toml.
fn toml_path(name: &str) -> Option<Vec<&str>> {
    if let Some(k) = KNOWN.iter().find(|k| k.name == name) {
        return Some(k.path.to_vec());
    }
    let (id, key) = split_addon_name(name)?;
    Some(vec!["addons", "settings", id, key])
}

/// Put `value` back at `name`'s place in a config table (a key not moved yet, `Config::save`).
pub fn put_in_table(t: &mut toml::Table, name: &str, value: &str) {
    let Some((last, parents)) = toml_path(name).and_then(|p| {
        let (l, ps) = p.split_last()?;
        Some((l.to_string(), ps.iter().map(|s| s.to_string()).collect::<Vec<_>>()))
    }) else {
        return;
    };
    let mut at = t;
    for p in parents {
        let entry = at.entry(p).or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let Some(next) = entry.as_table_mut() else { return };
        at = next;
    }
    at.insert(last, toml::Value::String(value.to_string()));
}

/// One line of config text, with the full key it sets, if any ("achievements",
/// "steam_web_api_key"), and the text after that key's `=`.
struct KeyLine<'a> {
    line: &'a str,
    key: Option<Vec<String>>,
    value: &'a str,
}

/// Config `text` line by line. Works on text that isn't valid TOML too: a line belongs to the
/// `[section]` above it.
fn key_lines(text: &str) -> Vec<KeyLine<'_>> {
    let mut section: Vec<String> = vec![];
    let mut out = vec![];
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        let mut key = None;
        let mut value = "";
        if let Some(h) = t.strip_prefix('[') {
            section = key_parts(h.strip_prefix('[').unwrap_or(h), ']').0;
        } else if !t.starts_with('#')
            && let (k, Some(rest)) = key_parts(t, '=')
        {
            key = Some(section.iter().cloned().chain(k).collect());
            value = rest;
        }
        out.push(KeyLine { line, key, value });
    }
    out
}

/// A line of config text without the secrets of `paths` it sets (None: drop the whole line).
/// A line that sets one is dropped; a hand-written inline table (`romm = { url = "…", password =
/// "…" }`) is written back without the secret fields. An inline table that isn't valid TOML and
/// names a secret field is dropped, since its value can't be told apart from the rest.
fn without_secrets<'a>(kl: &KeyLine<'a>, paths: &[Vec<&str>]) -> Option<std::borrow::Cow<'a, str>> {
    let line = std::borrow::Cow::Borrowed(kl.line);
    let Some(key) = &kl.key else { return Some(line) };
    let starts = |p: &Vec<&str>| p.len() >= key.len() && p.iter().zip(key).all(|(a, b)| a == b);
    let inside: Vec<&[&str]> = paths.iter().filter(|p| starts(p)).map(|p| &p[key.len()..]).collect();
    if inside.iter().any(|rest| rest.is_empty()) {
        return None;
    }
    if inside.is_empty() || !kl.value.trim_start().starts_with('{') {
        return Some(line);
    }
    let Some(mut table) = inline_table(kl.value) else {
        let named = inside.iter().any(|rest| rest.last().is_some_and(|field| kl.value.contains(field)));
        return (!named).then_some(line);
    };
    let removed = inside.iter().filter(|rest| take_path(&mut table, rest)).count();
    if removed == 0 {
        return Some(line);
    }
    // The key as written, then the table without the secrets, then the line's own ending.
    let body = kl.line.trim_end();
    let head = &body[..body.len() - kl.value.len()];
    let ending = &kl.line[body.len()..];
    Some(format!("{head} {}{ending}", toml::Value::Table(table)).into())
}

/// The table an inline-table value (`{ a = 1, b = { c = "d" } }`) holds; None for any other value.
fn inline_table(value: &str) -> Option<toml::Table> {
    let mut t = toml::from_str::<toml::Table>(&format!("v = {}", value.trim())).ok()?;
    match t.remove("v")? {
        toml::Value::Table(inner) => Some(inner),
        _ => None,
    }
}

/// The string values in `t` and the tables in it, with their keys below it.
fn string_leaves(t: &toml::Table) -> Vec<(Vec<String>, String)> {
    let mut out = vec![];
    for (k, v) in t {
        match v {
            toml::Value::String(s) => out.push((vec![k.clone()], s.clone())),
            toml::Value::Table(inner) => out.extend(string_leaves(inner).into_iter().map(|(mut p, s)| {
                p.insert(0, k.clone());
                (p, s)
            })),
            _ => {}
        }
    }
    out
}

/// Remove the value at `path` (keys below `t`); true when it was there.
fn take_path(t: &mut toml::Table, path: &[&str]) -> bool {
    let Some((last, parents)) = path.split_last() else { return false };
    let mut at = t;
    for p in parents {
        let Some(next) = at.get_mut(*p).and_then(toml::Value::as_table_mut) else { return false };
        at = next;
    }
    at.remove(*last).is_some()
}

/// config.toml `text` with the secrets `names` taken out (for `config.toml.bak`). Works on text
/// that isn't valid TOML too, line by line (`without_secrets`); for valid TOML that still holds
/// one in another shape, the table is written out without it.
pub fn strip_from_text(text: &str, names: &[String]) -> String {
    let paths: Vec<Vec<&str>> = names.iter().filter_map(|n| toml_path(n)).collect();
    let out: String = key_lines(text).iter().filter_map(|kl| without_secrets(kl, &paths)).collect();
    match toml::from_str::<toml::Table>(&out) {
        Ok(mut t) => {
            let removed = names.iter().filter(|n| take_from_table(&mut t, n)).count();
            if removed > 0 { toml::to_string_pretty(&t).unwrap_or(out) } else { out }
        }
        Err(_) => out,
    }
}

/// Secrets config.toml `text` holds that its settings didn't give (text that isn't valid TOML,
/// read as defaults): found line by line, put in `c` and counted as not moved yet, so they move
/// to the store like any others instead of being lost with the rest of the file. A
/// hand-written inline table's fields count as lines of their own.
///
/// Add-on settings are recovered the same way into `addons.settings`: which of them are secret
/// is known only once the add-ons are (`AddonsConfig::split_secrets` at start), and until then
/// saving writes them back like any add-on setting.
pub fn recover_from_text(c: &mut Config, text: &str) {
    for KeyLine { key, value, .. } in key_lines(text) {
        let Some(key) = key else { continue };
        let found: Vec<(Vec<String>, String)> = match inline_table(value) {
            Some(t) => string_leaves(&t)
                .into_iter()
                .filter(|(_, v)| set(v))
                .map(|(rest, v)| (key.iter().cloned().chain(rest).collect(), v))
                .collect(),
            None => string_value(value).map(|v| (key, v)).into_iter().collect(),
        };
        for (key, v) in found {
            recover(c, &key, v);
        }
    }
}

/// [`recover_from_text`] for one `key = "v"`.
fn recover(c: &mut Config, key: &[String], v: String) {
    if let Some(k) = KNOWN.iter().find(|k| k.path.iter().eq(key.iter())) {
        if crate::config::secret((k.get)(c)).is_none() {
            *(k.slot)(c) = Some(v.clone());
            c.secrets_in_file.add(k.name.to_string(), v);
        }
    } else if let [addons, settings, id, field] = key
        && addons == "addons"
        && settings == "settings"
    {
        c.addons.settings.entry(id.clone()).or_default().entry(field.clone()).or_insert(v);
    }
}

/// The text of a `key = "value"` line's value (a trailing comment allowed); None for anything
/// else, or a blank one.
fn string_value(value: &str) -> Option<String> {
    let t = toml::from_str::<toml::Table>(&format!("v = {}", value.trim())).ok()?;
    t.get("v").and_then(toml::Value::as_str).filter(|v| set(v)).map(str::to_string)
}

/// The parts of the TOML key at the start of `k`, up to `end` (`=` after a key, `]` after a
/// table header), and the text after `end` if it was found: `a. "b.c" .d = 1` → ["a", "b.c",
/// "d"] and " 1". Dots and `end` inside quotes are part of the name (an add-on id has dots).
fn key_parts(k: &str, end: char) -> (Vec<String>, Option<&str>) {
    let mut parts = vec![];
    let mut part = String::new();
    let mut quote = None;
    let mut chars = k.char_indices();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (Some('"'), '\\') => match chars.next() {
                Some((_, e @ ('"' | '\\'))) => part.push(e),
                Some((_, e)) => part.extend(['\\', e]),
                None => part.push(c),
            },
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => part.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, '.') => parts.push(std::mem::take(&mut part)),
            (None, _) if c == end => {
                parts.push(part);
                return (parts, Some(&k[i + c.len_utf8()..]));
            }
            (None, _) if c.is_whitespace() => {}
            (None, _) => part.push(c),
        }
    }
    parts.push(part);
    (parts, None)
}

/// Remove `name` from a config table; true when it was there.
fn take_from_table(t: &mut toml::Table, name: &str) -> bool {
    toml_path(name).is_some_and(|path| take_path(t, &path))
}

/// Secrets config.toml still holds, by name, until the store has taken them over
/// (`Config::secrets_in_file`). `Debug` shows only the names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Unmoved(BTreeMap<String, String>);

impl Unmoved {
    pub fn new(values: BTreeMap<String, String>) -> Unmoved {
        Unmoved(values)
    }

    pub fn add(&mut self, name: String, value: String) {
        self.0.insert(name, value);
    }

    /// The store has `name` now.
    pub fn moved(&mut self, name: &str) {
        self.0.remove(name);
    }

    pub fn values(&self) -> &BTreeMap<String, String> {
        &self.0
    }
}

impl std::fmt::Debug for Unmoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// Where the keys are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The desktop's keyring, by its everyday name when Lodestar knows it ("KDE Wallet").
    Keyring(Option<String>),
    /// The private keys file (the desktop has no keyring).
    File(PathBuf),
    /// The private keys file for now: the desktop's keyring can't be used at the moment
    /// (`why`). The keys move into it on a later start, or when Settings asks.
    FileForNow { path: PathBuf, why: Fallback },
}

/// Why the desktop's keyring isn't used now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// The user said no to unlocking it.
    Locked,
    /// It has no default collection yet (never set up); Settings offers to set it up.
    NotSetUp,
    /// It didn't answer, or answered with an error.
    Failed,
}

/// What the keeper says after a step. `Debug` shows the keys' names only.
#[derive(Clone, Default)]
pub struct Report {
    /// Where keys go now (None only when the keeper couldn't start).
    pub place: Option<Place>,
    /// The desktop is asking the user to unlock the keyring; a later report has the answer.
    pub waiting: bool,
    /// A (re)load finished: `holds` is what was read.
    pub loaded: bool,
    /// What the store holds now (None: unknown).
    pub holds: Option<BTreeMap<String, String>>,
    /// Secrets the store now holds that config.toml still had.
    pub moved: Vec<String>,
    /// Lodestar's names in the keyring, when keys go there and it was read
    /// (`Config::keys_in_keyring` keeps them).
    pub in_keyring: Option<BTreeSet<String>>,
    /// Keys the user cleared that a copy of may still be in the keyring (`Config::keys_cleared`
    /// keeps them).
    pub cleared: Option<BTreeSet<String>>,
    /// Plain words about what didn't work, for the user.
    pub problems: Vec<String>,
    /// Something to tell the user once (a keyring that stopped answering).
    pub notice: Option<String>,
}

impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Report")
            .field("place", &self.place)
            .field("waiting", &self.waiting)
            .field("loaded", &self.loaded)
            .field("holds", &self.holds.as_ref().map(|v| v.keys().collect::<Vec<_>>()))
            .field("moved", &self.moved)
            .field("in_keyring", &self.in_keyring)
            .field("cleared", &self.cleared)
            .field("problems", &self.problems)
            .field("notice", &self.notice)
            .finish()
    }
}

enum Job {
    Sync(BTreeMap<String, String>),
    /// Settings' button: unlock the keyring, set it up, or try it again.
    UseKeyring,
}

/// How a keeper starts.
pub struct Start {
    /// Where to look for a keyring (None: use the keys file, as with no keyring).
    pub bus: Option<Bus>,
    pub config_dir: PathBuf,
    /// The `application` attribute of the items ("lodestar").
    pub application: String,
    /// Secrets config.toml still holds, to move.
    pub from_config: BTreeMap<String, String>,
    /// The names config.toml says the keyring holds (`Config::keys_in_keyring`).
    pub recorded: BTreeSet<String>,
    /// Keys the user cleared that a copy of may still be in the keyring (`Config::keys_cleared`).
    pub cleared: BTreeSet<String>,
    /// Called after each report (the app's repaint).
    pub wake: Box<dyn Fn() + Send>,
}

/// The secrets thread: every store call happens there, never on the UI thread.
pub struct Keeper {
    jobs: Sender<Job>,
    reports: Receiver<Report>,
    /// Closed when the thread ends.
    done: Receiver<()>,
    /// Set when quitting stops waiting: from then on the thread leaves the keys file alone.
    handed_over: Arc<AtomicBool>,
}

impl Keeper {
    pub fn start(start: Start) -> Keeper {
        let (jobs, job_rx) = unbounded();
        let (report_tx, reports) = unbounded();
        let (done_tx, done) = crossbeam_channel::bounded::<()>(0);
        let failed = report_tx.clone();
        let handed_over = Arc::new(AtomicBool::new(false));
        let file = file::KeysFile::in_dir(&start.config_dir).until(handed_over.clone());
        let spawned = std::thread::Builder::new().name("secrets".into()).spawn(move || {
            let _done = done_tx;
            worker::run(start, file, &job_rx, &report_tx);
        });
        if let Err(e) = spawned {
            // Said like any other trouble, so nothing waits for a report that never comes.
            log::warn!("couldn't start the secrets thread: {e}");
            let _ = failed.send(Report { problems: vec![NOT_KEPT.into()], ..Default::default() });
        }
        Keeper { jobs, reports, done, handed_over }
    }

    /// Quitting: take no more jobs, and wait up to `timeout` for the ones handed over already.
    /// Returns whether they finished, and the reports not taken yet. From then on the keys file
    /// is the caller's: what the thread hadn't stored goes there (`keep_for_later`), and the
    /// thread, if it is still busy, changes the file no more.
    pub fn finish(self, timeout: Duration) -> (bool, Vec<Report>) {
        let Keeper { jobs, reports, done, handed_over } = self;
        drop(jobs);
        let finished = !matches!(done.recv_timeout(timeout), Err(crossbeam_channel::RecvTimeoutError::Timeout));
        handed_over.store(true, Ordering::SeqCst);
        (finished, reports.try_iter().collect())
    }

    /// Store what changed in `wanted` (every secret the config holds) and remove the ones that
    /// were cleared.
    pub fn sync(&self, wanted: BTreeMap<String, String>) {
        let _ = self.jobs.send(Job::Sync(wanted));
    }

    /// Use the keyring again: unlock it or set it up (the desktop asks), or look for it again
    /// after it didn't answer; then read it and move into it the keys kept in the file meanwhile.
    pub fn use_keyring(&self) {
        let _ = self.jobs.send(Job::UseKeyring);
    }

    /// Reports since the last call.
    pub fn reports(&self) -> Vec<Report> {
        self.reports.try_iter().collect()
    }

    /// Wait for the next report (command-line runs and tests).
    pub fn wait(&self, timeout: Duration) -> Option<Report> {
        self.reports.recv_timeout(timeout).ok()
    }
}

/// Copies a crash left in the settings folder `config_dir`: temporary files of config.toml, its
/// backup and the keys file that were written but never renamed. They are private, but may
/// hold keys.
pub fn remove_leftovers(config_dir: &Path) {
    crate::fsutil::remove_stale_temp_files(config_dir, &["config.toml", "config.toml.bak", file::FILE_NAME]);
}

/// Put `keys` in the keys file of `config_dir` (quitting before the store took them); the next
/// start moves them into the keyring.
pub fn keep_for_later(config_dir: &Path, keys: &BTreeMap<String, String>) -> anyhow::Result<()> {
    file::KeysFile::in_dir(config_dir).put_all(keys)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod service_tests;

#[cfg(test)]
mod guard_tests;
