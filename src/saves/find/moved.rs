//! A folder the player added in the Wine prefix a game used before: the same folder in the prefix
//! it uses now, where its new saves are. Both are backed up: which one the player means can't be
//! told, and leaving out the new one would lose what was played since.

use super::super::aim::{at_drive, same_dir, shell_of};
use super::super::manifest::Manifest;
use super::others::{self, Taken};
use super::walk::{self, Kind};
use super::{Env, GameInfo, PrefixNow, prefix_now, prefix_users, shared_folder, shell_dir, shell_place};
use std::path::{Path, PathBuf};

/// A folder (or file) the player added, and the same one in the game's prefix now, there or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub own: PathBuf,
    pub now: PathBuf,
}

/// `prefix_own`: no other game uses the prefix. In one others use, a folder that holds other games'
/// files (`AppData/Roaming`, `Documents`, a publisher's) isn't taken.
pub fn moved(g: &GameInfo, env: &Env, m: Option<&Manifest>, prefix_own: bool) -> Vec<Moved> {
    let PrefixNow::At(prefix) = prefix_now(g, env) else { return vec![] };
    let mut out: Vec<Moved> = vec![];
    let mut taken: Option<Taken> = None;
    for own in g.own.iter().filter(|p| p.is_absolute()) {
        // (Beside the program, which may have stayed where it was.)
        let program = g.install_dir.iter().chain(&g.bases).any(|d| own.starts_with(d));
        let Some((was, rel)) = at_drive(own).filter(|(was, _)| !program && !same_dir(was, &prefix)) else { continue };
        for now in places(&prefix, &was, &rel, prefix_own, env) {
            // (Wine may have linked both to the home folder's.)
            if !same_dir(own, &now)
                && !shared_folder(env, &now)
                && !g.own.contains(&now)
                && !out.iter().any(|m| m.now == now)
                && (prefix_own || !others_there(g, env, m, &prefix, (own, &now), &mut taken))
            {
                out.push(Moved { own: own.clone(), now });
            }
        }
    }
    out
}

/// `now` holds what may be another game's: a folder the list or the player gave one, or folders
/// named for other games' numbers that the player's own folder (`own`) doesn't have.
fn others_there(
    g: &GameInfo,
    env: &Env,
    m: Option<&Manifest>,
    prefix: &Path,
    (own, now): (&Path, &Path),
    taken: &mut Option<Taken>,
) -> bool {
    /// Longer ones are accounts', not games'.
    const LONGEST: u64 = 9_999_999;
    if walk::kind_of(now) == Kind::Missing {
        return false;
    }
    let names: Vec<&str> = g.names.iter().map(String::as_str).collect();
    let entry = m.and_then(|m| m.find(g.steam_appid, g.gog_id, &names));
    let taken = taken.get_or_insert_with(|| {
        let bases = others::user_places(prefix, env);
        g.others.as_ref().map(|o| Taken::of(g, entry, o, m, (prefix, &bases), env)).unwrap_or_default()
    });
    if taken.has(now, &[]) {
        return true;
    }
    let mine: Vec<u64> = entry.into_iter().flat_map(|e| e.numbers().chain(e.steam.iter().copied())).collect();
    let (folders, _) = others::scan(&[now.to_path_buf()], 20_000);
    let mut unknown = 0;
    for f in folders {
        let Some(n) = f.file_name().and_then(|n| others::number_of(&n.to_string_lossy())) else { continue };
        let here_before = f.strip_prefix(now).is_ok_and(|rel| walk::kind_of(&own.join(rel)) == Kind::Dir);
        if mine.contains(&n) || here_before || n > LONGEST {
            continue;
        }
        if taken.number(&n.to_string()) || m.is_some_and(|m| m.numbered(n)) {
            return true;
        }
        unknown += 1;
    }
    unknown > 1
}

/// `rest` below `dir`, unless a link is on the way: other programs' files may be there.
fn below(dir: &Path, rest: &Path) -> Option<PathBuf> {
    let mut p = dir.to_path_buf();
    for n in rest.iter() {
        p.push(n);
        if walk::kind_of(&p) == Kind::Other {
            return None;
        }
    }
    Some(p)
}

/// Where `rel` (`drive_c/…`) of the prefix `was` is in `prefix`: under the same user when there is
/// one, else under each.
fn places(prefix: &Path, was: &Path, rel: &Path, prefix_own: bool, env: &Env) -> Vec<PathBuf> {
    let parts: Vec<String> = rel.iter().map(|n| n.to_string_lossy().into_owned()).collect();
    let user = parts.get(2).filter(|u| parts[1].eq_ignore_ascii_case("users") && !u.eq_ignore_ascii_case("public"));
    let Some(user) = user else {
        // `drive_c/Games/Quest`; not a folder right on the drive.
        let one = parts.len() > 3 || (prefix_own && parts.len() > 2);
        return below(prefix, rel).filter(|_| one).into_iter().collect();
    };
    let tail: PathBuf = rel.iter().skip(3).collect();
    let (names, used) = shell_of(&tail).unwrap_or_default();
    let deeper: Vec<&String> = parts.iter().skip(3 + used).collect();
    // A user's whole folder is never one game's.
    let broad = deeper.is_empty() || (deeper.len() == 1 && deeper[0].eq_ignore_ascii_case("my games"));
    if tail.as_os_str().is_empty() || (broad && !prefix_own) {
        return vec![];
    }
    let mut users = prefix_users(prefix, env);
    if users.contains(user) {
        users = vec![user.clone()];
    } else if super::user_dirs(was).len() > 1 {
        // Which of them is this one can't be told.
        return vec![];
    }
    let rest: PathBuf = tail.iter().skip(used).collect();
    let at = |u: &String| {
        let dir = prefix.join("drive_c/users").join(u);
        if names.is_empty() {
            return below(&dir, &rest);
        }
        let d = names
            .iter()
            .filter(|n| !n.is_empty())
            .find_map(|n| shell_dir(&dir, n))
            .or_else(|| shell_place(&dir, names[0]))?;
        below(&d, &rest)
    };
    users.iter().filter_map(at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Pc {
        _t: tempfile::TempDir,
        env: Env,
        old: PathBuf,
        new: PathBuf,
    }

    fn pc(old_user: &str, new_user: &str) -> Pc {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let env = Env { home: home.clone(), ..Default::default() };
        let (old, new) = (home.join("old"), home.join("new"));
        for (p, u) in [(&old, old_user), (&new, new_user)] {
            for d in ["AppData/Roaming", "Documents"] {
                fs::create_dir_all(p.join("drive_c/users").join(u).join(d)).unwrap();
            }
        }
        Pc { _t: t, env, old, new }
    }

    impl Pc {
        fn of(&self, own: &[PathBuf], prefix_own: bool) -> Vec<PathBuf> {
            let g = GameInfo { own: own.to_vec(), launch_prefix: Some(self.new.clone()), ..Default::default() };
            moved(&g, &self.env, None, prefix_own).into_iter().map(|m| m.now).collect()
        }
    }

    #[test]
    fn an_added_folder_is_followed_to_the_prefix_the_game_uses_now() {
        let pc = pc("player", "steamuser");
        let old = |p: &str| pc.old.join("drive_c/users/player").join(p);
        let new = |p: &str| pc.new.join("drive_c/users/steamuser").join(p);
        let roaming = "AppData/Roaming/MadeUp/Saves";
        assert_eq!(pc.of(&[old(roaming)], false), [new(roaming)], "under the user there");
        assert_eq!(pc.of(&[old("Documents/MadeUp/slot.sav")], false), [new("Documents/MadeUp/slot.sav")]);
        assert_eq!(pc.of(&[old("Saved Things")], false), [new("Saved Things")]);
        let games = "drive_c/Games/MadeUp/saves";
        assert_eq!(pc.of(&[pc.old.join(games)], false), [pc.new.join(games)]);
        // In the game's prefix already, or in none.
        assert!(pc.of(&[new(roaming), pc.env.home.join("saves")], false).is_empty());
        // Both added by the player.
        assert!(pc.of(&[old(roaming), new(roaming)], false).is_empty());
    }

    #[test]
    fn a_folder_of_every_games_files_is_not_taken_in_a_shared_prefix() {
        let pc = pc("player", "player");
        for p in ["AppData/Roaming", "Documents", "Documents/My Games", ""] {
            let own = [pc.old.join("drive_c/users/player").join(p)];
            assert!(pc.of(&own, false).is_empty(), "{p}");
            assert_eq!(pc.of(&own, true).len(), usize::from(!p.is_empty()), "{p}: all the game's own");
        }
        assert!(pc.of(&[pc.old.join("drive_c")], true).is_empty());
        assert!(pc.of(&[pc.old.join("drive_c/Games")], false).is_empty());
    }

    /// The game had a prefix to itself; in the one it shares now, the same folder is every game's.
    #[test]
    fn a_publishers_or_a_stores_folder_is_not_taken_in_a_shared_prefix() {
        let pc = pc("player", "player");
        let roaming = |p: &Path| p.join("drive_c/users/player/AppData/Roaming/Some Store");
        let own = [roaming(&pc.old)];
        fs::create_dir_all(own[0].join("9123450")).unwrap();
        let now = roaming(&pc.new);
        fs::create_dir_all(now.join("9123450")).unwrap();
        assert_eq!(pc.of(&own, false), std::slice::from_ref(&now), "the game's own folder");
        // Accounts' numbers are longer than games'.
        for account in ["76500000000000001", "76500000000000002"] {
            fs::create_dir_all(now.join(account)).unwrap();
        }
        assert_eq!(pc.of(&own, false).len(), 1);
        for other in ["77123", "88123"] {
            fs::create_dir_all(now.join(other)).unwrap();
        }
        assert!(pc.of(&own, false).is_empty());
        assert_eq!(pc.of(&own, true).len(), 1, "no other game uses the prefix");
    }

    #[test]
    fn a_folder_behind_a_link_is_not_taken() {
        let pc = pc("player", "player");
        let roaming = |p: &Path| p.join("drive_c/users/player/AppData/Roaming");
        fs::create_dir_all(pc.env.home.join("elsewhere/Saves")).unwrap();
        std::os::unix::fs::symlink(pc.env.home.join("elsewhere"), roaming(&pc.new).join("MadeUp")).unwrap();
        assert!(pc.of(&[roaming(&pc.old).join("MadeUp/Saves")], false).is_empty());
        assert!(pc.of(&[roaming(&pc.old).join("MadeUp")], true).is_empty());
    }

    #[test]
    fn a_folder_both_prefixes_share_by_a_link_is_one() {
        let pc = pc("player", "player");
        let docs = pc.env.home.join("Documents");
        fs::create_dir_all(docs.join("MadeUp")).unwrap();
        for p in [&pc.old, &pc.new] {
            let d = p.join("drive_c/users/player/Documents");
            fs::remove_dir(&d).unwrap();
            std::os::unix::fs::symlink(&docs, &d).unwrap();
        }
        assert!(pc.of(&[pc.old.join("drive_c/users/player/Documents/MadeUp")], false).is_empty());
    }
}
