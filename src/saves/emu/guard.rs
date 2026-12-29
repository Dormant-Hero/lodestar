//! The last check before an emulator's save goes into a backup, and before a restore writes one:
//! never a game file, BIOS file, firmware, key or settings file, whatever found it. Only for
//! emulated games: a PC game may have a real save called `keys.txt`.
//!
//! A save that holds the game itself (some cores write the whole changed disk or cartridge) is
//! still a save: a file is a game's by where it is and its ending, never by what is in it.

use super::{EmuGame, SaveSet, Saves, card, foldercard, whole};
use crate::emulation::{bios, detect::Emulator, registry::Registry, roms as rom_list, roots};
use crate::model::Game;
use crate::saves::archive::{FileRec, RootRec};
use crate::saves::restore::Error;
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// No save file is larger: the biggest cartridge saves (Nintendo DS) are 8 MB.
pub const LARGEST: u64 = 16 * 1024 * 1024;

/// … but a Nintendo 64 `.srm`: ParaLLEl N64's holds the whole disk of a 64DD game (70,924,480
/// bytes in all).
pub const LARGEST_N64: u64 = 72 * 1024 * 1024;

/// Why a file may not be in a backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A key, a licence, or a settings file (it may hold a login): by its name, never opened.
    Private,
    /// A file of a game in the library: a ROM, a disc, a track, an update.
    GameFile,
    /// In a folder that holds only BIOS files, firmware or keys.
    SystemFolder,
    /// A BIOS file, by its name or what is in it.
    Bios,
    TooLarge,
    /// A link, a folder, a device.
    NotPlain,
    /// For a memory card's backup: another file, or no card.
    NotTheCard,
    /// The library's game files aren't known, so nothing can be told apart.
    Unchecked,
}

/// Keys, licences and logins (lower case, whole names).
pub(crate) const PRIVATE: &[&str] = &[
    "keys.txt",
    "aes_keys.txt",
    "boot9.bin",
    "boot11.bin",
    "seeddb.bin",
    "otp.bin",
    "seeprom.bin",
    "act.dat",
    "idps",
    "prodinfo.bin",
    "ppsspp_retroachievements.dat",
];

/// … by their ending. A settings file may hold a RetroAchievements login.
pub(crate) const PRIVATE_ENDINGS: &[&str] = &["keys", "rap", "rif", "edat", "cfg", "ini", "toml", "opt", "token"];

/// … of a file on a memory card that is a folder. (A game wrote it, so a settings file's ending says nothing.)
const PRIVATE_ON_CARD: &[&str] = &["keys", "rap", "rif", "edat", "token"];

/// … of a file in a folder of the game's own saves, where only keys and licences count: there it names its files as
/// it likes.
const PRIVATE_IN_SET: &[&str] = &["keys", "rap", "rif", "edat"];

/// Names of [`PRIVATE`] a game may well give a file of its own.
const NO_KEY_IN_SET: &[&str] = &["keys.txt", "act.dat"];

/// Whose the file is, for what its name says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Where {
    Loose,
    OnCard,
    InSet,
}

fn is_private(name: &str, at: Where) -> bool {
    let endings = match at {
        Where::Loose => PRIVATE_ENDINGS,
        Where::OnCard => PRIVATE_ON_CARD,
        Where::InSet => PRIVATE_IN_SET,
    };
    let named = PRIVATE.contains(&name) && !(at == Where::InSet && NO_KEY_IN_SET.contains(&name));
    named || name.rsplit_once('.').is_some_and(|(_, e)| endings.contains(&e))
}

/// How the name of a Dreamcast memory card of one game's own ends, after the game's number. (The card all games share
/// has no number.)
const DREAMCAST_CARD: &str = "_vmu_save_a1.bin";

/// The endings of the files emulators start, but those saves have too: a copy of a ROM that isn't
/// in the library is still no save.
fn is_a_games(name: &str) -> bool {
    if name.strip_suffix(DREAMCAST_CARD).is_some_and(|number| !number.is_empty()) {
        return false;
    }
    static ENDINGS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let endings = ENDINGS.get_or_init(|| {
        let last = |e: &'static str| e.rsplit('.').next().unwrap_or(e);
        let saves: HashSet<&str> = super::cores::endings().map(last).chain(["ips", "ups", "dat"]).collect();
        let started = crate::emulation::defs::all().iter().flat_map(|d| d.profiles).flat_map(|p| p.extensions);
        started.copied().filter(|e| !saves.contains(e)).collect()
    });
    name.rsplit_once('.').is_some_and(|(_, e)| endings.contains(e))
}

fn lower_name(p: &Path) -> Option<String> {
    Some(p.file_name()?.to_string_lossy().to_lowercase())
}

/// The library's game files and folders, by name (lower case).
#[derive(Debug, Default)]
pub struct Roms {
    by_name: HashMap<String, Vec<PathBuf>>,
}

impl Roms {
    pub fn of<'a>(games: impl IntoIterator<Item = &'a Game>) -> Roms {
        let mut out = Roms::default();
        for g in games {
            let Some(e) = &g.emu else { continue };
            let files = [&e.rom].into_iter().chain(&e.files).chain(&e.updates).chain(&e.dlc).cloned();
            // Those the player added to the game, too.
            let added = g.edits.roms.iter().filter(|r| !r.path.trim().is_empty());
            for p in files.chain(added.map(|r| rom_list::expand(&r.path, g.install_dir.as_deref()))) {
                if let Some(n) = lower_name(&p) {
                    out.by_name.entry(n).or_default().push(p);
                }
            }
        }
        out
    }

    /// The names (lower case) of the folders with a file of another game named like one of `names`,
    /// without its ending. `own`: the game's own files.
    pub fn namesakes(&self, names: &[String], own: &Roms) -> HashSet<String> {
        let names: HashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        let alike = |p: &Path| {
            p.file_stem().is_some_and(|s| names.contains(&s.to_string_lossy().to_lowercase()))
                || lower_name(p).is_some_and(|n| names.contains(&n))
        };
        let files = self.by_name.values().flatten().filter(|p| alike(p) && !own.hold(p));
        files.filter_map(|p| lower_name(p.parent()?)).collect()
    }

    /// `file` is one of them, or in a game that is a folder. Names compare without case (a
    /// restore finds a file whatever its case) and through links to the folders.
    fn hold(&self, file: &Path) -> bool {
        file.ancestors().any(|a| {
            lower_name(a).and_then(|n| self.by_name.get(&n)).is_some_and(|roms| roms.iter().any(|r| same_place(a, r)))
        })
    }

    /// One of them is this very file under another name (a hard link).
    fn hold_inode(&self, m: &std::fs::Metadata) -> bool {
        m.nlink() > 1
            && self
                .by_name
                .values()
                .flatten()
                .any(|r| std::fs::metadata(r).is_ok_and(|x| (x.dev(), x.ino()) == (m.dev(), m.ino())))
    }
}

/// Two paths whose last names are alike: in the same folder.
fn same_place(a: &Path, b: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    if lower(a) == lower(b) {
        return true;
    }
    let dir = |p: &Path| p.parent().and_then(|d| std::fs::canonicalize(d).ok());
    dir(a).is_some_and(|d| dir(b) == Some(d))
}

pub struct Guard {
    roms: Option<Arc<Roms>>,
    /// Firmware and keys: nothing below them.
    closed: Vec<PathBuf>,
    /// Folders of saves that are only numbered: nothing below them but what is the game's now ([`Guard::sets`]). A
    /// number may be another game's later.
    numbered: Vec<PathBuf>,
    /// BIOS folders: nothing right in them. The player can choose any folder for these, so one
    /// inside it may be for saves.
    bios: Vec<PathBuf>,
    /// The game is a Nintendo 64 one.
    n64: bool,
    /// It is a memory card: this file and nothing else, or what is on it when it is a folder.
    card: Option<PathBuf>,
    /// … of this emulator.
    maker: Option<&'static card::Maker>,
    /// The folders of the game's own saves.
    sets: Vec<SaveSet>,
}

impl Guard {
    /// `saves`: where the game's are.
    pub fn of(g: &EmuGame, saves: &Saves) -> Guard {
        let (mut closed, mut bios) = (vec![], vec![]);
        if let Some(reg) = &g.reg {
            for e in &reg.emulators {
                system_folders(e, reg, &mut closed, &mut bios);
            }
        }
        let numbered = g.reg.iter().flat_map(|reg| {
            let ryujinx = reg.emulators.iter().filter(|e| e.def == "ryujinx");
            ryujinx.filter_map(move |e| Some(super::real(&roots::user_dir(e, &reg.home)?.path.join("bis/user/save"))))
        });
        let numbered = numbered.collect();
        let (card, maker) = (card::file(&g.game).map(Path::to_path_buf), card::maker_of(&g.game));
        let n64 = g.console() == "nintendo_64";
        Guard { roms: g.roms.clone(), closed, numbered, bios, n64, card, maker, sets: saves.sets.clone() }
    }

    /// The most bytes `file` may have.
    fn largest(&self, file: &Path) -> u64 {
        let srm = || lower_name(file).is_some_and(|n| n.ends_with(".srm"));
        match self.card {
            Some(_) => self.maker.map_or(0, |m| m.format.largest),
            // (All of them together have a limit.)
            None if self.in_set(file) => whole::LARGEST,
            None if self.n64 && srm() => LARGEST_N64,
            None => LARGEST,
        }
    }

    fn in_set(&self, file: &Path) -> bool {
        self.sets.iter().any(|s| s.has(file))
    }

    /// `file` is one of the files of a memory card that is a folder.
    fn on_card(&self, file: &Path) -> bool {
        self.card.as_ref().is_some_and(|c| file.strip_prefix(c).is_ok_and(foldercard::belongs))
    }

    /// Why `file` may not be backed up, or written by a restore (it needn't be there then).
    pub fn refuses(&self, file: &Path) -> Option<Refused> {
        let Some(roms) = &self.roms else { return Some(Refused::Unchecked) };
        let Some(name) = lower_name(file) else { return Some(Refused::NotPlain) };
        let (on_card, in_set) = (self.on_card(file), self.in_set(file));
        let at = match (on_card, in_set) {
            (true, _) => Where::OnCard,
            (_, true) => Where::InSet,
            _ => Where::Loose,
        };
        if is_private(&name, at) {
            return Some(Refused::Private);
        }
        // (In a folder of its own, what is in it tells: below.)
        if !in_set && bios::table().any(|b| !b.file.is_empty() && b.base_name().eq_ignore_ascii_case(&name)) {
            return Some(Refused::Bios);
        }
        let real = file.parent().and_then(|d| std::fs::canonicalize(d).ok());
        let inside = |d: &PathBuf| file.starts_with(d) || real.as_ref().is_some_and(|r| r.starts_with(d));
        let right_in = |d: &PathBuf| file.parent() == Some(d) || real.as_ref() == Some(d);
        if self.closed.iter().any(inside)
            || self.bios.iter().any(right_in)
            || !in_set && self.numbered.iter().any(inside)
        {
            return Some(Refused::SystemFolder);
        }
        let another = |card: &PathBuf| {
            card != file && !(card.file_name() == file.file_name() && real.as_deref() == card.parent())
        };
        if !on_card && self.card.as_ref().is_some_and(another) {
            return Some(Refused::NotTheCard);
        }
        // (A card's ending may be a disc image's too: what it is shows below. In a folder of its own a game names
        // its files as it likes.)
        if (self.card.is_none() && !in_set && is_a_games(&name)) || roms.hold(file) {
            return Some(Refused::GameFile);
        }
        let Ok(m) = std::fs::symlink_metadata(file) else { return None };
        if !m.file_type().is_file() {
            return Some(Refused::NotPlain);
        }
        if roms.hold_inode(&m) {
            return Some(Refused::GameFile);
        }
        if m.len() > self.largest(file) {
            return Some(Refused::TooLarge);
        }
        if self.card.is_some() && !on_card {
            return (!self.maker.is_some_and(|m| card::may_be(file, m))).then_some(Refused::NotTheCard);
        }
        bios::identify_file(file).map(|_| Refused::Bios)
    }
}

impl Guard {
    /// Every file of a backup may go where it says, in `roots`; else the first that may not.
    pub fn allows_restore(&self, roots: &[RootRec], files: &[FileRec]) -> Result<(), Error> {
        let mut in_sets = 0u64;
        for f in files {
            let to = roots.get(f.root).map(|r| Path::new(&r.path).join(&f.rel)).unwrap_or_default();
            let largest = self.largest(&to);
            let sized = self.maker.is_some_and(|m| (m.format.is_size)(f.size));
            let another_size = self.card.is_some() && !self.on_card(&to) && !sized;
            if f.size > largest || another_size || self.refuses(&to).is_some() {
                return Err(Error::NotAllowed(to));
            }
            if self.in_set(&to) {
                in_sets = in_sets.saturating_add(f.size);
            }
            if in_sets > whole::LARGEST {
                return Err(Error::NotAllowed(to));
            }
        }
        Ok(())
    }
}

/// The folders of `e` that hold only BIOS files, firmware or keys. Not simply
/// [`bios::bios_dir`]: for Dolphin, Flycast and Cemu that is their whole folder, saves included.
fn system_folders(e: &Emulator, reg: &Registry, closed: &mut Vec<PathBuf>, bios_in: &mut Vec<PathBuf>) {
    let real = |p: Option<PathBuf>| p.map(|p| std::fs::canonicalize(&p).unwrap_or(p));
    match e.def.as_str() {
        "eden" | "citron" | "sudachi" | "ryujinx" => {
            closed.extend(real(bios::bios_dir(e, &reg.home)));
            closed.extend(real(bios::switch_firmware_dir(e, &reg.home)));
            // (With the list of whose each save is: an old one would lose every game's saves.)
            if let Some(user) = roots::user_dir(e, &reg.home).filter(|_| e.def == "ryujinx") {
                closed.push(super::real(&user.path.join("bis/system")));
            }
        }
        "rpcs3" => closed.extend(real(roots::rpcs3_dev_flash(e, &reg.home))),
        "duckstation" | "pcsx2" | "mednafen" => bios_in.extend(real(bios::bios_dir(e, &reg.home))),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
