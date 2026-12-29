//! An emulator with users, or profiles: a backup has the saves of each, and all are put back together. The question
//! before that names those whose saves aren't as in the backup, and those whose number was someone else's then.

use super::{SaveSet, Saves, whole};
use crate::saves::archive::{self, Index, RootRec, WholeRec};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// What the player is told of saves that aren't one user's.
pub const EVERYONES: &str = "all profiles together";

/// Of a save that Ryujinx's own list doesn't have.
pub const UNLISTED: &str = "a user its list doesn't name";

/// Whose saves a restore of the backup `idx`, its folders being `roots` now, changes. None: only one user has saves of the
/// game, here and in the backup, or nothing changes. `skip`: what the player left out.
pub fn line(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf]) -> Option<String> {
    let left_out = |p: &Path| skip.iter().any(|s| p.starts_with(s));
    // (Those whose saves are here are in it too, not changed so far.)
    let here = saves.sets.iter().filter(|s| !s.who.is_empty() && !s.folders().0.is_empty());
    let mut users: BTreeMap<&str, bool> = here.map(|s| (s.who.as_str(), false)).collect();
    for (_, dir) in folders(idx, roots, skip) {
        let Some(who) = saves.set_of(&dir).map(SaveSet::who).filter(|w| !w.is_empty()) else { continue };
        let then = idx.files.iter().filter_map(|f| Some((at(roots, f.root, &f.rel)?, (f.size, f.sha256.as_str()))));
        let then: HashMap<PathBuf, _> = then.filter(|(f, _)| f.starts_with(&dir) && !left_out(f)).collect();
        *users.entry(who).or_default() |= !is_as(&dir, &then, skip);
    }
    let count = users.keys().map(|w| user(w)).filter(|w| !w.starts_with(EVERYONES)).collect::<BTreeSet<_>>().len();
    let other: Vec<&str> = users.into_iter().filter(|(_, differs)| *differs).map(|(who, _)| who).collect();
    (count > 1 && !other.is_empty()).then(|| {
        format!(
            "Several users have saves of this game. Those whose saves aren't as in the backup now, and are replaced: {}.",
            other.join(", ")
        )
    })
}

/// The saves that go to someone else than they were of, where an emulator gives a new user the number of one that was
/// deleted, or that the backup doesn't say whose they were: a line for each. (The player may only have changed the name,
/// so it is said, not refused.)
pub fn others(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for (w, dir) in folders(idx, roots, skip) {
        let Some(set) = saves.set_of(&dir).filter(|s| s.reused && s.who != w.who) else { continue };
        // (The backup may be anyone's.)
        let then: String = w.who.chars().filter(|c| !c.is_control()).take(60).collect();
        let (now, emulator) = (&set.who, set.core);
        out.insert(if then.is_empty() {
            format!(
                "This backup doesn't say whose saves these were. They go to {now} in {emulator}. If they were someone \
                 else's, they take the place of any saves {now} has."
            )
        } else {
            format!(
                "The saves of {then} in this backup go to {now}, who has that number in {emulator} now. That is right if \
                 only the name was changed. If not, they take the place of any saves {now} has."
            )
        });
    }
    out.into_iter().collect()
}

/// The game's save folders here that the backup has nothing of, another account's for one: a restore leaves them, and so
/// does going back to the copy made before one that brought them. (By name: others in the same folder may go.)
pub fn stay(saves: &Saves, idx: &Index, roots: &[RootRec], skip: &[PathBuf], home: &Path) -> Option<String> {
    let to: Vec<PathBuf> = idx.files.iter().filter_map(|f| at(roots, f.root, &f.rel)).collect();
    let stays = |d: &PathBuf| {
        !skip.iter().any(|s| d.starts_with(s))
            && !to.iter().any(|f| f.starts_with(d))
            && whole::list(d, skip).is_ok_and(|l| !l.files.is_empty())
    };
    let all = saves.sets.iter().chain(&saves.inside).flat_map(|s| s.folders().0).filter(stays);
    let all: BTreeSet<String> = all.map(|d| crate::saves::short_path(&d, home)).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    (!all.is_empty()).then(|| {
        format!(
            "The backup has nothing of these save folders, so they stay as they are: {}.",
            crate::saves_app::names(&all)
        )
    })
}

/// Why what the backup has at `w` can't go into `dir`, where an emulator numbers its save folders and has each for one
/// user, or part of the game, for good ([`SaveSet::for_good`]): it was someone else's.
pub fn anothers(saves: &Saves, w: &WholeRec, dir: &Path) -> Option<String> {
    let set = saves.sets.iter().find(|s| s.folder_of(dir).is_some())?;
    let game = set.for_good.as_ref()?;
    // (The game's file may say its number since.)
    let ((then, of), (now, its)) = (of_game(&w.who), of_game(&set.who));
    let told_since =
        its.is_none() && of == Some(game.as_str()) && (user(then) == user(now) || renamed(user(then), user(now)));
    if set.who == w.who || renamed(&w.who, &set.who) || told_since {
        return None;
    }
    let then: String = w.who.chars().filter(|c| !c.is_control()).take(90).collect();
    let then = if then.is_empty() { "someone the backup doesn't name" } else { &then };
    let (now, emulator, folder) = (&set.who, set.core, dir.strip_prefix(set.dir()).unwrap_or(dir).display());
    if set.who == UNLISTED {
        return Some(format!(
            "The backup has saves of {then} in \"{folder}\". {emulator}'s own list of saves doesn't have that folder now, so \
             Lodestar can't tell whose it is."
        ));
    }
    Some(format!(
        "The backup has saves of {then} in \"{folder}\", which {emulator} uses for other saves now: those of {now}. They \
         would take the place of those."
    ))
}

/// The first of the folders `now` that is known to be another game's than it was in the backups `then`, the newest first:
/// what is in it isn't the game's any more.
pub fn another_game(now: &[(PathBuf, &str)], then: impl Iterator<Item = Index>) -> Option<PathBuf> {
    let mut left: Vec<_> = now.iter().filter_map(|(dir, who)| Some((dir, of_game(who).1?))).collect();
    // (Without such a folder no backup is read.)
    if left.is_empty() {
        return None;
    }
    for idx in then {
        let was = owners(&idx);
        let game = |dir: &PathBuf| was.iter().find(|(d, _)| d == dir).and_then(|(_, who)| of_game(who).1);
        if let Some((dir, _)) = left.iter().find(|(dir, now)| game(dir).is_some_and(|then| then != *now)) {
            return Some(dir.to_path_buf());
        }
        left.retain(|(dir, _)| game(dir).is_none());
        if left.is_empty() {
            break;
        }
    }
    None
}

/// Whose the folders of the backup `idx` that are one save each were.
pub fn owners(idx: &Index) -> Vec<(PathBuf, &str)> {
    idx.whole.iter().filter_map(|w| Some((at(&idx.roots, w.root, &w.rel)?, w.who.as_str()))).collect()
}

/// No folder in both is known to be of two users, or parts of the game: the same files are the same saves.
pub fn same_owners(a: &[(PathBuf, &str)], b: &[(PathBuf, &str)]) -> bool {
    // (A name alone may have been changed.)
    let numbered = |who: &str| who.contains("user ") || who.starts_with(EVERYONES);
    let one = |a: &str, b: &str| a == b || renamed(a, b) || !(numbered(a) && numbered(b));
    a.iter().all(|(dir, who)| b.iter().all(|(d, w)| d != dir || one(who, w)))
}

/// These may be one user by two names: they have the same number ([`super::named::user`]), in the same part of a game.
fn renamed(a: &str, b: &str) -> bool {
    let number = |who: &str| who.rsplit_once("user ").map(|(_, n)| n.replace(')', ""));
    number(a).is_some_and(|n| Some(n) == number(b))
}

/// `who`, of the part `n` of a game that saves in several.
pub fn part(who: &str, n: u64) -> String {
    format!("{who}{PART}{n}")
}

const PART: &str = ", part ";

/// `who`, of a save of the game with the number `game`, where the game's own file doesn't say that.
pub fn with_game(who: &str, game: &str) -> String {
    format!("{who}{GAME}{game}")
}

const GAME: &str = ", game ";

/// … taken apart.
fn of_game(who: &str) -> (&str, Option<&str>) {
    who.rsplit_once(GAME).map_or((who, None), |(who, game)| (who, Some(game)))
}

/// The user alone.
fn user(who: &str) -> &str {
    let who = of_game(who).0;
    who.rsplit_once(PART).map_or(who, |(user, _)| user)
}

fn at(roots: &[RootRec], root: usize, rel: &str) -> Option<PathBuf> {
    Some(Path::new(&roots.get(root)?.path).join(archive::plain_rel(rel)?))
}

/// The folders of the backup that are one save each, and where they go. Not what the player left out.
fn folders<'a>(idx: &'a Index, roots: &[RootRec], skip: &[PathBuf]) -> Vec<(&'a WholeRec, PathBuf)> {
    let all = idx.whole.iter().filter_map(|w| Some((w, at(roots, w.root, &w.rel)?)));
    all.filter(|(_, d)| !skip.iter().any(|s| d.starts_with(s))).collect()
}

/// The files in `dir` are these (by size and checksum).
fn is_as(dir: &Path, then: &HashMap<PathBuf, (u64, &str)>, skip: &[PathBuf]) -> bool {
    let Ok(now) = whole::list(dir, skip) else { return false };
    let same = |f: &PathBuf| {
        let f = dir.join(f);
        let size = std::fs::metadata(&f).ok().map(|m| m.len());
        then.get(&f).is_some_and(|(s, sum)| size == Some(*s) && archive::sha_file(&f).as_deref() == Some(*sum))
    };
    now.files.len() == then.len() && now.files.iter().all(same)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_with_another_number_or_part_is_another() {
        let eve = "Eve (user 00000001)";
        for (b, is) in [
            ("Adam (user 00000001)", true),
            ("user 00000001", true),
            ("Eve (user 00000002)", false),
            ("user 1122aabb", false),
            (&part(eve, 1), false),
            (EVERYONES, false),
            ("Eve", false),
        ] {
            assert_eq!((renamed(eve, b), renamed(b, eve)), (is, is), "{b}");
        }
        assert!(renamed(&part(eve, 1), "user 00000001, part 1"));
        assert!(!renamed(EVERYONES, &part(EVERYONES, 1)));
        let same = |b: &str| same_owners(&[("/s/1".into(), eve)], &[("/s/2".into(), "x"), ("/s/1".into(), b)]);
        assert!(["", "Eve", "Adam (user 00000001)"].iter().all(|b| same(b)));
        assert!([EVERYONES, UNLISTED, "Eve (user 00000002)", &part(eve, 1)].iter().all(|b| !same(b)));
        assert_eq!([user(&part(eve, 15)), user(eve), user(EVERYONES)], [eve, eve, EVERYONES]);
        assert_eq!([user(&with_game(eve, "AB")), user(&with_game(EVERYONES, "AB"))], [eve, EVERYONES]);
        let then = |who: &str| Index {
            roots: vec![RootRec { path: "/s".into(), ..Default::default() }],
            whole: vec![WholeRec { rel: "1".into(), who: who.into(), ..Default::default() }],
            ..Default::default()
        };
        let (ab, ac) = (with_game(eve, "AB"), with_game(EVERYONES, "AC"));
        let another = |now: &str, all: &[&str]| another_game(&[("/s/1".into(), now)], all.iter().map(|w| then(w)));
        assert_eq!(another(&ab, &[UNLISTED, eve, &ac, &ab]), Some("/s/1".into()), "the newest that names one");
        let same = with_game(EVERYONES, "AB");
        for all in [&[][..], &[UNLISTED, eve], &[same.as_str(), ac.as_str()]] {
            assert_eq!(another(&ab, all), None);
        }
        assert_eq!(another(eve, &[&ac]), None);
    }
}
