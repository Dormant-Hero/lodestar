//! Which folder a PC game is, or why that can't be told. Whoever wrote the entry in the library only had to name the
//! program: its folder may be one below the game's (`bin/x64`), or one with everything else in it too (`~/Downloads`).
//! So nothing is guessed wider than what is surely the game's, and each folder is looked at where links lead.

use crate::addgame::{is_for_many, norm_name};
use crate::emulation::detect::xdg_user_dir;
use crate::saves::lutris::{BIN_DIRS, too_broad};
use std::collections::HashSet;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Why a game's folder can't be copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// The program isn't there (now).
    Gone,
    /// What starts it isn't a file of the game, or isn't in the folder the player set; or that folder may be one for
    /// many things, or only a part of the game, and the player set none.
    Unclear,
    /// The folder is one for many things: the home folder, a drive, `Downloads`.
    Wide,
    /// It is in a Windows folder of Wine or Proton, or holds one.
    Prefix,
    /// Another game of the library is in it.
    Shared,
    /// A store's launcher keeps it.
    Store,
}

/// What is known of the folder besides the program's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    Nothing,
    /// The player's own word.
    Set(PathBuf),
    /// Folders its launcher has for it.
    Launcher(Vec<PathBuf>),
}

/// Another game of the library.
#[derive(Clone, Debug, Default)]
pub struct Other {
    pub name: String,
    /// Its program, folder and files, as far as they are known.
    pub at: Vec<PathBuf>,
    /// A store's launcher keeps it.
    pub store: bool,
}

/// What else there is on this PC.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub home: PathBuf,
    /// Lodestar's own folders, the backups, the launchers' data.
    pub never: Vec<PathBuf>,
    /// The library without the game.
    pub others: Vec<Other>,
}

/// A game's folder, links followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Its {
    pub dir: PathBuf,
    /// What starts it, a file in there.
    pub program: PathBuf,
}

/// Folders programs are in, below the game's own, besides [`BIN_DIRS`].
const MORE_BIN_DIRS: &[&str] = &[
    "linux",
    "linux32",
    "linux64",
    "linux_x64",
    "lin64",
    "x86_64",
    "amd64",
    "win_x64",
    "win_x86",
    "bin_x64",
    "bin_x86",
    "windows",
];
/// Folders that may be a part of a game too, with the rest beside them.
const PARTS: &[&str] = &[
    "client",
    "release",
    "debug",
    "build",
    "dist",
    "game",
    "launcher",
    "app",
    "application",
    "program",
    "exe",
    "main",
];
/// Folders for many things, besides those Lodestar knows of when a game is added.
const FOR_MANY: &[&str] = &[
    "pictures",
    "videos",
    "music",
    "public",
    "templates",
    "dropbox",
    "nextcloud",
    "onedrive",
    "google drive",
    "programs",
    "apps",
    "software",
    "roms",
    "backup",
    "backups",
    "temp",
    "tmp",
    "my games",
    "steamlibrary",
    "spiele",
    "jeux",
    "juegos",
    "giochi",
    "jogos",
    "spellen",
    "spel",
    "spill",
    "gry",
    "hry",
    "pelit",
    "oyunlar",
    "игры",
    "ігри",
    "ゲーム",
    "游戏",
    "遊戲",
    "게임",
];
const USERS: &[&str] = &[
    "xdg-desktop",
    "xdg-documents",
    "xdg-download",
    "xdg-music",
    "xdg-pictures",
    "xdg-public-share",
    "xdg-templates",
    "xdg-videos",
];

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn is_bin(p: &Path) -> bool {
    let name = name_of(p);
    // (Whatever a build for another system is called: `Binaries/WinGDK`.)
    BIN_DIRS.contains(&name.as_str())
        || MORE_BIN_DIRS.contains(&name.as_str())
        || p.parent().is_some_and(|above| name_of(above) == "binaries")
}

/// `p` as it is on most systems: where the system itself is read-only, `/home` and others lead into `/var`.
fn as_usual(p: &Path) -> PathBuf {
    let Ok(way) = p.strip_prefix("/var") else { return p.to_path_buf() };
    let there = ["home", "mnt", "opt", "srv", "media"].iter().any(|d| way.starts_with(d));
    if there { Path::new("/").join(way) } else { p.to_path_buf() }
}

/// Whether `d` can be one game's by its name and place, whatever is in it: `/opt/Quest`, but no folder of a person or
/// a drive.
fn may_be_one(d: &Path) -> bool {
    let above = d.parent().unwrap_or(d);
    d.components().count() >= 3
        && !["/home", "/media", "/run/media"].iter().any(|p| above == Path::new(p))
        && !is_for_many(d)
        && !FOR_MANY.contains(&name_of(d).as_str())
}

/// Both as it is written and where it leads.
fn ways(p: &Path) -> Vec<PathBuf> {
    let written: PathBuf = p.components().collect();
    let real = written.canonicalize().ok().filter(|r| *r != written);
    std::iter::once(written).chain(real).collect()
}

/// Whether another drive begins at `p`, or whether that can't be told.
pub fn is_a_drive(p: &Path) -> bool {
    let Ok(path) = CString::new(p.as_os_str().as_bytes()) else { return true };
    // SAFETY: all zero is a valid `statx`.
    let mut s: libc::statx = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string, only read, and a struct to be filled.
    let r = unsafe {
        libc::statx(libc::AT_FDCWD, path.as_ptr(), libc::AT_SYMLINK_NOFOLLOW, libc::STATX_BASIC_STATS, &raw mut s)
    };
    if r != 0 {
        return true;
    }
    let told = libc::STATX_ATTR_MOUNT_ROOT as u64;
    if s.stx_attributes_mask & told != 0 {
        // (A Btrfs subvolume has a number of its own, but is no other drive.)
        return s.stx_attributes & told != 0;
    }
    let of = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
    p.parent().is_none_or(|above| of(above) != of(p))
}

/// Whether `dir` is a Windows folder of Wine or Proton.
pub fn is_a_prefix(dir: &Path) -> bool {
    // (A folder that is only called `pfx` may hold a game's effects.)
    ["drive_c", "dosdevices", "pfx/drive_c", "pfx/dosdevices"].iter().any(|d| dir.join(d).is_dir())
}

/// Whether `p` is in one.
fn in_a_prefix(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("drive_c")) || p.ancestors().any(is_a_prefix)
}

impl Around {
    /// The home folder, as it is written and where it leads.
    fn homes(&self) -> Vec<PathBuf> {
        ways(&self.home).iter().map(|h| as_usual(h)).collect()
    }

    /// Whether the folder `d` (links followed) can't be one game's, by its place.
    fn wide(&self, d: &Path) -> bool {
        // (The names are the desktop's language's.)
        let users = USERS.iter().filter_map(|n| xdg_user_dir(&self.home, n));
        if users.flat_map(|u| ways(&u)).any(|u| u == d) || is_a_drive(d) {
            return true;
        }
        let d = &*as_usual(d);
        // (Behind a link the home folder is another one.)
        self.homes().iter().any(|home| {
            too_broad(d, home)
                // What doesn't show there is settings and programs' data, but for one folder that is for games.
                || d.strip_prefix(home).is_ok_and(|way| {
                    let hidden = way.iter().any(|n| n.as_encoded_bytes().starts_with(b"."));
                    hidden && !way.strip_prefix(".local/share/games").is_ok_and(|w| w.iter().next().is_some_and(shows))
                })
        }) || !may_be_one(d)
            || !d.file_name().is_some_and(shows)
    }

    /// Whether only the player can say that `d` is the game `name`, all of it and nothing else: a folder right in the
    /// home folder, or one with a name like `Client`. One called like the game is.
    fn is_doubtful(&self, d: &Path, name: &str) -> bool {
        let (its, game) = (norm_name(&name_of(d)), norm_name(name));
        if its.len() >= 3 && game.len() >= 3 && (its.contains(&game) || game.contains(&its)) {
            return false;
        }
        let d = &*as_usual(d);
        PARTS.contains(&name_of(d).as_str()) || self.homes().iter().any(|h| d.parent() == Some(h))
    }

    /// Why `dir` (links followed) isn't to be copied for the game `name` with this `program`.
    fn refuses(&self, dir: &Path, program: &Path, name: &str) -> Option<Unfit> {
        if dir.iter().any(|n| n.eq_ignore_ascii_case("steamapps")) {
            return Some(Unfit::Store);
        }
        if in_a_prefix(dir) {
            return Some(Unfit::Prefix);
        }
        // (Said first: a folder further in, like `bin`, may be too wide a name besides.)
        let homes = self.homes();
        let one = |p: &Path| may_be_one(&as_usual(p)) && !homes.iter().any(|h| h.starts_with(as_usual(p)));
        let in_a_stores = |o: &Other| o.at.iter().flat_map(|p| ways(p)).any(|p| dir.starts_with(&p) && one(&p));
        if self.others.iter().any(|o| o.store && in_a_stores(o)) {
            return Some(Unfit::Store);
        }
        if self.wide(dir) {
            return Some(Unfit::Wide);
        }
        let never = self.never.iter().flat_map(|n| ways(n));
        if never.into_iter().any(|n| dir.starts_with(&n) || n.starts_with(dir)) {
            return Some(Unfit::Wide);
        }
        let mut found = None;
        for o in &self.others {
            let at: HashSet<PathBuf> = o.at.iter().flat_map(|p| ways(p)).collect();
            // (A game of a store may be in the library a second time, added by hand.)
            if o.store && at.iter().any(|p| p.starts_with(dir)) {
                return Some(Unfit::Store);
            }
            let same = norm_name(&o.name) == norm_name(name) || at.contains(program);
            if !same && at.iter().any(|p| p.starts_with(dir)) {
                found = Some(Unfit::Shared);
            }
        }
        found
    }

    /// The folder of the game `name`, which `program` starts.
    pub fn folder_of(&self, name: &str, program: &Path, known: &Known) -> Result<Its, Unfit> {
        if !program.is_absolute() {
            return Err(Unfit::Unclear);
        }
        let program = program.canonicalize().map_err(|_| Unfit::Gone)?;
        if !program.is_file() {
            return Err(Unfit::Gone);
        }
        let holds = |d: &PathBuf| program.starts_with(d) && program != **d;
        let real = |d: &Path| d.canonicalize().ok().filter(|d| holds(d));
        let dir = match known {
            Known::Set(dir) => real(dir).ok_or(Unfit::Unclear)?,
            // (The outermost it has, if that is fine.)
            Known::Launcher(dirs) => {
                // (Some only know the folder the program is in.)
                let mut dirs: Vec<PathBuf> = dirs.iter().filter_map(|d| real(d)).collect();
                dirs.push(above_programs(&program));
                dirs.sort_by_key(|d| d.components().count());
                let fits = |d: &PathBuf| self.refuses(d, &program, name).is_none();
                dirs.iter().find(|d| fits(d)).cloned().unwrap_or_else(|| above_programs(&program))
            }
            Known::Nothing => above_programs(&program),
        };
        match self.refuses(&dir, &program, name) {
            Some(no) => Err(no),
            None if !matches!(known, Known::Set(_)) && self.is_doubtful(&dir, name) => Err(Unfit::Unclear),
            None => Ok(Its { dir, program }),
        }
    }

    /// The one file a game is: an AppImage, which usually lies among others.
    pub fn file_of(&self, program: &Path) -> Result<PathBuf, Unfit> {
        let program = program.canonicalize().map_err(|_| Unfit::Gone)?;
        // (Whoever put it into a prefix or a launcher's folder, that is no place for one.)
        match program.parent() {
            _ if !program.is_file() => Err(Unfit::Gone),
            Some(d) if d.iter().any(|n| n.eq_ignore_ascii_case("steamapps")) => Err(Unfit::Store),
            Some(d) if in_a_prefix(d) => Err(Unfit::Prefix),
            _ => Ok(program),
        }
    }
}

fn shows(name: &std::ffi::OsStr) -> bool {
    !name.as_encoded_bytes().starts_with(b".")
}

/// The folder `program` is in, or the one above when that is only for programs: `Game/bin/x64/game`.
fn above_programs(program: &Path) -> PathBuf {
    let mut dir = program.parent().unwrap_or(program);
    let mut last = PathBuf::new();
    while is_bin(dir)
        && let Some(above) = dir.parent()
    {
        last = dir.to_path_buf();
        dir = above;
    }
    // An Unreal game: `Quest/Quest/Binaries/Linux/Quest`, with `Quest/Engine` beside it.
    match dir.parent() {
        Some(above) if name_of(&last) == "binaries" && above.join("Engine").is_dir() => above.to_path_buf(),
        _ => dir.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Pc {
        t: tempfile::TempDir,
        around: Around,
    }

    impl Pc {
        fn new(files: &[&str]) -> Pc {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().canonicalize().unwrap().join("home/me");
            std::fs::create_dir_all(&home).unwrap();
            let pc = Pc { t, around: Around { home, ..Default::default() } };
            files.iter().for_each(|f| pc.file(f));
            pc
        }

        fn at(&self, p: &str) -> PathBuf {
            self.around.home.join(p)
        }

        fn file(&self, p: &str) {
            std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
            std::fs::write(self.at(p), p).unwrap();
        }

        fn of(&self, program: &str, known: &Known) -> Result<String, Unfit> {
            let its = self.around.folder_of("Quest", &self.at(program), known)?;
            assert!(its.program.starts_with(&its.dir) && its.program.is_file());
            Ok(its.dir.strip_prefix(&self.around.home).unwrap_or(&its.dir).to_string_lossy().into_owned())
        }

        fn other(&mut self, name: &str, at: &str, store: bool) {
            self.around.others.push(Other { name: name.into(), at: vec![self.at(at)], store });
        }
    }

    const NOTHING: &Known = &Known::Nothing;

    #[test]
    fn a_program_folder_isnt_the_game() {
        let programs = [
            ("Games/Quest/quest", "Games/Quest"),
            ("Games/Quest/bin/x64/quest.exe", "Games/Quest"),
            ("Games/Quest/Binaries/Win64/quest.exe", "Games/Quest"),
            ("Games/Quest/Binaries/WinGDK/quest.exe", "Games/Quest"),
            ("Games/Unreal/Quest/Binaries/Linux/Quest", "Games/Unreal"),
            (".local/share/games/Quest/quest", ".local/share/games/Quest"),
        ];
        let pc = Pc::new(&programs.map(|p| p.0));
        pc.file("Games/Unreal/Engine/x");
        for (program, dir) in programs {
            assert_eq!(pc.of(program, NOTHING).as_deref(), Ok(dir), "{program}");
        }
    }

    #[test]
    fn folders_for_many_things_are_refused() {
        let wide = [
            "quest",
            "Games/quest",
            "Games/bin/quest",
            "Downloads/quest",
            "bin/quest",
            "Desktop/quest.exe",
            ".local/share/games/quest",
            ".local/share/quest/quest",
            ".ssh/x/quest",
            ".config/app/quest/quest",
            "Games/.hidden/quest",
            "Pictures/quest",
            "Dropbox/quest",
            "disk/Spiele/quest",
        ];
        let pc = Pc::new(&wide);
        for program in wide {
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
            // … also when the player or a launcher says so.
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert_eq!(pc.of(program, &Known::Set(dir.clone())), Err(Unfit::Wide), "{program}");
            assert_eq!(pc.of(program, &Known::Launcher(vec![dir])), Err(Unfit::Wide), "{program}");
        }
        for above in ["", "..", "../.."] {
            assert_eq!(pc.of("Games/quest", &Known::Set(pc.at(above))), Err(Unfit::Wide), "{above}");
        }
        let sh = Path::new("/bin/sh");
        assert_eq!(pc.around.folder_of("Quest", sh, NOTHING), Err(Unfit::Wide));
        assert_eq!(pc.around.folder_of("Quest", sh, &Known::Set("/".into())), Err(Unfit::Wide));
        assert!(is_a_drive(Path::new("/proc")) && !is_a_drive(&pc.around.home));
    }

    /// They are called otherwise in other languages, and the desktop says how.
    #[test]
    fn the_users_folders_are_known_in_every_language() {
        let pc = Pc::new(&["Téléchargements/quest", "disk/Bilder/quest", "Quest/quest", "Zeug/quest", "Zeug/Q/quest"]);
        pc.file(".config/user-dirs.dirs");
        let says = "XDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\nXDG_PICTURES_DIR=\"$HOME/disk/Bilder\"\n";
        std::fs::write(pc.at(".config/user-dirs.dirs"), says).unwrap();
        for program in ["Téléchargements/quest", "disk/Bilder/quest"] {
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
            assert_eq!(pc.of(program, &Known::Set(dir)), Err(Unfit::Wide), "{program}");
        }
        // Any other right in the home folder is the game's when it is called like it, or the player says so.
        assert_eq!(pc.of("Quest/quest", NOTHING).as_deref(), Ok("Quest"));
        assert_eq!(pc.of("Zeug/quest", NOTHING), Err(Unfit::Unclear));
        assert_eq!(pc.of("Zeug/quest", &Known::Launcher(vec![pc.at("Zeug")])), Err(Unfit::Unclear));
        assert_eq!(pc.of("Zeug/quest", &Known::Set(pc.at("Zeug"))).as_deref(), Ok("Zeug"));
        assert_eq!(pc.of("Zeug/Q/quest", NOTHING).as_deref(), Ok("Zeug/Q"));
    }

    #[test]
    fn a_part_of_a_game_isnt_taken_for_all_of_it() {
        let pc = Pc::new(&["Games/Q/Client/quest.exe", "Games/Q/release/quest", "Games/Game/quest"]);
        for program in ["Games/Q/Client/quest.exe", "Games/Q/release/quest", "Games/Game/quest"] {
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Unclear), "{program}");
            let dir = pc.at(program).parent().unwrap().to_path_buf();
            assert!(pc.of(program, &Known::Set(dir)).is_ok(), "{program}");
        }
        let its = pc.around.folder_of("Game", &pc.at("Games/Game/quest"), NOTHING);
        assert_eq!(its.map(|i| i.dir), Ok(pc.at("Games/Game")), "called like it");
    }

    /// Where the system is read-only, `/home` leads to `/var/home`: nothing below `/var` is a game's otherwise.
    #[test]
    fn a_home_folder_elsewhere_changes_nothing() {
        assert_eq!(as_usual(Path::new("/var/home/me/Games/Q")), Path::new("/home/me/Games/Q"));
        assert_eq!(as_usual(Path::new("/var/lib/x")), Path::new("/var/lib/x"));
        assert_eq!(as_usual(Path::new("/var/homes/x")), Path::new("/var/homes/x"));
        let around = |home: &str| Around { home: home.into(), ..Default::default() };
        for home in ["/home/me", "/var/home/me"] {
            // (Folders that aren't there count as drives, so only the parts of it are asked.)
            assert_eq!(around(home).homes()[0], Path::new("/home/me"));
        }
        for one in ["/opt/Quest", "/games/Quest", "/mnt/Quest", "/home/me/x/Quest"] {
            assert!(may_be_one(Path::new(one)), "{one}");
        }
        for many in ["/opt", "/home/you", "/media/me", "/run/media/me", "/mnt/games", "/mnt/x/Spiele", "/"] {
            assert!(!may_be_one(Path::new(many)), "{many}");
        }
        // The home folder is a link itself.
        let mut pc = Pc::new(&["Games/Q/quest", "Downloads/quest"]);
        let link = pc.t.path().canonicalize().unwrap().join("home/link");
        symlink(&pc.around.home, &link).unwrap();
        let real = std::mem::replace(&mut pc.around.home, link);
        let its = |p: &str| pc.around.folder_of("Quest", &pc.at(p), NOTHING).map(|i| i.dir);
        assert_eq!(its("Games/Q/quest"), Ok(real.join("Games/Q")));
        assert_eq!(its("Downloads/quest"), Err(Unfit::Wide));
    }

    /// Bottles only knows the program's own folder, and so may Lutris.
    #[test]
    fn a_launchers_folder_may_be_the_programs() {
        let pc = Pc::new(&["Games/Q/bin/x64/quest.exe", "Games/U/Quest/Binaries/Win64/quest.exe", "Games/U/Engine/x"]);
        for (program, dir) in
            [("Games/Q/bin/x64/quest.exe", "Games/Q"), ("Games/U/Quest/Binaries/Win64/quest.exe", "Games/U")]
        {
            let its = pc.at(program).parent().unwrap().to_path_buf();
            let two = vec![its.clone(), its.parent().unwrap().to_path_buf()];
            for known in [Known::Launcher(vec![]), Known::Launcher(vec![its]), Known::Launcher(two)] {
                assert_eq!(pc.of(program, &known).as_deref(), Ok(dir));
            }
        }
    }

    /// A folder with a harmless name that leads to one of those.
    #[test]
    fn a_link_doesnt_make_a_folder_fit() {
        let mut pc = Pc::new(&["quest", "Downloads/quest", "Games/Two/quest", "Games/Two/other", ".mozilla/x/quest"]);
        pc.file("wine/drive_c/Quest/quest.exe");
        pc.file("lib/steamapps/common/Quest/quest");
        pc.other("Other", "Games/Two/other", false);
        for (to, link, no) in [
            ("", "Games/A", Unfit::Wide),
            ("Downloads", "Games/B", Unfit::Wide),
            (".mozilla/x", "Games/C", Unfit::Wide),
            ("Games/Two", "Games/D", Unfit::Shared),
            ("wine/drive_c/Quest", "Games/E", Unfit::Prefix),
            ("lib/steamapps/common/Quest", "Games/F", Unfit::Store),
        ] {
            symlink(pc.at(to), pc.at(link)).unwrap();
            let exe = if pc.at(link).join("quest").exists() { "quest" } else { "quest.exe" };
            let program = format!("{link}/{exe}");
            for known in [Known::Nothing, Known::Set(pc.at(link)), Known::Launcher(vec![pc.at(link)])] {
                assert_eq!(pc.of(&program, &known), Err(no), "{link}");
            }
        }
        // The program itself is one: its folder is where it leads.
        symlink(pc.at("Downloads/quest"), pc.at("Games/Two/start")).unwrap();
        assert_eq!(pc.of("Games/Two/start", NOTHING), Err(Unfit::Wide));
        assert_eq!(pc.of("Games/Two/start", &Known::Set(pc.at("Games/Two"))), Err(Unfit::Unclear));
    }

    #[test]
    fn a_folder_with_another_game_in_it_is_refused() {
        let mut pc = Pc::new(&["Games/Q/quest", "Games/Q/more/other", "Games/All/Q/quest", "Games/All/o"]);
        assert_eq!(pc.of("Games/Q/quest", NOTHING).as_deref(), Ok("Games/Q"));
        pc.other("Other", "Games/Q/more", false);
        assert_eq!(pc.of("Games/Q/quest", NOTHING), Err(Unfit::Shared));
        // The game itself, a second time; and one in a folder above.
        pc.around.others.clear();
        pc.other("Quest", "Games/Q", false);
        pc.other("By another name", "Games/Q/quest", false);
        pc.other("All", "Games/All", false);
        assert_eq!(pc.of("Games/Q/quest", NOTHING).as_deref(), Ok("Games/Q"));
        assert_eq!(pc.of("Games/All/Q/quest", NOTHING).as_deref(), Ok("Games/All/Q"));
    }

    #[test]
    fn a_stores_game_added_by_hand_is_refused() {
        let mut pc = Pc::new(&["Games/Q/bin/quest", "Games/R/r"]);
        pc.other("Quest", "Games/Q", true);
        assert_eq!(pc.of("Games/Q/bin/quest", NOTHING), Err(Unfit::Store));
        assert_eq!(pc.of("Games/Q/bin/quest", &Known::Set(pc.at("Games/Q/bin"))), Err(Unfit::Store));
        // (A store's game without a real folder says nothing of the others.)
        pc.other("Odd", "Games", true);
        assert_eq!(pc.of("Games/R/r", NOTHING).as_deref(), Ok("Games/R"));
    }

    #[test]
    fn prefixes_and_what_is_never_to_go_are_refused() {
        let mut pc =
            Pc::new(&["Games/Q/quest.exe", "Games/Q/drive_c/x", "Games/P/pfx/drive_c/x", "Games/P/g/quest.exe"]);
        assert_eq!(pc.of("Games/Q/quest.exe", NOTHING), Err(Unfit::Prefix));
        assert_eq!(pc.of("Games/P/g/quest.exe", NOTHING), Err(Unfit::Prefix));
        for (program, never) in [("Games/B/b", "Games/B/backups"), ("Games/L/data/b", "Games/L")] {
            pc.file(program);
            assert!(pc.of(program, NOTHING).is_ok());
            pc.around.never = vec![pc.at(never)];
            assert_eq!(pc.of(program, NOTHING), Err(Unfit::Wide), "{program}");
        }
    }

    /// A folder that is only called like one of Wine's.
    #[test]
    fn effects_are_no_prefix() {
        let pc = Pc::new(&["Games/Q/quest", "Games/Q/pfx/fire.dds"]);
        assert_eq!(pc.of("Games/Q/quest", NOTHING).as_deref(), Ok("Games/Q"));
        assert!(!is_a_prefix(&pc.at("Games/Q")));
    }

    #[test]
    fn the_players_and_a_launchers_folder_count() {
        let pc = Pc::new(&["Games/Q/Client/quest.exe", "Games/R/r"]);
        let program = "Games/Q/Client/quest.exe";
        assert_eq!(pc.of(program, &Known::Set(pc.at("Games/Q"))).as_deref(), Ok("Games/Q"));
        assert_eq!(pc.of(program, &Known::Set(pc.at("Games/R"))), Err(Unfit::Unclear));
        let dirs = |d: &[&str]| Known::Launcher(d.iter().map(|d| pc.at(d)).collect());
        assert_eq!(pc.of(program, &dirs(&["Games/Q/Client", "Games/Q", "Games"])).as_deref(), Ok("Games/Q"));
        assert_eq!(pc.of(program, &dirs(&["Games", "Games/R"])), Err(Unfit::Unclear));
        assert_eq!(pc.of("Games/Q/gone.exe", NOTHING), Err(Unfit::Gone));
        assert_eq!(pc.of("Games/Q/Client", NOTHING), Err(Unfit::Gone));
        assert_eq!(pc.around.folder_of("Quest", Path::new("quest"), NOTHING), Err(Unfit::Unclear));
    }

    #[test]
    fn an_appimage_is_one_file() {
        let pc = Pc::new(&["Applications/Quest.AppImage", "wine/drive_c/Q.AppImage"]);
        let its = pc.at("Applications/Quest.AppImage");
        assert_eq!(pc.around.file_of(&its), Ok(its.clone()));
        assert_eq!(pc.around.file_of(&pc.at("wine/drive_c/Q.AppImage")), Err(Unfit::Prefix));
        assert_eq!(pc.around.file_of(&pc.at("Applications")), Err(Unfit::Gone));
        assert!(pc.t.path().exists());
    }
}
