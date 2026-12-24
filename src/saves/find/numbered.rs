//! A game's saves in a folder named for its number in a store. A game bought elsewhere, or started
//! without its store's program, may keep them in the prefix's user folders like that
//! (`AppData/Roaming/<something>/<number>`), where the save-location list doesn't look: it names the
//! number only in the store's own folder. The number is the game's alone in the list, so such a
//! folder is told apart from other games' in a prefix they share, unless it is in or around one
//! that may be another library game's ([`Taken`]).

use super::super::manifest::{Entry, Manifest};
use super::others::{DEEP, Taken, not_one, scan, user_places};
use super::walk::{self, Pattern};
use super::{Env, GUESS_MAX_BYTES, GameInfo, browser_or_launcher, guessed_save, is_login, steam_secret};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// More files and folders than this aren't looked through.
const MAX_ENTRIES: usize = 200_000;

/// Where a game's numbered folder may be: also to put it back once it is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbered {
    bases: Vec<PathBuf>,
    numbers: Vec<String>,
    /// What may be another game's. None: not looked into, and then no folder is the game's.
    taken: Option<Taken>,
    /// The folders taken for its saves.
    pub found: Vec<PathBuf>,
    /// Those that hold what may be saves and aren't taken.
    pub passed: Vec<(PathBuf, Passed)>,
    /// The prefix holds too much to look through it all.
    pub cut: bool,
}

/// Why a folder with the game's number isn't taken for its saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passed {
    /// The library has the game twice.
    Twin,
    TooBig,
}

impl Passed {
    /// In plain words, after the folder's name.
    pub fn line(self) -> &'static str {
        match self {
            Passed::Twin => {
                "may hold its saves, but your library has this game twice, so Lodestar can't tell which one they are \
                 of. Add the folder to the one you play."
            }
            Passed::TooBig => "may hold its saves, but it is too big to be taken for them. Add it if it does.",
        }
    }
}

/// The folders of each prefix that are named for a number, found once for all games of a job.
#[derive(Clone, Debug, Default)]
pub struct Seen(Arc<Mutex<HashMap<PathBuf, Arc<Scan>>>>);

#[derive(Debug, Default)]
struct Scan {
    folders: Vec<PathBuf>,
    cut: bool,
}

impl Numbered {
    pub fn of(m: &Manifest, entry: &Entry, prefix: &Path, env: &Env) -> Numbered {
        let numbers = m.numbers_of(entry);
        let bases = if numbers.is_empty() { vec![] } else { user_places(prefix, env) };
        Numbered { bases, numbers, ..Default::default() }
    }

    /// Look into what may be another game's: needed once a folder is there, or for a restore.
    pub fn settle(&mut self, g: &GameInfo, entry: &Entry, m: &Manifest, prefix: &Path, env: &Env) {
        if self.taken.is_none() && !self.numbers.is_empty() {
            self.taken = g.others.as_ref().map(|o| Taken::of(g, Some(entry), o, Some(m), (prefix, &self.bases), env));
        }
    }

    /// The folder with the game's number that `path` is, or is in: with those it is in.
    fn at(&self, path: &Path) -> Option<(PathBuf, Vec<String>)> {
        self.bases.iter().find_map(|b| {
            let rel = path.strip_prefix(b).ok()?;
            let names: Vec<String> = rel.iter().map(|n| n.to_string_lossy().into_owned()).take(DEEP).collect();
            let i = names.iter().position(|n| self.numbers.contains(n))?;
            let above = names[..i].to_vec();
            let one = !above.iter().enumerate().any(|(i, n)| not_one(n, i == 0));
            one.then(|| (b.join(names[..=i].iter().collect::<PathBuf>()), above))
        })
    }

    /// Whether `path` is such a folder, there or not, or in one.
    pub fn holds(&self, path: &Path) -> bool {
        let Some(taken) = self.taken.as_ref().filter(|t| !t.twin) else { return false };
        self.at(path).is_some_and(|(dir, above)| !taken.has(&dir, &above))
    }

    /// `path` would be the game's if the library didn't have it twice.
    pub fn unsure(&self, path: &Path) -> bool {
        self.taken.as_ref().is_some_and(|t| t.twin && self.at(path).is_some_and(|(dir, above)| !t.has(&dir, &above)))
    }

    /// Find the folders that are there and hold a save.
    pub fn find(&mut self, g: &GameInfo, entry: &Entry, m: &Manifest, prefix: &Path, env: &Env, out: &mut walk::Found) {
        if self.numbers.is_empty() {
            return;
        }
        let known = env.numbered.0.lock().unwrap_or_else(PoisonError::into_inner).get(prefix).cloned();
        let seen = known.unwrap_or_else(|| {
            let (folders, cut) = scan(&self.bases, MAX_ENTRIES);
            if cut {
                log::info!("save backups: a Wine prefix holds too much to look through all of it for saves");
            }
            let s = Arc::new(Scan { folders, cut });
            env.numbered.0.lock().unwrap_or_else(PoisonError::into_inner).insert(prefix.to_path_buf(), s.clone());
            s
        });
        self.cut = seen.cut;
        for dir in &seen.folders {
            let Some((at, above)) = self.at(dir).filter(|(at, _)| at == dir) else { continue };
            if g.off.iter().chain(&g.own).any(|o| at.starts_with(o)) {
                continue;
            }
            self.settle(g, entry, m, prefix, env);
            let Some(taken) = self.taken.as_ref().filter(|t| !t.has(&at, &above)) else { continue };
            match saves_in(&at, &out.skip) {
                Ok(None) => {}
                Err(why) => self.passed.push((at, why)),
                Ok(Some(_)) if taken.twin => self.passed.push((at, Passed::Twin)),
                Ok(Some(one)) => {
                    out.skipped.extend(one.skipped);
                    out.unread.extend(one.unread);
                    for (root, files) in one.roots {
                        out.roots.entry(root).or_default().extend(files);
                    }
                    self.found.push(at);
                }
            }
        }
    }
}

/// The files of `dir` that may be saves, when one of them surely isn't something else and none looks
/// like a login. Err: too big for saves.
fn saves_in(dir: &Path, skip: &[PathBuf]) -> Result<Option<walk::Found>, Passed> {
    let mut one = walk::Found { skip: skip.to_vec(), ..Default::default() };
    walk::walk(&Pattern { base: dir.to_path_buf(), rest: vec![], ci: false }, &[], &mut one);
    let size = |p: PathBuf| std::fs::symlink_metadata(p).map_or(0, |m| m.len());
    let all: Vec<(&PathBuf, &PathBuf)> = one.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| (r, f))).collect();
    if all.iter().any(|(_, f)| may_hold_login(f)) || !all.iter().any(|(r, f)| may_be_a_save(f) && size(r.join(f)) > 0) {
        return Ok(None);
    }
    if one.too_many || all.iter().map(|(r, f)| size(r.join(f))).sum::<u64>() > GUESS_MAX_BYTES {
        log::info!("save backups: a folder with a game's number is too big to be taken for its saves");
        return Err(Passed::TooBig);
    }
    for files in one.roots.values_mut() {
        files.retain(|f| guessed_save(f) && !browser_or_launcher(f));
    }
    Ok(Some(one))
}

/// `rel` may hold a login, by its name or that of a folder it is in.
pub fn may_hold_login(rel: &Path) -> bool {
    steam_secret(rel)
        || rel.iter().any(|n| {
            let n = n.to_string_lossy().to_lowercase();
            // (`session.sav` is a save.)
            let save = Path::new(&n).extension().is_some_and(|e| e.to_string_lossy().contains("sav"));
            let word = |w: &str| super::has_word(&n, w, true);
            is_login(&n)
                || ["authdata", "authentic", "authoriz", "authkey"].iter().any(|w| n.contains(w))
                || (!save && ["session", "sessions", "ticket", "tickets", "secret", "secrets"].into_iter().any(word))
        })
}

/// `rel` isn't a log, a cache, a setting, a picture, a text or a program, nor what a store keeps of a
/// game beside its saves (achievements, stats).
fn may_be_a_save(rel: &Path) -> bool {
    const NOT: &[&str] = &[
        "ini", "cfg", "conf", "config", "settings", "reg", "exe", "dll", "png", "jpg", "jpeg", "bmp", "gif", "ico",
        "webp", "txt", "md", "htm", "html", "url", "pdf", "doc", "docx", "rtf",
    ];
    let lower = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (stem, end) = (lower(rel.file_stem()), lower(rel.extension()));
    let store = |n: &str| ["achievement", "leaderboard", "playtime"].iter().any(|w| n.contains(w)) || n == "stats";
    let setting = ["setting", "config", "option", "preference", "prefs", "keybind"].iter().any(|w| stem.contains(w));
    guessed_save(rel)
        && !browser_or_launcher(rel)
        && !NOT.contains(&end.as_str())
        && !(setting && !end.contains("sav"))
        && !rel.iter().any(|n| store(&lower(Path::new(n).file_stem())))
}

#[cfg(test)]
mod tests {
    use super::super::super::manifest::{Data, FileEntry};
    use super::super::others::Others;
    use super::super::{locate, places};
    use super::*;
    use crate::model::{Game, Source};
    use crate::saves::find::LAUNCHERS_TOP;
    use std::fs;

    const MINE: u64 = 9123450;

    /// A game that keeps its settings in Documents and, the list says, its saves in its store's
    /// folder under a number that isn't its Steam id; another of the list with an id of its own.
    fn list() -> Manifest {
        let file =
            |path: &str, tag: &str| FileEntry { path: path.into(), tags: vec![tag.into()], ..Default::default() };
        Manifest::new(Data {
            games: vec![
                Entry {
                    name: "Made-up Quest".into(),
                    files: vec![
                        file("<winDocuments>/Quest/quest.ini", "config"),
                        file("<root>/savegames/<storeUserId>/77123", "save"),
                    ],
                    steam: vec![MINE, 9123460, 9123470],
                    steam_main: Some(MINE),
                    ..Default::default()
                },
                Entry {
                    name: "Other Tale".into(),
                    files: vec![file("<winDocuments>/Other Tale", "save"), file("<winAppData>/*.tale", "save")],
                    steam: vec![9555550, 9123460],
                    steam_main: Some(9555550),
                    ..Default::default()
                },
            ],
            aliases: vec![("MQ".into(), "Made-up Quest".into())],
            ..Default::default()
        })
    }

    struct Pc {
        _t: tempfile::TempDir,
        env: Env,
        user: PathBuf,
        g: GameInfo,
    }

    /// The game in a prefix it shares with others.
    fn pc() -> Pc {
        let t = tempfile::tempdir().unwrap();
        let prefix = t.path().join("home/Games/shared");
        let user = prefix.join("drive_c/users/player");
        fs::create_dir_all(prefix.join("drive_c/windows")).unwrap();
        for d in ["AppData/Roaming", "AppData/Local", "AppData/LocalLow", "Documents", "Saved Games"] {
            fs::create_dir_all(user.join(d)).unwrap();
        }
        fs::create_dir_all(prefix.join("drive_c/users/Public/Documents")).unwrap();
        let env = Env { home: t.path().join("home"), user: "player".into(), ..Default::default() };
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            launch_prefix: Some(prefix),
            others: Some(Default::default()),
            ..Default::default()
        };
        Pc { _t: t, env, user, g }
    }

    /// The game with these others in the library, and the folders the player gave them.
    fn beside(g: &GameInfo, others: &[(Source, &str, &str)], own: &[(&str, PathBuf)]) -> GameInfo {
        let games: Vec<Game> = others
            .iter()
            .zip(100..)
            .map(|((source, id, name), n)| Game {
                id: n,
                source: *source,
                source_id: id.to_string(),
                ..Game::blank(name)
            })
            .collect();
        let mut c = crate::saves::SavesConfig::default();
        for (name, p) in own {
            let of = games.iter().find(|g| g.name == *name).unwrap();
            c.own.insert(c.key(of), vec![p.clone()]);
        }
        GameInfo { others: Some(Arc::new(Others::of(&games, &c))), ..g.clone() }
    }

    impl Pc {
        fn put(&self, rel: &str) {
            let p = self.user.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"x").unwrap();
        }
        /// This computer as a new job sees it: nothing looked through yet.
        fn job(&self) -> Env {
            Env { numbered: Default::default(), ..self.env.clone() }
        }
        /// The folders found, below the user's.
        fn found(&self, g: &GameInfo) -> Vec<String> {
            let l = locate(g, &self.job(), Some(&list()));
            assert!(!l.prefix_own);
            l.found.roots.keys().map(|r| r.strip_prefix(&self.user).unwrap_or(r).display().to_string()).collect()
        }
    }

    #[test]
    fn a_folder_with_the_games_number_is_found_in_a_shared_prefix() {
        for dir in [
            "AppData/Roaming/Some Store/9123450",
            "AppData/Local/SomeStore/77123",
            "Documents/SomeStore/Player/9123450",
            "Saved Games/9123450",
            "../Public/Documents/SomeStore/9123450",
        ] {
            let pc = pc();
            assert!(pc.found(&pc.g).is_empty());
            pc.put(&format!("{dir}/remote/slot0.dat"));
            pc.put("AppData/Roaming/Some Store/9555550/remote/slot0.dat");
            pc.put("AppData/Roaming/OtherGame/slot.sav");
            let found = pc.found(&pc.g);
            let want = pc.user.join(dir.trim_start_matches("../"));
            let want = if dir.starts_with("..") { pc.user.parent().unwrap().join(&dir[3..]) } else { want };
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(pc.user.join(&found[0]), want);
            // With the settings the list knows, it isn't only settings any more.
            pc.put("Documents/Quest/quest.ini");
            let l = locate(&pc.g, &pc.job(), Some(&list()));
            assert!(!l.only_settings && l.found.file_count() == 2, "{:?}", l.found.roots);
        }
    }

    #[test]
    fn a_number_that_may_be_another_games_is_never_taken() {
        let pc = pc();
        // Two games of the list have it; another game's; a number in a longer one; too deep; a year.
        pc.put("AppData/Roaming/Some Store/9123460/slot0.dat");
        pc.put("AppData/Roaming/Some Store/9555550/slot0.dat");
        pc.put("AppData/Roaming/Some Store/91234501/slot0.dat");
        pc.put("AppData/Roaming/a/b/c/9123450/slot0.dat");
        assert!(pc.found(&pc.g).is_empty(), "{:?}", pc.found(&pc.g));
        pc.put("AppData/Roaming/Some Store/9123450/slot0.dat");
        assert_eq!(pc.found(&pc.g).len(), 1);
        // The library has the game twice (from two stores), by its title or another name of it in the
        // list: whose are they? The page says so.
        for (id, name) in [("a", "Made-Up Quest™"), ("b", "MQ")] {
            let twice = beside(&pc.g, &[(Source::Epic, id, name)], &[]);
            assert!(pc.found(&twice).is_empty(), "{name}");
            let l = locate(&twice, &pc.job(), Some(&list()));
            assert_eq!(l.numbered.passed.len(), 1);
            assert_eq!(l.numbered.passed[0].1, Passed::Twin);
        }
        // Not known which games the library has. A Steam game's saves are in Steam's folder.
        assert!(pc.found(&GameInfo { others: None, ..pc.g.clone() }).is_empty());
        assert!(pc.found(&GameInfo { steam_appid: Some(MINE), ..pc.g.clone() }).is_empty());
        // Left out by the player.
        let off = vec![pc.user.join("AppData/Roaming/Some Store/9123450")];
        assert!(pc.found(&GameInfo { off, ..pc.g.clone() }).is_empty());
    }

    #[test]
    fn numbers_that_mean_something_else_are_not_used() {
        let entry = |steam: Vec<u64>, path: &str| Entry {
            name: "Quest".into(),
            files: vec![FileEntry { path: path.into(), tags: vec!["save".into()], ..Default::default() }],
            steam_main: steam.first().copied(),
            steam,
            ..Default::default()
        };
        let numbers = |e: Entry| Manifest::new(Data { games: vec![e.clone()], ..Default::default() }).numbers_of(&e);
        assert_eq!(
            [1024, 2077, 9999, 10000, 9123450].map(|n| numbers(entry(vec![n], "<base>/1234567")).len()),
            [0, 0, 0, 1, 1]
        );
        // The others of its Steam ids may be a demo's or another edition's.
        let extra = Entry { steam: vec![9123450, 9123470], ..entry(vec![9123450], "<base>/x") };
        assert_eq!(numbers(extra), ["9123450"]);
        assert_eq!(numbers(entry(vec![], "<root>/savegames/<storeUserId>/77123/x")), ["77123"]);
        for no in ["<winDocuments>/Quest/<storeUserId>/saves/77123", "<winDocuments>/Quest/<storeUserId>/77123/x"] {
            assert_eq!(numbers(entry(vec![], no)), Vec::<String>::new(), "{no}");
        }
        // One that is the Steam id of a game with no known saves.
        let list = |other: u64| {
            format!(
                "Quest:\n  files:\n    <root>/savegames/<storeUserId>/77120:\n      tags:\n        - save\n\
                 Bare:\n  steam:\n    id: {other}\n"
            )
        };
        for (other, n) in [(77121, 1), (77120, 0)] {
            let m = Manifest::new(super::super::super::manifest::parse(&list(other)).unwrap());
            assert_eq!(m.numbers_of(m.find(None, None, &["Quest"]).unwrap()).len(), n, "{other}");
        }
        // Another game's too, by its files or by its keys in the registry.
        let (mine, theirs) =
            (entry(vec![9123450], "<base>/x"), Entry { name: "Other".into(), ..entry(vec![9123450], "") });
        let by_files = Data { games: vec![mine.clone(), theirs.clone()], ..Default::default() };
        let by_keys = Data { games: vec![mine.clone()], registry_only: vec![theirs], ..Default::default() };
        for data in [by_files, by_keys] {
            assert_eq!(Manifest::new(data).numbers_of(&mine), Vec::<String>::new());
        }
    }

    #[test]
    fn settings_logs_achievements_and_logins_are_no_saves() {
        let dir = "AppData/Roaming/Some Store/9123450";
        for f in
            ["game.log", "logs/a.dat", "settings.json", "user.ini", "achievements.json", "stats/kills.dat", "Cache/x"]
        {
            let pc = pc();
            pc.put(&format!("{dir}/{f}"));
            assert!(pc.found(&pc.g).is_empty(), "{f}");
            // With a save, the folder is the game's.
            pc.put(&format!("{dir}/slot0.dat"));
            assert_eq!(pc.found(&pc.g), [dir], "{f}");
        }
        for f in [
            "Cookies",
            "auth.json",
            "token.dat",
            "accounts.xml",
            "Login Data",
            "deep/er/refresh_token",
            "authdata.bin",
            "authentication.json",
            "session.dat",
            "ticket.bin",
            "secret.bin",
            "auth/data.bin",
            "accounts/1.dat",
        ] {
            let pc = pc();
            pc.put(&format!("{dir}/slot0.dat"));
            pc.put(&format!("{dir}/{f}"));
            assert!(pc.found(&pc.g).is_empty(), "{f}");
        }
        let pc = pc();
        for d in ["Microsoft", "Temp", "Epic Games Launcher", "CrashReports"] {
            pc.put(&format!("AppData/Local/{d}/9123450/slot0.dat"));
        }
        fs::create_dir_all(pc.user.join(dir)).unwrap();
        fs::write(pc.user.join(dir).join("empty.dat"), b"").unwrap();
        assert!(pc.found(&pc.g).is_empty(), "{:?}", pc.found(&pc.g));
    }

    /// A link is never followed; the folder may be put back once it is gone, and nothing beside it.
    #[test]
    fn links_and_putting_it_back() {
        let pc = pc();
        pc.put("elsewhere/9123450/slot0.dat");
        std::os::unix::fs::symlink(pc.user.join("elsewhere"), pc.user.join("AppData/Roaming/Some Store")).unwrap();
        assert!(pc.found(&pc.g).is_empty());
        let p = places(&pc.g, &pc.env, Some(&list()));
        let at = |rel: &str| pc.user.join(rel);
        assert!(
            p.hold(&at("AppData/Local/SomeStore/9123450")) && p.hold(&at("AppData/Local/SomeStore/9123450/remote"))
        );
        assert!(p.holds_file(&at("AppData/Local/SomeStore/9123450/remote/slot0.dat")));
        for no in
            ["AppData/Local/SomeStore", "AppData/Local/SomeStore/9555550", "AppData/Local/a/b/c/9123450", "9123450"]
        {
            assert!(!p.hold(&at(no)), "{no}");
        }
        let twin = places(&beside(&pc.g, &[(Source::Epic, "a", "Made-up Quest")], &[]), &pc.env, Some(&list()));
        let there = at("AppData/Local/SomeStore/9123450");
        assert!(!twin.hold(&there) && twin.numbered.unsure(&there));
        // Windows' folder isn't there any more.
        fs::remove_dir_all(at("Saved Games")).unwrap();
        assert!(places(&pc.g, &pc.env, Some(&list())).hold(&at("Saved Games/9123450")));
    }

    /// Wine links a prefix's Documents to the home folder's: the player's own papers.
    #[test]
    fn a_linked_documents_folder_is_not_searched() {
        let pc = pc();
        let papers = pc.env.home.join("Documents");
        fs::create_dir_all(papers.join("Clients/9123450")).unwrap();
        fs::write(papers.join("Clients/9123450/plan.dat"), b"x").unwrap();
        fs::remove_dir(pc.user.join("Documents")).unwrap();
        std::os::unix::fs::symlink(&papers, pc.user.join("Documents")).unwrap();
        assert!(pc.found(&pc.g).is_empty(), "{:?}", pc.found(&pc.g));
        let p = places(&pc.g, &pc.env, Some(&list()));
        assert!(!p.hold(&papers.join("Clients/9123450")) && !p.hold(&pc.user.join("Documents/Clients/9123450")));
    }

    #[test]
    fn a_numbered_folder_in_another_games_folder_is_that_games() {
        let pc = pc();
        let tale = [(Source::Desktop, "tale.desktop", "Other Tale")];
        let numbered = |d: &str| (format!("{d}/slot0.dat"), pc.user.join(d));
        // In a folder the list gives another game of the library, or below its number.
        for dir in ["Documents/Other Tale/9123450", "AppData/Roaming/Some Store/9555550/9123450"] {
            let (file, at) = numbered(dir);
            pc.put(&file);
            assert_eq!(pc.found(&pc.g), [dir], "no such game in the library");
            let g = beside(&pc.g, &tale, &[]);
            assert!(pc.found(&g).is_empty(), "{dir}");
            assert!(!places(&g, &pc.env, Some(&list())).hold(&at), "{dir}");
            fs::remove_dir_all(&at).unwrap();
        }
        // In or around one the player gave it.
        let (file, at) = numbered("AppData/Local/SomeTool/9123450");
        pc.put(&file);
        for own in [at.parent().unwrap().to_path_buf(), at.join("theirs")] {
            assert!(pc.found(&beside(&pc.g, &tale, &[("Other Tale", own)])).is_empty());
        }
        // One it has beside it, and the whole of Windows' folder, say nothing.
        for own in [pc.user.join("AppData/Local/Else"), pc.user.join("AppData/Local")] {
            assert_eq!(pc.found(&beside(&pc.g, &tale, &[("Other Tale", own)])).len(), 1);
        }
    }

    #[test]
    fn pictures_and_texts_alone_are_no_saves() {
        let pc = pc();
        pc.put("Documents/Quest/quest.ini");
        for f in ["avatar.png", "readme.txt"] {
            pc.put(&format!("AppData/Roaming/Some Store/9123450/{f}"));
        }
        let l = locate(&pc.g, &pc.job(), Some(&list()));
        assert!(l.only_settings && l.numbered.found.is_empty(), "{:?}", l.found.roots);
        pc.put("AppData/Roaming/Some Store/9123450/slot0.dat");
        let l = locate(&pc.g, &pc.job(), Some(&list()));
        assert!(!l.only_settings && l.numbered.found.len() == 1, "{:?}", l.found.roots);
    }

    #[test]
    fn launchers_own_folders_and_windows_xps_names() {
        let pc = pc();
        for d in LAUNCHERS_TOP {
            pc.put(&format!("AppData/Roaming/{d}/9123450/slot0.dat"));
        }
        assert!(pc.found(&pc.g).is_empty(), "{:?}", pc.found(&pc.g));
        for d in ["Application Data/Some Store/9123450", "Local Settings/Application Data/9123450"] {
            pc.put(&format!("{d}/slot0.dat"));
            let l = locate(&pc.g, &pc.job(), Some(&list()));
            assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [&pc.user.join(d)]);
            fs::remove_dir_all(pc.user.join(d)).unwrap();
        }
    }

    #[test]
    fn too_much_to_look_through_or_to_take_is_said() {
        let pc = pc();
        for n in 0..50 {
            fs::create_dir_all(pc.user.join(format!("AppData/Local/Tool/{n}/deep"))).unwrap();
        }
        pc.put("AppData/Roaming/9123450/slot0.dat");
        let bases = user_places(pc.g.launch_prefix.as_ref().unwrap(), &pc.env);
        // What is least deep is found first, so a folder full of others doesn't hide it.
        let (found, cut) = scan(&bases, 30);
        assert_eq!((found.len(), cut), (1, true));
        assert!(!scan(&bases, 10_000).1);
        let big = pc.user.join("AppData/Roaming/9123450/world.dat");
        fs::File::create(&big).unwrap().set_len(GUESS_MAX_BYTES + 1).unwrap();
        let l = locate(&pc.g, &pc.job(), Some(&list()));
        assert!(l.found.roots.is_empty());
        assert_eq!(l.numbered.passed, [(big.parent().unwrap().to_path_buf(), Passed::TooBig)]);
        // Added by the player, it is theirs.
        let own = vec![big.parent().unwrap().to_path_buf()];
        let l = locate(&GameInfo { own, ..pc.g.clone() }, &pc.job(), Some(&list()));
        assert!(l.numbered.passed.is_empty() && l.found.file_count() == 2);
    }
}
