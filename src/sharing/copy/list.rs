//! What a game consists of, as the other PC says it, and the check of that before the first byte is asked for.
//! None of it is trusted: one entry that isn't as it should be refuses the whole game.

use super::{edat, logins};
use crate::emulation::bios;
use crate::saves::emu::guard;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path};

/// The names of the folders a copy is made in. (The scans skip what begins with a dot.)
pub const OURS: &str = ".lodestar-copy-";

pub const MOST_ENTRIES: usize = 1_000_000;
/// 16 TB: no game is larger, and nothing below is counted wrong.
const MOST_BYTES: u64 = 1 << 44;
/// The longest name a drive holds, and what still fits in a path with the player's folder before it.
const LONGEST_NAME: usize = 255;
const LONGEST_PATH: usize = 3000;
const DEEPEST: usize = 64;
/// So many links one after another Linux follows.
const MOST_LINKS: usize = 40;
/// So many steps are followed for all links together: a list could be made to take hours.
const MOST_STEPS: usize = 4_000_000;
/// The names of all folders and what is in them, in bytes: each folder on the way to a file counts, so a short list
/// could stand for very many.
const MOST_NAMES: usize = 64 << 20;
/// What a file or folder takes on a drive besides its bytes, about.
const EACH: u64 = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// From the game's folder, its parts with `/` between.
    pub path: String,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    File {
        size: u64,
        /// When it was written, in nanoseconds: another time is another file.
        time: i64,
        /// It may be started.
        #[serde(default)]
        program: bool,
    },
    Link(String),
    /// (Told of only when it is empty.)
    Folder,
}

impl Entry {
    pub fn size(&self) -> u64 {
        if let What::File { size, .. } = self.what { size } else { 0 }
    }
}

/// Why a game isn't taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Odd {
    Empty,
    TooMany,
    TooLarge,
    /// A path that isn't one inside the game.
    Path(String),
    /// Twice in the list, or a file here and a folder there.
    Twice(String),
    /// A link that leads out of the game, or out of the folder of it that it is in.
    Link(String),
    /// Nothing an emulated game consists of: a link, a program, a key, a BIOS file.
    NotARom(String),
    /// Something of a PC game that never leaves a PC: a login, a key.
    Private(String),
    /// A Windows folder of Wine or Proton: this PC makes its own.
    Prefix(String),
    /// A PC game is one folder with everything in it: there is more, no folder, or one that doesn't show.
    NotAFolder,
}

/// A list that was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    entries: Vec<Entry>,
    /// What is in each folder ("": the game's own), a folder of the list or on the way to something in it.
    folders: HashMap<String, Vec<String>>,
    bytes: u64,
    /// Two names that differ only in capitals, for a drive that takes them for one.
    pub alike: Option<(String, String)>,
}

/// The plain names `path` is made of.
fn parts(path: &str) -> Option<Vec<&str>> {
    let plain = |name: &&str| {
        let mut c = Path::new(name).components();
        matches!((c.next(), c.next()), (Some(Component::Normal(_)), None))
            && name.len() <= LONGEST_NAME
            && !name.chars().any(char::is_control)
            && !name.to_lowercase().starts_with(OURS)
    };
    let parts: Vec<&str> = path.split('/').collect();
    (path.len() <= LONGEST_PATH && parts.len() <= DEEPEST && parts.iter().all(plain)).then_some(parts)
}

/// Whether the link at `path` stays at every step, also through others, in the game and in the folder right in that
/// which it is in: a PC game is one folder, and beside it are the player's other games. `steps`: how many are left.
fn stays(path: &str, links: &HashMap<&str, &str>, steps: &mut usize) -> bool {
    let mut at: Vec<&str> = path.split('/').collect();
    let Some(first) = at.pop().and_then(|_| links.get(path)) else { return false };
    let outermost = usize::from(!at.is_empty());
    let mut followed = 1;
    let mut left: Vec<&str> = first.rsplit('/').collect();
    let fine = |to: &str| !to.is_empty() && !to.starts_with('/') && !to.contains('\0') && to.len() <= LONGEST_PATH;
    if !fine(first) {
        return false;
    }
    while let Some(part) = left.pop() {
        let Some(fewer) = steps.checked_sub(1) else { return false };
        *steps = fewer;
        match part {
            "" | "." => {}
            ".." => {
                if at.len() <= outermost {
                    return false;
                }
                at.pop();
            }
            name => {
                at.push(name);
                if let Some(to) = links.get(at.join("/").as_str()) {
                    followed += 1;
                    if followed > MOST_LINKS || !fine(to) {
                        return false;
                    }
                    at.pop();
                    left.extend(to.rsplit('/'));
                }
            }
        }
    }
    true
}

/// The links of `all` (where each is, and what it says) that lead out of the game, for the PC that has it to leave out.
pub fn leading_out(all: &[(String, String)]) -> Vec<String> {
    let links: HashMap<&str, &str> = all.iter().map(|(at, to)| (at.as_str(), to.as_str())).collect();
    let mut steps = MOST_STEPS;
    links.keys().filter(|l| !stays(l, &links, &mut steps)).map(|l| l.to_string()).collect()
}

/// Whether `path` is one a list may have.
pub fn fits(path: &str) -> bool {
    parts(path).is_some()
}

/// The endings in the save backups' list that are only settings: a game may have such a file of its own.
const SETTINGS: &[&str] = &["cfg", "ini", "toml", "opt"];
/// Tickets, disc keys and licences those don't have to know, as they never are saves.
const LICENCES: &[&str] = &["tik", "dkey", "pup"];
const LICENCE_FILES: &[&str] = &["cetk", "work.bin", "cert.bin"];

/// Keys, licences, firmware and BIOS files by their name (lower case): they never leave a PC, and none is taken. (Not a
/// PS3 game's `.edat`: [`edat`] tells those apart.)
pub fn never_named(name: &str) -> bool {
    a_keys_name(name) || bios::table().any(|b| !b.file.is_empty() && b.base_name().eq_ignore_ascii_case(name))
}

/// The same without the BIOS files: many of those have names like `exec.bin`, which a PC game may have too.
pub fn a_keys_name(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
    guard::PRIVATE.contains(&name)
        || (guard::PRIVATE_ENDINGS.contains(&ending) && !SETTINGS.contains(&ending) && ending != "edat")
        || LICENCES.contains(&ending)
        || LICENCE_FILES.contains(&name)
}

/// Whether there is only what an emulated game may consist of. (Before [`List::check`], as it is quick.)
pub fn only_a_rom(entries: &[Entry]) -> Result<(), Odd> {
    let fits = |e: &Entry| match e.what {
        What::File { program, size, .. } => {
            let name = e.path.rsplit('/').next().unwrap_or_default().to_lowercase();
            !program && !never_named(&name) && (!edat::is_one(&e.path) || edat::may_be(&e.path, size))
        }
        What::Folder => true,
        What::Link(_) => false,
    };
    entries.iter().find(|e| !fits(e)).map_or(Ok(()), |e| Err(Odd::NotARom(e.path.clone())))
}

/// Whether nothing in the list of a PC game is one of those that stay, by its name. (What is in a file only the PC that
/// has it can tell before it is sent.)
pub fn only_a_pc_game(entries: &[Entry]) -> Result<(), Odd> {
    let stays = |e: &&Entry| {
        let name = e.path.rsplit('/').next().unwrap_or_default().to_lowercase();
        let file = matches!(e.what, What::File { .. });
        (file && logins::by_name(&e.path)) || (file && a_keys_name(&name) && !MAY_BE_A_GAMES.contains(&name.as_str()))
    };
    // (The scan takes a folder with these for a prefix, and lists what store launchers have in it.)
    let of_wine = |name: &str| ["drive_c", "dosdevices"].contains(&name.to_lowercase().as_str());
    if let Some(e) = entries.iter().find(|e| e.path.split('/').any(of_wine)) {
        return Err(Odd::Prefix(e.path.clone()));
    }
    entries.iter().find(stays).map_or(Ok(()), |e| Err(Odd::Private(e.path.clone())))
}

/// Whether the folder of the PC game that `main` starts would be `~/Games/Lodestar`, where each new game's prefix goes.
pub fn is_where_prefixes_go(into: &Path, main: &str) -> bool {
    into.ends_with("Games") && main.split('/').next().is_some_and(|its| its.eq_ignore_ascii_case("Lodestar"))
}

/// Names of keys and licences that a PC game may well use, for its keyboard or a scene: what is in them decides.
pub const MAY_BE_A_GAMES: &[&str] = &["keys.txt", "act.dat", "work.bin"];

/// Whether the scan takes a folder for a game or an update because of this name in it (`folder_game` in
/// `scan/emulation/walk.rs`).
pub fn marks_a_game(name: &str) -> bool {
    const MARKS: &[&str] = &[
        "eboot.bin",
        "sce_sys",
        "ps3_game",
        "param.sfo",
        "usrdir",
        "code",
        "content",
        "meta",
        "title.tmd",
        "psp_game",
        "eboot.pbp",
    ];
    let name = name.to_lowercase();
    MARKS.contains(&name.as_str()) || name.starts_with("tmd.")
}

impl List {
    pub fn check(entries: Vec<Entry>) -> Result<List, Odd> {
        if entries.is_empty() {
            return Err(Odd::Empty);
        }
        if entries.len() > MOST_ENTRIES {
            return Err(Odd::TooMany);
        }
        let (mut bytes, mut names) = (0u64, 0);
        let mut folders: HashMap<String, Vec<String>> = HashMap::from([(String::new(), vec![])]);
        let mut files: HashMap<&str, ()> = HashMap::new();
        let mut links: HashMap<&str, &str> = HashMap::new();
        for e in &entries {
            let parts = parts(&e.path).ok_or_else(|| Odd::Path(e.path.clone()))?;
            bytes = bytes.checked_add(e.size()).filter(|b| *b <= MOST_BYTES).ok_or(Odd::TooLarge)?;
            // The folders it is in, from the outermost on.
            let mut end = 0;
            let mut above = "";
            for (n, part) in parts.iter().enumerate() {
                end += part.len() + usize::from(n > 0);
                let here = &e.path[..end];
                let last = n + 1 == parts.len();
                if files.contains_key(here) || (last && folders.contains_key(here)) {
                    return Err(Odd::Twice(here.to_string()));
                }
                let folder = !last || e.what == What::Folder;
                if !folders.contains_key(here) {
                    folders.entry(above.to_string()).or_default().push(part.to_string());
                    names += part.len();
                    if folder {
                        folders.insert(here.to_string(), vec![]);
                        names += here.len();
                    }
                    if folders.len() > MOST_ENTRIES || names > MOST_NAMES {
                        return Err(Odd::TooMany);
                    }
                }
                if !folder {
                    files.insert(here, ());
                }
                above = here;
            }
            if let What::Link(to) = &e.what {
                links.insert(&e.path, to);
            }
        }
        let mut steps = MOST_STEPS;
        if let Some(out) = links.keys().find(|l| !stays(l, &links, &mut steps)) {
            return Err(Odd::Link(out.to_string()));
        }
        let alike = folders.iter().find_map(|(folder, names)| {
            let mut seen = HashMap::new();
            let whole = |n: &str| if folder.is_empty() { n.to_string() } else { format!("{folder}/{n}") };
            names.iter().find_map(|n| seen.insert(n.to_lowercase(), n).map(|other| (whole(other), whole(n))))
        });
        Ok(List { entries, folders, bytes, alike })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// What it takes on a drive besides the bytes.
    pub fn around(&self) -> u64 {
        EACH * (self.entries.len() + self.folders.len()) as u64
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The one folder everything is in.
    pub fn one_folder(&self) -> Option<&str> {
        match self.names_in("")? {
            [name] => self.names_in(name).map(|_| name.as_str()),
            _ => None,
        }
    }

    /// The names right in `folder` ("": the game's own). None: it is no folder of the game.
    pub fn names_in(&self, folder: &str) -> Option<&[String]> {
        self.folders.get(folder).map(Vec::as_slice)
    }

    /// The folders of the game, each before those in it.
    pub fn folders(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.folders.keys().map(String::as_str).filter(|f| !f.is_empty()).collect();
        all.sort_unstable();
        all
    }

    /// The characters in its names that some drives (Windows' own) can't hold.
    pub fn special(&self) -> String {
        let mut found: Vec<char> = r#"<>:"|?*\"#.chars().filter(|c| self.any_name(|n| n.contains(*c))).collect();
        // (Such drives drop a dot or a space at the end.)
        found.extend(['.', ' '].into_iter().filter(|c| self.any_name(|n| n.ends_with(*c))).take(1));
        found.into_iter().collect()
    }

    /// How long the longest of its names is, and that name.
    pub fn longest(&self) -> (usize, &str) {
        self.folders.values().flatten().map(|n| (n.len(), n.as_str())).max().unwrap_or_default()
    }

    fn any_name(&self, f: impl Fn(&str) -> bool) -> bool {
        self.folders.values().flatten().any(|n| f(n))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn file(path: &str, size: u64) -> Entry {
        Entry { path: path.into(), what: What::File { size, time: 7, program: false } }
    }

    pub fn link(path: &str, to: &str) -> Entry {
        Entry { path: path.into(), what: What::Link(to.into()) }
    }

    pub fn folder(path: &str) -> Entry {
        Entry { path: path.into(), what: What::Folder }
    }

    fn odd(entries: Vec<Entry>) -> Odd {
        List::check(entries).unwrap_err()
    }

    #[test]
    fn a_game_as_it_should_be_is_taken() {
        let l = List::check(vec![
            file("game.cue", 3),
            file("tracks/one.bin", 10),
            file("tracks/deep/two.bin", 20),
            folder("saves"),
            link("tracks/latest.bin", "deep/../deep/./two.bin"),
            link("lib.so", "tracks/latest.bin"),
        ])
        .unwrap();
        assert_eq!(l.bytes(), 33);
        assert_eq!(l.folders(), ["saves", "tracks", "tracks/deep"]);
        assert_eq!(l.names_in("").unwrap(), ["game.cue", "tracks", "saves", "lib.so"]);
        assert_eq!(l.names_in("saves").unwrap().len(), 0);
        assert_eq!(l.names_in("game.cue"), None);
        assert_eq!((l.alike.as_ref(), l.special().as_str()), (None, ""));
    }

    #[test]
    fn a_path_that_isnt_in_the_game_is_refused() {
        let long = "x".repeat(256);
        let deep = vec!["d"; 65].join("/");
        let paths = [
            "",
            "/etc/passwd",
            "../up",
            "a/../../up",
            "a/..",
            "a//b",
            "a/",
            "/",
            ".",
            "./a",
            "a/./b",
            "a\0b",
            "a\nb",
            ".lodestar-copy-1/x",
            "a/.LODESTAR-copy-x",
            &long,
            &deep,
        ];
        for path in paths {
            assert_eq!(odd(vec![file("fine", 1), file(path, 1)]), Odd::Path(path.into()), "{path}");
        }
        assert_eq!(odd(vec![folder("a/../..")]), Odd::Path("a/../..".into()));
        assert_eq!(odd(vec![link("../l", "x")]), Odd::Path("../l".into()));
        // (Odd, but plain names all the same.)
        for path in ["~/game.sh", "-rf", "...", ".hidden", "a b", "$HOME", "journal.json"] {
            assert!(List::check(vec![file(path, 1)]).is_ok(), "{path}");
        }
    }

    #[test]
    fn nothing_is_in_the_list_twice() {
        for (a, b, twice) in [
            (file("a", 1), file("a", 1), "a"),
            (file("a", 1), file("a/b", 1), "a"),
            (file("a/b", 1), file("a", 1), "a"),
            (link("a", "b"), file("a/c", 1), "a"),
            (file("a/c", 1), link("a", "b"), "a"),
            (file("a/c", 1), folder("a"), "a"),
            (folder("a"), folder("a"), "a"),
            (folder("a"), file("a", 1), "a"),
        ] {
            assert_eq!(odd(vec![a.clone(), b.clone()]), Odd::Twice(twice.into()), "{a:?} {b:?}");
        }
        assert!(List::check(vec![folder("a"), file("a/b", 1)]).is_ok());
    }

    #[test]
    fn a_link_stays_in_the_game_at_every_step() {
        for to in ["/etc/passwd", "", "..", "../x", "sub/../../x", "a\0b", "sub/../../in/file"] {
            assert_eq!(odd(vec![file("sub/file", 1), link("l", to)]), Odd::Link("l".into()), "{to}");
        }
        // Through another one: `up` leads to `a`, so `up/../..` is out.
        let through = vec![file("a/b/f", 1), link("a/b/up", ".."), link("l", "a/b/up/../../x")];
        assert_eq!(odd(through), Odd::Link("l".into()));
        // In a circle.
        assert!(matches!(odd(vec![link("a", "b"), link("b", "a")]), Odd::Link(_)));
        assert_eq!(odd(vec![link("a", "a")]), Odd::Link("a".into()));
        // To what isn't there, or a folder above, all inside.
        assert!(List::check(vec![link("s/a", "gone"), link("s/d/top", ".."), link("s/t", "d/top/a")]).is_ok());
    }

    /// Beside a PC game's folder are the player's other ones.
    #[test]
    fn a_link_stays_in_the_folder_it_is_in() {
        for to in ["..", "../Other/save", "d/../../Other", "d/up/../../Other"] {
            let game = vec![file("Quest/d/f", 1), link("Quest/d/up", ".."), link("Quest/l", to)];
            assert_eq!(odd(game), Odd::Link("Quest/l".into()), "{to}");
        }
        assert_eq!(odd(vec![link("Quest/d/top", "../..")]), Odd::Link("Quest/d/top".into()));
        assert!(List::check(vec![file("Quest/d/f", 1), link("Quest/d/l", "../d/f"), link("Quest/all", ".")]).is_ok());
    }

    #[test]
    fn a_list_has_an_end() {
        assert_eq!(odd(vec![]), Odd::Empty);
        assert_eq!(odd(vec![file("a", u64::MAX), file("b", 2)]), Odd::TooLarge);
        assert_eq!(odd(vec![file("a", MOST_BYTES), file("b", 1)]), Odd::TooLarge);
        assert_eq!(odd(vec![folder("a"); MOST_ENTRIES + 1]), Odd::TooMany);
        // Few entries, but very many folders on the way to them, or very long names of such.
        let deep = |n: usize| file(&format!("{n}{}/f", "/a".repeat(DEEPEST - 2)), 0);
        assert_eq!(odd((0..20_000).map(deep).collect()), Odd::TooMany);
        let long = |n: usize| file(&format!("{n:0200}{}/f", format!("/{}", "a".repeat(200)).repeat(12)), 0);
        assert_eq!(odd((0..5_000).map(long).collect()), Odd::TooMany);
    }

    /// Each link is followed through 39 others with long ways: hours for all of them.
    #[test]
    fn links_arent_followed_for_ever() {
        let way = format!("a/{}", "x/../".repeat(500));
        let mut all: Vec<Entry> = (1..39).map(|n| link(&format!("l{n}"), &format!("{way}../l{}", n - 1))).collect();
        all.push(file("l0", 1));
        assert!(List::check(all.clone()).is_ok());
        all.extend((0..100_000).map(|n| link(&format!("m{n}"), "l38")));
        assert!(matches!(odd(all), Odd::Link(_)));
    }

    #[test]
    fn names_some_drives_cant_hold_are_known() {
        let l = List::check(vec![file("Data/a", 1), file("data/b", 1), file("x/Ä", 1), file("x/ä", 1)]).unwrap();
        assert!(l.alike.is_some());
        let l = List::check(vec![file("s/Save", 1), file("t/save", 1), file("What?: a game.", 1)]).unwrap();
        assert_eq!((l.alike.as_ref(), l.special().as_str()), (None, ":?."));
    }

    #[test]
    fn it_goes_over_as_it_is() {
        let all = vec![file("a", 5), link("b", "a"), folder("c")];
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(text.matches("path").count(), 3);
        assert_eq!(serde_json::from_str::<Vec<Entry>>(&text).unwrap(), all);
    }

    #[test]
    fn an_emulated_game_has_neither_links_nor_programs_nor_keys() {
        let program = Entry { path: "d/run".into(), what: What::File { size: 1, time: 7, program: true } };
        for bad in [link("l", "a"), program, file("x/prod.keys", 1), file("NeoGeo.zip", 1), file("PS3UPDAT.PUP", 1)] {
            assert_eq!(only_a_rom(&[file("a", 1), folder("b"), bad.clone()]), Err(Odd::NotARom(bad.path)));
        }
        for bad in [file("a.rap", 500), file("exdata/a.edat", 500), file("a.edat", 0), file("a.edat", 3)] {
            assert_eq!(only_a_rom(std::slice::from_ref(&bad)), Err(Odd::NotARom(bad.path)));
        }
        assert_eq!(only_a_rom(&[file("a", 1), folder("b"), file("b/a.edat", 500)]), Ok(()));
    }
}
