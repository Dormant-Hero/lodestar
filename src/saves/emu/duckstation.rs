//! Where DuckStation keeps its games' saves (its `system.cpp`, `settings.cpp` and `core.cpp`, read December 2026):
//! on memory cards, `<name>_<slot>.mcd` in its folder for them. Usually each game has its own, called what
//! DuckStation's list of games calls it. That list can't always be read (an AppImage has it inside), so such a card is
//! told by the saves on it, which have their game's number. A player can have all games share one card instead.

use super::saver::{Saver, Way, settings};
use super::{By, SaveFile, Saves, Told, Unplaced, ps1card, real};
use crate::emulation::{registry, roots};
use crate::scan::emulation::{identify, names};
use std::path::{Path, PathBuf};

const NAME: &str = "DuckStation";

pub const SAVER: Saver = Saver { id: "duckstation", name: NAME, program: "duckstation", place };

/// Said before a restore.
const LOADS_STATE: &str = "This game starts with an argument that has DuckStation load a save state, which can bring \
                           back other progress than the restored saves. To start from them, take that argument out \
                           first.";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| w == "-dataroot")?;
    let unknown = || Unplaced::Number(way.emu.name.clone());
    let own = roots::user_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    let general = own.join("settings.ini");
    let numbers = numbers(way);
    let [folder, games] = settings(&general, [("MemoryCards", "Directory"), ("Folders", "GameSettings")]);
    let folder = folder.filter(|v| !v.is_empty()).map(|v| own.join(v));
    if folder.as_ref().is_some_and(|d| !d.is_dir() && !d.parent().is_some_and(Path::is_dir)) {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    let dir = real(&folder.unwrap_or_else(|| own.join("memcards")));
    let games = own.join(games.filter(|v| !v.is_empty()).unwrap_or_else(|| "gamesettings".into()));
    let mut left = Ok(());
    for slot in ["1", "2"] {
        let key = format!("Card{slot}Type");
        // (All discs of a game have the first one's settings.)
        let mut set = None;
        for file in numbers.iter().map(|n| games.join(format!("{n}.ini"))).chain([general.clone()]) {
            let [v] = way.settings(&file, [("MemoryCards", key.as_str())])?;
            set = set.or(v);
        }
        let usual = if slot == "1" { "PerGameTitle" } else { "None" };
        let mut named = |name: &str| {
            let file = PathBuf::from(format!("{}_{slot}.mcd", clean(name)));
            out.files.push(SaveFile { dir: dir.clone(), file, core: NAME });
        };
        match kind(set.as_deref()).unwrap_or(usual) {
            "Shared" => left = Err(Unplaced::Shared(way.emu.name.clone())),
            // (Without a number, both of these are the shared card.)
            "PerGame" | "PerGameTitle" if numbers.is_empty() => left = Err(unknown()),
            "PerGame" => numbers.iter().for_each(|n| named(n)),
            "PerGameFileTitle" => {
                let discs = registry::disc_files(way.profile, way.e).into_iter().map(|(_, p)| p);
                let files: Vec<PathBuf> = way.started.iter().cloned().chain(discs).collect();
                files.iter().filter_map(|f| f.file_stem()?.to_str()).for_each(&mut named);
            }
            "PerGameTitle" => {
                let its = Told { dir: dir.clone(), core: NAME, by: By::Cards(slot, numbers.clone()), loose: false };
                if its.find().is_ok_and(|v| v.is_empty()) && mixed(&dir, slot, &numbers) {
                    left = Err(Unplaced::Shared(way.emu.name.clone()));
                }
                out.told.push(its);
            }
            _ => {}
        }
    }
    let state = |w: &String| ["-state", "-statefile", "-resume"].contains(&w.as_str());
    if way.typed().is_some_and(|w| w.iter().any(state)) {
        out.notes.push(LOADS_STATE);
    }
    out.files.dedup();
    left
}

/// The kinds of card a slot can have, as DuckStation reads them. One it doesn't know is as if none were set.
fn kind(set: Option<&str>) -> Option<&'static str> {
    const KINDS: [&str; 6] = ["None", "Shared", "PerGame", "PerGameTitle", "PerGameFileTitle", "NonPersistent"];
    KINDS.into_iter().find(|k| set.is_some_and(|s| s.eq_ignore_ascii_case(k)))
}

/// What DuckStation makes of a name for a file.
fn clean(name: &str) -> String {
    name.chars().map(|c| if c == '/' || c == '*' || c.is_control() { '_' } else { c }).collect()
}

/// The numbers of the game's discs ("SLUS-12345"), the first one's first.
fn numbers(way: &Way) -> Vec<String> {
    let mut out: Vec<String> = way.number().into_iter().collect();
    let discs = way.e.files.iter().filter(|f| **f != way.e.rom);
    // (A sound track has none.)
    let holds = |f: &&PathBuf| {
        let ext = names::ext(&f.to_string_lossy());
        ["bin", "chd", "iso", "img", "pbp", "ecm"].contains(&ext.as_str())
    };
    for f in discs.filter(holds) {
        let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
        out.extend(identify::probe_file(f, size).serial.filter(|s| !out.contains(s)));
    }
    out.retain(|n| of_game(&format!("BA{n}"), std::slice::from_ref(n)));
    out
}

/// The save called `name` on a card is of the game with one of these `numbers`.
fn of_game(name: &str, numbers: &[String]) -> bool {
    super::ps2card::serial(name).is_some_and(|s| numbers.iter().any(|n| n == s))
}

/// Whether the card at `file` is the game's: all saves on it are. None: it has none, or isn't there. (One that is no
/// card is another's.)
pub fn is_of(file: &Path, numbers: &[String]) -> Option<bool> {
    // (The one for all games, which DuckStation calls so, needn't have others' saves yet.)
    if file.file_name().is_some_and(|n| n.to_string_lossy().starts_with("shared_card_")) {
        return Some(false);
    }
    match ps1card::saves(file) {
        Some(saves) => (!saves.is_empty()).then(|| saves.iter().all(|s| of_game(s, numbers))),
        None => file.symlink_metadata().is_ok().then_some(false),
    }
}

/// A card for this slot has the game's saves and others'.
fn mixed(dir: &Path, slot: &str, numbers: &[String]) -> bool {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut cards = all.filter(|p| p.to_string_lossy().ends_with(&format!("_{slot}.mcd")));
    cards.any(|p| ps1card::saves(&p).is_some_and(|v| v.iter().any(|s| of_game(s, numbers))))
}

#[cfg(test)]
mod tests;
