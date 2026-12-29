//! Where Dolphin keeps GameCube games' saves (its `EXI_DeviceMemoryCard.cpp`, `GCMemcardDirectory.cpp`,
//! `MainSettings.cpp` and `GameConfigLoader.cpp`, read December 2026): usually a file for each save, in a folder for
//! all games of a region (`GC/USA/Card A/01-GAME-name.gci`). Dolphin goes by the game's code in the file, whatever it
//! is called. A slot may have a memory card in one file instead, one for each region (`GC/MemoryCardA.USA.raw`), which
//! its games share: those are items of their own ([`super::card`]).
//!
//! A Wii game's are in its copy of the console's storage (`Common/NandPaths.cpp`, `UICommon/UICommon.cpp`): in
//! `title/<first half of the title id>/<second half>/data`. The installed game itself, in `content` beside it, is no save.

use super::card::{CardFile, Maker, On};
use super::gccard;
use super::ps2card::Card;
use super::saver::{Saver, Way, settings};
use super::{By, SaveSet, Saves, Told, Unplaced, named, real};
use crate::emulation::detect::Emulator;
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Not the name of RetroArch's core.
const NAME: &str = "Dolphin on its own";

/// (KDE's file manager is called `dolphin`.)
pub const SAVER: Saver = Saver { id: "dolphin", name: NAME, program: "dolphin-emu", place };

pub const CARDS: Maker = Maker {
    saver: SAVER,
    name: "Dolphin",
    platform: "nintendo_gamecube",
    database: "Nintendo - GameCube",
    format: gccard::FORMAT,
    one_game: Some(gccard::ALONE),
    cards_of,
};

/// More games' settings, or files in a folder for cards, than this aren't looked at.
const MAX_LISTED: usize = 2000;

/// The memory cards in one file that are here, for the slots that have such a card, in general or for a game.
fn cards_of(emu: &Emulator, home: &Path) -> Vec<CardFile> {
    let (Some(user), Some(config)) = (roots::user_dir(emu, home), roots::config_dir(emu, home)) else { return vec![] };
    let user = user.path;
    let listed = |dir: &Path| {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_LISTED);
        let mut v: Vec<PathBuf> = all.map(|e| e.path()).collect();
        v.sort();
        v
    };
    let own = listed(&user.join("GameSettings"));
    let mut out: Vec<CardFile> = vec![];
    for slot in ["A", "B"] {
        let keys = [format!("Slot{slot}"), format!("Memcard{slot}Path")];
        let of =
            |file: &Path, section: &str| settings(file, [(section, keys[0].as_str()), (section, keys[1].as_str())]);
        let [kind, path] = of(&config.path.join("Dolphin.ini"), "Core");
        let general = (kind, path.map(unquoted).filter(|p| !p.is_empty()));
        // (Each path once, the general one first.)
        let mut paths: Vec<Option<String>> = vec![];
        if general.0.as_deref() == Some(CARD_FILE) {
            paths.push(general.1.clone());
        }
        for file in own.iter().filter(|p| p.extension().is_some_and(|e| e == "ini")) {
            let ([k1, p1], [k2, p2]) = (of(file, "Core"), of(file, "Dolphin.Core"));
            let path = p1.or(p2).map(unquoted).filter(|p| !p.is_empty()).or_else(|| general.1.clone());
            if k1.or(k2).or_else(|| general.0.clone()).as_deref() == Some(CARD_FILE) && !paths.contains(&path) {
                paths.push(path);
            }
        }
        for path in paths {
            let usual = path.as_ref() == general.1.as_ref();
            let path = path.map_or_else(|| user.join(format!("GC/MemoryCard{slot}.raw")), PathBuf::from);
            let Some(dir) = path.parent().filter(|_| path.is_absolute()) else { continue };
            for (file, region, blocks) in listed(dir).into_iter().filter_map(|f| {
                let (region, blocks) = of_region(&f, &path)?;
                Some((real(&f), region, blocks))
            }) {
                // (A backup names its file in plain text.)
                if file.to_str().is_none() || out.iter().any(|c| c.path == file) {
                    continue;
                }
                let name = match (usual, blocks) {
                    (true, None) => format!("Dolphin memory card {slot} ({region})"),
                    (true, Some(n)) => format!("Dolphin memory card {slot} ({region}, {n} blocks)"),
                    _ => format!("Dolphin memory card ({})", file.file_stem().unwrap_or_default().to_string_lossy()),
                };
                if let Some(on) = look(&file) {
                    out.push(CardFile { path: file, name, on });
                }
            }
        }
    }
    out
}

/// `file` is the card for a region that Dolphin makes of the path `set`: which, and how many blocks it has when that is
/// said in its name ("Cards/all.USA.raw", "Cards/all.USA.251.raw").
fn of_region(file: &Path, set: &Path) -> Option<(&'static str, Option<u32>)> {
    let regions = ["USA", "JAP", "EUR"];
    let stem = set.file_stem()?.to_str()?;
    // (A region in the path is taken off; which one doesn't matter.)
    let cut = regions.iter().chain(&["DEV"]).find_map(|r| stem.strip_suffix(r)?.strip_suffix('.'));
    let rest = file.file_stem()?.to_str()?.strip_prefix(cut.unwrap_or(stem))?.strip_prefix('.')?;
    if file.extension() != set.extension() {
        return None;
    }
    let (region, blocks) = rest.split_once('.').map_or((rest, None), |(r, n)| (r, Some(n)));
    let region = regions.into_iter().find(|r| *r == region)?;
    match blocks {
        None => Some((region, None)),
        Some(n) => Some((region, Some(n.parse().ok()?))),
    }
}

/// What is at `path`; None: something else than a card.
fn look(path: &Path) -> Option<On> {
    match gccard::read_file(path) {
        Ok(Card::Saves(v)) => Some(On::Saves(v)),
        Ok(Card::Blank) => Some(On::Nothing),
        Ok(Card::Not) => None,
        Err(_) => Some(On::Saves(None)),
    }
}

/// (Dolphin takes quotes off.)
fn unquoted(v: String) -> String {
    v.trim_matches('"').to_string()
}

/// What may be in a slot (`EXIDeviceType`).
const CARD_FILE: &str = "1";
const CARD_FOLDER: &str = "8";
const NOTHING: &str = "255";

/// The folders for the regions: how the usual place and a place of the player's call them.
const REGIONS: [(&str, &str); 3] = [("USA", "USA"), ("JAP", "JPN"), ("EUR", "EUR")];

/// The region of a game's code (its last letter), by its place in [`REGIONS`].
fn region(code: &str) -> usize {
    match code.chars().last() {
        Some('E' | 'B' | 'N') => 0,
        Some('J' | 'K' | 'Q' | 'T' | 'W') => 1,
        _ => 2,
    }
}

/// `-u` moves its folders, and `-C Dolphin.Core.GCIFolderAPath=…` sets any option.
fn moves_saves(w: &str) -> bool {
    let w = w.to_lowercase();
    let set = [".slota", ".slotb", ".gcifolder", ".memcard"].iter().any(|k| w.contains(k));
    w.starts_with("-u") || w.starts_with("--u") || set
}

/// … and those of a Wii game.
fn moves_storage(w: &str) -> bool {
    moves_saves(w) || w.to_lowercase().contains(".nandroot")
}

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    let on_wii = way.e.platform == "nintendo_wii";
    if !on_wii && way.e.platform != CARDS.platform {
        return Err(Unplaced::Emulator(way.emu.name.clone()));
    }
    way.unmoved(if on_wii { moves_storage } else { moves_saves })?;
    let unknown = || Unplaced::Number(way.emu.name.clone());
    let id =
        way.number().filter(|n| n.len() == 6 && n.chars().all(|c| c.is_ascii_alphanumeric())).ok_or_else(unknown)?;
    let user = roots::user_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    let config = roots::config_dir(way.emu, &way.reg.home).ok_or_else(unknown)?.path;
    if way.typed().is_some_and(|w| w.iter().any(|w| w.starts_with("-s") || w.starts_with("--s"))) {
        out.notes.push(LOADS_STATE);
    }
    if on_wii {
        return wii(way, out, &user, &config, &id);
    }
    let mut shared = false;
    // (Both are read first: with one that can't be told, neither is taken for all there is.)
    let slots = [("A", set_for(way, &user, &config, &id, "A")?), ("B", set_for(way, &user, &config, &id, "B")?)];
    for (slot, [kind, folder, exact]) in slots {
        match kind.as_deref().unwrap_or(usual_in(slot)) {
            CARD_FILE => shared = true,
            CARD_FOLDER => folders(way, out, &user.join(format!("GC/{{}}/Card {slot}")), folder, exact, &id[..4])?,
            _ => {}
        }
    }
    // (With files of its own in the other slot, those are the game's.)
    if shared && out.told.is_empty() { Err(Unplaced::Card(CARDS.name.into())) } else { Ok(()) }
}

/// A Wii game's folder. Its title id is in the disc's own list, which only an `.iso` has as it is. Else it is one of two
/// that both end with the game's code: a game that also puts a channel on the Wii has the other start.
fn wii(way: &Way, out: &mut Saves, user: &Path, config: &Path, code: &str) -> Result<(), Unplaced> {
    way.settings_text(&config.join("Dolphin.ini"))?;
    // (A game's own settings can move it too, for that game.)
    for file in own_settings(user, code).into_iter().chain(of_revisions(user, code)) {
        let [moved] = way.settings(&file, [("Dolphin.General", "NANDRootPath")])?;
        if moved.map(unquoted).is_some_and(|v| !v.is_empty()) {
            return Err(named::unknown(way));
        }
    }
    let dir = named::there(way, roots::saves::dolphin_wii(way.emu, &way.reg.home))?.join("title");
    let ids = title_id::wii(&way.e.rom, code);
    let names = match ids[..] {
        [id] => format!("{:08x}/{{id}}/data", id >> 32),
        _ => "0001000[04]/{id}/data".into(),
    };
    let low = ids.first().map(|id| format!("{:08x}", id & 0xFFFF_FFFF)).unwrap_or_default();
    let set = SaveSet::new(real(&dir), &names, &low, NAME);
    out.sets.push(set.ok_or_else(|| Unplaced::Number(way.emu.name.clone()))?);
    Ok(())
}

/// Said before a restore.
const LOADS_STATE: &str = "This game starts with an argument that has Dolphin load a save state, which can bring back \
                           other progress than the restored saves. To start from them, take that argument out first.";

/// The files with a game's own settings, the more exact first.
fn own_settings(user: &Path, id: &str) -> [PathBuf; 3] {
    [id, &id[..3], &id[..1]].map(|n| user.join("GameSettings").join(format!("{n}.ini")))
}

/// … and those for one revision of the disc each ("GAME01r1.ini"), which count over these. Which one it is isn't read.
fn of_revisions(user: &Path, id: &str) -> Vec<PathBuf> {
    let all = std::fs::read_dir(user.join("GameSettings")).into_iter().flatten().flatten();
    let is = |n: &str| n.strip_prefix(id).and_then(|n| n.strip_prefix('r')).is_some_and(|n| n.ends_with(".ini"));
    all.filter(|e| is(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
}

/// What is in the slot, and its folder, with and without one for each region in it. A game's own settings count over
/// the general ones, the more exact file over the other.
fn set_for(way: &Way, user: &Path, config: &Path, id: &str, slot: &str) -> Result<[Option<String>; 3], Unplaced> {
    let keys = [format!("Slot{slot}"), format!("GCIFolder{slot}Path"), format!("GCIFolder{slot}PathOverride")];
    let wanted = |section| std::array::from_fn::<_, 3, _>(|i| (section, keys[i].as_str()));
    let own = own_settings(user, id);
    let mut out = [const { None }; 3];
    // (`[Dolphin.Core]` is the same section in a game's file.)
    let files = own.iter().flat_map(|f| [(f.clone(), "Core"), (f.clone(), "Dolphin.Core")]);
    for (file, section) in files.chain([(config.join("Dolphin.ini"), "Core")]) {
        let there = way.settings(&file, wanted(section))?;
        for (o, v) in out.iter_mut().zip(there) {
            *o = o.take().or(v);
        }
    }
    // (An empty one is as if it weren't set.)
    let out = out.map(|v| v.map(unquoted).filter(|v| !v.is_empty()));
    // One for a revision that says something else: it can't be told whether the game is that one.
    let is = |i: usize| out[i].as_deref().unwrap_or(if i == 0 { usual_in(slot) } else { "" });
    for (file, section) in of_revisions(user, id).iter().flat_map(|f| [(f, "Core"), (f, "Dolphin.Core")]) {
        let there = way.settings(file, wanted(section))?;
        if there.into_iter().enumerate().any(|(i, v)| v.map(unquoted).is_some_and(|v| v != is(i))) {
            return Err(named::unknown(way));
        }
    }
    Ok(out)
}

/// What is in a slot that no settings name.
fn usual_in(slot: &str) -> &'static str {
    if slot == "A" { CARD_FOLDER } else { NOTHING }
}

/// The folder of a slot: `usual` with the region for `{}`, or the player's own.
fn folders(
    way: &Way,
    out: &mut Saves,
    usual: &Path,
    folder: Option<String>,
    exact: Option<String>,
    code: &str,
) -> Result<(), Unplaced> {
    let away = |d: &Path| !d.is_absolute() || (!d.is_dir() && !d.parent().is_some_and(Path::is_dir));
    let set = |dir: PathBuf| Told { dir: real(&dir), core: NAME, by: By::Code(code.into()), loose: false };
    if let Some(dir) = exact.map(PathBuf::from) {
        if away(&dir) {
            return Err(Unplaced::Away(way.emu.name.clone()));
        }
        out.told.push(set(dir));
        return Ok(());
    }
    // (Its last part may be a region, any.)
    let base = folder.map(|f| {
        let f = PathBuf::from(f);
        let ends = REGIONS.iter().any(|(_, r)| f.ends_with(r)) || f.ends_with("DEV");
        if ends { f.parent().map(Path::to_path_buf).unwrap_or_default() } else { f }
    });
    if base.as_deref().is_some_and(away) {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    let at = |i: usize| match &base {
        Some(b) => b.join(REGIONS[i].1),
        None => PathBuf::from(usual.to_string_lossy().replace("{}", REGIONS[i].0)),
    };
    let own = region(code);
    out.told.push(set(at(own)));
    // Some games' region isn't the one their code says. No other game has the code, so its saves tell.
    let more = (0..REGIONS.len()).filter(|i| *i != own).map(|i| set(at(i)));
    out.told.extend(more.filter(|t| t.find().is_ok_and(|v| !v.is_empty())));
    Ok(())
}

/// The save file `file` is of the game with this code: by what is in it, as Dolphin tells it. One that isn't there by
/// its name, unless that is one of the player's.
pub fn is_of(file: &Path, code: &str) -> bool {
    match std::fs::metadata(file) {
        Ok(m) => {
            let mut head = [0; 4];
            let mut read = || std::fs::File::open(file)?.read_exact(&mut head);
            m.is_file() && read().is_ok() && head == code.as_bytes()
        }
        Err(_) => {
            let name = file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let mut parts = name.split('-');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(maker), Some(of), Some(_)) if maker.len() == 2 && of.len() == 4 => of == code,
                _ => true,
            }
        }
    }
}

/// As much of a save file as says which save it is.
pub const HEAD: usize = 0x28;

/// Which of the saves of the game with this code a file is that starts with `head`: Dolphin loads no second one with
/// the same maker and name. None: it is another game's, or none.
pub fn save_of(head: &[u8], code: &str) -> Option<Vec<u8>> {
    let (of, name) = (head.get(..6)?, head.get(8..HEAD)?);
    let name = name.split(|b| *b == 0).next().unwrap_or_default();
    of.starts_with(code.as_bytes()).then(|| [of, name].concat())
}

/// … the file `file`.
pub fn save_in(file: &Path, code: &str) -> Option<Vec<u8>> {
    let mut head = [0; HEAD];
    std::fs::File::open(file).ok()?.read_exact(&mut head).ok()?;
    save_of(&head, code)
}

#[cfg(test)]
mod tests;
