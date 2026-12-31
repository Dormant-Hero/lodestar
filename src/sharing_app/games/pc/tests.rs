use super::super::super::saves::tests::{GAMES, Two, id, pc};
use super::*;
use crate::model::{GameId, LaunchSpec, ScannedGame};
use crate::saves::manifest::{self, Data, Entry, FileEntry};
use crate::sharing::copy::give::Why;
use crate::sharing::copy::list::What;
use crate::sharing::copy::take::Want;
use crate::sharing::service::{Listed, Not};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const ELF: &[u8] = b"\x7fELF\x01\x01\x01";

pub(in crate::sharing_app) fn put(st: &AppState, path: &str, what: &[u8]) -> PathBuf {
    let p = st.paths.home.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, what).unwrap();
    p
}

fn command(program: &Path, args: &[&str]) -> LaunchSpec {
    let args = args.iter().map(|a| a.to_string()).collect();
    LaunchSpec::Command { program: program.to_string_lossy().into_owned(), args, cwd: None, env: vec![] }
}

fn game(st: &mut AppState, source: Source, source_id: &str, name: &str, launch: LaunchSpec, dir: &Path) -> GameId {
    let mut g = ScannedGame::new(source, source_id, name);
    g.launch = Some(launch);
    g.install_dir = Some(dir.to_path_buf());
    st.db.merge_scan(&[g], &[]).unwrap();
    st.reload_library();
    id(st, name)
}

/// A game added by hand, as Add Game keeps it: its folder is the program's.
pub(in crate::sharing_app) fn by_hand(st: &mut AppState, name: &str, program: &str) -> GameId {
    let p = put(st, program, ELF);
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    game(st, Source::Manual, program, name, command(&p, &[]), p.parent().unwrap())
}

/// The desktop lets the laptop copy its games, these too.
fn both_allowed() -> Two {
    let mut t = Two::new(GAMES, GAMES);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    t.desk.give_pc_games_to(lap, true);
    t
}

fn asked(t: &mut Two, game: GameId) -> Result<Listed, Not> {
    let said = t.lap.asker(pc(&t.lap).id).unwrap().game_files(game);
    t.wait(said)
}

fn told(t: &mut Two, game: GameId) -> Option<PcSays> {
    let said = t.lap.asker(pc(&t.lap).id).unwrap().installed();
    t.wait(said).unwrap().into_iter().find(|s| s.told.id == game).unwrap().pc
}

fn paths(l: &Listed) -> Vec<&str> {
    l.entries.iter().map(|e| e.path.as_str()).collect()
}

/// Every Windows game has a Proton and a Windows folder there. Those are no options that are missing here.
#[test]
fn what_starts_a_windows_game_is_no_option() {
    let mut t = both_allowed();
    let exe = put(&t.desk, "Games/Quest/quest.exe", b"MZ");
    put(&t.desk, "Games/Quest/data/a.pak", b"a.pak");
    let proton = crate::addgame::ProtonVersion { name: "P".into(), path: "/p".into() };
    let home = t.desk.paths.home.clone();
    for (n, umu) in [Some("umu-run".to_string()), None].into_iter().enumerate() {
        let its = crate::addgame::windows_launch_with(&exe, &proton, Path::new("/prefix"), umu, &home);
        let LaunchSpec::Command { program, args, env, cwd } = its.clone() else { panic!() };
        let more = [args.clone(), vec!["-fullscreen".into()]].concat();
        let more = LaunchSpec::Command { program: program.clone(), args: more, env: env.clone(), cwd: cwd.clone() };
        let run = [args.clone(), vec!["run".into()]].concat();
        let run = LaunchSpec::Command { program: program.clone(), args: run, env: env.clone(), cwd: cwd.clone() };
        // (umu has fixes for that game.)
        let mut fixes = env.clone();
        fixes.iter_mut().find(|(k, _)| k == "GAMEID").unwrap().1 = "umu-1091500".into();
        let fixes = LaunchSpec::Command { program: program.clone(), args: args.clone(), env: fixes, cwd: cwd.clone() };
        let var = [env, vec![("DXVK_HUD".into(), "1".into())]].concat();
        let var = LaunchSpec::Command { program, args, env: var, cwd };
        let all = [(its, false), (more, true), (run, true), (fixes, true), (var, true)];
        for (k, (launch, options)) in all.into_iter().enumerate() {
            let name = format!("Quest {n}{k}");
            let id = game(&mut t.desk, Source::Manual, &name, &name, launch, exe.parent().unwrap());
            let mut edits = t.desk.library.get(id).unwrap().edits.clone();
            edits.folder_chosen = true;
            t.desk.set_edits(id, edits);
            let got = asked(&mut t, id).unwrap();
            assert_eq!((got.options, got.main.as_str()), (options, "Quest/quest.exe"), "{name}");
            assert!(got.entries.iter().all(|e| !matches!(e.what, What::File { program: true, .. })));
            t.desk.db.delete(id).unwrap();
            t.desk.reload_library();
        }
    }
}

/// `wine quest.exe`: the file is found the way Wine finds it.
#[test]
fn a_game_that_plain_wine_starts_is_found() {
    let mut t = both_allowed();
    let exe = put(&t.desk, "Games/Quest/quest.exe", b"MZ");
    let dir = exe.parent().unwrap().to_path_buf();
    let by_z = format!("Z:{}", exe.display().to_string().replace('/', "\\"));
    let here = Ok("Quest/quest.exe".to_string());
    let inside = Err(Not::No(No::FolderPrefix));
    let unclear = Err(Not::No(No::FolderUnclear));
    for (n, (program, cwd, wanted)) in [
        ("quest.exe", Some(dir.clone()), here.clone()),
        (".\\quest.exe", Some(dir.clone()), here.clone()),
        (&*by_z, None, here),
        ("C:\\Quest\\quest.exe", Some(dir.clone()), inside),
        ("quest.exe", None, unclear),
    ]
    .into_iter()
    .enumerate()
    {
        let launch = LaunchSpec::Command { program: "wine".into(), args: vec![program.into()], cwd, env: vec![] };
        let name = format!("Quest {n}");
        let id = game(&mut t.desk, Source::Manual, &name, &name, launch, &dir);
        let mut edits = t.desk.library.get(id).unwrap().edits.clone();
        edits.folder_chosen = true;
        t.desk.set_edits(id, edits);
        let got = asked(&mut t, id);
        assert!(got.as_ref().map_or(true, |l| !l.options), "{program}");
        assert_eq!(got.map(|l| l.main), wanted, "{program}");
        t.desk.db.delete(id).unwrap();
        t.desk.reload_library();
    }
}

/// `wine "C:\\Quest\\quest.exe"`: that is in the prefix it is started in.
#[test]
fn a_path_on_the_windows_drive_is_found_in_its_prefix() {
    let mut t = both_allowed();
    put(&t.desk, "one/drive_c/Program Files/Quest/Quest.exe", b"MZ");
    put(&t.desk, ".wine/drive_c/Quest/quest.exe", b"MZ");
    put(&t.desk, ".wine/drive_c/users/me/Quest/quest.exe", b"MZ");
    put(&t.desk, "d/Quest/quest.exe", b"MZ");
    let d = t.desk.paths.home.join(".wine/dosdevices");
    fs::create_dir_all(&d).unwrap();
    std::os::unix::fs::symlink(t.desk.paths.home.join("d"), d.join("d:")).unwrap();
    let one = vec![("WINEPREFIX".to_string(), t.desk.paths.home.join("one").display().to_string())];
    let gone = Err(Not::No(No::FolderPrefix));
    for (n, (by, path, env, wanted)) in [
        ("wine", "C:\\Program Files\\quest\\quest.exe", one.clone(), Ok("Quest/Quest.exe".to_string())),
        ("wine", "C:\\Quest\\quest.exe", vec![], Ok("Quest/quest.exe".to_string())),
        ("wine", "C:\\users\\me\\Quest\\quest.exe", vec![], gone.clone()),
        ("wine", "C:\\Quest\\quest.exe", one, gone.clone()),
        ("wine", "D:\\Quest\\quest.exe", vec![], gone.clone()),
        ("wine", "C:\\Quest\\quest.exe", vec![("WINEPREFIX".into(), ".wine".into())], gone),
        // (Nothing tells that this starts a Windows program: it isn't told of.)
        ("another-tool", "C:\\Quest\\quest.exe", vec![], Err(Not::No(No::NotThere))),
    ]
    .into_iter()
    .enumerate()
    {
        let launch = LaunchSpec::Command { program: by.into(), args: vec![path.into()], cwd: None, env };
        let id = game(&mut t.desk, Source::Manual, &n.to_string(), "Quest", launch, Path::new(""));
        assert_eq!(asked(&mut t, id).map(|l| l.main), wanted, "{n}: {path}");
        t.desk.db.delete(id).unwrap();
        t.desk.reload_library();
    }
    // Another game that is known by such a path is seen in the folder too.
    put(&t.desk, ".wine/drive_c/Quest/other.exe", b"MZ");
    let mut add = |name: &str, path: &str| {
        let launch = LaunchSpec::Command { program: "wine".into(), args: vec![path.into()], cwd: None, env: vec![] };
        game(&mut t.desk, Source::Manual, name, name, launch, Path::new(""))
    };
    let quest = add("Quest", "C:\\Quest\\quest.exe");
    add("Other", "C:\\Quest\\other.exe");
    assert_eq!(asked(&mut t, quest), Err(Not::No(No::FolderShared)));
}

/// Add Game notes the program's folder as the game's. That isn't the player's word.
#[test]
fn a_folder_add_game_noted_is_not_taken_for_the_players_choice() {
    let mut t = both_allowed();
    let add = |t: &mut Two, name: &str, program: &str| {
        let p = put(&t.desk, program, ELF);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        let info = crate::addgame::detect_program_in(&t.desk.scan_ctx_here(), &p).unwrap();
        assert_eq!(info.install_dir.as_deref(), p.parent());
        let new = crate::edit_app::NewGame {
            name: name.into(),
            launch: info.launch,
            install_dir: info.install_dir,
            ..Default::default()
        };
        t.desk.add_game(new).unwrap()
    };
    put(&t.desk, "Kram/letter.txt", b"mine");
    let stray = add(&mut t, "Tin Robots", "Kram/start");
    assert_eq!(asked(&mut t, stray), Err(Not::No(No::FolderUnclear)));
    put(&t.desk, "Games/Quest/data/a.pak", b"a.pak");
    let quest = add(&mut t, "Quest", "Games/Quest/bin/x64/quest");
    let got = asked(&mut t, quest).unwrap();
    assert!(paths(&got).contains(&"Quest/data/a.pak"), "{:?}", paths(&got));
    // In Edit the player says that this very folder is it.
    let mut edits = t.desk.library.get(stray).unwrap().edits.clone();
    edits.folder_chosen = true;
    t.desk.set_edits(stray, edits);
    assert!(paths(&asked(&mut t, stray).unwrap()).contains(&"Kram/letter.txt"));
}

#[test]
fn a_pc_game_goes_only_by_the_second_permission() {
    let mut t = Two::new(GAMES, GAMES);
    let quest = by_hand(&mut t.desk, "Quest by hand", "Games/Quest/bin/quest");
    put(&t.desk, "Games/Quest/data/a.pak", b"a.pak");
    let lap = pc(&t.desk).id;
    let off = Err(Not::No(No::Off));
    t.desk.give_pc_games_to(lap, true);
    assert_eq!(asked(&mut t, quest), off, "nothing without the first");
    t.desk.give_pc_games_to(lap, false);
    t.desk.give_games_to(lap, true);
    assert_eq!(asked(&mut t, quest), off);
    assert_eq!(told(&mut t, quest), Some(PcSays::Not(No::Off)));
    t.desk.give_pc_games_to(lap, true);
    assert_eq!(told(&mut t, quest), Some(PcSays::Ask));
    let l = asked(&mut t, quest).unwrap();
    assert_eq!((paths(&l), l.main.as_str()), (vec!["Quest/data/a.pak", "Quest/bin/quest"], "Quest/bin/quest"));
    assert!(matches!(l.entries[1].what, What::File { program: true, .. }));
    assert_eq!(t.desk.sharing.given.lock()[&lap].files.len(), 2, "this PC's player sees what goes");
    // Switched off, no further piece goes, and emulated games still may.
    let piece = |t: &mut Two| {
        let first = Want { file: 0, from: 0, size: 5 };
        let said = t.lap.asker(pc(&t.lap).id).unwrap().pieces(l.list.clone(), vec![first]);
        said.recv_timeout(Duration::from_secs(20)).unwrap().unwrap().remove(0)
    };
    assert_eq!(piece(&mut t), Ok(Some(b"a.pak".to_vec())));
    t.desk.give_pc_games_to(lap, false);
    assert_eq!(piece(&mut t), Err(Not::No(No::Off)));
    let rom = super::super::tests::rom_here(&mut t.desk, "Rom", "sony_playstation", &["ps1/q.chd"]);
    assert!(asked(&mut t, rom).is_ok());
    assert_eq!(told(&mut t, rom), None);
}

#[test]
fn the_folder_a_game_is_in_decides() {
    let mut t = both_allowed();
    for (name, program, no) in [
        ("Loose", "Downloads/loose", No::FolderWide),
        ("First", "Games/Two/first", No::FolderShared),
        ("Second", "Games/Two/second", No::FolderShared),
        ("In Steam", "lib/steamapps/common/X/x", No::FolderStore),
        ("In Wine", "wine/drive_c/X/x", No::FolderPrefix),
        ("In Steam's", "lib/steamapps/compatdata/7/pfx/drive_c/X/x.exe", No::FolderPrefix),
        ("With Wine", "Games/With Wine/x", No::FolderPrefix),
        ("Of GOG", "Games/G/x", No::FolderStore),
    ] {
        let g = by_hand(&mut t.desk, name, program);
        if name == "First" {
            by_hand(&mut t.desk, "Second", "Games/Two/second");
        }
        put(&t.desk, "Games/With Wine/prefix/drive_c/x", b"x");
        let gog = t.desk.paths.home.join("Games/G");
        game(&mut t.desk, Source::Gog, "123", "Its shop's", LaunchSpec::Url("heroic://x".into()), &gog);
        assert_eq!(asked(&mut t, g), Err(Not::No(no)), "{name}");
    }
    // The player set another folder, which isn't the game's.
    let g = by_hand(&mut t.desk, "Set", "Games/Set/Client/set");
    put(&t.desk, "Games/Set/a.pak", b"x");
    let set = |t: &mut Two, dir: &str| {
        let dir = t.desk.paths.home.join(dir);
        let edits = crate::model::UserEdits { install_dir: Some(dir), folder_chosen: true, ..Default::default() };
        t.desk.db.set_edits(g, &edits).unwrap();
        t.desk.reload_library();
    };
    set(&mut t, "Games/With Wine");
    assert_eq!(asked(&mut t, g), Err(Not::No(No::FolderUnclear)));
    set(&mut t, "Games/Set");
    assert_eq!(paths(&asked(&mut t, g).unwrap()), ["Set/a.pak", "Set/Client/set"]);
    // Not a game that is copied at all.
    let other = id(&t.desk, "Racer");
    assert_eq!(told(&mut t, other), None);
    assert_eq!(asked(&mut t, other), Err(Not::No(No::NotThere)));
}

/// What the launchers have of a game's program and folder.
#[test]
fn launchers_games_are_found_by_their_own_files() {
    let mut t = both_allowed();
    let exe = put(&t.desk, "Games/Red Lantern/bin/x64/f.exe", b"MZ");
    put(&t.desk, "Games/Red Lantern/f.pak", b"x");
    let list = serde_json::json!([{"gameid": "f", "title": "F", "path": exe, "prefix": "", "runner": ""}]);
    put(&t.desk, ".local/share/faugus-launcher/games.json", list.to_string().as_bytes());
    let faugus = command(Path::new("faugus-launcher"), &["--game", "f"]);
    let f = game(&mut t.desk, Source::Faugus, "f", "Red Lantern", faugus, exe.parent().unwrap());
    let l = asked(&mut t, f).unwrap();
    assert_eq!(
        (paths(&l), l.main.as_str()),
        (vec!["Red Lantern/f.pak", "Red Lantern/bin/x64/f.exe"], "Red Lantern/bin/x64/f.exe")
    );

    let exe = put(&t.desk, "Games/Blue Lantern/Client/l", ELF);
    put(&t.desk, "Games/Blue Lantern/l.pak", b"x");
    let db = put(&t.desk, ".local/share/lutris/pga.db", b"");
    fs::remove_file(&db).unwrap();
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, directory TEXT, configpath TEXT, runner TEXT,
            service TEXT, service_id TEXT)",
    )
    .unwrap();
    let dir = t.desk.paths.home.join("Games/Blue Lantern");
    for (id, runner, service) in [(1, "linux", ""), (2, "linux", "egs"), (3, "dosbox", "")] {
        let row = "INSERT INTO games VALUES (?1, 'L', 'l', ?2, 'l-1', ?3, ?4, '5')";
        c.execute(row, rusqlite::params![id, dir.to_str().unwrap(), runner, service]).unwrap();
    }
    let yml = format!("game:\n  exe: {}\n  args: -window\n", exe.display());
    put(&t.desk, ".local/share/lutris/games/l-1.yml", yml.as_bytes());
    let url = |id: i64| LaunchSpec::Url(format!("lutris:rungameid/{id}"));
    let l1 = game(&mut t.desk, Source::Lutris, "1", "Blue Lantern", url(1), &dir);
    let l = asked(&mut t, l1).unwrap();
    assert_eq!(
        (paths(&l), l.main.as_str()),
        (vec!["Blue Lantern/l.pak", "Blue Lantern/Client/l"], "Blue Lantern/Client/l")
    );
    assert!(l.options);
    for (id, no) in [("2", No::FolderStore), ("3", No::FolderUnclear), ("9", No::FolderUnclear)] {
        let g = game(&mut t.desk, Source::Lutris, id, &format!("Lutris {id}"), url(id.parse().unwrap()), &dir);
        assert_eq!(asked(&mut t, g), Err(Not::No(no)), "{id}");
    }
}

/// What an installer put into a prefix of Faugus: that folder goes, and nothing around it. Its settings program is an
/// entry of its own there.
#[test]
fn a_game_in_a_prefix_goes_without_the_prefix() {
    let mut t = both_allowed();
    let at = "Faugus/football/drive_c";
    let own = format!("{at}/Program Files (x86)/SP Football 2026");
    let exe = put(&t.desk, &format!("{own}/FB_2026.exe"), b"MZ");
    let settings = put(&t.desk, &format!("{own}/Settings.exe"), b"MZ");
    put(&t.desk, &format!("{own}/data/a.pak"), b"x");
    for other in
        ["../user.reg", "../system.reg", "users/me/Documents/x.txt", "windows/x.dll", "Program Files/Other/o.exe"]
    {
        put(&t.desk, &format!("{at}/{other}"), b"private");
    }
    let of =
        |id: &str, exe: &Path| serde_json::json!({"gameid": id, "title": id, "path": exe, "prefix": "", "runner": ""});
    let list = serde_json::json!([of("f", &exe), of("s", &settings)]);
    put(&t.desk, ".local/share/faugus-launcher/games.json", list.to_string().as_bytes());
    let mut add = |id: &str, name: &str| {
        let launch = command(Path::new("faugus-launcher"), &["--game", id]);
        game(&mut t.desk, Source::Faugus, id, name, launch, exe.parent().unwrap())
    };
    let (football, its_settings) = (add("f", "Football 2026"), add("s", "Football 2026 Settings"));
    let l = asked(&mut t, football).unwrap();
    let mut all = paths(&l);
    all.sort_unstable();
    let its = ["FB_2026.exe", "Settings.exe", "data/a.pak"].map(|p| format!("SP Football 2026/{p}"));
    assert_eq!((all, l.main.as_str()), (its.iter().map(String::as_str).collect(), its[0].as_str()));
    assert!(l.kept.is_empty());
    // The settings alone are no game.
    assert_eq!(asked(&mut t, its_settings), Err(Not::No(No::FolderShared)));
    // With a store's launcher beside it, nobody can tell whose it is.
    put(&t.desk, &format!("{at}/Program Files (x86)/Battle.net/x"), b"x");
    assert_eq!(asked(&mut t, football), Err(Not::No(No::FolderBesideStore)));
}

#[test]
fn saves_and_what_lodestar_changed_stay() {
    let mut t = Two::new(&GAMES[1..], GAMES);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    t.desk.give_pc_games_to(lap, true);
    // The list knows where this one saves: in its own folder.
    let entry = Entry {
        name: GAMES[0].1.into(),
        files: vec![FileEntry { path: "<base>/saves".into(), tags: vec!["save".into()], when: vec![] }],
        ..Default::default()
    };
    let list = Data { games: vec![entry], ..Default::default() };
    let at = manifest::dir(&t.desk.paths.cache_dir).join("manifest.json");
    fs::write(at, serde_json::to_vec(&list).unwrap()).unwrap();
    let quest = by_hand(&mut t.desk, GAMES[0].1, "Games/Quest/quest");
    put(&t.desk, "Games/Quest/saves/1.sav", b"progress");
    put(&t.desk, "Games/Quest/net.ini", b"token=a8f3Kd93jfLs02mXq7Zt");
    let l = asked(&mut t, quest).unwrap();
    assert_eq!(paths(&l), ["Quest/quest", "Quest/saves"], "the folder is there, and empty");
    let kept: Vec<_> = l.kept.iter().map(|k| (k.path.as_str(), k.why)).collect();
    assert_eq!(kept, [("Quest/net.ini", Why::Login), ("Quest/saves/1.sav", Why::Save)]);
}

/// Bottles only knows the folder the program is in.
#[test]
fn a_game_of_bottles_goes_whole() {
    let mut t = both_allowed();
    let exe = put(&t.desk, "Games/Old Lantern/bin/x64/b.exe", b"MZ");
    put(&t.desk, "Games/Old Lantern/b.pak", b"x");
    let at = ".local/share/bottles";
    put(
        &t.desk,
        &format!("{at}/library.yml"),
        b"abc:\n  bottle:\n    name: Games\n    path: Games\n  id: b1\n  name: B\n",
    );
    let bottle = format!("External_Programs:\n  b1:\n    id: b1\n    name: B\n    path: {}\n", exe.display());
    put(&t.desk, &format!("{at}/bottles/Games/bottle.yml"), bottle.as_bytes());
    let launch = command(Path::new("bottles-cli"), &["run"]);
    let b = game(&mut t.desk, Source::Bottles, "abc", "Old Lantern", launch, exe.parent().unwrap());
    let l = asked(&mut t, b).unwrap();
    assert_eq!(
        (paths(&l), l.main.as_str()),
        (vec!["Old Lantern/b.pak", "Old Lantern/bin/x64/b.exe"], "Old Lantern/bin/x64/b.exe")
    );
}

/// Add Game keeps a script that isn't marked as a program with the shell in front.
#[test]
fn a_script_is_whats_after_the_shell() {
    let mut t = both_allowed();
    let script = put(&t.desk, "Games/Script/start.sh", b"#!/bin/sh\n");
    let shell = command(Path::new("/bin/bash"), &[script.to_str().unwrap()]);
    let s = game(&mut t.desk, Source::Manual, "s", "Script", shell, script.parent().unwrap());
    let l = asked(&mut t, s).unwrap();
    assert_eq!((paths(&l), l.main.as_str()), (vec!["Script/start.sh"], "Script/start.sh"));
    assert_eq!((l.options, l.made_for), (false, None));
    assert!(matches!(l.entries[0].what, What::File { program: true, .. }));
}

/// The other PC hears that there are start options, and not one letter of them.
#[test]
fn start_options_are_only_said_to_be_there() {
    let mut t = both_allowed();
    let elf = |machine: u8| [b"\x7fELF\x02\x01\x01".to_vec(), vec![0; 11], vec![machine, 0]].concat();
    let g = by_hand(&mut t.desk, "Quest by hand", "Games/Quest/quest");
    let program = put(&t.desk, "Games/Quest/quest", &elf(183));
    let l = asked(&mut t, g).unwrap();
    assert_eq!((l.options, l.made_for.as_deref()), (false, Some("aarch64")));
    let over = crate::model::LaunchOverride { options: "SECRET=hunter2 %command%".into(), ..Default::default() };
    t.desk.db.set_launch_override(g, Some(&over)).unwrap();
    t.desk.reload_library();
    let l = asked(&mut t, g).unwrap();
    assert!(l.options && !format!("{l:?}").contains("hunter2"));
    let with = command(&program, &["-login", "hunter2"]);
    let g = game(&mut t.desk, Source::Manual, "other", "Quest with arguments", with, program.parent().unwrap());
    t.desk.db.delete(id(&t.desk, "Quest by hand")).unwrap();
    t.desk.reload_library();
    let l = asked(&mut t, g).unwrap();
    assert!(l.options && !format!("{l:?}").contains("hunter2"));
}

/// Starting them on another PC takes more than their files, so they say so instead of "it isn't clear".
#[test]
fn java_games_have_a_reason_of_their_own() {
    let mut t = both_allowed();
    let jar = put(&t.desk, "Games/J/quest.jar", b"PK");
    let own = put(&t.desk, "Games/J/jre/bin/java", ELF);
    let (dir, jar) = (jar.parent().unwrap().to_path_buf(), jar.to_str().unwrap().to_string());
    for (name, program, args) in [
        ("Java", "/usr/bin/java", vec!["-Xmx2G", "-jar", &jar]),
        ("By its name", "java", vec!["-jar", &jar]),
        ("Its own", own.to_str().unwrap(), vec!["-cp", &jar, "Main"]),
        ("With a wrapper", "gamemoderun", vec!["java", "-jar", &jar]),
        ("The file itself", &jar, vec![]),
    ] {
        let g = game(&mut t.desk, Source::Manual, name, name, command(Path::new(program), &args), &dir);
        assert_eq!(told(&mut t, g), Some(PcSays::Not(No::Java)), "{name}");
        assert_eq!(asked(&mut t, g), Err(Not::No(No::Java)), "{name}");
    }
    let lap = pc(&t.desk).id;
    t.desk.give_pc_games_to(lap, false);
    let g = id(&t.desk, "Java");
    assert_eq!(told(&mut t, g), Some(PcSays::Not(No::Off)));
}

/// An AppImage lies in a folder with others, and is all there is of the game.
#[test]
fn an_appimage_goes_alone() {
    let mut t = both_allowed();
    let mut image = ELF.to_vec();
    image.extend([0; 1]);
    image.extend(b"AI\x02");
    let g = by_hand(&mut t.desk, "Image", "Applications/Image-1.2.AppImage");
    put(&t.desk, "Applications/Image-1.2.AppImage", &image);
    put(&t.desk, "Applications/other", b"x");
    let l = asked(&mut t, g).unwrap();
    assert_eq!(paths(&l), ["Image-1.2/Image-1.2.AppImage"]);
}

/// A Lodestar from before says and asks nothing of this.
#[test]
fn an_older_lodestar_shows_none() {
    let old = r#"{"told":{"id":1,"name":"Q","source":"manual","installed":true},"size":5}"#;
    let shown: crate::sharing::games::Shown = serde_json::from_str(old).unwrap();
    assert_eq!(shown.pc, None);
    let new = crate::sharing::games::Shown { pc: Some(PcSays::Not(No::FolderStore)), ..shown };
    let text = serde_json::to_string(&new).unwrap();
    assert_eq!(serde_json::from_str::<crate::sharing::games::Shown>(&text).unwrap(), new);
}

/// Python isn't copied, and to say "set its folder" would lead nowhere.
#[test]
fn a_game_another_program_runs_says_so() {
    let mut t = both_allowed();
    let main = put(&t.desk, "Games/Snake/main.py", b"import snake\n");
    let launch = command(Path::new("/usr/bin/python3"), &[main.to_str().unwrap()]);
    let g = game(&mut t.desk, Source::Manual, "snake", "Snake", launch, main.parent().unwrap());
    assert_eq!(asked(&mut t, g), Err(Not::No(No::Another)));
    // One that says itself what runs it is a script like any other.
    fs::write(&main, b"#!/usr/bin/env python3\nimport snake\n").unwrap();
    assert_eq!(asked(&mut t, g).map(|l| l.main).as_deref(), Ok("Snake/main.py"));
}
