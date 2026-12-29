//! What the player can add for a game whose saves Lodestar can't tell, by its emulator. Where a save is a folder, the
//! one they choose counts as the game's as it is ([`SaveSet`]), but only when its path shows that it is one game's:
//! never the folder of all saves, a user's or a profile's. What can't be told isn't taken.
//!
//! (The places are those in each emulator's own file beside this one.)

use super::users::UNLISTED;
use super::{SaveSet, Unplaced, rpcs3, ryujinx, vita3k};
use crate::emulation::{detect::Emulator, roots};
use crate::saves::walk::{self, Pattern};
use std::path::{Path, PathBuf};

/// What an emulator's saves are, to choose one by hand.
#[derive(Clone, Copy, Debug)]
pub enum Add {
    /// Files named like the game's own: a folder with them will do, whatever else is in it.
    Named,
    /// A folder for each game, or more than one.
    Folder(Kind),
    /// Files that only the player can tell. In plain words, after "Choose".
    File(&'static str),
    /// It isn't known which.
    Unsure,
    /// Saves of many games together.
    Nothing,
}

/// The folder of one game's save.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// How its path ends, and how many parts of that are the game's own. A part is a glob, or one of `{8}` (so many
    /// hexadecimal digits), `{number}` (16 of them, in lower case), `{n}` (a number), `{id}` ("TEST12345"), `{save}` (any name a console gives a save) and
    /// `{file}` (the name of the game's file).
    ends: &'static [(&'static str, usize)],
    /// In plain words, after "Choose".
    said: &'static str,
}

const AZAHAR: Kind = Kind {
    ends: &[("title/0004000[0-9a-f]/{8}/data", 2)],
    said: "the folder \"data\" inside the one named after the game's number (in \"title\")",
};
const YUZU: Kind = Kind {
    ends: &[
        ("user/save/0000000000000000/{32}/{16}", 1),
        ("user/save/account/{32}/{16}/0", 2),
        ("user/save/device/{16}/0", 2),
    ],
    said: "the folder named after the game's number (in \"user/save\"), or \"0\" inside it where there is one",
};
const SHADPS4: Kind = Kind {
    ends: &[("{n}/savedata/{id}", 1), ("savedata/{n}/{id}", 1)],
    said: "the folder named after the game's number (in \"savedata\")",
};
const VITA3K: Kind =
    Kind { ends: &[("user/{n}/savedata/{id}", 1)], said: "the folder named after the game's number (in \"savedata\")" };
const RPCS3: Kind = Kind { ends: &[("home/{n}/savedata/{save}", 1)], said: "one save's own folder (in \"savedata\")" };
const PPSSPP: Kind = Kind { ends: &[("PSP/SAVEDATA/{save}", 1)], said: "one save's own folder (in \"SAVEDATA\")" };
const CEMU: Kind = Kind {
    ends: &[("usr/save/0005000[0-9a-fA-F]/{8}/user", 2)],
    said: "the folder \"user\" inside the one named after the game's number (in \"usr/save\")",
};
const WII: Kind = Kind {
    ends: &[("title/0001000[0145]/{8}/data", 2)],
    said: "the folder \"data\" inside the one named after the game's number (in \"title\")",
};
const RYUJINX: Kind = Kind {
    ends: &[("bis/user/save/{number}/0", 2)],
    said: "the folder \"0\" inside the numbered one with this game's save (in \"bis/user/save\")",
};
const MAME: Kind = Kind { ends: &[("nvram/{file}", 1)], said: "the folder named like the game's file (in \"nvram\")" };

/// The [`Kind`] of one of the game's emulators.
#[derive(Clone, Debug)]
pub struct Its {
    kind: Kind,
    core: &'static str,
    /// The folder its settings name in place of the start of that path, whatever it is called, with `{n}/{id}` in it.
    under: Option<PathBuf>,
    /// What it calls the user of a folder, by that and its number, where a new user may have the number later.
    called: Option<fn(&Path, &str) -> String>,
    /// The game's file, where the emulator has a list of whose each save folder is ([`ryujinx::chosen`]).
    listed: Option<PathBuf>,
}

/// What is right in [`Its::under`], with how many parts are the game's own.
const UNDER: (&str, usize) = ("{n}/{id}", 1);

impl Its {
    pub fn new(kind: Kind, core: &'static str, emu: &Emulator, home: &Path, rom: &Path) -> Its {
        // (None for the other emulators.)
        let under = roots::saves::shadps4_before(emu, home).map(|f| super::real(&f.path));
        let called: Option<fn(&Path, &str) -> String> = match emu.def.as_str() {
            "rpcs3" => Some(rpcs3::called),
            "vita3k" => Some(vita3k::called),
            _ => None,
        };
        let listed = (emu.def == ryujinx::SAVER.id).then(|| rom.to_path_buf());
        Its { kind, core, under, called, listed }
    }
}

/// What can be added for a game of `platform` in the emulator `def` (its id).
pub fn of(def: &str, platform: &str) -> Add {
    match def {
        "retroarch" => Add::Named,
        "azahar" | "lime3ds" | "citra" => Add::Folder(AZAHAR),
        "eden" | "citron" | "sudachi" => Add::Folder(YUZU),
        "ryujinx" => Add::Folder(RYUJINX),
        "shadps4" => Add::Folder(SHADPS4),
        "vita3k" => Add::Folder(VITA3K),
        "rpcs3" => Add::Folder(RPCS3),
        "ppsspp" => Add::Folder(PPSSPP),
        "cemu" => Add::Folder(CEMU),
        "mame" => Add::Folder(MAME),
        "dolphin" => match platform {
            "nintendo_wii" => Add::Folder(WII),
            "nintendo_gamecube" => Add::File("this game's \".gci\" file"),
            _ => Add::Unsure,
        },
        "flycast" if platform == "sega_dreamcast" => Add::File(
            "the memory card of this game alone: its name ends in \"_vmu_save_A1.bin\", after the game's number",
        ),
        "duckstation" => Add::File("the \".mcd\" memory card of this game alone"),
        "pcsx2" => Add::Nothing,
        "melonds" | "mgba" | "snes9x" | "mesen" | "mednafen" | "ares" | "supermodel" | "mupen64plus" | "rmg"
        | "gopher64" | "flycast" => Add::File("this game's save file"),
        _ => Add::Unsure,
    }
}

/// How the player can add a game's saves, said after why Lodestar can't tell where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// Empty: that says it already.
    pub text: String,
    /// With "Add file…", not "Add folder…".
    pub file: bool,
}

/// … for a game of `add`. None: nothing they could add would help.
pub fn hint(why: &Unplaced, add: Add) -> Option<Hint> {
    let file = |what: &str| Some(Hint { text: format!("Choose {what} with \"Add file…\"."), file: true });
    let unsure = || {
        let text = "If this game's save is a file of its own, choose that with \"Add file…\".".to_string();
        Some(Hint { text, file: true })
    };
    match why {
        // Known in a moment; on cards or in files all games share; or where the emulator wouldn't read them. With
        // the last two the line says what to do.
        Unplaced::NotLooked
        | Unplaced::Card(_)
        | Unplaced::Shared(_)
        | Unplaced::Profile(_)
        | Unplaced::Moved(_)
        | Unplaced::Renumbered(_)
        | Unplaced::HalfSaved(_)
        | Unplaced::LostUser(_)
        | Unplaced::Unread(_)
        | Unplaced::Packed(_)
        | Unplaced::Away(_) => None,
        Unplaced::OtherNames(_) => Some(Hint { text: String::new(), file: false }),
        Unplaced::Namesake(_) => Some(Hint { text: String::new(), file: true }),
        Unplaced::NoEmulator | Unplaced::Core(_) => unsure(),
        Unplaced::Emulator(e) if e.ends_with(rpcs3::CLASSICS) => unsure(),
        Unplaced::Emulator(_)
        | Unplaced::Number(_)
        | Unplaced::Unlisted(_)
        | Unplaced::Settings(_)
        | Unplaced::Arguments => match add {
            Add::Named => {
                let text = "Choose the folder with its saves with \"Add folder…\": Lodestar takes the files in it that are \
                            named like the game.";
                Some(Hint { text: text.into(), file: false })
            }
            Add::Folder(k) => Some(Hint { text: format!("Choose {} with \"Add folder…\".", k.said), file: false }),
            Add::File(what) => file(what),
            Add::Unsure => unsure(),
            Add::Nothing => None,
        },
    }
}

impl Its {
    /// How many parts at the end of `dir`, a folder the player added (links in it followed; `chosen` with them), there or
    /// not, are the game's own. `files`: the names of the game's files, without their endings. None: it can't be told to
    /// be one game's. With that which of the two paths ends as it should.
    fn own<'a>(&self, chosen: &'a Path, dir: &'a Path, files: &[String]) -> Option<(usize, Option<&'a Path>)> {
        let parts = |p: &Path| p.iter().map(|p| Some(p.to_str()?.to_string())).collect::<Option<Vec<String>>>();
        let (at, picked) = (parts(dir)?, parts(chosen)?);
        let fits = |parts: &[String], ends: &str| {
            let ends: Vec<&str> = ends.split('/').collect();
            let last = parts.len().checked_sub(ends.len()).map(|n| &parts[n..]);
            last.is_some_and(|last| ends.iter().zip(last).all(|(like, name)| is(like, name, files)))
        };
        // (Where a link leads, the folders around the game's own may have other names.)
        let same = |own: usize| picked.len() >= own && at.ends_with(&picked[picked.len() - own..]);
        let kind = self.kind.ends.iter().find(|(ends, own)| fits(&at, ends) || (same(*own) && fits(&picked, ends)));
        let under = || dir.ancestors().nth(2).is_some_and(|d| Some(d) == self.under.as_deref()) && fits(&at, UNDER.0);
        let told = kind.map(|(ends, own)| (*own, Some(if fits(&at, ends) { dir } else { chosen })));
        told.or_else(|| under().then_some((UNDER.1, None)))
    }

    /// `dir` can be told to be one game's by its path.
    pub fn fits(&self, dir: &Path, files: &[String]) -> bool {
        self.own(dir, dir, files).is_some()
    }

    /// The game's save `dir` is, [`Its::own`] as this. None: it isn't one, or is another's.
    fn set(&self, chosen: &Path, dir: &Path, files: &[String]) -> Option<SaveSet> {
        let (own, place) = self.own(chosen, dir, files)?;
        // (Where the save folders are a link, the list is beside that. Two that say different things tell nothing.)
        let by_list = |rom: &PathBuf| {
            if ryujinx::one_list(chosen, dir) {
                return ryujinx::chosen(chosen, rom);
            }
            let [a, b] = [chosen, dir].map(|d| ryujinx::chosen(d, rom));
            let (a, b) = (a?, b?);
            if a.0 == UNLISTED { Some(b) } else { (a == b || b.0 == UNLISTED).then_some(a) }
        };
        // The folder of the user it is in: `{n}/savedata/…`.
        let user = place.and_then(|p| p.ancestors().nth(2));
        let by_folder = || self.called.zip(user).and_then(|(called, u)| Some(called(u, u.file_name()?.to_str()?)));
        let (who, for_good) = match &self.listed {
            Some(rom) => by_list(rom).map(|(who, game)| (Some(who), Some(game)))?,
            None => (by_folder(), None),
        };
        let at = dir.iter().map(|p| p.to_str()).collect::<Option<Vec<&str>>>()?;
        let (base, names) = at.split_at(at.len() - own);
        // (None has a character that means something in a pattern: `is`.)
        Some(SaveSet {
            pattern: Pattern::new(base.iter().collect::<PathBuf>(), &names.join("/"), false),
            core: self.core,
            reused: who.is_some() && for_good.is_none(),
            who: who.unwrap_or_default(),
            added: true,
            for_good,
        })
    }

    /// What to say of a folder that isn't [`Its::set`].
    fn refused(&self, chosen: &Path, dir: &Path, files: &[String]) -> String {
        match self.listed {
            Some(_) if self.own(chosen, dir, files).is_some() => ryujinx::NOT_ITS.into(),
            _ => self.kind.refused(),
        }
    }

    /// Any folder may be where `dir` is, a save's own: what the console writes with every save is missing there. (One
    /// that is gone, or was emptied, can be put back.)
    fn hollow(&self, dir: &Path) -> bool {
        let named = dir.file_name().and_then(|n| n.to_str()?.get(..9)).is_some_and(is_id);
        let any = self.kind.ends.iter().any(|(ends, _)| ends.ends_with("{save}"));
        any && !named && !dir.join(EVERY_SAVE).is_file() && !is_empty(dir)
    }
}

/// What a PlayStation 3 or PSP writes with every save.
pub const EVERY_SAVE: &str = "PARAM.SFO";

impl Kind {
    /// Said of a folder of the player's that isn't one.
    pub fn refused(&self) -> String {
        format!("this isn't the save folder of one game, so it isn't backed up. Choose {} instead.", self.said)
    }
}

/// The part `name` of a path is as `like` says ([`Kind::ends`]).
fn is(like: &str, name: &str, files: &[String]) -> bool {
    let plain = |n: &str| n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) && !n.starts_with('.');
    match like {
        "{n}" => super::named::is_number(name),
        "{id}" => is_id(name),
        "{number}" => name.len() == 16 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{save}" => plain(name) && !name.is_empty(),
        // (With a number after it when the machine has another BIOS.)
        "{file}" => {
            let number = |n: &str| n.strip_prefix('_').is_some_and(|n| n.len() < 3 && super::named::is_number(n));
            let of = |f: &String| name.strip_prefix(f.as_str()).is_some_and(|end| end.is_empty() || number(end));
            plain(name) && files.iter().any(of)
        }
        _ => match like.strip_prefix('{').and_then(|l| l.strip_suffix('}')?.parse::<usize>().ok()) {
            Some(len) => name.len() == len && name.bytes().all(|b| b.is_ascii_hexdigit()),
            None => walk::glob_match(like, name, false),
        },
    }
}

/// A game's number as Sony's consoles have it: "TEST12345".
fn is_id(name: &str) -> bool {
    let (letters, digits) = name.as_bytes().split_at(name.len().min(4));
    letters.iter().all(u8::is_ascii_uppercase) && digits.len() == 5 && digits.iter().all(u8::is_ascii_digit)
}

/// Nothing is in `dir`, or it isn't there.
fn is_empty(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut all) => all.next().is_none(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// What the player's own folders are.
#[derive(Default)]
pub struct Sorted {
    /// Those that aren't the game's save, with what to say.
    pub not_its: Vec<(PathBuf, String)>,
    /// Those that may be, but without [`EVERY_SAVE`]: only a backup that has it tells.
    pub hollow: Vec<SaveSet>,
    /// What Lodestar found by itself that is in one of them, which stands for it now.
    pub inside: Vec<SaveSet>,
}

/// Of the player's own `folders` (as they chose them, and with links followed), those that are a save of a game of one
/// of `kinds` go to `sets`, what Lodestar found itself, in the place of those in it. One that those cover is neither.
pub fn sort(folders: &[(PathBuf, PathBuf)], kinds: &[Its], files: &[String], sets: &mut Vec<SaveSet>) -> Sorted {
    let mut out = Sorted::default();
    for (chosen, dir) in folders.iter().filter(|(_, d)| !d.is_file()) {
        let its = kinds.iter().find_map(|k| Some((k, k.set(chosen, dir, files)?)));
        match (its, kinds.first()) {
            (Some((k, set)), _) => {
                let hollow = k.hollow(dir);
                if !hollow {
                    out.inside.extend(sets.extract_if(.., |s| s.is_in(dir)));
                }
                if sets.iter().any(|s| s.pattern.meets(dir)) {
                } else if hollow {
                    let why = format!(
                        "there is no \"{EVERY_SAVE}\" in this folder, which every save has, so it isn't backed up. You \
                         can still restore a backup of it. If it isn't one of this game's saves, choose {} instead.",
                        k.kind.said
                    );
                    out.not_its.push((dir.clone(), why));
                    out.hollow.push(set);
                } else {
                    sets.push(set);
                }
            }
            (None, Some(k)) if dir.is_dir() && !sets.iter().any(|s| s.folder_of(dir).is_some()) => {
                out.not_its.push((dir.clone(), k.refused(chosen, dir, files)));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests;
