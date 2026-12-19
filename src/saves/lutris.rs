//! What Lutris knows of a game that save backups need, read the way Lutris keeps it:
//! `pga.db` (`games` table: `directory`, `configpath`, `slug`), opened read-only, and the game's
//! file `games/<configpath>.yml` (`game: prefix:`, `game: exe:`, `game: working_dir:`). Lodestar
//! starts a Lutris game through Lutris (`lutris:rungameid/<id>`), so its Wine prefix and its
//! folders are only in these files. Nothing else of Lutris's is read (no runner or system
//! settings, which may hold the player's own values), and nothing is written.

use std::path::{Path, PathBuf};

/// One Lutris install: its database and the folders its game files are in (newer Lutris keeps
/// them in its data folder, older in its config folder).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Install {
    pub db: PathBuf,
    pub games: Vec<PathBuf>,
}

/// The native and the Flatpak Lutris of `home`.
pub fn installs(home: &Path, xdg_data: &Path, xdg_config: &Path) -> Vec<Install> {
    let fp = home.join(".var/app").join(crate::scan::lutris::FLATPAK_ID);
    vec![
        Install {
            db: xdg_data.join("lutris/pga.db"),
            games: vec![xdg_data.join("lutris/games"), xdg_config.join("lutris/games")],
        },
        Install {
            db: fp.join("data/lutris/pga.db"),
            games: vec![fp.join("data/lutris/games"), fp.join("config/lutris/games")],
        },
    ]
}

/// A Lutris game's prefix and folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    /// Its Wine prefix (`game: prefix:`).
    pub prefix: Option<PathBuf>,
    /// The folders the game is in: Lutris's game folder (`directory`), its working folder, the
    /// folder of its .exe, and the one above that when it is a program folder (`System`, `bin` …).
    pub folders: Vec<PathBuf>,
    /// How many of Lutris's games name the same prefix (this one included).
    pub prefix_games: usize,
    /// The store Lutris installed it from and its id there (`service`, `service_id`: "gog",
    /// "1207664663"), lowercase.
    pub service: Option<(String, String)>,
}

/// Program folders a game's .exe is often in, below the game's own folder.
const BIN_DIRS: &[&str] = &["bin", "bin32", "bin64", "binaries", "system", "x64", "x86", "win32", "win64"];

/// Lutris's game `id` (`source_id`), read from the first install that has it.
pub fn game(installs: &[Install], home: &Path, id: &str) -> Option<Game> {
    let id: i64 = id.parse().ok()?;
    installs.iter().find_map(|inst| game_in(inst, home, id))
}

fn game_in(inst: &Install, home: &Path, id: i64) -> Option<Game> {
    if !inst.db.is_file() {
        return None;
    }
    let conn = crate::scan::desktop::common::open_sqlite_ro(&inst.db).ok()?;
    let cols = crate::scan::desktop::common::table_columns(&conn, "games");
    let col = |c: &str| if cols.contains(c) { c.to_string() } else { "NULL".to_string() };
    let sql = format!(
        "SELECT {}, {}, {}, {}, {} FROM games WHERE id = ?1",
        col("configpath"),
        col("slug"),
        col("directory"),
        col("service"),
        col("service_id")
    );
    // Lenient: Lutris has kept numbers in text columns.
    let text = |r: &rusqlite::Row, i: usize| match r.get_ref(i) {
        Ok(rusqlite::types::ValueRef::Text(t)) => String::from_utf8_lossy(t).trim().to_string(),
        Ok(rusqlite::types::ValueRef::Integer(n)) => n.to_string(),
        _ => String::new(),
    };
    let (configpath, slug, directory, service, service_id) =
        conn.query_row(&sql, [id], |r| Ok((text(r, 0), text(r, 1), text(r, 2), text(r, 3), text(r, 4)))).ok()?;
    let service = (!service.is_empty() && !service_id.is_empty()).then(|| (service.to_lowercase(), service_id));
    let directory = expand(&directory, home);
    let yml = game_file(inst, configpath.trim(), slug.trim());
    let y = yml
        .as_ref()
        .and_then(|p| crate::scan::util::read_text(p).ok())
        .map(|t| crate::scan::winprefix::lutris_yaml(&t));
    let get = |k: &str| y.as_ref().and_then(|y| y.get(k)).map(String::as_str).unwrap_or("");
    let prefix = expand(get("game.prefix"), home);
    let relative =
        |s: &str| expand(s, home).or_else(|| (!s.is_empty()).then(|| directory.as_ref().map(|d| d.join(s))).flatten());
    let exe = relative(get("game.exe"));
    let working = relative(get("game.working_dir"));
    let mut folders: Vec<PathBuf> = vec![];
    let mut add = |p: Option<PathBuf>| {
        if let Some(p) = p.filter(|p| p.is_absolute() && p.parent().is_some() && *p != home && p.is_dir())
            && !folders.contains(&p)
        {
            folders.push(p);
        }
    };
    add(directory.clone());
    add(working);
    let exe_dir = exe.as_ref().and_then(|e| e.parent()).map(Path::to_path_buf);
    add(exe_dir.clone());
    // `Game/System/Game.exe`, `Game/bin/x64/game.exe`: the game's own folder is above.
    let mut up = exe_dir;
    while let Some(d) =
        up.filter(|d| d.file_name().is_some_and(|n| BIN_DIRS.contains(&n.to_string_lossy().to_lowercase().as_str())))
    {
        up = d.parent().map(Path::to_path_buf);
        add(up.clone());
    }
    let prefix_games = prefix.as_ref().map_or(0, |p| prefix_users(inst, home, p));
    Some(Game { prefix, folders, prefix_games, service })
}

/// The game's file: `<configpath>.yml`, else the newest `<slug>-<digits>.yml`.
fn game_file(inst: &Install, configpath: &str, slug: &str) -> Option<PathBuf> {
    let plain = |s: &str| !s.is_empty() && !s.contains('/') && s != "." && s != "..";
    if plain(configpath) {
        return inst.games.iter().map(|d| d.join(format!("{configpath}.yml"))).find(|p| p.is_file());
    }
    if !plain(slug) {
        return None;
    }
    let mut best: Option<PathBuf> = None;
    for d in &inst.games {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().take(5000) {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(ts) =
                name.strip_suffix(".yml").and_then(|s| s.strip_prefix(slug)).and_then(|s| s.strip_prefix('-'))
            else {
                continue;
            };
            if !ts.is_empty() && ts.bytes().all(|b| b.is_ascii_digit()) && best.as_ref().is_none_or(|b| e.path() > *b) {
                best = Some(e.path());
            }
        }
    }
    best
}

/// How many of the install's game files name `prefix`.
fn prefix_users(inst: &Install, home: &Path, prefix: &Path) -> usize {
    let same = |p: &Path| p == prefix || canon(p) == canon(prefix);
    let mut n = 0;
    for d in &inst.games {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().take(5000) {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "yml") {
                continue;
            }
            let Ok(t) = crate::scan::util::read_text(&p) else { continue };
            let y = crate::scan::winprefix::lutris_yaml(&t);
            if y.get("game.prefix").and_then(|s| expand(s, home)).is_some_and(|p| same(&p)) {
                n += 1;
            }
        }
    }
    n
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.components().collect())
}

/// `~/x`, `$HOME/x` or an absolute path.
fn expand(s: &str, home: &Path) -> Option<PathBuf> {
    let s = s.trim().trim_matches(|c| c == '\'' || c == '"');
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("$HOME/")) {
        return Some(home.join(rest));
    }
    let p = PathBuf::from(s);
    p.is_absolute().then(|| p.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    fn db(path: &Path, rows: &[(i64, &str, &str, &str)]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, directory TEXT, configpath TEXT)",
        )
        .unwrap();
        for (id, slug, dir, cp) in rows {
            c.execute(
                "INSERT INTO games (id, name, slug, directory, configpath) VALUES (?1, ?1, ?2, ?3, ?4)",
                rusqlite::params![id, slug, dir, cp],
            )
            .unwrap();
        }
    }

    /// The prefix and folders come from the game's file, its .exe relative to Lutris's game
    /// folder or absolute; a prefix other games' files name too is counted.
    #[test]
    fn a_games_prefix_and_folders_come_from_its_game_file() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let data = home.join(".local/share");
        let config = home.join(".config");
        let inst = installs(&home, &data, &config);
        let shared = home.join("Games/shared");
        let deus = home.join("Games/repacks/Deus Ex");
        touch(&deus.join("System/DeusEx.exe"));
        let own = home.join("Games/stardew");
        touch(&own.join("drive_c/GOG Games/Stardew/Stardew Valley.exe"));
        let diablo = t.path().join("mnt/Diablo");
        touch(&diablo.join("Diablo.exe"));
        db(
            &data.join("lutris/pga.db"),
            &[
                (1, "deus-ex", "", "deus-ex-1700000001"),
                (2, "stardew", "~/Games/stardew", "stardew-1700000002"),
                (3, "diablo", diablo.to_str().unwrap(), ""),
            ],
        );
        let games = data.join("lutris/games");
        std::fs::create_dir_all(&games).unwrap();
        std::fs::write(
            games.join("deus-ex-1700000001.yml"),
            format!(
                "game:\n  exe: {}\n  prefix: {}\nwine:\n  version: ge\n",
                deus.join("System/DeusEx.exe").display(),
                shared.display()
            ),
        )
        .unwrap();
        std::fs::write(
            games.join("stardew-1700000002.yml"),
            "game:\n  exe: drive_c/GOG Games/Stardew/Stardew Valley.exe\n  prefix: ~/Games/stardew/\n",
        )
        .unwrap();
        // The older place for game files; found by its slug (no configpath).
        std::fs::create_dir_all(config.join("lutris/games")).unwrap();
        std::fs::write(
            config.join("lutris/games/diablo-1600000000.yml"),
            format!("game:\n  exe: Diablo.exe\n  prefix: '{}'\n", shared.display()),
        )
        .unwrap();
        let g = game(&inst, &home, "1").unwrap();
        assert_eq!(g.prefix.as_deref(), Some(shared.as_path()));
        assert_eq!(g.folders, [deus.join("System"), deus.clone()]);
        assert_eq!(g.prefix_games, 2);
        let g = game(&inst, &home, "2").unwrap();
        assert_eq!(g.prefix.as_deref(), Some(own.as_path()));
        assert_eq!(g.folders, [own.clone(), own.join("drive_c/GOG Games/Stardew")]);
        assert_eq!(g.prefix_games, 1);
        let g = game(&inst, &home, "3").unwrap();
        assert_eq!((g.folders, g.prefix_games), (vec![diablo.clone()], 2));
        assert_eq!(game(&inst, &home, "4"), None);
        assert_eq!(game(&inst, &home, "x"), None);
    }
}
