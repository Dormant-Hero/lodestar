//! Whether a save folder the player added looks like the wrong one: it holds only settings or logs, it is
//! the game's install folder, or nothing in it changed though the game was played. By names, sizes and
//! times only: no save is opened. A folder that may be right is never doubted, so whatever isn't surely
//! wrong is let be, and a doubt only shows a line on the game's page: nothing is refused or left out.

use super::{GameInfo, Located};
use crate::saves::archive::{self, Index};
use crate::saves::learn;
use crate::saves::manifest::Entry;
use crate::saves::names;
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A play this long (seconds) is one the game is likely to have saved in.
const REAL_PLAY: i64 = 30 * 60;
/// So many of them with only settings or logs in the folder.
const PLAYS_WITHOUT_SAVES: usize = 2;
/// So many of them with nothing changed in it.
const PLAYS_WITHOUT_CHANGE: usize = 3;
/// More than these are said without their number.
const COUNTED: usize = 99;

/// What the player's folders are judged by besides what is in them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// When the game was played on this computer: start and length (seconds), oldest first.
    pub plays: Vec<(i64, i64)>,
    /// The folders the player said are right.
    pub fine: Vec<PathBuf>,
    /// A game runs: no folder is said to be wrong.
    pub busy: bool,
}

/// A folder of the player's that may be the wrong one, and why.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Doubt {
    pub folder: PathBuf,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// It has only settings or logs.
    Settings,
    /// It is the game's install folder.
    Install,
    /// Nothing in it changed the last times the game was played: how many.
    Unchanged(usize),
}

impl Doubt {
    /// The line that says so.
    pub fn line(&self, home: &Path) -> String {
        let why = match self.why {
            Why::Settings => "it has only settings or logs.".to_string(),
            Why::Install => "it is the folder the game is installed in.".to_string(),
            Why::Unchanged(n) if n > COUNTED => "nothing in it changed since you added it.".to_string(),
            Why::Unchanged(n) => format!("nothing in it changed the last {n} times you played."),
        };
        format!("The folder {} may not be where this game saves: {why}", crate::saves::short_path(&self.folder, home))
    }
}

/// A file in the folder.
struct Seen {
    name: String,
    len: u64,
    /// When what is in it changed.
    written: i64,
    /// The same, or when the disk last had it changed, copied here or restored.
    touched: i64,
}

/// The first of the player's folders for `g` that looks wrong. None as soon as the game may have its saves
/// somewhere: in a folder Lodestar found, or in another one of the player's.
pub(super) fn doubt(g: &GameInfo, entry: Option<&Entry>, l: &Located, backups: &super::known::Lists) -> Option<Doubt> {
    let check = g.check.as_ref()?;
    // (An emulated game's save may be the game itself, and an online game's saves are elsewhere.)
    let whole = !l.found.too_many && l.found.unread.is_empty();
    if check.busy || g.emu.is_some() || g.online || !l.own_alone || !whole {
        return None;
    }
    let mut first = None;
    let read = || backups.all();
    for p in &g.own {
        let files = files_in(p, l);
        if files.is_empty() {
            continue;
        }
        // (A file the player picked is what they meant.)
        if check.fine.contains(p) || !p.is_dir() || leads_away(p, l) {
            return None;
        }
        let why = judge(p, &files, &check.plays, entry, l, &read)?;
        first = first.or(Some(Doubt { folder: p.clone(), why }));
    }
    // Its saves may be in a folder that isn't here now (on a drive that is away): the backups have them.
    let here: Vec<&PathBuf> = g.own.iter().filter(|p| !files_in(p, l).is_empty()).collect();
    let saved_elsewhere = |b: &Index| {
        b.files.iter().any(|f| {
            let at = b.roots.get(f.root).map(|r| Path::new(&r.path).join(&f.rel));
            f.size > 0 && at.is_some_and(|at| !mere(&at, entry) && !here.iter().any(|p| at.starts_with(p)))
        })
    };
    first.filter(|_| !read().iter().any(saved_elsewhere))
}

/// A link in `p` to somewhere else, which isn't followed: the saves may be behind it.
fn leads_away(p: &Path, l: &Located) -> bool {
    let whole = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let away = |s: &PathBuf| std::fs::canonicalize(s).map_or(true, |to| !to.starts_with(&whole));
    l.found.skipped.iter().any(|s| s.starts_with(p) && s.is_symlink() && away(s))
}

/// Settings or a log beyond a reasonable doubt, unless the list has it as a save.
pub(super) fn mere(file: &Path, entry: Option<&Entry>) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    names::surely_no_save(&name) && !entry.is_some_and(|e| e.names_save(&name))
}

pub(super) fn files_in(p: &Path, l: &Located) -> Vec<PathBuf> {
    let all = l.found.roots.iter().flat_map(|(r, fs)| fs.iter().map(move |f| r.join(f)));
    all.filter(|f| f.starts_with(p)).collect()
}

/// Why `p` looks wrong; None when it may be right. `read`: the backups' lists of files.
fn judge<'a>(
    p: &Path,
    files: &[PathBuf],
    plays: &[(i64, i64)],
    entry: Option<&Entry>,
    l: &Located,
    read: &dyn Fn() -> &'a [Index],
) -> Option<Why> {
    let long: Vec<i64> = plays.iter().filter(|(_, secs)| *secs >= REAL_PLAY).map(|(at, _)| *at).collect();
    let (first_play, _) = plays.first().filter(|_| long.len() >= PLAYS_WITHOUT_SAVES)?;
    let seen: Vec<Seen> = files.iter().map(|f| see(f)).collect::<Option<_>>()?;
    let solid: Vec<&Seen> =
        files.iter().zip(&seen).filter(|(p, f)| f.len > 0 && !mere(p, entry)).map(|(_, f)| f).collect();
    // A file named as the list says its saves are.
    if solid.iter().any(|f| entry.is_some_and(|e| e.names_save(&f.name))) {
        return None;
    }
    // Something was written since the game is played here: maybe by the game.
    if solid.iter().any(|f| f.written >= *first_play) {
        return None;
    }
    let install = l.install.as_deref().is_some_and(|i| same(i, p));
    if install && solid.iter().any(|f| learn::like_a_save(&f.name)) {
        return None;
    }
    // (Not the install folder, which is often called as the save folder is.)
    if !install && entry.is_some_and(|e| named_by_the_list(e, p)) {
        return None;
    }
    let backups = read();
    // What each backup has of the folder, its settings aside; the first one shows since when it is here.
    let held = |b: &Index| -> Option<BTreeSet<(PathBuf, String)>> {
        let path = |f: &archive::FileRec| Some(Path::new(&b.roots.get(f.root)?.path).join(&f.rel));
        let its: Vec<_> =
            b.files.iter().filter_map(|f| Some((path(f)?, f))).filter(|(at, _)| at.starts_with(p)).collect();
        let saves =
            |(at, f): (PathBuf, &archive::FileRec)| (f.size > 0 && !mere(&at, entry)).then(|| (at, f.sha256.clone()));
        (!its.is_empty()).then(|| its.into_iter().filter_map(saves).collect())
    };
    let held: Vec<(i64, BTreeSet<_>)> = backups.iter().filter_map(|b| Some((b.created, held(b)?))).collect();
    // Its saves went in or changed at some time.
    if held.iter().any(|(_, h)| *h != held[0].1) {
        return None;
    }
    // (A whole game may be too large to have been backed up.)
    let elsewhere = entry.is_some_and(saves_elsewhere);
    if install && elsewhere && !solid.is_empty() {
        return Some(Why::Install);
    }
    // The long plays since it is surely here.
    let since = held.iter().map(|(at, _)| *at).min()?;
    let real: Vec<i64> = long.into_iter().filter(|at| *at > since).collect();
    if solid.is_empty() {
        let none_held = held.iter().all(|(_, h)| h.is_empty());
        let some = seen.iter().any(|f| f.len > 0);
        let wrong = some && none_held && real.len() >= PLAYS_WITHOUT_SAVES;
        return (wrong && !kept_writing(files, &seen, &real, backups)).then_some(Why::Settings);
    }
    let first = *real.first().filter(|_| real.len() >= PLAYS_WITHOUT_CHANGE)?;
    if seen.iter().any(|f| f.touched >= first) || dirs_touched(p, files) >= first {
        return None;
    }
    let played = plays.iter().filter(|(at, _)| *at >= first).count();
    Some(if install { Why::Install } else { Why::Unchanged(played) })
}

/// A settings file the game keeps changing may be where it saves after all: written since the newest backup,
/// or in the last long play (`real`: those since the folder is here) and not the same in every backup, or
/// different in more of them than that.
fn kept_writing(files: &[PathBuf], seen: &[Seen], real: &[i64], backups: &[Index]) -> bool {
    let newest = backups.iter().map(|b| b.created).max().unwrap_or_default();
    files.iter().zip(seen).filter(|(_, s)| s.len > 0 && !names::is_log(&s.name)).any(|(p, s)| {
        if s.written < real[0] {
            return false;
        }
        if s.written > newest {
            return true;
        }
        let of = |b: &Index| {
            let its =
                |f: &&archive::FileRec| b.roots.get(f.root).is_some_and(|r| Path::new(&r.path).join(&f.rel) == **p);
            b.files.iter().find(its).map(|f| f.sha256.clone())
        };
        let differ: BTreeSet<String> = backups.iter().filter_map(of).collect();
        differ.len() > PLAYS_WITHOUT_SAVES || differ.len() > 1 && real.last().is_some_and(|last| s.written >= *last)
    })
}

fn see(f: &Path) -> Option<Seen> {
    let m = std::fs::symlink_metadata(f).ok()?;
    let name = f.file_name()?.to_string_lossy().into_owned();
    Some(Seen { name, len: m.len(), written: m.mtime(), touched: m.mtime().max(m.ctime()) })
}

/// When something was last added to or removed from `p` or a folder in it that has files.
fn dirs_touched(p: &Path, files: &[PathBuf]) -> i64 {
    let dirs: BTreeSet<&Path> =
        files.iter().flat_map(|f| f.ancestors().skip(1).take_while(|d| d.starts_with(p))).collect();
    // (One that can't be looked at may have changed.)
    let at = |d: &&Path| std::fs::metadata(d).map_or(i64::MAX, |m| m.mtime().max(m.ctime()));
    dirs.iter().map(at).max().unwrap_or(i64::MAX)
}

pub(super) fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || real(a) == real(b)
}

/// `p` ends as one of the list's save places does, after what differs by computer: it may be that place, as
/// another system or store has it.
fn named_by_the_list(e: &Entry, p: &Path) -> bool {
    named_by_the_list_as(e, p, &|_| true)
}

/// The same, where `sure` holds for the part of the list's path that is the same everywhere.
pub(super) fn named_by_the_list_as(e: &Entry, p: &Path, sure: &dyn Fn(&ListEnd) -> bool) -> bool {
    let own: Vec<String> = p.iter().map(|c| c.to_string_lossy().to_lowercase()).collect();
    e.files.iter().filter(|f| f.is_save()).any(|f| {
        let path = f.path.replace('\\', "/").to_lowercase();
        let parts: Vec<&str> = path.split('/').filter(|c| !c.is_empty()).collect();
        let differs = |c: &&str| c.contains(['<', '*', '$']);
        // With and without what may be the save's own name.
        let folder = parts.split_last().filter(|(last, _)| last.contains(['*', '.'])).map(|(_, folder)| folder);
        let of_files = parts.last().is_some_and(|last| last.contains('.'));
        let whole = (&parts[..], of_files && parts.last().is_some_and(&differs));
        [Some(whole), folder.map(|f| (f, of_files))].into_iter().flatten().any(|(parts, of_files)| {
            // (A folder for each player at the end: with it or without.)
            let ends = parts.iter().rev().take_while(|c| differs(c)).count();
            let parts = &parts[..parts.len() - ends];
            let fixed = &parts[parts.iter().rposition(&differs).map_or(0, |i| i + 1)..];
            let is = |own: &[String]| own.len() >= fixed.len() && own[own.len() - fixed.len()..] == *fixed;
            let end = ListEnd { fixed, of_files };
            !fixed.is_empty() && sure(&end) && (is(&own) || own.len() > ends && is(&own[..own.len() - ends]))
        })
    })
}

/// The end of a save place in the list, after what differs by computer.
pub(super) struct ListEnd<'a> {
    pub fixed: &'a [&'a str],
    /// The list names files in it: the folder alone says little.
    pub of_files: bool,
}

/// The list has save places for the game, and none may be in its install folder. (`<root>`, a store's
/// folder, is the only one it has for many: it says nothing of a copy from elsewhere.)
fn saves_elsewhere(e: &Entry) -> bool {
    let inside = |p: &str| p.contains("<base>") || p.contains("<game>") || p.to_lowercase().contains("/common/");
    let mut saves = e.files.iter().filter(|f| f.is_save()).map(|f| f.path.as_str()).peekable();
    saves.peek().is_some() && !saves.clone().any(inside) && saves.any(|p| !p.starts_with("<root>"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saves::archive::{Kind, Plan, RootIn};
    use crate::saves::find::{Env, locate};
    use crate::saves::manifest::{Data, FileEntry, Manifest};
    use crate::saves::store;
    use crate::test_support::write_file;

    pub const HOUR: i64 = 3600;

    pub struct Home {
        pub _t: tempfile::TempDir,
        pub env: Env,
        pub g: GameInfo,
        pub list: Vec<Entry>,
        pub now: i64,
    }

    /// "Made-up Quest", installed, with `own` (in the home folder) added to its save folders.
    pub fn home(own: &str) -> Home {
        let t = tempfile::tempdir().unwrap();
        let h = std::fs::canonicalize(t.path()).unwrap();
        let env = Env { home: h.clone(), xdg_data: h.join(".local/share"), ..Default::default() };
        let g = GameInfo {
            names: vec!["Made-up Quest".into()],
            game: archive::GameRef { source: "desktop".into(), source_id: "1".into(), name: "Made-up Quest".into() },
            install_dir: Some(h.join("Games/Quest")),
            own: vec![h.join(own)],
            check: Some(Check::default()),
            ..Default::default()
        };
        let now = crate::model::now_unix();
        Home { _t: t, env, g, list: vec![], now }
    }

    impl Home {
        /// Written with something new in it, and backed up then.
        pub fn change(&mut self, path: &str, what: &str, hours: i64) -> &mut Self {
            let p = self.put(path, hours).env.home.join(path);
            let at = std::fs::metadata(&p).unwrap().modified().unwrap();
            std::fs::write(&p, what).unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(at).unwrap();
            self.back_up(hours)
        }

        /// Written `hours` after now (before: negative).
        pub fn put(&mut self, path: &str, hours: i64) -> &mut Self {
            let p = self.env.home.join(path);
            write_file(&p, path);
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs((self.now + hours * HOUR) as u64);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(at).unwrap();
            self
        }

        /// The list has the game, saving in these.
        pub fn listed(&mut self, paths: &[&str]) -> &mut Self {
            let file = |p: &&str| FileEntry { path: p.to_string(), tags: vec!["save".into()], when: vec![] };
            let files = paths.iter().map(file).collect();
            self.list = vec![Entry { name: "Made-up Quest".into(), files, ..Default::default() }];
            self
        }

        /// Played at these hours from now, an hour each.
        pub fn played(&mut self, hours: &[i64]) -> &mut Self {
            self.g.check.as_mut().unwrap().plays = hours.iter().map(|h| (self.now + h * HOUR, HOUR)).collect();
            self
        }

        pub fn list(&self) -> Option<Manifest> {
            (!self.list.is_empty()).then(|| Manifest::new(Data { games: self.list.clone(), ..Default::default() }))
        }

        /// Backed up at that hour.
        pub fn back_up(&mut self, hours: i64) -> &mut Self {
            let l = locate(&self.g, &self.env, self.list().as_ref());
            let root = |(p, fs): (&PathBuf, &BTreeSet<PathBuf>)| RootIn {
                path: p.clone(),
                portable: String::new(),
                files: fs.iter().cloned().collect(),
            };
            let created = self.now + hours * HOUR;
            let roots = l.found.roots.iter().map(root).collect();
            let plan = Plan { game: self.g.game.clone(), kind: Kind::Manual, created, roots, skipped: vec![] };
            let dir = store::game_dir(&self.env.home.join("Backups"), &self.g.game);
            std::fs::create_dir_all(&dir).unwrap();
            archive::write(&store::new_path(&dir, created), &plan).unwrap();
            self
        }

        pub fn why(&self) -> Option<Why> {
            let list = self.list();
            let l = locate(&self.g, &self.env, list.as_ref());
            let backups = || store::list_game(&self.env.home.join("Backups"), &self.g.game, &self.g.split);
            let d = doubt(&self.g, self.list.first(), &l, &super::super::known::Lists::of(backups));
            assert!(d.as_ref().is_none_or(|d| self.g.own.contains(&d.folder)));
            d.map(|d| d.why)
        }
    }

    #[test]
    fn a_folder_with_only_settings_or_logs_is_doubted_after_two_long_plays() {
        let mut h = home("Odd");
        h.put("Odd/GameUserSettings.ini", -50).put("Odd/Player.log", -1).back_up(-2);
        assert_eq!(h.why(), None, "not played yet");
        assert_eq!(h.played(&[1]).why(), None, "it may not have saved yet");
        assert_eq!(h.played(&[1, 3]).why(), Some(Why::Settings));
        h.g.check.as_mut().unwrap().plays[1].1 = 60;
        assert_eq!(h.why(), None, "a short play says nothing");
        assert_eq!(h.played(&[-9, -7, 1]).why(), None, "nor do those from before the folder was here");
        h.played(&[1, 3]).put("Odd/progress.ini", -40);
        assert_eq!(h.why(), None, "an .ini that may be the save");
    }

    /// Its name says settings, but the game writes in it each time it is played: maybe its save.
    #[test]
    fn a_settings_file_changed_in_every_play_may_be_the_save() {
        let mut h = home("Odd");
        h.put("Odd/config.cfg", -50).back_up(-2).played(&[1, 3]).put("Odd/config.cfg", 2);
        assert_eq!(h.why(), None, "written since the newest backup");
        // Each backup has what the play before it wrote.
        h.change("Odd/config.cfg", "one", 2);
        assert_eq!(h.why(), Some(Why::Settings), "a setting changed once");
        h.change("Odd/config.cfg", "two", 4);
        assert_eq!(h.why(), None);
        // One backup after several plays.
        let mut h = home("Odd");
        h.put("Odd/config.cfg", -50).back_up(-2).played(&[1, 3, 5]).change("Odd/config.cfg", "one", 6);
        assert_eq!(h.why(), None);
    }

    /// Links aren't followed, so what is behind one is unknown.
    #[test]
    fn a_link_to_another_folder_may_lead_to_the_saves() {
        let mut h = home("Odd");
        h.put("Odd/settings.ini", -50).put("Synced/slot.sav", 2).back_up(-2).played(&[1, 3]);
        let odd = h.env.home.join("Odd");
        std::os::unix::fs::symlink("settings.ini", odd.join("latest.ini")).unwrap();
        assert_eq!(h.why(), Some(Why::Settings), "one within the folder");
        std::os::unix::fs::symlink(h.env.home.join("Synced"), odd.join("Saves")).unwrap();
        assert_eq!(h.why(), None);
    }

    #[test]
    fn saves_the_backups_have_from_a_folder_that_is_away_end_the_doubt() {
        let mut h = home("Odd");
        let card = h.env.home.join("Card");
        h.g.own.push(card.clone());
        h.put("Odd/settings.ini", -50).put("Card/slot.bin", -50).back_up(-2).played(&[1, 3]);
        std::fs::remove_dir_all(&card).unwrap();
        assert_eq!(h.why(), None);
        // It had only settings too.
        let mut h = home("Odd");
        h.g.own.push(card.clone());
        h.put("Odd/settings.ini", -50).put("Card/video.ini", -50).back_up(-2).played(&[1, 3]);
        std::fs::remove_dir_all(h.env.home.join("Card")).unwrap();
        assert_eq!(h.why(), Some(Why::Settings));
    }

    #[test]
    fn a_settings_name_the_list_has_as_the_save_is_right() {
        let mut h = home("Odd");
        h.put("Odd/config.ini", -50).back_up(-2).played(&[1, 3, 5]);
        assert_eq!(h.why(), Some(Why::Settings));
        assert_eq!(h.listed(&["<winAppData>/Quest/config.ini"]).why(), None);
        assert_eq!(h.listed(&["<winAppData>/Quest"]).why(), Some(Why::Settings));
        assert_eq!(h.listed(&["<home>/Odd"]).why(), None, "the list's own save folder");
    }

    #[test]
    fn a_backup_with_more_than_settings_in_it_says_the_folder_is_right() {
        let mut h = home("Odd");
        h.put("Odd/settings.ini", -50).put("Odd/world.bin", -50).back_up(-5).played(&[1, 3]);
        std::fs::remove_file(h.env.home.join("Odd/world.bin")).unwrap();
        assert_eq!(h.why(), None);
    }

    #[test]
    fn the_install_folder_is_doubted_when_the_game_saves_elsewhere() {
        let mut h = home("Games/Quest");
        h.put("Games/Quest/quest.exe", -90).put("Games/Quest/data/level1.pak", -90);
        assert_eq!(h.listed(&["<winAppData>/Quest"]).why(), None, "not played yet");
        assert_eq!(h.played(&[-5]).why(), None, "it may not have saved yet");
        assert_eq!(h.played(&[-7, -5]).why(), Some(Why::Install), "also when it is too large for a backup");
        assert_eq!(h.listed(&["<winAppData>/Quest", "<base>/saves"]).why(), None);
        assert_eq!(h.listed(&["<winAppData>/Quest"]).put("Games/Quest/data/SaveFile.quest", -80).why(), None);
    }

    #[test]
    fn an_install_folder_the_game_writes_in_is_right() {
        let mut h = home("Games/Quest");
        h.put("Games/Quest/quest.exe", -90).listed(&["<winAppData>/Quest"]).played(&[-7, -5]);
        assert_eq!(h.why(), Some(Why::Install));
        assert_eq!(h.put("Games/Quest/progress.bin", -4).why(), None);
    }

    #[test]
    fn a_save_folder_inside_the_install_folder_is_not_the_install_folder() {
        let mut h = home("Games/Quest/profiles");
        h.put("Games/Quest/quest.exe", -90).put("Games/Quest/profiles/a.bin", -90).listed(&["<winAppData>/Quest"]);
        assert_eq!(h.played(&[-7, -5]).back_up(-8).why(), None);
    }

    #[test]
    fn the_install_folder_of_a_game_the_list_does_not_know_needs_three_plays_without_a_change() {
        let mut h = home("Games/Quest");
        h.put("Games/Quest/quest.exe", -90).back_up(-2);
        assert_eq!(h.played(&[1, 3]).why(), None);
        assert_eq!(h.played(&[1, 3, 5]).why(), Some(Why::Install));
    }

    #[test]
    fn a_folder_the_list_has_for_another_system_is_right() {
        let mut h = home("Shared/Maker/Quest");
        h.put("Shared/Maker/Quest/a.bin", -50).back_up(-2).played(&[1, 3, 5]);
        for right in [
            "<home>/Maker/Quest",
            "<winAppData>/Shared/Maker/<storeUserId>",
            "<winDocuments>/maker/quest/*.dat",
            "<root>/x/<storeUserId>/Quest",
        ] {
            assert_eq!(h.listed(&[right]).why(), None, "{right}");
        }
        for other in ["<winAppData>/Maker/Quest/Saves", "<winAppData>/Maker", "<winAppData>/<game>", "<home>"] {
            assert_eq!(h.listed(&[other]).why(), Some(Why::Unchanged(3)), "{other}");
        }
    }

    #[test]
    fn a_folder_nothing_changed_in_is_doubted_after_three_long_plays() {
        let mut h = home("Odd");
        h.put("Odd/a.bin", -50).put("Odd/deep/b.bin", -50).back_up(-2);
        assert_eq!(h.played(&[1, 3]).why(), None);
        assert_eq!(h.played(&[1, 3, 5]).why(), Some(Why::Unchanged(3)));
        assert_eq!(h.played(&[-1, 1, 3]).why(), None, "the folder's files came since the first of them");
        assert_eq!(h.played(&[1, 3, 5]).put("Odd/deep/b.bin", 4).why(), None);
        h.put("Odd/deep/b.bin", -50);
        assert_eq!(h.played(&[-60, 1, 3, 5]).why(), None, "written in an earlier play");
    }

    #[test]
    fn two_backups_that_differ_say_the_folder_is_right() {
        let mut h = home("Odd");
        h.put("Odd/a.bin", -50).back_up(-9).put("Odd/b.bin", -8).back_up(-7).played(&[1, 3, 5]);
        assert_eq!(h.why(), None);
    }

    #[test]
    fn saves_found_elsewhere_and_the_players_word_end_the_doubt() {
        let mut h = home("Odd");
        h.put("Odd/a.bin", -50).back_up(-2).played(&[1, 3, 5]);
        assert_eq!(h.why(), Some(Why::Unchanged(3)));
        h.put(".local/share/Quest/slot.sav", -50).listed(&["<xdgData>/Quest"]);
        assert_eq!(h.why(), None, "Lodestar found its saves");
        h.list.clear();
        let odd = h.g.own[0].clone();
        // Another folder of the player's that may be right.
        let other = h.env.home.join("Other");
        h.put("Other/c.bin", 2).g.own.insert(0, other);
        assert_eq!(h.why(), None);
        h.g.own.remove(0);
        h.g.check.as_mut().unwrap().fine = vec![odd];
        assert_eq!(h.why(), None, "It's right");
        h.g.check.as_mut().unwrap().fine.clear();
        assert!(h.why().is_some());
        let emulated: fn(&mut GameInfo) = |g| {
            let game = crate::model::Game::blank("Made-up Quest").into();
            g.emu = Some(crate::saves::emu::EmuGame { game, reg: None, roms: None, alike: vec![] });
        };
        for f in [|g: &mut GameInfo| g.online = true, |g: &mut GameInfo| g.check = None, emulated] {
            let mut g = h.g.clone();
            f(&mut h.g);
            assert_eq!(h.why(), None);
            std::mem::swap(&mut g, &mut h.g);
        }
    }

    #[test]
    fn a_file_the_player_picked_is_never_doubted() {
        let mut h = home("Odd/settings.ini");
        h.put("Odd/settings.ini", -50).back_up(-2).played(&[1, 3, 5]);
        assert_eq!(h.why(), None);
    }

    #[test]
    fn the_lines_say_which_folder_and_why() {
        let d = |why| Doubt { folder: "/home/me/Games/Odd".into(), why }.line(Path::new("/home/me"));
        let start = "The folder ~/Games/Odd may not be where this game saves: ";
        assert_eq!(d(Why::Settings), format!("{start}it has only settings or logs."));
        assert_eq!(d(Why::Install), format!("{start}it is the folder the game is installed in."));
        assert_eq!(d(Why::Unchanged(3)), format!("{start}nothing in it changed the last 3 times you played."));
        assert_eq!(d(Why::Unchanged(100)), format!("{start}nothing in it changed since you added it."));
    }
}
