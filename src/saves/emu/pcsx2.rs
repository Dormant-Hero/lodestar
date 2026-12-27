//! PCSX2's memory cards: which there are, by its settings and what is in its folder for them.

use super::ps2card::{self, Card, Save};
use crate::emulation::detect::Emulator;
use crate::emulation::registry::Registry;
use crate::emulation::roots;
use std::path::{Path, PathBuf};

/// The emulator's id in `emulation::defs`.
pub const ID: &str = "pcsx2";
/// Its settings files are never this large.
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// More files than this aren't looked at in one folder.
const MAX_LISTED: usize = 1000;
/// What a card kept as a folder has in it.
const FOLDER_CARD: &str = "_pcsx2_superblock";

/// Which card files its settings name. No other line is kept: they also hold a login.
#[derive(Default)]
struct Settings {
    /// `[Folders] MemoryCards`.
    folder: Option<String>,
    /// `[MemoryCards] <slot>_Filename`, by slot in lower case ("slot1").
    slots: Vec<(String, String)>,
}

/// The first of two equal keys counts, and neither their case nor a section's.
fn settings(file: &Path) -> Settings {
    let mut out = Settings::default();
    if !std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return out;
    }
    let Ok(bytes) = std::fs::read(file) else { return out };
    let mut section = String::new();
    for line in String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            section = s.trim().to_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=').filter(|_| !line.starts_with([';', '#'])) else { continue };
        let (k, v) = (k.trim().to_lowercase(), v.trim());
        match (section.as_str(), k.strip_suffix("_filename")) {
            ("folders", _) if k == "memorycards" && !v.is_empty() => {
                out.folder.get_or_insert_with(|| v.to_string());
            }
            ("memorycards", Some(slot)) if !out.slots.iter().any(|(s, _)| s == slot) => {
                out.slots.push((slot.to_string(), v.to_string()));
            }
            _ => {}
        }
    }
    out
}

/// What is on a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum On {
    /// Its saves. None: they can't be told.
    Saves(Option<Vec<Save>>),
    /// Nothing, or it isn't there (any more).
    Nothing,
    /// It is a folder with a file for each save, which isn't backed up. Its saves' folders.
    Folder(Vec<String>),
}

/// A memory card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFile {
    /// Links followed.
    pub path: PathBuf,
    /// "PCSX2 memory card 1", "PCSX2 memory card (Quest)".
    pub name: String,
    pub on: On,
}

/// What is at `path`; None: something else than a card.
fn look(path: &Path) -> Option<On> {
    let Ok(m) = std::fs::symlink_metadata(path) else { return Some(On::Nothing) };
    if m.is_dir() {
        let folders = std::fs::read_dir(path).ok().filter(|_| path.join(FOLDER_CARD).is_file())?;
        let names = folders.flatten().take(MAX_LISTED).filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
        let mut names: Vec<String> = names.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        return Some(On::Folder(names));
    }
    if !m.is_file() {
        return None;
    }
    match ps2card::read_file(path) {
        Ok(Card::Saves(v)) => Some(On::Saves(v)),
        Ok(Card::Blank) => Some(On::Nothing),
        Ok(Card::Not) => None,
        Err(_) => Some(On::Saves(None)),
    }
}

/// The files (and folders) of `dir` by name, no links.
fn listed(dir: &Path) -> Vec<PathBuf> {
    let there = std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_LISTED);
    let mut v: Vec<PathBuf> =
        there.filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink())).map(|e| e.path()).collect();
    v.sort();
    v
}

fn has_ending(p: &Path, of: &[&str]) -> bool {
    p.extension().is_some_and(|e| of.iter().any(|o| e.eq_ignore_ascii_case(o)))
}

/// The cards of one install: those its slots name (also of a slot that is off), those a game's own settings
/// name, and the others in its card folder.
fn cards_of(emu: &Emulator, home: &Path) -> Vec<CardFile> {
    let Some(user) = roots::user_dir(emu, home).map(|u| u.path) else { return vec![] };
    let main = settings(&user.join("inis/PCSX2.ini"));
    let folder = super::real(&user.join(main.folder.as_deref().unwrap_or("memcards")));
    let mut named: Vec<(PathBuf, String)> = vec![];
    let slot = |n: &str| {
        let set = main.slots.iter().find(|(s, _)| s == &format!("slot{n}")).map(|(_, f)| f.clone());
        set.unwrap_or_else(|| format!("Mcd00{n}.ps2"))
    };
    named.extend(["1", "2"].map(|n| (PathBuf::from(slot(n)), format!("PCSX2 memory card {n}"))));
    // (Multitap slots, and games with a card of their own.)
    let own = listed(&user.join("gamesettings")).into_iter().filter(|p| has_ending(p, &["ini"]));
    let others = main.slots.into_iter().chain(own.flat_map(|p| settings(&p).slots)).map(|(_, f)| PathBuf::from(f));
    let there = listed(&folder).into_iter().filter(|p| has_ending(p, &["ps2", "mc2", "bin"]));
    named.extend(others.chain(there).map(|f| {
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        (f, format!("PCSX2 memory card ({stem})"))
    }));
    let mut out: Vec<CardFile> = vec![];
    for (file, name) in named.into_iter().filter(|(f, _)| !f.as_os_str().is_empty()) {
        let path = super::real(&folder.join(file));
        // (A backup names its file in plain text.)
        if path.to_str().is_none() || path.file_name().is_none() || out.iter().any(|c| c.path == path) {
            continue;
        }
        if let Some(on) = look(&path) {
            out.push(CardFile { path, name, on });
        }
    }
    out
}

/// The cards of every PCSX2 here, each file once. Reads its settings and the cards' lists of saves.
pub fn cards(reg: &Registry) -> Vec<CardFile> {
    let mut out: Vec<CardFile> = vec![];
    for emu in reg.emulators.iter().filter(|e| e.def == ID) {
        for mut c in cards_of(emu, &reg.home) {
            if out.iter().any(|o| o.path == c.path) {
                continue;
            }
            // (Two installs, each with a card 1.)
            if out.iter().any(|o| o.name == c.name) && !emu.how.is_empty() {
                c.name = format!("{} ({})", c.name, emu.how);
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests;
