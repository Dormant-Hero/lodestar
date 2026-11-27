//! Which theme folder holds which identity.
//!
//! Everything Lodestar keeps per theme (and, later, the theme the player picked) is keyed by
//! the theme's identity. A theme folder can come from anyone, so files inside it never decide
//! which identity it gets; they only claim one (`[theme] id`). Lodestar's own record,
//! `theme-identities.toml` beside the themes folder, holds the decision, made once per folder
//! when the scan first sees it (or sees its claim or its import grant change):
//!
//! 1. built-ins are `lodestar.<key>` and need no entry;
//! 2. a folder Lodestar's importer wrote (an import grant, only ever written by Lodestar) gets
//!    `playnite.<package>`, when no other folder holds it. The one exception is the first run,
//!    which grants the folders an older Lodestar imported from their own records, and so also
//!    a folder copied in by hand before it ends: such grants are marked, and rebuilding one for
//!    its options reads only the copy kept in the folder itself, never a path its records name;
//! 3. else its `[theme] id`, when that is a valid claim and no other folder holds it;
//! 4. else `dir.<key>`.
//!
//! One identity, one folder: the folder already holding it keeps it, and of two newcomers the
//! lower key in byte order wins. So a fork, a second clone or a copy can never take the
//! original's stored choices. An entry never changes on its own; it is dropped when its
//! folder is gone, so a renamed or reinstalled theme claims its id again. A folder whose
//! theme.toml can't be read keeps its entry, so nobody else takes its identity meanwhile.

use super::load::{RECORD_LIMIT, read_text};
use super::{folders, ident};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

const FILE: &str = "theme-identities.toml";
/// Lodestar's import records, which name the package a folder was imported from.
const IMPORT_RECORD: &str = "playnite-import.toml";
const INSTALL_RECORD: &str = "install.toml";

/// The record is read, changed and written under this lock: the importer adds grants from its
/// worker while the UI thread may be scanning.
static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    identity: String,
    /// The `[theme] id` the folder claimed when this was decided.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    claim: String,
    /// The import grant it had when this was decided.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    grant: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Record {
    /// The first run (`assign`) isn't over: every listing so far was of a themes folder that run
    /// made, and an older Lodestar's imports may still be put back into it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    first_run_pending: bool,
    folders: BTreeMap<String, Entry>,
    /// Folders Lodestar's importer wrote: folder key → the package's id, normalised.
    grants: BTreeMap<String, String>,
    /// The grants the first run gave from the folders' own records (see the module docs).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    first_run_grants: BTreeSet<String>,
}

/// A folder as the scan found it.
pub struct Folder<'a> {
    pub key: &'a str,
    /// Its `[theme] id`.
    pub claim: &'a str,
    /// Its `[theme] origin`.
    pub origin: &'a str,
}

/// What a folder holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Decided {
    pub identity: String,
    /// Lodestar's importer wrote it, and its records still name that package.
    pub imported: bool,
    /// Why it didn't get the identity it asked for (another folder holds it).
    pub note: Option<String>,
}

pub struct Assigned {
    pub by_key: HashMap<String, Decided>,
    /// The record couldn't be read and was set aside: every import lost its grant until it is
    /// imported again.
    pub rebuilt: bool,
}

fn record_path(themes_dir: &Path) -> PathBuf {
    themes_dir.parent().unwrap_or(themes_dir).join(FILE)
}

/// `assign` for what the scan of the themes folder found (folders.rs).
pub fn assign_scanned(themes_dir: &Path, found: &[folders::Found], unreadable: &[folders::Unreadable]) -> Assigned {
    let list: Vec<Folder> =
        found.iter().map(|f| Folder { key: &f.key, claim: &f.meta.id, origin: &f.meta.origin }).collect();
    let keep: Vec<String> = unreadable.iter().filter_map(|u| u.key.clone()).collect();
    assign(themes_dir, &list, &keep)
}

/// Themes folders this run of Lodestar made (`make_themes_folder`).
static MADE: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());
/// Those of them the player hasn't been told about yet (`take_away_notice`).
static UNTOLD: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());

/// What the player is told when a themes folder had to be made while themes may be away.
pub const AWAY_NOTICE: &str = "Your themes folder wasn't there, so Lodestar made an empty one. If you didn't remove \
     it yourself, your themes may only be away (moved, or on a drive that isn't connected): put them back in it \
     before Lodestar starts again, so they keep their settings.";

/// Make the themes folder, when it isn't there, for a theme about to be written into it.
///
/// A folder that is missing may only be away (on a drive that isn't connected, or moved aside
/// for a restore), so until Lodestar starts again a listing of the folder made here says nothing
/// about the folders the record names: their entries and grants are kept, and the first run
/// waits for a listing of a folder that was there at start. That lasts until Lodestar starts
/// again, so the player is told (`AWAY_NOTICE`) when the record named themes or its first run
/// isn't over.
pub fn make_themes_folder(themes_dir: &Path) -> std::io::Result<()> {
    if let Some(parent) = themes_dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::create_dir(themes_dir) {
        Ok(()) => {
            MADE.lock().push(themes_dir.to_path_buf());
            let _guard = LOCK.lock();
            let rec = std::fs::read_to_string(record_path(themes_dir)).ok().and_then(|t| parse(&t));
            if rec.is_none_or(|r| !r.folders.is_empty() || r.first_run_pending) {
                UNTOLD.lock().push(themes_dir.to_path_buf());
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && themes_dir.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// Whether `themes_dir` was made while themes may be away and the player hasn't been told
/// yet (`AWAY_NOTICE`); true once.
pub fn take_away_notice(themes_dir: &Path) -> bool {
    let mut untold = UNTOLD.lock();
    let before = untold.len();
    untold.retain(|d| d != themes_dir);
    untold.len() != before
}

/// A new start of Lodestar, for tests: one that didn't make `themes_dir`.
#[cfg(test)]
pub fn restart(themes_dir: &Path) {
    MADE.lock().retain(|d| d != themes_dir);
}

/// Decide the identity of every folder found (`folders`), keeping the entries of folders that
/// can't be read at the moment (`unreadable`). Writes the record when an entry changed.
///
/// Only ever called with a listing that succeeded: a folder the scan doesn't show is taken to be
/// gone and its entry is dropped, unless this run made the themes folder.
pub fn assign(themes_dir: &Path, folders: &[Folder], unreadable: &[String]) -> Assigned {
    let made = MADE.lock().iter().any(|d| d == themes_dir);
    let _guard = LOCK.lock();
    let path = record_path(themes_dir);
    let (mut rec, missing, rebuilt) = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Record::default(), true, false),
        Ok(text) => match parse(&text) {
            Some(r) => (r, false, false),
            None => (set_aside(&path), false, true),
        },
        Err(e) => {
            log::warn!("{}: {e}", path.display());
            (set_aside(&path), false, true)
        }
    };
    let first_run = missing || rec.first_run_pending;
    let before = rec.clone();
    let present = |k: &str| made || folders.iter().any(|f| f.key == k) || unreadable.iter().any(|u| u == k);
    rec.folders.retain(|k, _| present(k));
    rec.grants.retain(|k, _| present(k));
    if first_run {
        // Themes imported before this record existed: the folders 0.18's importer wrote. A
        // themes folder this run made holds only what was put back or written since (a .zip
        // comes without import records), so there the first run goes on until a listing of a
        // folder that was there at start. A folder copied in by hand meanwhile can't be told
        // from such an import, which is why these grants are marked.
        for f in folders.iter().filter(|f| f.origin == "playnite") {
            if let Some(raw) = package_of(&themes_dir.join(f.key)) {
                rec.grants.insert(f.key.to_string(), raw);
                rec.first_run_grants.insert(f.key.to_string());
            }
        }
        rec.first_run_pending = made;
    }
    // A grant holds only while the folder's own records still name the same package.
    let found_keys: Vec<&str> = folders.iter().map(|f| f.key).collect();
    rec.grants.retain(|k, raw| {
        !found_keys.contains(&k.as_str()) || package_of(&themes_dir.join(k)).as_deref() == Some(raw.as_str())
    });
    let Record { grants, first_run_grants, .. } = &mut rec;
    first_run_grants.retain(|k| grants.contains_key(k));
    let mut sorted: Vec<&Folder> = folders.iter().collect();
    sorted.sort_by(|a, b| a.key.as_bytes().cmp(b.key.as_bytes()));
    for f in sorted {
        let grant = rec.grants.get(f.key).cloned().unwrap_or_default();
        if rec.folders.get(f.key).is_some_and(|e| e.claim == f.claim && e.grant == grant) {
            continue;
        }
        let free = |id: &str| holder(&rec, f.key, id).is_none();
        let identity =
            wanted(f, &grant).into_iter().find(|id| free(id)).unwrap_or_else(|| ident::folder_identity(f.key));
        rec.folders.insert(f.key.to_string(), Entry { identity, claim: f.claim.to_string(), grant });
    }
    if rec != before || missing || rebuilt {
        write(&path, &rec);
    }
    let by_key = folders
        .iter()
        .filter_map(|f| {
            let e = rec.folders.get(f.key)?;
            let imported = rec.grants.contains_key(f.key);
            Some((f.key.to_string(), Decided { identity: e.identity.clone(), imported, note: note(&rec, f, e) }))
        })
        .collect();
    Assigned { by_key, rebuilt }
}

/// The identities a folder asks for, best first: its import's, then its own claim.
fn wanted(f: &Folder, grant: &str) -> Vec<String> {
    let mut out = vec![];
    if !grant.is_empty() {
        out.push(ident::playnite_identity(grant));
    }
    if ident::is_claim(f.claim) {
        out.push(f.claim.to_string());
    }
    out
}

/// The folder other than `key` that holds `identity`.
fn holder<'a>(rec: &'a Record, key: &str, identity: &str) -> Option<&'a str> {
    rec.folders.iter().find(|(k, e)| *k != key && e.identity == identity).map(|(k, _)| k.as_str())
}

/// Why a folder got `dir.<key>` although it asked for another identity.
fn note(rec: &Record, f: &Folder, e: &Entry) -> Option<String> {
    if e.identity != ident::folder_identity(f.key) {
        return None;
    }
    if let Some(other) = wanted(f, &e.grant).iter().find_map(|id| holder(rec, f.key, id)) {
        return Some(format!(
            "The theme in folder “{}” uses the id of the one in folder “{other}”, so its choices are kept apart",
            f.key
        ));
    }
    (!f.claim.is_empty() && !ident::is_claim(f.claim)).then(|| {
        format!(
            "Its id “{}” can't be used: ids are made of a–z, 0–9, ., _ and -, and lodestar., playnite. and dir. are Lodestar's own",
            f.claim
        )
    })
}

/// Run at every start, before any theme folder is listed. A new install (Lodestar has no library
/// here yet) starts its record empty at once: only an older Lodestar that ran here can have
/// left imports without grants, and whatever is put into the themes folder from now on, a
/// shared .zip or a folder copied in by hand, is nobody's import, whatever records it carries.
pub fn start(paths: &crate::config::Paths) {
    let path = record_path(&paths.themes_dir());
    let _guard = LOCK.lock();
    if !paths.db_file().exists()
        && std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        write(&path, &Record::default());
    }
}

/// No record yet, or its first run isn't over (an import or a query from the command line
/// before the window listed the themes): the grants older versions' imports get on the first run
/// have to be written before anything reads or adds to them. A themes folder that can't be
/// listed decides nothing, so the next scan that succeeds still makes the first run. Which
/// folders a run made is known to that process only, so another Lodestar running meanwhile (a
/// command line query) ends a pending first run while the window that made the folder is open.
fn ensure_record(themes_dir: &Path) {
    let path = record_path(themes_dir);
    let first_run = match std::fs::symlink_metadata(&path) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(_) => std::fs::read_to_string(&path).ok().and_then(|t| parse(&t)).is_some_and(|r| r.first_run_pending),
    };
    if first_run && let Ok((found, unreadable)) = folders::scan(themes_dir) {
        assign_scanned(themes_dir, &found, &unreadable);
    }
}

/// Record that Lodestar's importer wrote folder `key` from the package `raw` (its `Id`). A
/// `rebuild` (an import from the folder's own kept copy, for its options) keeps the grant
/// marked as the first run's when it was: it was made from that same copy.
pub fn grant_import(themes_dir: &Path, key: &str, raw: &str, rebuild: bool) {
    let raw = ident::norm(raw);
    if raw.is_empty() {
        return;
    }
    ensure_record(themes_dir);
    let path = record_path(themes_dir);
    let _guard = LOCK.lock();
    let mut rec = match std::fs::read_to_string(&path) {
        Ok(text) => match parse(&text) {
            Some(r) => r,
            // The next scan sets it aside; a grant written into it now would be lost anyway.
            None => return,
        },
        // Never written over: the grants it holds would be lost.
        Err(e) => return log::warn!("{}: {e}", path.display()),
    };
    rec.grants.insert(key.to_string(), raw);
    if !rebuild {
        rec.first_run_grants.remove(key);
    }
    write(&path, &rec);
}

/// The package folder `key` was imported from, when Lodestar's importer wrote it and its
/// records still say so. Lodestar treats a folder as its own import only then: a clone can
/// carry every record file an import has.
pub fn import_grant(themes_dir: &Path, key: &str) -> Option<String> {
    ensure_record(themes_dir);
    let _guard = LOCK.lock();
    let rec = parse(&std::fs::read_to_string(record_path(themes_dir)).ok()?)?;
    let raw = rec.grants.get(key)?;
    (package_of(&themes_dir.join(key)).as_deref() == Some(raw.as_str())).then(|| raw.clone())
}

/// Whether folder `key`'s import grant was given by the first run, from the folder's own
/// records, rather than written by Lodestar's importer.
pub fn first_run_grant(themes_dir: &Path, key: &str) -> bool {
    let _guard = LOCK.lock();
    std::fs::read_to_string(record_path(themes_dir))
        .ok()
        .and_then(|t| parse(&t))
        .is_some_and(|r| r.first_run_grants.contains(key))
}

/// The package a folder's import records name: `playnite_id` of its import record, else the
/// id of a Playnite list install. A record that can't be read counts as none.
fn package_of(dir: &Path) -> Option<String> {
    let table = |rel: &str| read_text(dir, rel, RECORD_LIMIT).ok().and_then(|t| toml::from_str::<Table>(&t).ok());
    let import = table(IMPORT_RECORD).and_then(|t| t.get("playnite_id").and_then(Value::as_str).map(str::to_string));
    let raw = import.filter(|s| !s.trim().is_empty()).or_else(|| {
        let t = table(INSTALL_RECORD)?;
        (t.get("index").and_then(Value::as_str) == Some("playnite"))
            .then(|| t.get("id").and_then(Value::as_str).map(str::to_string))?
    })?;
    Some(ident::norm(&raw)).filter(|n| !n.is_empty())
}

/// The record, entry by entry: an entry of the wrong shape is left out (its folder is decided
/// again). None when the file isn't TOML at all.
fn parse(text: &str) -> Option<Record> {
    let t: Table = toml::from_str(text).ok()?;
    let mut rec = Record {
        first_run_pending: t.get("first_run_pending").and_then(Value::as_bool).unwrap_or(false),
        ..Record::default()
    };
    if let Some(Value::Table(folders)) = t.get("folders") {
        for (k, v) in folders {
            if let Ok(e) = Entry::deserialize(v.clone()) {
                rec.folders.insert(k.clone(), e);
            }
        }
    }
    if let Some(Value::Table(grants)) = t.get("grants") {
        for (k, v) in grants {
            if let Some(s) = v.as_str() {
                rec.grants.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(Value::Array(marked)) = t.get("first_run_grants") {
        rec.first_run_grants.extend(marked.iter().filter_map(Value::as_str).map(str::to_string));
    }
    Some(rec)
}

/// Keep a damaged record for the player (`…damaged-<time>`) and start an empty one.
fn set_aside(path: &Path) -> Record {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let aside = path.with_file_name(format!("{FILE}.damaged-{secs}"));
    if let Err(e) = std::fs::rename(path, &aside) {
        log::warn!("couldn't set {} aside: {e}", path.display());
    }
    log::warn!("theme identities were damaged and have been rebuilt ({} kept)", aside.display());
    Record::default()
}

fn write(path: &Path, rec: &Record) {
    let text = match toml::to_string(rec) {
        Ok(t) => t,
        Err(e) => return log::warn!("theme identities: {e}"),
    };
    if let Some(dir) = path.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        return log::warn!("{}: {e}", dir.display());
    }
    if let Err(e) = crate::fsutil::write_atomic(path, text.as_bytes()) {
        log::warn!("{}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests;
