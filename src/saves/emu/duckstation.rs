//! Where DuckStation keeps its games' saves (its `system.cpp`, `settings.cpp` and `core.cpp`, read December 2026):
//! on memory cards, `<name>_<slot>.mcd` in its folder for them. Usually each game has its own, called what
//! DuckStation's list of games calls it. That list can't always be read (an AppImage has it inside), so such a card is
//! told by the saves on it, which have their game's number. A player can have all games share one card instead: that
//! one is an item of its own ([`super::card`]), as is one with several games' saves on it.

use super::card::{CardFile, Maker, On};
use super::ps2card::Card;
use super::saver::{Saver, Way, settings};
use super::{By, SaveFile, Saves, Told, Unplaced, ps1card, real};
use crate::emulation::detect::Emulator;
use crate::emulation::{registry, roots};
use crate::scan::emulation::{identify, names};
use std::path::{Path, PathBuf};

const NAME: &str = "DuckStation";

pub const SAVER: Saver = Saver { id: "duckstation", name: NAME, program: "duckstation", place };

pub const CARDS: Maker = Maker {
    saver: SAVER,
    name: NAME,
    platform: "sony_playstation",
    database: "Sony - PlayStation",
    format: ps1card::FORMAT,
    one_game: false,
    cards_of,
};

/// More files than this aren't looked at in one folder.
const MAX_LISTED: usize = 2000;

/// Its folders.
struct Folders {
    /// The settings file, and the folder with games' own.
    general: PathBuf,
    games: PathBuf,
    /// The cards' (links not followed), and whether it is the player's choice.
    cards: PathBuf,
    chosen: bool,
}

/// A value of its settings. (It puts one with `#` or `;` in it in quotes. Without them a remark starts there.)
fn value(v: Option<String>) -> Option<String> {
    let v = v?;
    let quoted = v.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    let v = quoted.unwrap_or_else(|| v.split(['#', ';']).next().unwrap_or_default().trim());
    (!v.is_empty()).then(|| v.to_string())
}

fn folders(emu: &Emulator, home: &Path) -> Option<Folders> {
    let own = roots::user_dir(emu, home)?.path;
    let general = own.join("settings.ini");
    let [cards, games] = settings(&general, [("MemoryCards", "Directory"), ("Folders", "GameSettings")])
        .map(|v| value(v).map(|v| own.join(v)));
    let chosen = cards.is_some();
    let cards = cards.unwrap_or_else(|| own.join("memcards"));
    Some(Folders { games: games.unwrap_or_else(|| own.join("gamesettings")), cards, chosen, general })
}

/// The files right in `dir` with this ending, in order; no links.
fn listed(dir: &Path, ending: &str) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_LISTED);
    let files = all.filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path());
    let mut out: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == ending)).collect();
    out.sort();
    out
}

/// The cards many games share: those the settings name for that, the general ones and a game's own, and the others
/// that have several games' saves.
fn cards_of(emu: &Emulator, home: &Path) -> Vec<CardFile> {
    let Some(f) = folders(emu, home) else { return vec![] };
    let dir = real(&f.cards);
    let mut named: Vec<(PathBuf, String, bool)> = vec![];
    let own = listed(&f.games, "ini");
    for slot in ["1", "2"] {
        let of = |file: &Path| {
            let keys = [format!("Card{slot}Type"), format!("Card{slot}Path")];
            let [kind_of, path] =
                settings(file, [("MemoryCards", keys[0].as_str()), ("MemoryCards", keys[1].as_str())]);
            (kind(value(kind_of).as_deref()), value(path))
        };
        let (general, usual) = of(&f.general);
        // (Also one that isn't there yet: a restore may bring it back.)
        let mut used = general == Some("Shared");
        for (kind, path) in own.iter().map(|f| of(f)) {
            let shared = kind.or(general) == Some("Shared");
            used |= shared && path.is_none();
            if let Some(p) = path.map(PathBuf::from).filter(|_| shared) {
                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                named.push((p, format!("{NAME} memory card ({stem})"), true));
            }
        }
        let usual = usual.unwrap_or_else(|| format!("shared_card_{slot}.mcd"));
        named.push((usual.into(), format!("{NAME} shared memory card {slot}"), used));
    }
    named.sort_by_key(|(_, name, _)| !name.contains(" shared "));
    let mut out: Vec<CardFile> = vec![];
    let mut add = |file: &Path, name: String, on: Option<On>| {
        let path = real(&dir.join(file));
        // (A backup names its file in plain text.)
        if path.to_str().is_none() || path.file_name().is_none() || out.iter().any(|c| c.path == path) {
            return;
        }
        if let Some(on) = on {
            out.push(CardFile { path, name, on });
        }
    };
    for (file, name, used) in named {
        let path = real(&dir.join(&file));
        let on = look(&path).filter(|on| used || *on != On::Nothing);
        add(&file, name, on);
    }
    for p in listed(&dir, "mcd") {
        let Some(On::Saves(Some(saves))) = look(&p) else { continue };
        let of = |i: usize| (ps1card::FORMAT.serial)(&saves[i].folder);
        if (1..saves.len()).any(|i| of(i) != of(0)) {
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            add(&p, format!("{NAME} memory card ({stem})"), Some(On::Saves(Some(saves))));
        }
    }
    out
}

/// What is at `path`; None: something else than a card.
fn look(path: &Path) -> Option<On> {
    if path.symlink_metadata().is_err() {
        return Some(On::Nothing);
    }
    match (ps1card::FORMAT.read_file)(path) {
        Ok(Card::Saves(v)) => Some(On::Saves(v)),
        Ok(Card::Blank) => Some(On::Nothing),
        Ok(Card::Not) => None,
        Err(_) => Some(On::Saves(None)),
    }
}

/// Said before a restore.
const LOADS_STATE: &str = "This game starts with an argument that has DuckStation load a save state, which can bring \
                           back other progress than the restored saves. To start from them, take that argument out \
                           first.";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| w == "-dataroot")?;
    let unknown = || Unplaced::Number(way.emu.name.clone());
    let Folders { general, games, cards, chosen } = folders(way.emu, &way.reg.home).ok_or_else(unknown)?;
    let numbers = numbers(way);
    if chosen && !cards.is_dir() && !cards.parent().is_some_and(Path::is_dir) {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    let dir = real(&cards);
    let (mut left, mut shared) = (Ok(()), false);
    for slot in ["1", "2"] {
        let key = format!("Card{slot}Type");
        // (All discs of a game have the first one's settings.)
        let mut set = None;
        for file in numbers.iter().map(|n| games.join(format!("{n}.ini"))).chain([general.clone()]) {
            let [v] = way.settings(&file, [("MemoryCards", key.as_str())])?;
            set = set.or(value(v));
        }
        let usual = if slot == "1" { "PerGameTitle" } else { "None" };
        let mut named = |name: &str| {
            let file = PathBuf::from(format!("{}_{slot}.mcd", clean(name)));
            out.files.push(SaveFile { dir: dir.clone(), file, core: NAME });
        };
        match kind(set.as_deref()).unwrap_or(usual) {
            "Shared" => shared = true,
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
                // (Its card has other games' saves too: that is backed up as a shared one.)
                if its.find().is_ok_and(|v| v.is_empty()) && mixed(&dir, slot, &numbers) {
                    shared = true;
                } else {
                    out.told.push(its);
                }
            }
            _ => {}
        }
    }
    let state = |w: &String| ["-state", "-statefile", "-resume"].contains(&w.as_str());
    if way.typed().is_some_and(|w| w.iter().any(state)) {
        out.notes.push(LOADS_STATE);
    }
    out.files.dedup();
    // (With a card of its own as well, that is the game's.)
    if shared && out.files.is_empty() && out.told.is_empty() { Err(Unplaced::Card(NAME.into())) } else { left }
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
