//! `lodestar --save-backups-report`: for every game "Back up all games now" looks at, where its
//! saves are, or why none were found, in plain text a tester can send.
//!
//! Read-only: it reads the library (never migrating it), the cached save-location list, folder
//! listings and file sizes. It never opens a save file (but an emulated game's, only to tell it from
//! a BIOS file), downloads anything, writes, or backs up.

use super::emu::Unplaced;
use super::find::{self, GameInfo, Located};
use super::manifest::{self, Manifest};
use crate::config::{Config, Paths};
use crate::model::Game;
use std::fmt::Write;
use std::path::Path;

/// Why a game has saves to back up, or hasn't.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// Saves were found.
    Found,
    /// Saves were found, and it is left out of backups of many games and after playing: its
    /// store keeps its saves in its cloud (backed up one by one, by hand, or with the setting on).
    Cloud,
    /// The save-location list doesn't know the game (and the player added no folder).
    NoEntry,
    /// The list doesn't know the game, and its Wine prefix isn't its alone (other games use it):
    /// nothing is guessed there.
    SharedPrefix,
    /// The list knows it, its saves are inside a Wine / Proton prefix, and Lodestar found none.
    NoPrefix,
    /// A Minecraft instance: Lodestar knows where its worlds are, and it has none yet.
    NoWorlds,
    /// The list knows it, and nothing is at any of its save paths here.
    NothingThere,
    /// An online game: automatic backups leave it out.
    Online,
    /// Only its settings or logs are at its save paths. They are backed up all the same.
    Settings,
    /// Only files the game came with are at its save paths (empty placeholders, its default
    /// settings): no saves yet.
    Shipped,
    /// It keeps its progress in the Windows registry, not in files: that can't be backed up yet.
    Registry,
    /// An emulated game: Lodestar knows where its emulator saves, and nothing is there yet.
    NotSaved,
    /// An emulated game: Lodestar can't tell where its emulator saves.
    Unplaced(Unplaced),
}

impl Why {
    pub fn of(l: &Located, g: &GameInfo, backed: &[crate::saves::CloudSource]) -> Why {
        if g.online {
            return Why::Online;
        }
        let none = l.found.file_count() == 0 || l.shipped;
        if let Some(s) = l.emu.as_ref().filter(|_| l.found.file_count() == 0) {
            s.unplaced.clone().map_or(Why::NotSaved, Why::Unplaced)
        } else if none && l.registry == Some(find::InRegistry::All) && g.own.is_empty() {
            Why::Registry
        } else if l.found.file_count() > 0 && l.shipped {
            Why::Shipped
        } else if l.found.file_count() > 0 {
            if find::left_out(l, g, backed).is_some() {
                Why::Cloud
            } else if l.only_settings {
                Why::Settings
            } else {
                Why::Found
            }
        } else if !g.launcher_saves.is_empty() {
            Why::NoWorlds
        } else if !l.known && l.prefix.is_some() && !l.prefix_own {
            Why::SharedPrefix
        } else if !l.known {
            Why::NoEntry
        } else if l.in_prefix && l.prefix.is_none() {
            Why::NoPrefix
        } else {
            Why::NothingThere
        }
    }

    /// The reason in plain words (a heading of the report, a line of the log).
    pub fn words(&self) -> &'static str {
        match self {
            Why::Found => "saves found",
            Why::Cloud => "saves found, left out: its store keeps them in the cloud",
            Why::Online => "online games, left out: their progress is kept on their servers",
            Why::Settings => "only settings or logs found, not its saves (backed up all the same)",
            Why::NoEntry => "not in the save-location list",
            Why::SharedPrefix => {
                "not in the save-location list, in a Wine prefix that may hold other games, so nothing is guessed \
                 (add its save folder)"
            }
            Why::NoPrefix => "in the list, but its Wine / Proton prefix wasn't found",
            Why::NoWorlds => "Minecraft instances without worlds yet",
            Why::NothingThere => "in the list, but nothing is at its save paths",
            Why::Shipped => "no saves yet: only files the game came with (empty placeholders, default settings)",
            Why::Registry => "its progress is in the Windows registry, not in files: that can't be backed up yet",
            Why::NotSaved => "emulated, and no saves in its emulator's folder yet",
            Why::Unplaced(_) => "emulated, and Lodestar can't tell where its emulator saves",
        }
    }
}

/// One game's line in the report.
pub struct Row {
    pub name: String,
    pub store: String,
    pub installed: bool,
    pub why: Why,
    pub located: Located,
}

/// Every game "Back up all" looks at, located (read-only).
pub fn rows(games: &[Game], config: &Config, env: &find::Env, m: Option<&Manifest>) -> Vec<Row> {
    let roms = std::sync::Arc::new(super::emu::guard::Roms::of(games));
    let others = std::sync::Arc::new(find::others::Others::of(games, &config.save_backups));
    let c = &config.save_backups;
    let copy = |g: &Game| {
        let own = c.games.get(&c.key(g)).and_then(crate::saves::GameRules::when);
        let on = own.unwrap_or_else(|| c.when()) != super::rules::When::ByHand;
        find::copies::Copy { info: GameInfo::of(g, c), on }
    };
    let by_id: std::collections::HashMap<_, &Game> = games.iter().map(|g| (g.id, g)).collect();
    games
        .iter()
        .filter(|g| crate::saves_app::can_back_up(g))
        .map(|g| {
            let mut info = GameInfo { others: Some(others.clone()), ..GameInfo::of(g, &config.save_backups) };
            info.copies = others.copies(g.id).iter().filter_map(|id| by_id.get(id)).map(|g| copy(g)).collect();
            if let Some(e) = &mut info.emu {
                e.roms = Some(roms.clone());
            }
            let located = find::locate(&info, env, m);
            Row {
                name: g.display_name().to_string(),
                store: format!("{} {}", g.source.key(), g.source_id),
                installed: g.installed,
                why: Why::of(&located, &info, &config.save_backups.cloud_backed()),
                located,
            }
        })
        .collect()
}

fn size(root: &Path, files: &std::collections::BTreeSet<std::path::PathBuf>) -> u64 {
    files.iter().filter_map(|f| std::fs::symlink_metadata(root.join(f)).ok()).map(|m| m.len()).sum()
}

/// The report's text.
pub fn text(rows: &[Row], list: Option<&manifest::Meta>, enabled: bool, home: &Path) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Lodestar {} — save backups report (read-only)", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "Save backups: {}", if enabled { "on" } else { "off" });
    match list {
        Some(m) => {
            let _ = writeln!(
                out,
                "Save-location list: {} games with save paths, updated {}",
                m.games,
                super::store::day_label(m.updated)
            );
        }
        None => {
            let _ = writeln!(
                out,
                "Save-location list: not downloaded yet (it is fetched once save backups are on), so only your own \
                 save folders are used."
            );
        }
    }
    // (Each game's own line says why its place isn't known.)
    let unplaced = Why::Unplaced(Unplaced::NoEmulator);
    let is = |r: &Row, w: &Why| std::mem::discriminant(&r.why) == std::mem::discriminant(w);
    let count = |w: &Why| rows.iter().filter(|r| is(r, w)).count();
    let _ = writeln!(out, "Games looked at: {}", rows.len());
    let emulated = [Why::NotSaved, unplaced];
    let listed = [
        Why::Found,
        Why::Cloud,
        Why::Online,
        Why::Settings,
        Why::NoEntry,
        Why::SharedPrefix,
        Why::NoPrefix,
        Why::NothingThere,
        Why::Shipped,
        Why::Registry,
    ];
    // (The lines for emulated games only when there are some.)
    for w in listed.into_iter().chain(emulated.iter().filter(|w| count(w) > 0).cloned()) {
        let _ = writeln!(out, "  {:>4}  {}", count(&w), w.words());
        if w == Why::Cloud && count(&w) > 0 {
            let _ = writeln!(
                out,
                "        (backed up when you back the game up by hand, or with Settings → Save backups → Advanced → \
                 \"{}\")",
                crate::saves::CLOUD_HEADING
            );
        }
    }
    let groups = [
        Why::Found,
        Why::Cloud,
        Why::Online,
        Why::Settings,
        Why::Shipped,
        Why::NothingThere,
        Why::NoPrefix,
        Why::SharedPrefix,
        Why::NoEntry,
        Why::Registry,
    ];
    for w in groups.into_iter().chain(emulated) {
        let mut group: Vec<&Row> = rows.iter().filter(|r| is(r, &w)).collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by_key(|r| (!r.installed, r.name.to_lowercase()));
        let _ = writeln!(out, "\n== {} ({}) ==", w.words(), group.len());
        for r in group {
            let l = &r.located;
            let mut head = format!("{} [{}]", r.name, r.store);
            if !r.installed {
                head.push_str(" (not installed)");
            }
            if let Some((name, how)) = &l.entry {
                let _ = write!(head, " — list: \"{name}\" by {}", how.label());
            }
            if let Some(c) = l.cloud {
                let _ = write!(head, " — cloud: {}", super::cloud_name(c));
            }
            if let Some(c) = l.cloud_partly {
                let _ = write!(head, " — {} keeps only some of the saves found here", super::cloud_name(c));
            } else if let Some(c) = l.cloud_unsynced {
                let _ = write!(head, " — {} doesn't keep the saves found here", super::cloud_name(c));
            }
            let _ = writeln!(out, "{head}");
            if let Some(p) = &l.prefix {
                let shared = if l.prefix_own { "" } else { " (may hold other games)" };
                let _ = writeln!(out, "    prefix: {}{shared}", super::short_path(p, home));
            }
            if let Some(u) = l.emu.as_ref().and_then(|s| s.unplaced.as_ref()) {
                let _ = writeln!(out, "    {}", u.line());
            }
            for d in &l.folders {
                let _ = writeln!(out, "    game folder: {}", super::short_path(d, home));
            }
            if l.registry == Some(find::InRegistry::Part) {
                let _ = writeln!(out, "    (part of its progress is in the Windows registry, which isn't backed up)");
            }
            if l.guessed {
                let _ =
                    writeln!(out, "    (the list has nothing here: these are the folders in the game's own prefix)");
            }
            for (root, files) in &l.found.roots {
                let _ = writeln!(
                    out,
                    "    {} ({} file{}, {})",
                    super::short_path(root, home),
                    files.len(),
                    if files.len() == 1 { "" } else { "s" },
                    super::size_label(size(root, files))
                );
            }
            for p in &l.numbered.found {
                let _ = writeln!(out, "    (found by the game's number: {})", super::short_path(p, home));
            }
            for (p, why) in &l.numbered.passed {
                let _ = writeln!(out, "    not taken: {} {}", super::short_path(p, home), why.line());
            }
            if l.numbered.cut {
                let _ = writeln!(out, "    (its prefix holds too much to look through all of it by the game's number)");
            }
            for (p, whose) in &l.theirs {
                let _ = writeln!(out, "    left to {}: {}", whose.copy(), super::short_path(p, home));
            }
            if l.found.too_many {
                let _ = writeln!(out, "    (stopped at {} files: not a save folder)", super::walk::MAX_FILES);
            }
            for m in &l.moved {
                let _ = writeln!(
                    out,
                    "    your folder is in another prefix; in the game's own: {}",
                    super::short_path(&m.now, home)
                );
            }
            for p in &l.own_missing {
                let _ = writeln!(out, "    your folder has no files: {}", super::short_path(p, home));
            }
        }
    }
    out
}

/// `lodestar --save-backups-report`.
pub fn run(paths: &Paths, config: &Config) -> i32 {
    let Some(db) = crate::db::Db::open_read_only(&paths.db_file()) else {
        eprintln!("No library to read at {} (or it is from another version of Lodestar).", paths.db_file().display());
        return 1;
    };
    let games = match db.load_all() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("Couldn't read the library: {e:#}");
            return 1;
        }
    };
    let c = &config.save_backups;
    let ctx = super::worker::Ctx {
        folder: c.folder(paths),
        chosen: c.folder.is_some(),
        limits: Default::default(),
        paths: paths.clone(),
        scan: config.scan.clone(),
        online: false,
        cloud_backed: c.cloud_backed(),
        turn: None,
    };
    let mut env = ctx.env();
    env.read_steam_cloud(games.iter().filter_map(|g| g.steam_appid().map(u64::from)));
    crate::emulation::registry::refresh(&crate::scan::ScanContext::from_config(config));
    let m = manifest::load(&paths.cache_dir);
    let meta = m.as_ref().map(|_| manifest::read_meta(&paths.cache_dir));
    let rows = rows(&games, config, &env, m.as_ref());
    print!("{}", text(&rows, meta.as_ref(), c.enabled, &paths.home));
    0
}

#[cfg(test)]
mod tests {
    use super::super::manifest::{Data, Entry, FileEntry, Meta};
    use super::*;
    use crate::model::{ScannedGame, Source};

    fn game(source: Source, id: &str, name: &str) -> Game {
        let s = ScannedGame::new(source, id, name);
        let mut db = crate::db::Db::open_memory().unwrap();
        db.merge_scan(&[s], &[source]).unwrap();
        db.load_all().unwrap().remove(0)
    }

    /// A game is left out as one whose store keeps its saves in the cloud only when what runs it
    /// here syncs them: Epic's own launcher does; Heroic only with its "sync saves" setting on for
    /// the game; Legendary alone and Lutris (a GOG game there too) never.
    #[test]
    fn cloud_games_are_left_out_only_when_their_launcher_syncs_them() {
        use crate::model::LaunchSpec;
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let mut env = find::Env {
            home: home.clone(),
            xdg_data: home.join(".local/share"),
            xdg_config: home.join(".config"),
            heroic: vec![home.join(".config/heroic")],
            ..Default::default()
        };
        env.lutris = super::super::lutris::installs(&home, &env.xdg_data, &env.xdg_config);
        for d in ["gogsaves", "epicsaves"] {
            std::fs::create_dir_all(home.join(".local/share").join(d)).unwrap();
            std::fs::write(home.join(".local/share").join(d).join("s.sav"), b"1").unwrap();
        }
        let file = |p: &str| FileEntry { path: p.into(), ..Default::default() };
        let m = Manifest::new(Data {
            games: vec![
                Entry {
                    name: "Cloudy GOG".into(),
                    files: vec![file("<xdgData>/gogsaves")],
                    gog: vec![111],
                    cloud: vec!["gog".into()],
                    steam_cloud: true,
                    ..Default::default()
                },
                Entry {
                    name: "Cloudy Epic".into(),
                    files: vec![file("<xdgData>/epicsaves")],
                    cloud: vec!["epic".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let game_with = |source: Source, id: &str, name: &str, launch: Option<LaunchSpec>| {
            let mut s = ScannedGame::new(source, id, name);
            s.launch = launch;
            let mut db = crate::db::Db::open_memory().unwrap();
            db.merge_scan(&[s], &[source]).unwrap();
            db.load_all().unwrap().remove(0)
        };
        let egl = LaunchSpec::Url("com.epicgames.launcher://apps/a%3Ab%3AEpicOne?action=launch&silent=true".into());
        let heroic = LaunchSpec::Url("heroic://launch?appName=111&runner=gog".into());
        let games = [
            game_with(Source::Gog, "111", "Cloudy GOG", Some(heroic)),
            game_with(Source::Epic, "EpicOne", "Cloudy Epic", Some(egl)),
            game_with(Source::Epic, "EpicTwo", "Cloudy Epic", None),
            game_with(Source::Lutris, "7", "GOG Game In Lutris", None),
            // A non-Steam game added to Steam: Steam Cloud doesn't keep its saves.
            game_with(Source::Steam, "shortcut:3000000000", "Cloudy GOG", None),
        ];
        // Lutris installed the GOG game (found by its GOG id).
        let data = home.join(".local/share/lutris");
        std::fs::create_dir_all(&data).unwrap();
        let c = rusqlite::Connection::open(data.join("pga.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, directory TEXT, service TEXT, \
             service_id TEXT); INSERT INTO games VALUES (7, 'x', 'x', '', 'gog', '111');",
        )
        .unwrap();
        let why = |env: &find::Env| -> Vec<(Why, Option<&str>)> {
            rows(&games, &Config::default(), env, Some(&m))
                .iter()
                .map(|r| (r.why.clone(), r.located.cloud_unsynced))
                .collect()
        };
        let heroic_cfg = home.join(".config/heroic/GamesConfig");
        std::fs::create_dir_all(&heroic_cfg).unwrap();
        // Heroic's setting off (or no settings file): backed up.
        std::fs::write(heroic_cfg.join("111.json"), r#"{"111": {"autoSyncSaves": false}}"#).unwrap();
        let off = [
            (Why::Found, Some("gog")),
            (Why::Cloud, None),
            (Why::Found, Some("epic")),
            (Why::Found, Some("gog")),
            (Why::Found, None),
        ];
        assert_eq!(why(&env), off);
        // On, but with no save folder set for Heroic to sync: backed up.
        std::fs::write(heroic_cfg.join("111.json"), r#"{"111": {"autoSyncSaves": true, "gogSaves": []}}"#).unwrap();
        assert_eq!(why(&env)[0], (Why::Found, Some("gog")));
        // On with a save folder that isn't where the saves are: backed up.
        let set = |loc: &str| {
            let json = format!(
                r#"{{"111": {{"autoSyncSaves": true, "gogSaves": [{{"name": "saves", "location": "{loc}"}}]}}}}"#
            );
            std::fs::write(heroic_cfg.join("111.json"), json).unwrap();
        };
        set("C:/x");
        assert_eq!(why(&env)[0], (Why::Found, Some("gog")));
        // On with its save folder: left out.
        set(&home.join(".local/share/gogsaves").display().to_string());
        assert_eq!(why(&env)[0], (Why::Cloud, None));
        // Lutris's GOG game stays backed up whatever Heroic says of the same game.
        assert_eq!(why(&env)[3], (Why::Found, Some("gog")));
        let text = text(&rows(&games, &Config::default(), &env, Some(&m)), None, true, &home);
        assert!(
            text.contains(
                "GOG Game In Lutris [lutris 7] — list: \"Cloudy GOG\" by GOG id — GOG Galaxy doesn't keep the saves found here"
            ),
            "{text}"
        );
    }

    #[test]
    fn says_for_every_game_where_its_saves_are_or_why_none_were_found() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().to_path_buf();
        let env = find::Env {
            home: home.clone(),
            xdg_data: home.join(".local/share"),
            xdg_config: home.join(".config"),
            ..Default::default()
        };
        let saves = home.join(".local/share/madeup");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::write(saves.join("slot.sav"), b"12345").unwrap();
        // Steam Auto-Cloud's mark: Steam Cloud keeps this folder.
        let cloudy = home.join(".local/share/cloudy");
        std::fs::create_dir_all(&cloudy).unwrap();
        std::fs::write(cloudy.join("slot.sav"), b"1").unwrap();
        std::fs::write(cloudy.join("steam_autocloud.vdf"), b"").unwrap();
        let file = |p: &str| FileEntry { path: p.into(), ..Default::default() };
        let m = Manifest::new(Data {
            games: vec![
                Entry { name: "Made-up Quest".into(), files: vec![file("<xdgData>/madeup")], ..Default::default() },
                Entry { name: "Windows Only".into(), files: vec![file("<winAppData>/WinOnly")], ..Default::default() },
                Entry { name: "Gone Saves".into(), files: vec![file("<xdgData>/gone")], ..Default::default() },
                Entry {
                    name: "Cloudy".into(),
                    files: vec![file("<xdgData>/cloudy")],
                    steam: vec![4242],
                    cloud: vec!["steam".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        // In a prefix that isn't known to be its alone.
        let mut in_prefix = game(Source::Desktop, "e.desktop", "In A Prefix");
        let in_prefix_dir = home.join("Games/shared/drive_c/Games/X");
        std::fs::create_dir_all(&in_prefix_dir).unwrap();
        in_prefix.install_dir = Some(in_prefix_dir);
        let games = [
            game(Source::Desktop, "a.desktop", "Made-up Quest"),
            game(Source::Desktop, "b.desktop", "Windows Only"),
            game(Source::Desktop, "c.desktop", "Gone Saves"),
            game(Source::Desktop, "d.desktop", "Nobody Knows"),
            game(Source::Steam, "4242", "Cloudy"),
            in_prefix,
        ];
        let rows = rows(&games, &Config::default(), &env, Some(&m));
        let why: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.why.clone())).collect();
        assert_eq!(
            why,
            [
                ("Made-up Quest", Why::Found),
                ("Windows Only", Why::NoPrefix),
                ("Gone Saves", Why::NothingThere),
                ("Nobody Knows", Why::NoEntry),
                ("Cloudy", Why::Cloud),
                ("In A Prefix", Why::SharedPrefix),
            ]
        );
        let mut with_cloud = Config::default();
        with_cloud.save_backups.set_cloud(crate::saves::CloudSource::Ea, true);
        assert_eq!(super::rows(&games[4..5], &with_cloud, &env, Some(&m))[0].why, Why::Cloud, "another source");
        with_cloud.save_backups.set_cloud(crate::saves::CloudSource::Steam, true);
        assert_eq!(super::rows(&games[4..5], &with_cloud, &env, Some(&m))[0].why, Why::Found);
        let meta = Meta { games: 3, updated: 0, ..Default::default() };
        let text = text(&rows, Some(&meta), true, &home);
        assert!(text.contains("Save-location list: 3 games with save paths"), "{text}");
        assert!(text.contains("     1  saves found"), "{text}");
        assert!(text.contains("     1  saves found, left out: its store keeps them in the cloud"), "{text}");
        assert!(text.contains("Cloudy [steam 4242] — list: \"Cloudy\" by Steam id — cloud: Steam Cloud"), "{text}");
        assert!(text.contains("Made-up Quest [desktop a.desktop] — list: \"Made-up Quest\" by title"), "{text}");
        assert!(text.contains("~/.local/share/madeup (1 file, 5 bytes)"), "{text}");
        assert!(text.contains("== not in the save-location list (1) ==\nNobody Knows [desktop d.desktop]"), "{text}");
        assert!(text.contains("In A Prefix [desktop e.desktop]\n    prefix: ~/Games/shared (may hold other games)\n    game folder: ~/Games/shared/drive_c/Games/X\n"), "{text}");
        // Without the list it says so.
        assert!(super::text(&[], None, false, &home).contains("not downloaded yet"));
    }
}
