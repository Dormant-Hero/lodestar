//! The library's other games. In a Wine prefix games share, a folder is taken for one game's saves only
//! when it can't be another's: one the list or the player gave another game, one below another
//! game's number, or one of a game the library has twice.

use super::super::manifest::{Entry, Manifest, SHORTEST_NUMBER, fold};
use super::super::walk::{self, Kind, Pattern};
use super::{Env, GameInfo, LAUNCHERS, LAUNCHERS_TOP, NOT_SAVES, NOT_SAVES_PARTS, patterns, prefix_users};
use crate::model::{Game, GameId, Source};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The user folders looked in, those of Windows XP too.
const PLACES: &[&[&str]] = &[
    &["AppData", "Roaming"],
    &["AppData", "Local"],
    &["AppData", "LocalLow"],
    &["Application Data"],
    &["Local Settings", "Application Data"],
    &["Documents"],
    &["My Documents"],
    &["Saved Games"],
];
/// The number is at most the third name below one of them.
pub(super) const DEEP: usize = 3;

/// What is known of each game (taken on the UI thread, nothing read).
#[derive(Clone, Debug)]
struct Other {
    id: GameId,
    names: Vec<String>,
    titles: Vec<String>,
    steam: Option<u64>,
    gog: Option<u64>,
    stores: &'static [&'static str],
    install_dir: Option<PathBuf>,
    own: Vec<PathBuf>,
    /// Its saves are looked for in the list and in a prefix: not a streamed or an emulated game.
    listed: bool,
}

/// Every game of the library, the one that is looked at included.
#[derive(Clone, Debug, Default)]
pub struct Others(Vec<Other>);

impl Others {
    pub fn of<'a>(games: impl IntoIterator<Item = &'a Game>, c: &crate::saves::SavesConfig) -> Others {
        let other = |g: &Game| {
            let mut names = vec![g.display_name().to_string()];
            if g.name != names[0] {
                names.push(g.name.clone());
            }
            Other {
                id: g.id,
                titles: names.iter().map(|n| fold(n)).filter(|t| !t.is_empty()).collect(),
                names,
                steam: g.steam_appid().map(u64::from),
                gog: (g.source == Source::Gog).then(|| g.source_id.parse().ok()).flatten(),
                stores: super::store_and_sync(g).0,
                install_dir: g.install_dir.clone(),
                own: c.own.get(&c.key(g)).cloned().unwrap_or_default(),
                listed: crate::saves_app::can_back_up(g) && g.source != Source::Emulator,
            }
        };
        Others(games.into_iter().map(other).collect())
    }

    /// One of `parts` (a path's folders) has the title of another game, not of `g`.
    pub fn named_for_another(&self, g: &GameInfo, parts: &[String]) -> bool {
        let mine: Vec<String> = g.names.iter().map(|n| fold(n)).collect();
        let parts: Vec<String> = parts.iter().map(|p| fold(p)).filter(|p| !p.is_empty() && !mine.contains(p)).collect();
        self.0.iter().filter(|o| o.id != g.id).flat_map(|o| &o.titles).any(|t| parts.contains(t))
    }

    /// The other games of the library with a title of the game `id`.
    pub fn copies(&self, id: GameId) -> Vec<GameId> {
        let Some(me) = self.0.iter().find(|o| o.id == id && o.listed) else { return vec![] };
        let same = |o: &&Other| o.id != id && o.listed && o.titles.iter().any(|t| me.titles.contains(t));
        self.0.iter().filter(same).map(|o| o.id).collect()
    }
}

/// What in a prefix may be another game's than the one looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The library has the game from two stores: whose a folder of its name or number is can't be
    /// told. (Not with Steam's: its saves are in Steam's own folders.)
    pub twin: bool,
    patterns: Vec<Pattern>,
    dirs: Vec<PathBuf>,
    numbers: HashSet<String>,
}

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl Taken {
    /// `entry`: the list's for the game. `bases`: the user folders of `prefix`, which hold every
    /// game's (one another game has whole says nothing of what is in it).
    pub fn of(
        g: &GameInfo,
        entry: Option<&Entry>,
        others: &Others,
        m: Option<&Manifest>,
        (prefix, bases): (&Path, &[PathBuf]),
        env: &Env,
    ) -> Taken {
        let mut out = Taken::default();
        let mine: Vec<String> = g.names.iter().map(|n| fold(n)).collect();
        let broad = |d: &Path| bases.iter().any(|b| b.starts_with(d));
        for o in others.0.iter().filter(|o| o.id != g.id) {
            let names: Vec<&str> = o.names.iter().map(String::as_str).collect();
            let theirs = m.filter(|_| o.listed).and_then(|m| m.find(o.steam, o.gog, &names));
            let same = o.titles.iter().any(|t| mine.contains(t))
                || matches!((entry, theirs), (Some(a), Some(b)) if a.name == b.name);
            out.twin |= same && o.listed && o.steam.is_none();
            out.dirs.extend(o.own.iter().chain(&o.install_dir).filter(|d| !broad(d) && !broad(&real(d))).cloned());
            if same {
                continue;
            }
            let ids = o.steam.into_iter().chain(o.gog).chain(theirs.into_iter().flat_map(Entry::numbers));
            out.numbers.extend(ids.map(|n| n.to_string()));
            if let Some(e) = theirs {
                let info = GameInfo {
                    names: o.names.clone(),
                    steam_appid: o.steam,
                    gog_id: o.gog,
                    stores: o.stores,
                    ..Default::default()
                };
                let every = |p: &Pattern| broad(&p.base) && p.rest.first().is_none_or(|r| r.bytes().all(|b| b == b'*'));
                let its = patterns(e, &info, env, Some(prefix), false).0;
                out.patterns.extend(its.into_iter().filter(|p| p.base.starts_with(prefix) && !every(p)));
            }
        }
        out
    }

    /// `dir` is in or around another game's folder, or below another game's number (`above`: the
    /// folders it is in, below the user folder).
    pub fn has(&self, dir: &Path, above: &[String]) -> bool {
        let at = real(dir);
        let meets = |d: &Path| {
            let d2 = real(d);
            [dir, at.as_path()].iter().any(|c| [d, d2.as_path()].iter().any(|d| c.starts_with(d) || d.starts_with(c)))
        };
        above.iter().any(|n| self.numbers.contains(n))
            || self.dirs.iter().any(|d| meets(d))
            || self.patterns.iter().any(|p| p.meets(dir))
    }

    /// `dir` is in or around another game's folder but for capitals (one folder to Wine).
    pub fn has_in_any_case(&self, dir: &Path) -> bool {
        let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let at = [lower(dir), lower(&real(dir))];
        let meets = |d: PathBuf| at.iter().any(|a| a.starts_with(&d) || d.starts_with(a));
        self.dirs.iter().any(|d| meets(lower(d)) || meets(lower(&real(d))))
    }

    /// `number` is another game's of the library.
    pub fn number(&self, number: &str) -> bool {
        self.numbers.contains(number)
    }
}

/// The user folders of `prefix` that may hold games' folders, there or not. Never one that is
/// reached through a link (Wine's `Documents` to the home folder's): other programs' files are there.
pub fn user_places(prefix: &Path, env: &Env) -> Vec<PathBuf> {
    let users = prefix.join("drive_c/users");
    let mut out: Vec<PathBuf> = vec![];
    for u in prefix_users(prefix, env) {
        out.extend(PLACES.iter().filter_map(|p| in_prefix(&users.join(&u), p)));
    }
    out.extend(in_prefix(&users.join("Public"), &["Documents"]));
    out.dedup();
    out
}

/// `parts` below `user` (their names whatever their case), every one of them that is there a
/// folder, not a link.
fn in_prefix(user: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut p = user.to_path_buf();
    for part in parts {
        let next = match walk::kind_of(&p.join(part)) {
            Kind::Missing => walk::find_ci(&p, part).unwrap_or_else(|| p.join(part)),
            _ => p.join(part),
        };
        p = next;
        if !matches!(walk::kind_of(&p), Kind::Dir | Kind::Missing) {
            return None;
        }
    }
    matches!(walk::kind_of(user), Kind::Dir | Kind::Missing).then_some(p)
}

/// A number long enough to be a game's.
pub fn number_of(name: &str) -> Option<u64> {
    let digits = !name.starts_with('0') && name.bytes().all(|b| b.is_ascii_digit());
    name.parse().ok().filter(|n| digits && *n >= SHORTEST_NUMBER)
}

/// The folders below `bases` named for a number, those least deep first (then a folder full of
/// others can't keep one beside it from being found), and whether there was too much to see all.
pub fn scan(bases: &[PathBuf], most: usize) -> (Vec<PathBuf>, bool) {
    let (mut out, mut left, mut at) = (vec![], most, bases.to_vec());
    for deep in 0..DEEP {
        let mut next = vec![];
        for dir in at {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if left == 0 {
                    return (out, true);
                }
                left -= 1;
                // (Never through a link.)
                if !e.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if number_of(&name).is_some() {
                    out.push(e.path());
                }
                if !not_one(&name, deep == 0) {
                    next.push(e.path());
                }
            }
        }
        at = next;
    }
    (out, false)
}

/// A folder no game's numbered folder is in: Windows', a launcher's, a cache's. `top`: right in a
/// user folder.
pub(super) fn not_one(name: &str, top: bool) -> bool {
    let n = name.to_lowercase();
    NOT_SAVES.contains(&n.as_str())
        || LAUNCHERS.contains(&n.as_str())
        || (top && LAUNCHERS_TOP.contains(&n.as_str()))
        || NOT_SAVES_PARTS.iter().any(|p| n.contains(p))
}
