//! The files of a PC game, on the side it is copied from: all of its folder but what never leaves this PC.
//!
//! What stays: what may hold a login ([`logins`]), saves (they go another way, with a backup), keys and BIOS files
//! (somebody may have added an emulator as a game), and links that lead out of the folder. All of it is named. Where
//! Lodestar changed a file itself (OptiScaler), the game's own goes in its place.

use super::folder::{Unfit, is_a_drive, is_a_prefix};
use super::give::{Cant, Given, INSTALLED, Kept, Why, is_data, time};
use super::list::{Entry, MOST_ENTRIES, What, a_keys_name, fits, leading_out};
use super::{edat, logins};
use crate::addgame::{is_a_script, made_for, program_at};
use crate::emulation::bios;
use crate::game_files::Ours;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A PC game to be copied, with links followed in all paths.
#[derive(Clone, Debug, Default)]
pub struct PcGame {
    /// Its folder. None: it is only the file `program`.
    pub dir: Option<PathBuf>,
    pub program: PathBuf,
    /// Files that are its saves, for sure.
    pub saves: HashSet<PathBuf>,
    /// … that may be.
    pub maybe_saves: HashSet<PathBuf>,
    /// What Lodestar put into the folder.
    pub ours: HashMap<PathBuf, Ours>,
    /// Only what `fits` needs; and whether that is to stop.
    pub glance: Option<Arc<AtomicBool>>,
}

fn open(p: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW).open(p)
}

/// Whether the file is a console's key, licence or BIOS file.
fn is_private(f: &File, p: &Path, path: &str, name: &str, size: u64) -> bool {
    // Names a PC game may well use, for its keyboard or a scene: what is in them decides.
    if name == "keys.txt" {
        // (Not asked of the BIOS files: there it is one by its name, an emulator's.)
        let mut text = vec![];
        let read = f.take(1 << 20).read_to_end(&mut text);
        return read.is_err() || text.split(|b| !b.is_ascii_hexdigit()).any(|digits| digits.len() >= 32);
    }
    let of_a_console = match name {
        "act.dat" => size == 4152,
        "work.bin" => size == 512,
        // (A Switch's firmware, and a PlayStation's BIOS whatever its checksum. `path`, as its folder counts too.)
        // (The firmware is a folder with such a name and a file `00`, or a file.)
        _ if path.split('/').any(|n| n.to_lowercase().ends_with(".nca"))
            || (name.starts_with("scph") && name.ends_with(".bin")) =>
        {
            true
        }
        _ => a_keys_name(name) || (edat::is_one(path) && !is_data(f, path)),
    };
    of_a_console || (bios::could_be_one(name, size) && bios::identify_file(p).is_some())
}

/// Whether a game may have a folder of this name itself, though emulators do.
fn may_be_a_games(name: &std::ffi::OsStr) -> bool {
    ["nand", "mlc"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Whether the folder `p` has what a console's storage has: a Switch's, a Wii's, a 3DS's (whose folders are numbers).
fn is_a_consoles(p: &Path) -> bool {
    let has = |n: &&str| p.join(n).is_dir();
    ["system", "title", "ticket", "shared1", "usr", "sys", "00000000000000000000000000000000"].iter().any(has)
}

impl PcGame {
    /// Whether it can be copied, without a look into its files but the one that starts it. (`files` may still find that
    /// it can't, as things change.) Stopped, the answer means nothing.
    pub fn fits(self, stop: Arc<AtomicBool>) -> Result<(), Cant> {
        PcGame { glance: Some(stop), ..self }.files().map(drop)
    }

    /// Its files. (Reads into many of them: not on the app's own thread.)
    pub fn files(&self) -> Result<Given, Cant> {
        let Some(dir) = &self.dir else { return self.one_file() };
        let top = dir.file_name().and_then(|n| n.to_str()).filter(|n| fits(n)).ok_or(Cant::Name)?;
        let way = self.program.strip_prefix(dir).map_err(|_| Cant::Gone)?;
        let main = format!("{top}/{}", way.to_str().ok_or(Cant::Name)?);
        let mut given = Given { main, base: Some(dir.clone()), ..Default::default() };
        let mut links = vec![];
        let mut left = vec![(dir.clone(), top.to_string())];
        while let Some((dir, path)) = left.pop() {
            if self.glance.as_ref().is_some_and(|stop| stop.load(Ordering::Relaxed)) {
                return Err(Cant::Failed);
            }
            if is_a_prefix(&dir) {
                return Err(Cant::Unfit(Unfit::Prefix));
            }
            let names: io::Result<Vec<_>> = std::fs::read_dir(&dir).and_then(Iterator::collect);
            let Ok(mut names) = names else {
                given.keep(path, Why::Unread);
                continue;
            };
            names.sort_by_key(std::fs::DirEntry::file_name);
            if names.is_empty() {
                given.push(dir, Entry { path, what: What::Folder })?;
                continue;
            }
            for e in names {
                let (p, name) = (e.path(), e.file_name());
                let path = format!("{path}/{}", name.to_string_lossy());
                let Ok(m) = std::fs::symlink_metadata(&p) else {
                    given.keep(path, Why::Unread);
                    continue;
                };
                let folder = || m.is_dir() && logins::is_a_folder(&name.to_string_lossy());
                // (An emulator that somebody added as a game: what is installed in it, its firmware.)
                let installed = m.is_dir() && INSTALLED.iter().any(|f| name.eq_ignore_ascii_case(f));
                if name.to_str().is_none() || !fits(&path) {
                    given.keep(path, Why::Other);
                } else if folder() || (!m.is_dir() && logins::by_name(&path)) {
                    given.keep(path, Why::Login);
                } else if installed && (!may_be_a_games(&name) || is_a_consoles(&p)) {
                    given.keep(path, Why::Private);
                } else if m.is_symlink() {
                    match std::fs::read_link(&p).ok().and_then(|to| to.to_str().map(str::to_string)) {
                        Some(to) => links.push((path, to)),
                        None => given.keep(path, Why::Elsewhere),
                    }
                } else if !m.is_dir() {
                    self.add(&mut given, p, path, &m)?;
                } else if is_a_drive(&p) {
                    given.keep(path, Why::Elsewhere);
                } else {
                    left.push((p, path));
                }
                if left.len() + links.len() > MOST_ENTRIES {
                    return Err(Cant::TooMany);
                }
            }
        }
        let out: HashSet<String> = leading_out(&links).into_iter().collect();
        for (path, to) in links {
            if out.contains(&path) {
                given.keep(path, Why::Elsewhere);
            } else {
                given.push(dir.clone(), Entry { path, what: What::Link(to) })?;
            }
        }
        // Where only saves were, the game may look for the folder.
        let of_saves = given.kept.iter().filter(|k| k.why == Why::Save);
        let folders: BTreeSet<String> = of_saves.filter_map(|k| Some(k.path.rsplit_once('/')?.0.to_string())).collect();
        let mut there = HashSet::new();
        for e in &given.entries {
            there.extend(e.path.match_indices('/').map(|(i, _)| e.path[..i].to_string()));
        }
        for path in folders.into_iter().filter(|f| !there.contains(f)) {
            let at = dir.parent().unwrap_or(dir).join(&path);
            given.push(at, Entry { path, what: What::Folder })?;
        }
        given.started()
    }

    /// An AppImage lies among others, and goes into a folder of its own there.
    fn one_file(&self) -> Result<Given, Cant> {
        let name = self.program.file_name().and_then(|n| n.to_str()).ok_or(Cant::Name)?;
        // (Not one that doesn't show.)
        let folder = name.rsplit_once('.').map_or(name, |(stem, _)| stem).trim_start_matches('.').trim();
        let path = format!("{}/{name}", if folder.is_empty() { "Game" } else { folder });
        if !fits(&path) {
            return Err(Cant::Name);
        }
        let m = std::fs::symlink_metadata(&self.program).map_err(|_| Cant::Gone)?;
        let base = self.program.parent().map(Path::to_path_buf);
        let mut given = Given { main: path.clone(), base, ..Default::default() };
        self.add(&mut given, self.program.clone(), path, &m)?;
        given.started()
    }

    fn add(&self, given: &mut Given, p: PathBuf, path: String, m: &Metadata) -> Result<(), Cant> {
        match self.ours.get(&p) {
            None => {}
            Some(Ours::Added) => return Ok(()),
            Some(Ours::AddedAndChanged) => {
                given.keep(path, Why::Mod);
                return Ok(());
            }
            Some(Ours::Replaced(its)) => {
                // (Where it is kept no game or launcher writes. It is looked at like any other.)
                return match std::fs::symlink_metadata(its) {
                    Ok(m) if m.is_file() => self.look(given, its.clone(), path, &m),
                    _ => {
                        given.keep(path, Why::Unread);
                        Ok(())
                    }
                };
            }
        }
        if self.saves.contains(&p) {
            given.keep(path, Why::Save);
            return Ok(());
        }
        if self.maybe_saves.contains(&p) {
            given.maybe_saves.push(path.clone());
        }
        self.look(given, p, path, m)
    }

    fn look(&self, given: &mut Given, p: PathBuf, path: String, m: &Metadata) -> Result<(), Cant> {
        let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
        if !m.is_file() {
            given.keep(path, Why::Other);
            return Ok(());
        }
        if self.glance.is_some() && p != self.program {
            return given.push(p, Entry { path, what: What::File { size: m.len(), time: time(m), program: false } });
        }
        let why = match open(&p) {
            Err(_) => Some(Why::Unread),
            Ok(f) if is_private(&f, &p, &path, &name, m.len()) => Some(Why::Private),
            Ok(f) if logins::is_read(&path, m.len()) => {
                match logins::holds_one(&f, m.len(), logins::has_texts(&path)) {
                    Ok(false) => None,
                    Ok(true) => Some(Why::Login),
                    Err(_) => Some(Why::Unread),
                }
            }
            Ok(_) => None,
        };
        if let Some(why) = why {
            given.keep(path, why);
            return Ok(());
        }
        // Marked so, and one by what is in it: on a Windows drive every file is marked. Wine asks for no mark, so in a
        // Windows game nothing is told of as one, and it can go to a drive that keeps none.
        let on_linux = |p: &Path| program_at(p).is_some_and(|(kind, _)| kind.is_linux());
        // (What starts the game may have been added without the mark, as a script for the shell.)
        let program = if p == self.program {
            given.made_for = made_for(&p).map(str::to_string);
            on_linux(&p) || is_a_script(&p)
        } else {
            m.permissions().mode() & 0o111 != 0
                && on_linux(&p)
                && (on_linux(&self.program) || is_a_script(&self.program))
        };
        given.push(p, Entry { path, what: What::File { size: m.len(), time: time(m), program } })
    }
}

impl Given {
    fn keep(&mut self, path: String, why: Why) {
        // (A name with an odd character in it is shown, but never one that ends a line.)
        let path = path.replace(char::is_control, "\u{fffd}");
        self.maybe_saves.retain(|p| *p != path);
        self.kept.push(Kept { path, why });
    }

    /// What starts the game has to be among its files.
    fn started(self) -> Result<Given, Cant> {
        let is_it = |e: &Entry| e.path == self.main && matches!(e.what, What::File { .. });
        if self.entries.iter().any(is_it) {
            return Ok(self);
        }
        let kept = self.kept.iter().any(|k| k.path == self.main);
        Err(if kept { Cant::Private } else { Cant::Gone })
    }
}

#[cfg(test)]
mod tests {
    use super::super::give::{NoPiece, Reader};
    use super::super::list::List;
    use super::*;
    use std::os::unix::fs::symlink;

    struct Made {
        t: tempfile::TempDir,
        game: PcGame,
    }

    const ELF: &[u8] = b"\x7fELF\x01\x01\x01";

    impl Made {
        /// `Quest/quest` and these files, each holding its path.
        fn new(files: &[&str]) -> Made {
            let t = tempfile::tempdir().unwrap();
            let dir = t.path().canonicalize().unwrap().join("Quest");
            let program = dir.join("quest");
            let made = Made { t, game: PcGame { dir: Some(dir), program, ..Default::default() } };
            files.iter().for_each(|f| made.put(f, f.as_bytes()));
            made.put("quest", ELF);
            made.mode("quest", 0o755);
            made
        }

        fn at(&self, p: &str) -> PathBuf {
            self.game.dir.as_ref().unwrap().join(p)
        }

        fn put(&self, p: &str, what: &[u8]) {
            std::fs::create_dir_all(self.at(p).parent().unwrap()).unwrap();
            std::fs::write(self.at(p), what).unwrap();
        }

        fn mode(&self, p: &str, mode: u32) {
            std::fs::set_permissions(self.at(p), std::fs::Permissions::from_mode(mode)).unwrap();
        }

        fn given(&self) -> Given {
            let g = self.game.files().unwrap();
            assert!(List::check(g.entries.clone()).is_ok_and(|l| l.one_folder() == Some("Quest")));
            g
        }
    }

    /// What goes besides the program, without the game's folder.
    fn paths(g: &Given) -> Vec<&str> {
        let mut all: Vec<&str> = g.entries.iter().map(|e| e.path.strip_prefix("Quest/").unwrap()).collect();
        all.retain(|p| *p != "quest");
        all.sort_unstable();
        all
    }

    fn kept(g: &Given) -> Vec<(&str, Why)> {
        let mut all: Vec<_> = g.kept.iter().map(|k| (k.path.strip_prefix("Quest/").unwrap(), k.why)).collect();
        all.sort_unstable_by_key(|k| k.0);
        all
    }

    #[test]
    fn a_game_goes_whole() {
        let m = Made::new(&["data/a.pak", "data/deep/b.json", ".config/x", "start.sh"]);
        std::fs::create_dir(m.at("empty")).unwrap();
        let g = m.given();
        assert_eq!(paths(&g), [".config/x", "data/a.pak", "data/deep/b.json", "empty", "start.sh"]);
        assert_eq!((g.main.as_str(), g.kept.len()), ("Quest/quest", 0));
        let mut r = Reader::new(Arc::new(g));
        let at = r.given().entries.iter().position(|e| e.path == "Quest/data/a.pak").unwrap();
        assert_eq!(r.read(at, 5, 5).unwrap(), b"a.pak");
    }

    /// Marked, and one by its content.
    #[test]
    fn only_programs_are_told_of_as_such() {
        let m = Made::new(&["readme", "lib.so", "tool", "run.sh", "plain.sh", "game.exe"]);
        m.put("tool", ELF);
        m.put("run.sh", b"#!/bin/sh\n");
        m.put("plain.sh", b"#!/bin/sh\n");
        m.put("game.exe", b"MZ");
        for p in ["readme", "tool", "run.sh", "game.exe"] {
            m.mode(p, 0o4755);
        }
        let g = m.given();
        let programs: Vec<&str> = g
            .entries
            .iter()
            .filter(|e| matches!(e.what, What::File { program: true, .. }))
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(programs, ["Quest/quest", "Quest/run.sh", "Quest/tool"]);
        let mut m = m;
        m.game.program = m.at("game.exe");
        let none = m.given().entries.iter().all(|e| !matches!(e.what, What::File { program: true, .. }));
        assert!(none, "a Windows game");
    }

    #[test]
    fn logins_keys_and_saves_stay_and_are_named() {
        let m = Made::new(&[
            ".env",
            ".ssh/config",
            "cef/Cookies",
            "cookies/oat.png",
            "saves/1.sav",
            "saves/2.sav",
            "x/prod.keys",
        ]);
        m.put("cfg/net.ini", b"[net]\nauth_token=a8f3Kd93jfLs02mXq7Zt\n");
        m.put("cfg/video.ini", b"[video]\nwidth=100\n");
        m.put("server.key", b"-----BEGIN PRIVATE KEY-----\n");
        m.put("chitin.key", b"KEY V1");
        m.put("keys.txt", b"jump = space\n");
        m.put("wiiu/keys.txt", b"0123456789abcdef0123456789abcdef # x\n");
        m.put("disc.bin", b"lodestar fake ps1 bios");
        let mut m = m;
        m.game.saves = [m.at("saves/1.sav"), m.at(".env")].into();
        m.game.maybe_saves = [m.at("saves/2.sav"), m.at("cfg/net.ini")].into();
        let g = m.given();
        assert_eq!(paths(&g), ["cfg/video.ini", "chitin.key", "cookies/oat.png", "keys.txt", "saves/2.sav"]);
        let named = [
            (".env", Why::Login),
            (".ssh", Why::Login),
            ("cef/Cookies", Why::Login),
            ("cfg/net.ini", Why::Login),
            ("disc.bin", Why::Private),
            ("saves/1.sav", Why::Save),
            ("server.key", Why::Login),
            ("wiiu/keys.txt", Why::Private),
            ("x/prod.keys", Why::Private),
        ];
        assert_eq!(kept(&g), named);
        assert_eq!(g.maybe_saves, ["Quest/saves/2.sav"]);
    }

    #[test]
    fn links_that_lead_out_stay() {
        let m = Made::new(&["lib/libx.so.1.2", "data/a"]);
        std::fs::write(m.t.path().join("secret"), "secret").unwrap();
        for (to, at) in [
            ("libx.so.1.2", "lib/libx.so.1"),
            ("libx.so.1", "lib/libx.so"),
            ("../data", "lib/data"),
            ("../../secret", "lib/out"),
            ("../Quest/data", "round"),
            ("/etc/passwd", "etc"),
            ("lib/out", "through"),
            ("nowhere", "gone"),
        ] {
            symlink(to, m.at(at)).unwrap();
        }
        let g = m.given();
        let stay = [
            ("etc", Why::Elsewhere),
            ("lib/out", Why::Elsewhere),
            ("round", Why::Elsewhere),
            ("through", Why::Elsewhere),
        ];
        assert_eq!(kept(&g), stay);
        assert_eq!(
            paths(&g),
            ["data/a", "gone", "lib/data", "lib/libx.so", "lib/libx.so.1", "lib/libx.so.1.2"],
            "nothing behind a link is told of twice"
        );
        // A link that took a file's or a folder's place since isn't followed.
        let at = g.entries.iter().position(|e| e.path == "Quest/data/a").unwrap();
        std::fs::rename(m.at("data"), m.t.path().join("moved")).unwrap();
        symlink(m.t.path().join("moved"), m.at("data")).unwrap();
        assert_eq!(Reader::new(Arc::new(g)).read(at, 0, 1), Err(NoPiece::Changed));
    }

    /// Looked at when the list is made, and once more when it is read.
    #[test]
    fn a_login_that_came_since_isnt_read() {
        let m = Made::new(&[]);
        let (plain, login) = (b"auth_token=                    ", b"auth_token=a8f3Kd93jfLs02mXq7Zt");
        m.put("net.ini", plain);
        let then = std::fs::metadata(m.at("net.ini")).unwrap().modified().unwrap();
        let g = Arc::new(m.given());
        let at = g.entries.iter().position(|e| e.path == "Quest/net.ini").unwrap();
        assert!(Reader::new(g.clone()).read(at, 0, 4).is_ok());
        m.put("net.ini", login);
        File::options().write(true).open(m.at("net.ini")).unwrap().set_modified(then).unwrap();
        assert_eq!(Reader::new(g).read(at, 0, 4), Err(NoPiece::Changed));
    }

    #[test]
    fn what_lodestar_changed_goes_as_it_was() {
        let mut m = Made::new(&["dxgi.dll", "OptiScaler.ini", "new/ours.dll", "nvngx.dll", "winmm.dll"]);
        let backup = m.t.path().join("backup");
        std::fs::write(&backup, "the game's own").unwrap();
        m.game.ours = [
            (m.at("dxgi.dll"), Ours::Replaced(backup.clone())),
            (m.at("OptiScaler.ini"), Ours::Added),
            (m.at("new/ours.dll"), Ours::Added),
            (m.at("winmm.dll"), Ours::AddedAndChanged),
            (m.at("nvngx.dll"), Ours::Replaced(m.t.path().join("gone"))),
        ]
        .into();
        let g = m.given();
        assert_eq!(
            (paths(&g), kept(&g)),
            (vec!["dxgi.dll"], vec![("nvngx.dll", Why::Unread), ("winmm.dll", Why::Mod)])
        );
        let at = g.entries.iter().position(|e| e.path == "Quest/dxgi.dll").unwrap();
        assert_eq!(Reader::new(Arc::new(g)).read(at, 0, 14).unwrap(), b"the game's own");
    }

    /// An emulator that was added as a game.
    #[test]
    fn what_is_installed_in_an_emulator_stays() {
        let m = Made::new(&[
            "dev_flash/sys/x.sprx",
            "mlc01/usr/x",
            "nand/system/x",
            "title/0100.nca/00",
            "vs0/app/x",
            "maps/nand/map.dat",
            "scph1001.bin",
            "a/exdata/x.edat",
        ]);
        m.put("data/x.edat", &[b'm'; 256]);
        let g = m.given();
        assert!(kept(&g).iter().all(|k| k.1 == Why::Private));
        let stay: Vec<&str> = kept(&g).iter().map(|k| k.0).collect();
        assert_eq!(stay, ["a/exdata/x.edat", "dev_flash", "mlc01", "nand", "scph1001.bin", "title/0100.nca/00", "vs0"]);
        assert_eq!(paths(&g), ["data/x.edat", "maps/nand/map.dat"]);
    }

    /// The other PC gets an empty one: some games don't make it themselves.
    #[test]
    fn a_folder_with_only_saves_is_there_still() {
        let mut m = Made::new(&["saves/slot/1.sav", "own/1.sav", "own/readme"]);
        m.game.saves = [m.at("saves/slot/1.sav"), m.at("own/1.sav")].into();
        let g = m.given();
        assert_eq!(paths(&g), ["own/readme", "saves/slot"]);
        let slot = g.entries.iter().find(|e| e.path == "Quest/saves/slot").unwrap();
        assert_eq!(slot.what, What::Folder);
    }

    /// Added as `/bin/bash start.sh`, as it has no mark.
    #[test]
    fn what_starts_the_game_is_a_program_without_the_mark() {
        let mut m = Made::new(&[]);
        m.put("start.sh", b"#!/bin/sh\n");
        m.put("other.sh", b"#!/bin/sh\n");
        m.game.program = m.at("start.sh");
        let g = m.given();
        let is = |p: &str| {
            let e = g.entries.iter().find(|e| e.path == p).unwrap();
            matches!(e.what, What::File { program: true, .. })
        };
        assert!(is("Quest/start.sh") && !is("Quest/other.sh"));
    }

    #[test]
    fn a_prefix_further_in_refuses_the_game() {
        for inside in ["wine/drive_c/x", "a/b/pfx/drive_c/x"] {
            let m = Made::new(&[inside]);
            assert_eq!(m.game.files(), Err(Cant::Unfit(Unfit::Prefix)), "{inside}");
        }
    }

    #[test]
    fn a_game_isnt_given_without_what_starts_it() {
        let mut m = Made::new(&["prod.keys"]);
        m.game.program = m.at("prod.keys");
        assert_eq!(m.game.files(), Err(Cant::Private));
        m.game.program = m.at("gone");
        assert_eq!(m.game.files(), Err(Cant::Gone));
    }

    #[test]
    fn a_pipe_and_a_file_that_cant_be_read_stay() {
        let m = Made::new(&["shut"]);
        m.mode("shut", 0);
        let pipe = std::ffi::CString::new(m.at("pipe").to_str().unwrap()).unwrap();
        // SAFETY: a valid C string, only read.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        let g = m.given();
        assert_eq!(kept(&g)[0], ("pipe", Why::Other));
        // (Root reads everything.)
        assert!(kept(&g).contains(&("shut", Why::Unread)) || File::open(m.at("shut")).is_ok());
    }

    #[test]
    fn an_appimage_goes_alone_into_a_folder() {
        let t = tempfile::tempdir().unwrap();
        for f in ["Quest.AppImage", "other"] {
            std::fs::write(t.path().join(f), ELF).unwrap();
        }
        let program = t.path().canonicalize().unwrap().join("Quest.AppImage");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let g = PcGame { program, ..Default::default() }.files().unwrap();
        assert_eq!((g.entries.len(), g.main.as_str()), (1, "Quest/Quest.AppImage"));
        assert!(matches!(g.entries[0].what, What::File { program: true, .. }));
        assert_eq!(Reader::new(Arc::new(g)).read(0, 0, 4).unwrap(), b"\x7fELF");
    }
}
