//! What Lutris knows of a game that save backups need, read the way Lutris keeps it:
//! `pga.db` (`games` table: `directory`, `configpath`, `slug`), opened read-only, and the game's
//! file `games/<configpath>.yml` (`game: prefix:`, `game: exe:`, `game: working_dir:`). Lodestar
//! starts a Lutris game through Lutris (`lutris:rungameid/<id>`), so its Wine prefix and its
//! folders are only in these files. Nothing else of Lutris's is read (no runner or system
//! settings, which may hold the player's own values), and nothing is written.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One Lutris install: its database and the folders its game files are in (newer Lutris keeps
/// them in its data folder, older in its config folder).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Install {
    pub db: PathBuf,
    pub games: Vec<PathBuf>,
    /// The Flatpak's (`net.lutris.Lutris`).
    pub flatpak: bool,
}

/// The native and the Flatpak Lutris of `home`.
pub fn installs(home: &Path, xdg_data: &Path, xdg_config: &Path) -> Vec<Install> {
    let fp = home.join(".var/app").join(crate::scan::lutris::FLATPAK_ID);
    vec![
        Install {
            db: xdg_data.join("lutris/pga.db"),
            games: vec![xdg_data.join("lutris/games"), xdg_config.join("lutris/games")],
            flatpak: false,
        },
        Install {
            db: fp.join("data/lutris/pga.db"),
            games: vec![fp.join("data/lutris/games"), fp.join("config/lutris/games")],
            flatpak: true,
        },
    ]
}

/// A Lutris game's prefix and folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    /// Its Wine prefix: `game: prefix:`, else (Lutris's own rule for a Wine game) the prefix its
    /// .exe is in, else Wine's own (`~/.wine`).
    pub prefix: Option<PathBuf>,
    /// The folders the game is in: Lutris's game folder (`directory`), its working folder, the
    /// folder of its .exe, and the one above that when it is a program folder (`System`, `bin` …);
    /// for a Windows game also those between Lutris's folder and the .exe's.
    /// Of the first two, not one that only holds the prefix the game is in ([`Game::around`]).
    pub folders: Vec<PathBuf>,
    /// The program is on its prefix's drive, so a folder that is the prefix or holds it isn't the game's
    /// own: an installer makes the prefix the game's `directory`, and the game is further in.
    pub around: bool,
    /// How many of Lutris's games run in the same prefix (this one included; at least 2 for
    /// `~/.wine`, which anything run with Wine may use).
    pub prefix_games: usize,
    /// The store Lutris installed it from and its id there (`service`, `service_id`: "gog",
    /// "1207664663"), lowercase.
    pub service: Option<(String, String)>,
    /// What starts it, and Lutris's name for what runs it ("wine", "linux").
    pub exe: Option<PathBuf>,
    pub runner: String,
    /// It is started with arguments.
    pub args: bool,
}

/// Program folders a game's .exe is often in, below the game's own folder.
pub(crate) const BIN_DIRS: &[&str] = &["bin", "bin32", "bin64", "binaries", "system", "x64", "x86", "win32", "win64"];

/// Lutris's game `id` (`source_id`), read from the Lutris that runs it (the Flatpak's, or the
/// native one's): each numbers its games itself, so the same id is another game in the other.
pub fn game(installs: &[Install], home: &Path, id: &str, flatpak: bool) -> Option<Game> {
    let id: i64 = id.parse().ok()?;
    installs.iter().filter(|i| i.flatpak == flatpak).find_map(|inst| game_in(inst, home, id))
}

fn game_in(inst: &Install, home: &Path, id: i64) -> Option<Game> {
    if !inst.db.is_file() {
        return None;
    }
    let conn = crate::scan::desktop::common::open_sqlite_ro(&inst.db).ok()?;
    let cols = crate::scan::desktop::common::table_columns(&conn, "games");
    let col = |c: &str| if cols.contains(c) { c.to_string() } else { "NULL".to_string() };
    let sql = format!(
        "SELECT {}, {}, {}, {}, {}, {} FROM games WHERE id = ?1",
        col("configpath"),
        col("slug"),
        col("directory"),
        col("service"),
        col("service_id"),
        col("runner")
    );
    // Lenient: Lutris has kept numbers in text columns.
    let text = |r: &rusqlite::Row, i: usize| match r.get_ref(i) {
        Ok(rusqlite::types::ValueRef::Text(t)) => String::from_utf8_lossy(t).trim().to_string(),
        Ok(rusqlite::types::ValueRef::Integer(n)) => n.to_string(),
        _ => String::new(),
    };
    let (configpath, slug, directory, service, service_id, runner) = conn
        .query_row(&sql, [id], |r| Ok((text(r, 0), text(r, 1), text(r, 2), text(r, 3), text(r, 4), text(r, 5))))
        .ok()?;
    let service = (!service.is_empty() && !service_id.is_empty()).then(|| (service.to_lowercase(), service_id));
    let directory = expand(&directory, home);
    let yml = game_file(inst, configpath.trim(), slug.trim());
    let y =
        yml.as_ref().and_then(|p| crate::scan::util::read_text(p).ok()).map(|t| game_section(&t)).unwrap_or_default();
    let get = |k: &str| y.get(k).map(String::as_str).unwrap_or("");
    let prefix = prefix_in(&y, directory.as_deref(), home, is_wine(&runner));
    let exe = relative(get("exe"), directory.as_deref(), home);
    let working = relative(get("working_dir"), directory.as_deref(), home);
    let mut folders: Vec<PathBuf> = vec![];
    let mut add = |p: Option<PathBuf>| {
        if let Some(p) = p.filter(|p| p.is_absolute() && !too_broad(p, home) && p.is_dir())
            && !folders.contains(&p)
        {
            folders.push(p);
        }
    };
    let on_drive = |p: &Path| exe.as_ref().is_some_and(|e| holds(&wine_root(p).join("drive_c"), e));
    let around = prefix.as_deref().is_some_and(on_drive);
    let its = |d: &PathBuf| !around || !prefix.as_deref().is_some_and(|p| holds(d, p));
    add(directory.clone().filter(its));
    add(working.filter(its));
    let exe_dir = exe.as_ref().and_then(|e| e.parent()).map(Path::to_path_buf);
    add(exe_dir.clone());
    // `Game/System/Game.exe`, `Game/bin/x64/game.exe`: the game's own folder is above.
    let mut up = exe_dir.clone();
    while let Some(d) =
        up.filter(|d| d.file_name().is_some_and(|n| BIN_DIRS.contains(&n.to_string_lossy().to_lowercase().as_str())))
    {
        up = d.parent().map(Path::to_path_buf).filter(|p| !too_broad(p, home));
        add(up.clone());
    }
    // `Games/Valley` for Lutris, and the program in `Games/Valley/Valley/Client`.
    if let (Some(d), Some(e), false) = (&directory, &exe_dir, around || prefix.is_none()) {
        e.ancestors().skip(1).take_while(|a| *a != d.as_path() && a.starts_with(d)).for_each(|a| add(Some(a.into())));
    }
    let prefix_games = prefix.as_ref().map_or(0, |p| prefix_users(inst, &conn, home, p));
    let args = !get("args").trim().is_empty();
    Some(Game { prefix, folders, around, prefix_games, service, exe, runner: runner.to_lowercase(), args })
}

/// `d` is the prefix `p`, or a folder it is in.
pub fn holds(d: &Path, p: &Path) -> bool {
    p.starts_with(d) || canon(p).starts_with(canon(d))
}

/// A folder that holds more than one game: the system's (`/usr/bin`, `/opt` …), home or one
/// above it, a hidden one in home (`~/.local`), or home's own folders for programs or files
/// (`~/bin`, `~/Games`, `~/Downloads` …). A native game started from `/usr/bin` has no folder.
pub(crate) fn too_broad(p: &Path, home: &Path) -> bool {
    const SYSTEM: &[&str] =
        &["/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/var", "/proc", "/sys", "/dev", "/boot"];
    const HOME_DIRS: &[&str] = &["bin", "games", "desktop", "downloads", "documents", "applications", "appimages"];
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    home.starts_with(p)
        || p.components().count() <= 2
        || SYSTEM.iter().any(|s| p.starts_with(s))
        || (p.starts_with("/run") && !p.starts_with("/run/media"))
        || p.starts_with(home.join(".local/bin"))
        || (p.parent() == Some(home) && (name(p).starts_with('.') || HOME_DIRS.contains(&name(p).as_str())))
}

/// Lutris runs the game with Wine (its `runner`; not known: taken as Wine).
fn is_wine(runner: &str) -> bool {
    runner.is_empty() || runner.eq_ignore_ascii_case("wine")
}

/// `~/x`, `$HOME/x`, an absolute path, or one relative to Lutris's game folder.
fn relative(s: &str, directory: Option<&Path>, home: &Path) -> Option<PathBuf> {
    expand(s, home).or_else(|| (!s.trim().is_empty()).then(|| directory.map(|d| d.join(s.trim()))).flatten())
}

/// The prefix Lutris runs a game in: its game file's `prefix`, else for a Wine game the prefix
/// its .exe is in (a folder above it with `drive_c`, or its `prefix` / `pfx`), else Wine's own
/// (`~/.wine`) when the game's file names a Wine build. With Proton (umu), or with no version
/// named (Lutris's default is Proton through umu), umu picks a prefix by itself: not known here.
fn prefix_in(y: &HashMap<String, String>, directory: Option<&Path>, home: &Path, wine: bool) -> Option<PathBuf> {
    if let Some(p) = y.get("prefix").and_then(|s| expand(s, home)) {
        return Some(p);
    }
    if !wine {
        return None;
    }
    let exe = y.get("exe").and_then(|s| relative(s, directory, home));
    let found = exe
        .iter()
        .flat_map(|e| e.ancestors().skip(1))
        .take_while(|d| *d != home && d.parent().is_some())
        .flat_map(|d| [d.to_path_buf(), d.join("prefix"), d.join("pfx")])
        .find(|d| d.join("drive_c").is_dir());
    let version = y.get("wine.version").map(|v| v.to_lowercase()).unwrap_or_default();
    let plain_wine = !version.is_empty() && !version.contains("proton") && !version.contains("umu");
    found.or_else(|| plain_wine.then(|| home.join(".wine")))
}

/// The folder Wine's files are in: `p`, or its `pfx` (umu and Proton keep them there).
fn wine_root(p: &Path) -> PathBuf {
    if !p.join("drive_c").is_dir() && p.join("pfx/drive_c").is_dir() { p.join("pfx") } else { p.to_path_buf() }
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

/// How many of the install's games run in `prefix` (each game file's prefix found as Lutris
/// does, [`prefix_in`]; a file the database doesn't name is counted as a Wine game's).
fn prefix_users(inst: &Install, conn: &rusqlite::Connection, home: &Path, prefix: &Path) -> usize {
    let same = |p: &Path| p == prefix || canon(&wine_root(p)) == canon(&wine_root(prefix));
    let cols = crate::scan::desktop::common::table_columns(conn, "games");
    let col = |c: &str| if cols.contains(c) { c.to_string() } else { "NULL".to_string() };
    let sql = format!("SELECT {}, {}, {} FROM games", col("configpath"), col("directory"), col("runner"));
    let text = |r: &rusqlite::Row, i: usize| match r.get_ref(i) {
        Ok(rusqlite::types::ValueRef::Text(t)) => String::from_utf8_lossy(t).trim().to_string(),
        _ => String::new(),
    };
    let mut rows: HashMap<String, (String, String)> = HashMap::new();
    if let Ok(mut st) = conn.prepare(&sql)
        && let Ok(it) = st.query_map([], |r| Ok((text(r, 0), text(r, 1), text(r, 2))))
    {
        for (cp, dir, runner) in it.flatten().take(20_000) {
            rows.insert(cp, (dir, runner));
        }
    }
    let mut n = 0;
    for d in &inst.games {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().take(5000) {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "yml") {
                continue;
            }
            let Ok(t) = crate::scan::util::read_text(&p) else { continue };
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let (dir, runner) = rows.get(&stem).cloned().unwrap_or_default();
            if prefix_in(&game_section(&t), expand(&dir, home).as_deref(), home, is_wine(&runner))
                .is_some_and(|p| same(&p))
            {
                n += 1;
            }
        }
    }
    if default_prefix(home, prefix) { n.max(2) } else { n }
}

/// Wine's own prefix (`~/.wine`), or umu's for games it doesn't know (`~/Games/umu/umu-default`):
/// anything run with Wine (or umu) may use it, so it is never one game's.
pub fn default_prefix(home: &Path, prefix: &Path) -> bool {
    [home.join(".wine"), home.join("Games/umu/umu-default")]
        .iter()
        .any(|d| prefix == d || prefix == d.join("pfx") || canon(&wine_root(prefix)) == canon(&wine_root(d)))
}

/// The values directly under `game:` in a Lutris game file, as Lutris writes it (PyYAML's
/// `safe_dump`, block style): a long value goes on over the lines below, indented deeper; one with
/// characters outside ASCII is double-quoted with escapes (`"Pok\xE9mon"`). Keys of deeper
/// entries (a launch option's `exe`, `working_dir` under `launch_configs:`) are not the game's.
/// Also the game's own Wine version (`wine: version:`, as `wine.version`).
fn game_section(text: &str) -> HashMap<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    let indent_of = |l: &str| l.len() - l.trim_start().len();
    let mut out = HashMap::new();
    let mut section: Option<&str> = None;
    let mut child: Option<usize> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        i += 1;
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let indent = indent_of(line);
        if indent == 0 {
            section = match body {
                "game:" => Some(""),
                "wine:" => Some("wine."),
                _ => None,
            };
            child = None;
            continue;
        }
        let Some(section) = section else { continue };
        if indent != *child.get_or_insert(indent) || body.starts_with('-') {
            continue;
        }
        let (key, first) = match body.split_once(": ") {
            Some((k, v)) => (k, v.trim()),
            None => match body.strip_suffix(':') {
                Some(k) => (k, ""),
                None => continue,
            },
        };
        if first.is_empty() {
            continue;
        }
        // The value's further lines: indented deeper than the key.
        let mut parts = vec![first];
        while let Some(next) = lines.get(i).map(|l| l.trim_end())
            && !next.trim().is_empty()
            && indent_of(next) > indent
        {
            parts.push(next.trim());
            i += 1;
        }
        out.insert(format!("{section}{key}"), scalar(&parts));
    }
    out
}

/// A YAML scalar's text from its lines (folded: a line break is a space; in double quotes a
/// line ending in `\` goes on with no space).
fn scalar(parts: &[&str]) -> String {
    let first = parts[0];
    if first.starts_with('"') {
        let mut joined = String::new();
        for p in parts {
            // An odd number of `\` at the end: the last escapes the line break (an even number
            // are escaped `\\`).
            if joined.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1 {
                joined.pop();
            } else if !joined.is_empty() {
                joined.push(' ');
            }
            joined.push_str(p);
        }
        let inner = joined.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(&joined[1..]);
        unescape(inner)
    } else if first.starts_with('\'') {
        let joined = parts.join(" ");
        let inner = joined.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(&joined[1..]);
        inner.replace("''", "'")
    } else {
        let joined = parts.join(" ");
        // A comment after a plain value (PyYAML quotes a value with ` #` in it).
        joined.split_once(" #").map_or(joined.as_str(), |(v, _)| v).trim_end().to_string()
    }
}

/// A double-quoted YAML scalar's escapes.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let hex = |chars: &mut std::str::Chars, n: usize| {
            let h: String = chars.by_ref().take(n).collect();
            u32::from_str_radix(&h, 16).ok().and_then(char::from_u32)
        };
        let decoded = match chars.next() {
            Some('0') => Some('\0'),
            Some('a') => Some('\u{7}'),
            Some('b') => Some('\u{8}'),
            Some('t' | '\t') => Some('\t'),
            Some('n') => Some('\n'),
            Some('v') => Some('\u{b}'),
            Some('f') => Some('\u{c}'),
            Some('r') => Some('\r'),
            Some('e') => Some('\u{1b}'),
            Some('N') => Some('\u{85}'),
            Some('_') => Some('\u{a0}'),
            Some('L') => Some('\u{2028}'),
            Some('P') => Some('\u{2029}'),
            Some('x') => hex(&mut chars, 2),
            Some('u') => hex(&mut chars, 4),
            Some('U') => hex(&mut chars, 8),
            Some(c @ (' ' | '"' | '/' | '\\')) => Some(c),
            _ => None,
        };
        out.extend(decoded);
    }
    out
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

    /// The native Lutris and the Flatpak's number their games each by itself: a game is read
    /// from the one that runs it, never from the other's game with the same id.
    #[test]
    fn a_game_is_read_from_the_lutris_that_runs_it() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let data = home.join(".local/share");
        let inst = installs(&home, &data, &home.join(".config"));
        let fp = home.join(".var/app/net.lutris.Lutris/data/lutris");
        let native_dir = home.join("Games/native-one");
        let flatpak_dir = home.join("Games/flatpak-one");
        touch(&native_dir.join("one.exe"));
        touch(&flatpak_dir.join("one.exe"));
        db(&data.join("lutris/pga.db"), &[(1, "one", native_dir.to_str().unwrap(), "")]);
        db(&fp.join("pga.db"), &[(1, "one", flatpak_dir.to_str().unwrap(), "")]);
        assert!(game(&inst, &home, "1", false).unwrap().folders.contains(&native_dir));
        assert!(game(&inst, &home, "1", true).unwrap().folders.contains(&flatpak_dir));
        assert!(!game(&inst, &home, "1", true).unwrap().folders.contains(&native_dir));
        std::fs::remove_file(fp.join("pga.db")).unwrap();
        assert_eq!(game(&inst, &home, "1", true), None, "never the native one's game instead"); // The library's game says which Lutris runs it.
        use crate::model::{LaunchSpec, ScannedGame, Source};
        let of = |program: &str, args: &[&str]| {
            let mut db = crate::db::Db::open_memory().unwrap();
            db.merge_scan(&[ScannedGame::new(Source::Lutris, "1", "One")], &[Source::Lutris]).unwrap();
            let mut g = db.load_all().unwrap().remove(0);
            g.launch = Some(LaunchSpec::Command {
                program: program.into(),
                args: args.iter().map(|a| a.to_string()).collect(),
                cwd: None,
                env: vec![],
            });
            crate::saves::find::GameInfo::of(&g, &Default::default()).lutris_flatpak
        };
        assert!(of("flatpak", &["run", "net.lutris.Lutris", "lutris:rungameid/1"]));
        assert!(!of("lutris", &["lutris:rungameid/1"]));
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
        let g = game(&inst, &home, "1", false).unwrap();
        assert_eq!(g.prefix.as_deref(), Some(shared.as_path()));
        assert_eq!(g.folders, [deus.join("System"), deus.clone()]);
        assert_eq!(g.prefix_games, 2);
        let g = game(&inst, &home, "2", false).unwrap();
        assert_eq!(g.prefix.as_deref(), Some(own.as_path()));
        // (Its `directory` is the prefix: not the game's own folder.)
        assert_eq!(g.folders, [own.join("drive_c/GOG Games/Stardew")]);
        assert_eq!(g.prefix_games, 1);
        let g = game(&inst, &home, "3", false).unwrap();
        assert_eq!((g.folders, g.prefix_games), (vec![diablo.clone()], 2));
        assert_eq!(game(&inst, &home, "4", false), None);
        assert_eq!(game(&inst, &home, "x", false), None);
    }

    /// A native game started from a folder of the system's or of home's own has no game folder.
    #[test]
    fn system_and_home_folders_are_no_games_folder() {
        let home = Path::new("/home/u");
        for p in ["/", "/usr", "/usr/bin", "/usr/local/bin", "/usr/games", "/opt", "/mnt", "/run/user/1000", "/home"] {
            assert!(too_broad(Path::new(p), home), "{p}");
        }
        for p in
            ["/home/u", "/home/u/.local", "/home/u/.local/bin/x", "/home/u/bin", "/home/u/Games", "/home/u/Downloads"]
        {
            assert!(too_broad(Path::new(p), home), "{p}");
        }
        for p in ["/opt/madeup", "/mnt/games", "/run/media/u/Drive/Game", "/home/u/Games/Madeup", "/home/u/Madeup"] {
            assert!(!too_broad(Path::new(p), home), "{p}");
        }
    }

    /// A game file with no prefix runs in the prefix its .exe is in, else in `~/.wine` (Lutris's
    /// own rule), and counts for that prefix: a prefix another game uses that way isn't one
    /// game's alone, nor is `~/.wine` ever.
    #[test]
    fn a_prefix_named_by_no_game_file_is_found_and_counted() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let data = home.join(".local/share");
        let inst = installs(&home, &data, &home.join(".config"));
        let shared = home.join("Games/wine-shared");
        touch(&shared.join("drive_c/Games/Two/two.exe"));
        touch(&home.join(".wine/drive_c/windows/win.ini"));
        db(
            &data.join("lutris/pga.db"),
            &[
                (1, "one", "", "one-1"),
                (2, "two", "", "two-2"),
                (3, "three", "/mnt/x", "three-3"),
                (4, "four", "", "four-4"),
                (5, "five", "/mnt/y", "five-5"),
                (6, "six", "", "six-6"),
                (7, "seven", "", "seven-7"),
            ],
        );
        let games = data.join("lutris/games");
        std::fs::create_dir_all(&games).unwrap();
        let write = |n: &str, s: String| std::fs::write(games.join(format!("{n}.yml")), s).unwrap();
        write(
            "one-1",
            format!("game:\n  exe: {}\n  prefix: {}\n", shared.join("drive_c/one.exe").display(), shared.display()),
        );
        write("two-2", format!("game:\n  exe: {}\n", shared.join("drive_c/Games/Two/two.exe").display()));
        write("three-3", "game:\n  exe: three.exe\n".into());
        write("four-4", "game:\n  prefix: ~/.wine\n".into());
        write("five-5", "game:\n  exe: five.exe\nwine:\n  version: wine-9.0-staging\n".into());
        // A prefix named without its `pfx` folder, and a game run in it named with it.
        let umu = home.join("Games/umu/pair");
        touch(&umu.join("pfx/drive_c/Games/Seven/seven.exe"));
        write("six-6", format!("game:\n  exe: x.exe\n  prefix: {}\n", umu.display()));
        write("seven-7", format!("game:\n  exe: {}\n", umu.join("pfx/drive_c/Games/Seven/seven.exe").display()));
        let g = |id: &str| game(&inst, &home, id, false).unwrap();
        assert_eq!((g("1").prefix, g("1").prefix_games), (Some(shared.clone()), 2));
        assert_eq!((g("2").prefix, g("2").prefix_games), (Some(shared.clone()), 2));
        // Lutris's default runs it with umu, which picks the prefix: not known.
        assert_eq!((g("3").prefix, g("3").prefix_games), (None, 0));
        assert_eq!((g("5").prefix, g("5").prefix_games), (Some(home.join(".wine")), 2));
        assert_eq!(g("4").prefix_games, 2);
        assert_eq!((g("6").prefix_games, g("7").prefix_games), (2, 2));
    }

    /// A game file as Lutris writes it: keys sorted, a long path folded over two lines, a path
    /// with an accent escaped in double quotes, a launch option's own folder (not the game's).
    #[test]
    fn game_files_are_read_as_lutris_writes_them() {
        let text = "game:\n  exe: /home/u/Games/wine-shared/drive_c/Program Files (x86)/Ubisoft/Assassins\n    Creed \
                    Brotherhood/AC Brotherhood.exe\n  launch_configs:\n  - exe: /g/tools/editor.exe\n    name: Editor\n    \
                    working_dir: /g/tools\n  prefix: \"/home/u/Games/Pok\\xE9mon \\u6771\\\n    \\ x\"\n  working_dir: '/g/it''s'\n\
                    system:\n  env:\n    prefix: /nope\nwine:\n  version: ge # a comment\n";
        let y = game_section(text);
        assert_eq!(
            y.get("exe").map(String::as_str),
            Some(
                "/home/u/Games/wine-shared/drive_c/Program Files (x86)/Ubisoft/Assassins Creed Brotherhood/AC Brotherhood.exe"
            )
        );
        assert_eq!(y.get("prefix").map(String::as_str), Some("/home/u/Games/Pok\u{e9}mon \u{6771} x"));
        assert_eq!(y.get("working_dir").map(String::as_str), Some("/g/it's"));
        assert_eq!((y.len(), y.get("wine.version").map(String::as_str)), (4, Some("ge")), "{y:?}");
        assert_eq!(scalar(&["ge # a comment"]), "ge");
        // PyYAML may wrap right after an escaped `\\` (then a `\` escaping the break).
        assert_eq!(scalar(&["\"/g/Pok\\xE9mon/Reborn\\\\\\", "Game.exe\""]), "/g/Pok\u{e9}mon/Reborn\\Game.exe");
        assert_eq!(scalar(&["\"/g/a\\\\", "b\""]), "/g/a\\ b");
    }
}
