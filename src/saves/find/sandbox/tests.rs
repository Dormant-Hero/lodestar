use super::super::super::aim::aim;
use super::super::super::archive::{FileRec, Index, RootRec};
use super::super::super::manifest::{Data, Entry, FileEntry, Manifest, When};
use super::super::{locate, portable_in};
use super::*;
use std::fs;

const V: [&str; 3] =
    [".var/app/com.valvesoftware.Steam", ".var/app/com.heroicgameslauncher.hgl", ".var/app/net.lutris.Lutris"];

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn list(paths: &[&str]) -> Manifest {
    let when = || vec![When { os: Some("linux".into()), store: None }];
    let file = |p: &&str| FileEntry { path: p.to_string(), tags: vec!["save".into()], when: when() };
    let entry = Entry { name: "Made-up Valley".into(), files: paths.iter().map(file).collect(), ..Default::default() };
    Manifest::new(Data { games: vec![entry], ..Default::default() })
}

/// A computer with the game in each of the three launchers: as Flatpaks, or not.
struct Pc {
    _t: tempfile::TempDir,
    home: PathBuf,
    flatpak: bool,
}

fn pc(flatpak: bool) -> Pc {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap();
    let v = |i: usize| if flatpak { home.join(V[i]) } else { home.clone() };
    put(&v(0).join(".local/share/Steam/steamapps/libraryfolders.vdf"), "\"libraryfolders\"\n{\n}\n");
    let heroic = if flatpak { v(1).join("config/heroic") } else { home.join(".config/heroic") };
    put(
        &heroic.join("gog_store/installed.json"),
        r#"{"installed":[{"appName":"77","platform":"linux"},{"appName":"78","platform":"windows"}]}"#,
    );
    put(
        &heroic.join("sideload_apps/library.json"),
        r#"{"games":[{"app_name":"mine","install":{"platform":"Linux"}}]}"#,
    );
    Pc { _t: t, home, flatpak }
}

impl Pc {
    fn env(&self) -> Env {
        let steam = if self.flatpak { self.home.join(V[0]) } else { self.home.clone() }.join(".local/share/Steam");
        Env::detect(&self.home, vec![steam], vec![])
    }

    fn game(&self, launcher: usize) -> GameInfo {
        let g =
            GameInfo { names: vec!["Made-up Valley".into()], others: Some(Default::default()), ..Default::default() };
        match launcher {
            0 => GameInfo { steam_appid: Some(4242), ..g },
            1 => GameInfo { heroic_app: Some("77".into()), ..g },
            _ => GameInfo { lutris_id: Some("5".into()), lutris_flatpak: self.flatpak, ..g },
        }
    }

    /// The folders found for the game, below the home folder.
    fn found(&self, launcher: usize, m: &Manifest) -> Vec<String> {
        let l = locate(&self.game(launcher), &self.env(), Some(m));
        l.found.roots.keys().map(|r| r.strip_prefix(&self.home).unwrap().to_str().unwrap().to_string()).collect()
    }

    /// What a backup of the game made here says of its folders.
    fn backup(&self, launcher: usize, m: &Manifest) -> Index {
        let (g, env) = (self.game(launcher), self.env());
        let l = locate(&g, &env, Some(m));
        let app = of(&g, &env, l.prefix.as_deref());
        let mut i = Index::default();
        for (n, (root, files)) in l.found.roots.iter().enumerate() {
            let portable = portable_in(app, root, None, None, &env);
            i.roots.push(RootRec { path: root.to_str().unwrap().into(), portable, ..Default::default() });
            i.files.extend(files.iter().map(|f| FileRec {
                root: n,
                rel: f.to_str().unwrap().into(),
                sha256: fs::read_to_string(root.join(f)).unwrap(),
                ..Default::default()
            }));
        }
        i
    }

    /// Where a restore of `i` puts its folders, below the home folder; or why not.
    fn aimed(&self, launcher: usize, m: &Manifest, i: &Index) -> Result<Vec<String>, String> {
        let a = aim(&self.game(launcher), &self.env(), Some(m), i);
        assert!(a.offers.is_empty(), "{:?}", a.offers);
        let roots = a.roots.map_err(|e| e.to_string())?;
        Ok(roots.iter().map(|r| r.path.strip_prefix(self.home.to_str().unwrap()).unwrap()[1..].to_string()).collect())
    }
}

/// The itch app's Linux game: in its Flatpak, or not.
#[test]
fn an_itch_games_folders_are_those_of_the_app_that_runs_it() {
    let m = list(&LISTED);
    for flatpak in [true, false] {
        let p = pc(flatpak);
        let its = p.home.join(".var/app/io.itch.itch");
        let app = if flatpak { its.join("config") } else { p.home.join(".config") };
        put(&app.join("itch/db/butler.db"), "db");
        let g = GameInfo { itch: true, windows: Some(false), lutris_id: None, ..p.game(2) };
        let (data, config) = (its.join("data/Valley"), its.join("config/Valley"));
        put(&data.join("a.sav"), "1");
        put(&config.join("b.sav"), "2");
        let roots = |g: &GameInfo| locate(g, &p.env(), Some(&m)).found.roots.into_keys().collect::<Vec<_>>();
        assert_eq!(roots(&g), if flatpak { vec![config.clone(), data.clone()] } else { vec![] });
        // With both apps, the folder it is installed in tells.
        put(&p.home.join(".config/itch/db/butler.db"), "db");
        put(&its.join("config/itch/db/butler.db"), "db");
        assert!(roots(&g).is_empty());
        let there = GameInfo { install_dir: Some(its.join("config/itch/apps/valley")), ..g };
        assert_eq!(roots(&there), [config, data]);
        // The app's own folder (its logins are in it) is never a game's, whatever the list says.
        for own in ["<xdgConfig>/itch", "<xdgConfig>/itch/*", "<xdgData>/wine", "<xdgData>/pki"] {
            let l = locate(&there, &p.env(), Some(&list(&[own])));
            let var = p.home.join(".var");
            assert!(!l.found.roots.keys().any(|r| r.starts_with(&var)), "{own}: {:?}", l.found.roots);
        }
    }
}

/// Where each launcher's Flatpak has its games' data, config and home folder; what a game writes straight to
/// `~/.config`.
const PLACES: [[&str; 4]; 3] = [
    [
        ".var/app/com.valvesoftware.Steam/.local/share/Valley",
        ".var/app/com.valvesoftware.Steam/.config/Valley",
        ".var/app/com.valvesoftware.Steam/.valley",
        ".var/app/com.valvesoftware.Steam/.config/Straight",
    ],
    [
        ".var/app/com.heroicgameslauncher.hgl/data/Valley",
        ".var/app/com.heroicgameslauncher.hgl/config/Valley",
        ".var/app/com.heroicgameslauncher.hgl/.valley",
        ".var/app/com.heroicgameslauncher.hgl/.config/Straight",
    ],
    [
        ".var/app/net.lutris.Lutris/data/Valley",
        ".var/app/net.lutris.Lutris/config/Valley",
        ".valley",
        ".config/Straight",
    ],
];
const NORMAL: [&str; 4] = [".local/share/Valley", ".config/Valley", ".valley", ".config/Straight"];
const LISTED: [&str; 4] = ["<xdgData>/Valley", "<xdgConfig>/Valley", "<home>/.valley", "<home>/.config/Straight"];

/// Found where the launcher that runs the game has them, and in the home folder too; and a backup goes from a
/// Flatpak launcher to a normal one, back, and from one launcher to another.
#[test]
fn a_linux_games_saves_are_found_and_put_back_where_its_launcher_has_them() {
    for (launcher, its) in PLACES.iter().enumerate() {
        for (n, listed) in LISTED.iter().enumerate() {
            let m = list(&[listed]);
            let (flat, normal) = (pc(true), pc(false));
            let (there, here) = (its[n], NORMAL[n]);
            put(&flat.home.join(there).join("slot.sav"), "a");
            put(&normal.home.join(here).join("slot.sav"), "b");
            assert_eq!(flat.found(launcher, &m), [there], "{listed}");
            assert_eq!(normal.found(launcher, &m), [here], "{listed}");
            let (from_flat, from_normal) = (flat.backup(launcher, &m), normal.backup(launcher, &m));
            assert_eq!(from_normal.roots[0].portable, format!("<home>/{here}"));
            assert_eq!(from_flat.roots[0].portable.starts_with("<home>/"), !there.starts_with(".var"), "{from_flat:?}");
            // To computers with no saves yet, and back to their own.
            for (to, theirs) in PLACES.iter().enumerate() {
                for i in [&from_flat, &from_normal] {
                    assert_eq!(pc(true).aimed(to, &m, i).unwrap(), [theirs[n]], "{listed}: {i:?}");
                    assert_eq!(pc(false).aimed(to, &m, i).unwrap(), [here], "{listed}: {i:?}");
                }
            }
            assert_eq!(flat.aimed(launcher, &m, &from_flat).unwrap(), [there]);
            assert_eq!(normal.aimed(launcher, &m, &from_normal).unwrap(), [here]);
            // Saves in the home folder, from before the launcher was a Flatpak.
            if there != here {
                put(&flat.home.join(here).join("slot.sav"), "c");
                let both = flat.found(launcher, &m);
                assert!(both.len() == 2 && both.contains(&there.into()) && both.contains(&here.into()), "{both:?}");
                let i = flat.backup(launcher, &m);
                assert_eq!(flat.aimed(launcher, &m, &i).unwrap(), both, "each to its own");
                assert_eq!(pc(true).aimed(launcher, &m, &i).unwrap(), both, "also on another computer");
                assert!(pc(false).aimed(launcher, &m, &i).unwrap_err().contains("two different sets"));
                fs::remove_dir_all(flat.home.join(there)).unwrap();
                assert_eq!(flat.found(launcher, &m), [here]);
                let i = flat.backup(launcher, &m);
                // (A game of Lutris' sees them there; one of the others doesn't.)
                let to = if launcher == 2 { here } else { there };
                assert_eq!(flat.aimed(launcher, &m, &i).unwrap(), [to], "{listed}");
            }
        }
    }
}

/// The launcher is a Flatpak now, or no longer one, and the saves from before are still in the other place: a
/// backup from then goes where the game looks now, and both folders are named. A game of Lutris' may look in
/// either: the one it wrote last, and with nothing to tell that by, neither.
#[test]
fn a_backup_from_before_goes_where_the_game_saves_now() {
    let at = |p: &Path, secs: u64| {
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        fs::File::options().write(true).open(p.join("slot.sav")).unwrap().set_modified(time).unwrap();
    };
    let aim_at = |p: &Pc, launcher: usize, m: &Manifest, i: &Index| aim(&p.game(launcher), &p.env(), Some(m), i);
    for (launcher, its) in PLACES.iter().enumerate() {
        for (n, listed) in LISTED.iter().enumerate().filter(|(n, _)| its[*n] != NORMAL[*n]) {
            let m = list(&[listed]);
            for from_flatpak in [false, true] {
                // The backup is from the other kind of the launcher, on this very computer.
                let mut p = pc(!from_flatpak);
                let (there, here) = (p.home.join(its[n]), p.home.join(NORMAL[n]));
                let (now, before) = if from_flatpak { (&here, &there) } else { (&there, &here) };
                put(&before.join("slot.sav"), "a");
                let i = {
                    let root = before.to_str().unwrap().to_string();
                    p.flatpak = from_flatpak;
                    let app = from_flatpak.then(|| [&STEAM, &HEROIC, &LUTRIS][launcher]);
                    let portable = portable_in(app, before, None, None, &p.env());
                    p.flatpak = !from_flatpak;
                    let file = FileRec { root: 0, rel: "slot.sav".into(), sha256: "a".into(), ..Default::default() };
                    Index {
                        roots: vec![RootRec { path: root, portable, ..Default::default() }],
                        files: vec![file],
                        ..Default::default()
                    }
                };
                assert!(aim_at(&p, launcher, &m, &i).two.is_empty(), "{listed}: only in one place");
                put(&now.join("slot.sav"), "b");
                at(before, 1_000);
                at(now, 9_000);
                let a = aim_at(&p, launcher, &m, &i);
                assert_eq!(a.roots.unwrap()[0].path, now.to_str().unwrap(), "{listed} {from_flatpak}");
                assert_eq!(a.two, [super::super::super::aim::Two { goes: now.clone(), other: before.clone() }]);
                // The other one was written last.
                at(before, 20_000);
                let a = aim_at(&p, launcher, &m, &i);
                let to = if launcher == 2 && !from_flatpak { before } else { now };
                assert_eq!(a.roots.unwrap()[0].path, to.to_str().unwrap(), "{listed} {from_flatpak}");
                // At the same time: said, until the player adds the one it is.
                at(now, 20_010);
                let a = aim_at(&p, launcher, &m, &i);
                if launcher == 2 && !from_flatpak {
                    let why = a.roots.unwrap_err().to_string();
                    let both = [now, before].iter().all(|d| why.contains(d.to_str().unwrap()));
                    assert!(both && why.contains("Add folder"), "{why}");
                    for d in [now, before] {
                        let g = GameInfo { own: vec![d.clone()], ..p.game(launcher) };
                        assert_eq!(aim(&g, &p.env(), Some(&m), &i).roots.unwrap()[0].path, d.to_str().unwrap());
                    }
                } else {
                    assert_eq!(a.roots.unwrap()[0].path, now.to_str().unwrap(), "{listed} {from_flatpak}");
                }
            }
        }
    }
    // The settings were copied over and are as old in both; the saves beside them tell.
    let (p, m) = (pc(true), list(&["<xdgData>/Valley", "<xdgConfig>/Valley"]));
    for (place, secs) in [(PLACES[2][0], 9_000), (NORMAL[0], 1_000), (PLACES[2][1], 1_000), (NORMAL[1], 1_000)] {
        put(&p.home.join(place).join("slot.sav"), "x");
        at(&p.home.join(place), secs);
    }
    let normal = pc(false);
    put(&normal.home.join(NORMAL[1]).join("slot.sav"), "y");
    assert_eq!(p.aimed(2, &m, &normal.backup(2, &m)).unwrap(), [PLACES[2][1]]);
}

/// The launcher that runs the game says where it saves, not the Flatpaks there are; and a Windows game is looked
/// for as ever.
#[test]
fn only_the_launcher_that_runs_the_game_counts() {
    let m = list(&["<xdgData>/Valley"]);
    let mut p = pc(true);
    for (n, places) in PLACES.iter().enumerate() {
        put(&p.home.join(places[0]).join("slot.sav"), "x");
        assert_eq!(p.found(n, &m), [places[0]]);
    }
    let env = p.env();
    let desktop = GameInfo { steam_appid: None, ..p.game(0) };
    let heroic = |app: &str| GameInfo { heroic_app: Some(app.into()), ..desktop.clone() };
    let found = |g: &GameInfo| locate(g, &env, Some(&m)).found.roots.len();
    assert_eq!([&desktop, &heroic("78"), &heroic("99")].map(found), [0; 3]);
    assert_eq!(found(&heroic("mine")), 1);
    assert_eq!(of(&p.game(0), &env, Some(Path::new("/pfx"))), None);
    assert_eq!(of(&p.game(2), &env, Some(Path::new("/pfx"))), None);
    // Heroic has a prefix set for Linux games as well.
    assert_eq!(of(&p.game(1), &env, Some(Path::new("/pfx"))), Some(&HEROIC));
    // Both kinds of the launcher, and it is the normal one's game.
    let gog = r#"{"installed":[{"appName":"77","platform":"linux"}]}"#;
    put(&p.home.join(".config/heroic/gog_store/installed.json"), gog);
    assert!(p.found(1, &m).is_empty());
    p.flatpak = false;
    assert!(p.found(2, &m).is_empty());
    let (flat, normal) = (p.home.join(V[0]).join(".local/share/Steam"), p.home.join(".local/share/Steam"));
    let library = p.home.join("Library");
    fs::create_dir_all(library.join("steamapps")).unwrap();
    let has = format!("\"libraryfolders\"\n{{\n\"1\"\n{{\n\"path\" \"{}\"\n}}\n}}\n", library.display());
    put(&flat.join("steamapps/libraryfolders.vdf"), &has);
    put(&normal.join("steamapps/libraryfolders.vdf"), "\"libraryfolders\"\n{\n}\n");
    let run_by = |dir: &Path| {
        let env = Env::detect(&p.home, vec![normal.clone(), flat.clone()], vec![]);
        of(&GameInfo { install_dir: Some(dir.join("steamapps/common/Valley")), ..p.game(0) }, &env, None)
    };
    assert_eq!([&flat, &library, &normal].map(|d| run_by(d)), [Some(&STEAM), Some(&STEAM), None]);
    put(&normal.join("steamapps/libraryfolders.vdf"), &has);
    assert_eq!(run_by(&library), None);
}

/// Never the launcher's own files, nor the whole of a Flatpak's folders: not by a list's path, nor by a backup's.
#[test]
fn a_launchers_own_files_are_never_a_games() {
    let paths = [
        "<xdgData>",
        "<xdgConfig>",
        "<home>",
        "<xdgData>/*",
        "<xdgConfig>/*",
        "<home>/*",
        "<xdgConfig>/heroic",
        "<xdgData>/lutris",
        "<xdgData>/Steam",
        "<home>/.config/heroic",
        "<home>/config",
        "<home>/.config",
        "<home>/.local/share/*",
        "<xdgConfig>/*/auth.json",
        "<home>/.steam",
    ];
    let p = pc(true);
    {
        for (n, v) in V.iter().enumerate() {
            for d in ["data", "config", ".config", ".local/share", ""] {
                for name in ["heroic", "lutris", "Steam", "other"] {
                    put(&p.home.join(v).join(d).join(name).join("auth.json"), "secret");
                }
            }
            for path in paths {
                let found = p.found(n, &list(&[path]));
                assert!(found.iter().all(|f| !f.starts_with(".var")), "{path}: {found:?}");
            }
            for portable in
                ["<xdgConfig>/heroic", "<xdgConfig>", "<launcherHome>", "<launcherHome>/config", "<xdgData>/other"]
            {
                let rel = portable.split_once('/').map_or("", |(_, r)| r);
                let i = Index {
                    roots: vec![RootRec {
                        path: Path::new("/made").join(rel).to_str().unwrap().into(),
                        portable: portable.into(),
                        ..Default::default()
                    }],
                    files: vec![FileRec { root: 0, rel: "auth.json".into(), ..Default::default() }],
                    ..Default::default()
                };
                assert!(p.aimed(n, &list(&["<xdgData>/Valley"]), &i).is_err(), "{portable}");
            }
        }
        // A file of the game's right in the launcher's data folder: only it.
        put(&p.home.join(V[1]).join("data/valley.sav"), "x");
        let m = list(&["<xdgData>/valley.sav"]);
        let i = p.backup(1, &m);
        assert_eq!((i.files.len(), i.roots[0].portable.as_str()), (1, "<xdgData>"));
        assert_eq!(pc(false).aimed(1, &m, &i).unwrap(), [".local/share"]);
        let env = p.env();
        assert!(super::super::shared_folder(&env, &p.home.join(V[1]).join("data")));
        assert!(!super::super::shared_folder(&env, &p.home.join(V[1]).join("data/Valley")));
    }
}

/// A game with two save folders in one folder of its maker's: they are two folders, not one from two places,
/// so both go to the launcher that runs the game now.
#[test]
fn two_save_folders_side_by_side_both_follow_the_launcher() {
    let below = ["Maker/Valley/Autosaves", "Maker/Valley/Saves"];
    let m = list(&below.map(|b| format!("<xdgConfig>/{b}")).each_ref().map(|s| s.as_str()));
    let config = |launcher: usize, flatpak: bool| {
        let of = if flatpak { PLACES[launcher][1] } else { NORMAL[1] };
        of.strip_suffix("/Valley").unwrap()
    };
    for launcher in 0..3 {
        for from_flatpak in [false, true] {
            let (then, now) = (pc(from_flatpak), pc(!from_flatpak));
            let at = |flatpak: bool| below.map(|b| format!("{}/{b}", config(launcher, flatpak)));
            for d in at(from_flatpak) {
                put(&then.home.join(d).join("slot.sav"), "x");
            }
            let i = then.backup(launcher, &m);
            assert_eq!(i.roots.len(), 2);
            assert_eq!(now.aimed(launcher, &m, &i).unwrap(), at(!from_flatpak), "{launcher} {from_flatpak}");
        }
    }
}

/// What Steam keeps for a game goes to the Steam that runs it now, for the same account or the only one there:
/// never to a folder of the same name in the game's own folder.
#[test]
fn what_steam_keeps_goes_to_the_steam_that_runs_the_game() {
    let m = list(&["<root>/userdata/<storeUserId>/<storeGameId>/remote", "<base>/remote"]);
    let steam =
        |flatpak: bool| if flatpak { format!("{}/.local/share/Steam", V[0]) } else { ".local/share/Steam".into() };
    for from_flatpak in [false, true] {
        let then = pc(from_flatpak);
        put(&then.home.join(steam(from_flatpak)).join("userdata/77/4242/remote/slot.sav"), "x");
        let i = then.backup(0, &m);
        assert_eq!(i.roots.len(), 1);
        for (accounts, to) in [
            (&["77"][..], Some("77")),
            (&["88"], Some("88")),
            (&["77", "88"], Some("77")),
            (&["88", "99"], None),
            (&[], Some("77")),
        ] {
            let now = pc(!from_flatpak);
            let its = now.home.join(steam(!from_flatpak));
            for a in accounts {
                fs::create_dir_all(its.join("userdata").join(a)).unwrap();
            }
            let install = its.join("steamapps/common/Valley");
            fs::create_dir_all(&install).unwrap();
            let g = GameInfo { install_dir: Some(install), ..now.game(0) };
            let to = to.map(|a| its.join("userdata").join(a).join("4242/remote").to_str().unwrap().to_string());
            let roots = aim(&g, &now.env(), Some(&m), &i).roots;
            assert_eq!(roots.ok().map(|r| r[0].path.clone()), to, "{accounts:?} {from_flatpak}");
        }
    }
}

/// With both Steams here, what Steam keeps for a game goes to the one whose library the game is in, never to the
/// other because the backup is from there. The question names both when both have saves.
#[test]
fn with_both_steams_here_saves_go_to_the_one_that_has_the_game() {
    let steam =
        |flatpak: bool| if flatpak { format!("{}/.local/share/Steam", V[0]) } else { ".local/share/Steam".into() };
    let slot = |a: &str| format!("userdata/{a}/4242/remote");
    // (Some of the list's paths have Steam's folder written out.)
    let lists = ["<root>", "<xdgData>/Steam", "<home>/.local/share/Steam", "<home>/.steam/steam"]
        .map(|r| list(&[&format!("{r}/userdata/<storeUserId>/4242/remote")]));
    for (from_flatpak, m) in [false, true].into_iter().flat_map(|f| lists.iter().map(move |m| (f, m))) {
        let then = pc(from_flatpak);
        put(&then.home.join(steam(from_flatpak)).join(slot("77")).join("slot.sav"), "x");
        let i = then.backup(0, m);
        // (The accounts of the Steam that has the game now; the one its saves go to; the old one's accounts.)
        for (accounts, to, old) in [
            (&["77"][..], Some("77"), &["77"][..]),
            (&["77"], Some("77"), &[]),
            (&["88"], Some("88"), &["77"]),
            (&["88"], Some("88"), &[]),
            (&["88", "99"], None, &["77"]),
            (&[], Some("77"), &["77"]),
        ] {
            let case = format!("{accounts:?} {old:?} {from_flatpak}");
            let now = pc(false);
            let both = [false, true].map(|f| now.home.join(steam(f)));
            for s in &both {
                put(&s.join("steamapps/libraryfolders.vdf"), "\"libraryfolders\"\n{\n}\n");
            }
            let (its, other) = (&both[usize::from(!from_flatpak)], &both[usize::from(from_flatpak)]);
            for (s, ids) in [(its, accounts), (other, old)] {
                for a in ids {
                    fs::create_dir_all(s.join("userdata").join(a)).unwrap();
                }
            }
            let install = its.join("steamapps/common/Valley");
            fs::create_dir_all(&install).unwrap();
            let env = || Env::detect(&now.home, both.to_vec(), vec![]);
            let g = GameInfo { install_dir: Some(install), ..now.game(0) };
            let a = aim(&g, &env(), Some(m), &i);
            let to = to.map(|a| its.join(slot(a)).to_str().unwrap().to_string());
            assert_eq!(a.roots.ok().map(|r| r[0].path.clone()), to, "{case}");
            assert!(a.two.is_empty(), "{case}");
            let (Some(to), ["77"]) = (to, old) else { continue };

            // Saves in both now.
            put(&other.join(slot("77")).join("slot.sav"), "old");
            put(&Path::new(&to).join("slot.sav"), "new");
            let a = aim(&g, &env(), Some(m), &i);
            assert_eq!(a.roots.unwrap()[0].path, to, "{case}");
            let two: Vec<_> = a.two.iter().map(|t| (t.goes.clone(), t.other.clone())).collect();
            assert_eq!(two, [(PathBuf::from(&to), other.join(slot("77")))], "{case}");

            // Not installed, so it isn't known which Steam runs it: where it was.
            let gone = GameInfo { install_dir: None, ..now.game(0) };
            let was = other.join(slot("77")).to_str().unwrap().to_string();
            assert_eq!(aim(&gone, &env(), Some(m), &i).roots.unwrap()[0].path, was, "{case}");

            // An older backup of both: it doesn't say which are the game's.
            let mut of_both = i.clone();
            let portable = to.replacen(now.home.to_str().unwrap(), "<home>", 1);
            of_both.roots.push(RootRec { path: to.clone(), portable, ..Default::default() });
            of_both.files.push(FileRec { root: 1, rel: "slot.sav".into(), sha256: "y".into(), ..Default::default() });
            let a = aim(&g, &env(), Some(m), &of_both);
            assert!(matches!(a.roots, Err(crate::saves::restore::Error::Unplaced(_))), "{case}");

            // A new one has only what the game sees.
            let l = locate(&g, &env(), Some(m));
            assert_eq!(l.found.roots.keys().collect::<Vec<_>>(), [Path::new(&to)], "{case}");
        }
    }
}

/// A game that keeps its saves in a folder of its own in `~/.local`: there in the launcher's Flatpak too. What
/// every program has in `~/.local` is never taken for one.
#[test]
fn a_games_own_folder_in_dot_local_is_in_the_flatpak_too() {
    let m = list(&["<home>/.local/Valley/User"]);
    for launcher in [0, 1] {
        for from in [false, true] {
            let v = |flatpak: bool| if flatpak { V[launcher].to_string() + "/" } else { String::new() };
            let then = pc(from);
            put(&then.home.join(v(from)).join(".local/Valley/User/slot.sav"), "x");
            assert_eq!(then.found(launcher, &m), [format!("{}.local/Valley/User", v(from))]);
            let i = then.backup(launcher, &m);
            for to in [false, true] {
                let to_there = pc(to).aimed(launcher, &m, &i).unwrap();
                assert_eq!(to_there, [format!("{}.local/Valley/User", v(to))], "{launcher} {from} {to}");
            }
        }
    }
    let p = pc(true);
    for d in ["share", "state", "bin", "lib"] {
        put(&p.home.join(V[0]).join(".local").join(d).join("slot.sav"), "x");
        let found = p.found(0, &list(&[&format!("<home>/.local/{d}")]));
        assert!(found.iter().all(|f| !f.starts_with(".var")), "{d}: {found:?}");
    }
}
