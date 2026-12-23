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
                assert_eq!(flat.aimed(launcher, &m, &i).unwrap(), [here], "where the saves are");
            }
        }
    }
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
