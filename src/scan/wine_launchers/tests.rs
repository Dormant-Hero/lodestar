//! Tests for the Wine-prefix store launchers. Fixture: tests/fixtures/wine/home.

use super::battlenet::{Install, Wire, decode_product_db, fields, product_info};
use super::ea::*;
use super::stores::*;
use super::*;
use crate::scan::winprefix::Runner;
use std::path::Path;

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    crate::scan::winprefix::tests::fixture_home()
}

fn ids(v: &[Found]) -> Vec<(Source, String, String)> {
    v.iter().map(|f| (f.source, f.id.clone(), f.name.clone())).collect()
}

fn s(src: Source, id: &str, name: &str) -> (Source, String, String) {
    (src, id.into(), name.into())
}

// ---------------------------------------------------------------------------------------------
// Protobuf

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = vec![];
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

fn ln(field: u32, b: &[u8]) -> Vec<u8> {
    let mut v = varint((field as u64) << 3 | 2);
    v.extend(varint(b.len() as u64));
    v.extend_from_slice(b);
    v
}

/// Battle.net's list with one game in `folder`; `far`: how much of it is loaded, its size and what is left.
pub(crate) fn product_db(uid: &str, folder: &str, installed: bool, far: (f64, u64, u64)) -> Vec<u8> {
    let number = |field: u64, v: u64| [varint(field << 3), varint(v)].concat();
    let part = [varint(2 << 3 | 1), far.0.to_le_bytes().to_vec()].concat();
    let far = [part, number(4, far.1), number(5, far.2)].concat();
    let state = [ln(1, &number(1, installed.into())), ln(4, &far)].concat();
    let uid = ln(1, uid.as_bytes());
    ln(1, &[uid.clone(), [&[0x12], &uid[1..]].concat(), ln(3, &ln(1, folder.as_bytes())), ln(4, &state)].concat())
}

#[test]
fn protobuf_wire_format() {
    let mut msg = varint(1 << 3); // field 1 varint
    msg.extend(varint(300));
    msg.extend(varint(2 << 3 | 1)); // fixed64
    msg.extend(7u64.to_le_bytes());
    msg.extend(varint(3 << 3 | 5)); // fixed32
    msg.extend(9u32.to_le_bytes());
    msg.extend(ln(4, b"hi"));
    let f = fields(&msg).unwrap();
    assert_eq!(f, vec![(1, Wire::Varint(300)), (2, Wire::Fixed64(7)), (3, Wire::Fixed32(9)), (4, Wire::Bytes(b"hi"))]);
    // Truncated length, truncated varint, groups, field 0: rejected, never a panic.
    assert!(fields(&[0x0a, 0x05, b'a']).is_none());
    assert!(fields(&[0x08, 0xff]).is_none());
    assert!(fields(&[0x0b]).is_none());
    assert!(fields(&[0x00, 0x00]).is_none());
    assert!(fields(&[0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]).is_none());
    assert_eq!(fields(&[]), Some(vec![]));
}

#[test]
fn decodes_product_db() {
    let (_t, home) = fixture();
    let bytes = std::fs::read(home.join("Faugus/battlenet/drive_c/ProgramData/Battle.net/Agent/product.db")).unwrap();
    let v = decode_product_db(&bytes).unwrap();
    let codes: Vec<(&str, &str, Option<bool>)> =
        v.iter().map(|i| (i.uid.as_str(), i.product_code.as_str(), i.installed)).collect();
    assert_eq!(
        codes,
        vec![
            ("agent", "agent", Some(true)),
            ("battle.net", "bna", Some(true)),
            ("prometheus", "pro", Some(true)),
            ("fenris", "Fen", Some(true)),
            ("hs_beta", "WTCG", Some(true)),
            ("s2", "S2", Some(false)),
            ("zzz", "ZZZ", Some(true)),
        ]
    );
    assert_eq!(v[2].install_path, "C:/Program Files (x86)/Overwatch");
    assert_eq!(product_info(&v[2]), ("Pro".into(), Some("Overwatch 2")));
    assert_eq!(product_info(&v[4]), ("WTCG".into(), Some("Hearthstone")));
    assert_eq!(product_info(&v[6]), ("ZZZ".into(), None));
    // A minimal install with only uid + code + settings.
    let mut inst = ln(1, b"wow");
    inst.extend(ln(2, b"wow"));
    inst.extend(ln(3, &ln(1, b"C:/WoW")));
    let one = decode_product_db(&ln(1, &inst)).unwrap();
    assert_eq!(
        one,
        vec![Install {
            uid: "wow".into(),
            product_code: "wow".into(),
            install_path: "C:/WoW".into(),
            ..Default::default()
        }]
    );
    assert_eq!(product_info(&one[0]).0, "WoW");
    // Not protobuf at all → error; a broken install inside a good message → skipped.
    assert!(decode_product_db(b"\xff\xff\xff").is_err());
    assert_eq!(decode_product_db(&ln(1, &[0x0a, 0x09])).unwrap(), vec![]);
}

// ---------------------------------------------------------------------------------------------
// Per launcher

#[test]
fn battlenet_games() {
    let (_t, home) = fixture();
    let pfx = home.join("Faugus/battlenet");
    let (gone, v): (Vec<_>, Vec<_>) =
        battlenet::scan(&pfx).unwrap().into_iter().partition(|f| f.loading == Loading::Left);
    assert_eq!(ids(&gone), [s(Source::BattleNet, "S2", "StarCraft II")], "in the list as not installed");
    assert_eq!(
        ids(&v),
        vec![
            s(Source::BattleNet, "Pro", "Overwatch 2"),
            s(Source::BattleNet, "Fen", "Diablo IV"),
            s(Source::BattleNet, "ZZZ", "Mystery Game"),
        ]
    );
    assert_eq!(v[0].exe, pfx.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe"));
    assert_eq!(v[0].args, vec!["--exec=launch Pro".to_string()]);
    assert_eq!(v[1].install_dir, pfx.join("drive_c/Program Files (x86)/Diablo IV"));
    // No client → nothing; no product.db → nothing; garbage product.db → error.
    std::fs::remove_file(pfx.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe")).unwrap();
    assert!(battlenet::scan(&pfx).unwrap().is_empty());
    assert!(battlenet::scan(&home.join("Games/plain")).unwrap().is_empty());
    std::fs::write(pfx.join("drive_c/ProgramData/Battle.net/Agent/product.db"), b"\xff\xff").unwrap();
    assert!(battlenet::scan(&pfx).is_err());
}

/// Battle.net's list names a game from the start of its download, as not installed. That it loads,
/// the Agent's own log of updates says.
#[test]
fn a_battle_net_game_loads_until_the_list_says_it_is_installed() {
    let t = tempfile::tempdir().unwrap();
    let (pfx, c) = (t.path(), t.path().join("drive_c"));
    let agent = c.join("ProgramData/Battle.net/Agent");
    std::fs::create_dir_all(agent.join("Agent.9886/Logs")).unwrap();
    std::fs::create_dir_all(c.join("Program Files (x86)/Battle.net")).unwrap();
    std::fs::write(c.join("Program Files (x86)/Battle.net/Battle.net.exe"), "").unwrap();
    let list_far = |installed: bool, far: (f64, u64, u64)| {
        std::fs::write(agent.join("product.db"), product_db("s1", "C:/Games/StarCraft", installed, far)).unwrap();
    };
    let list = |installed: u64| list_far(installed == 1, (0.0, 0, 0));
    let found = || battlenet::scan(pfx).unwrap().into_iter().map(|f| (f.id, f.name, f.loading)).collect::<Vec<_>>();
    let is = |l: Loading| vec![("S1".to_string(), "StarCraft".to_string(), l)];
    list(0);
    assert_eq!(found(), is(Loading::Left), "nothing says that it loads");
    // Paused before Battle.net was started anew: its new log doesn't say a word.
    list_far(false, (0.19159794658077106, 5_741_742_039, 4_721_141_888));
    assert_eq!(found(), is(Loading::Yes));
    list(0);
    let log = |name: &str, text: &str| std::fs::write(agent.join("Agent.9886/Logs").join(name), text).unwrap();
    log("AgentUpdate-1.log", "[I 2026-12-31 13:32:00.0973] agent Update Progress - 1.0000 (1.0000)\n");
    assert_eq!(found(), is(Loading::Left), "the Agent itself");
    // The big log is never opened: a folder in its place would fail the reading.
    std::fs::create_dir(agent.join("Agent.9886/Logs/Agent-20261231.log")).unwrap();
    log("AgentUpdate-1.log", "[I 2026-12-31 13:34:28.0561] s1 Update Progress - 0.0193 (0.0193)\n");
    assert_eq!(found(), is(Loading::Yes));
    list(1);
    assert_eq!(found(), [], "installed, but its folder isn't there");
    std::fs::create_dir_all(c.join("Games/StarCraft")).unwrap();
    assert_eq!(found(), is(Loading::No));
}

#[test]
fn ubisoft_ea_rockstar_games() {
    let (_t, home) = fixture();
    let pfx = home.join("Games/ubisoft");
    let p = PrefixData::new(&pfx);
    let ubi = ubisoft(&p);
    assert_eq!(
        ids(&ubi),
        vec![s(Source::Ubisoft, "5595", "Far Cry 6"), s(Source::Ubisoft, "635", "Assassin's Creed Origins")]
    );
    assert_eq!(ubi[1].exe, pfx.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe"));
    assert_eq!(ubi[1].args, vec!["uplay://launch/635/0".to_string()]);
    assert_eq!(
        ubi[1].install_dir,
        pfx.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Assassin's Creed Origins")
    );

    let e = ea(&p);
    assert_eq!(
        ids(&e),
        vec![
            s(Source::Ea, "Origin.OFR.50.0000557", "Battlefield 1"),
            s(Source::Ea, "196749", "Mass Effect Legendary Edition"),
        ]
    );
    assert_eq!(e[0].exe, pfx.join("drive_c/Program Files/Electronic Arts/EA Desktop/EA Desktop/EADesktop.exe"));
    assert_eq!(e[0].args, vec!["origin2://game/launch?offerIds=Origin.OFR.50.0000557&autoDownload=1".to_string()]);

    let r = rockstar(&p);
    assert_eq!(
        ids(&r),
        vec![s(Source::Rockstar, "gta5", "Grand Theft Auto V"), s(Source::Rockstar, "mp3", "Max Payne 3")]
    );
    assert_eq!(r[0].exe, pfx.join("drive_c/Program Files/Rockstar Games/Launcher/Launcher.exe"));
    assert_eq!(
        r[0].args,
        vec!["-launchTitleInFolder".to_string(), "C:\\Program Files\\Rockstar Games\\Grand Theft Auto V".into()]
    );
    // Prefixes without these launchers don't even read the registry.
    let plain = PrefixData::new(&home.join("Games/plain"));
    assert!(ubisoft(&plain).is_empty() && ea(&plain).is_empty() && rockstar(&plain).is_empty());
    assert!(plain.system.get().is_none());
}

#[test]
fn a_ubisoft_game_loads_until_its_uninstall_entry_is_there() {
    let (_t, home) = fixture();
    let pfx = home.join("Games/ubisoft");
    let loading =
        |v: &[Found]| -> Vec<String> { v.iter().filter(|f| f.loading != Loading::No).map(|f| f.id.clone()).collect() };
    // 635 has the entry, 5595 doesn't.
    let (mut found, _) = scan_prefix(&pfx);
    assert_eq!(loading(&found), ["5595"]);
    let app = |at: &Path| Proc {
        cmdline: vec!["C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\upc.exe".into()],
        env: vec![("WINEPREFIX".into(), at.display().to_string())],
        ..Default::default()
    };
    assert_eq!(settle(&pfx, &mut found, || vec![app(&pfx)]), [Source::Ubisoft]);
    assert_eq!(loading(&found), ["5595"], "Ubisoft Connect is open there");
    assert_eq!(settle(&pfx, &mut found, || vec![app(&home.join("Games/other"))]), []);
    assert_eq!(found.iter().find(|f| f.id == "5595").unwrap().loading, Loading::Closed);
    found.retain(|f| f.loading == Loading::No);
    assert_eq!(settle(&pfx, &mut found, || panic!("nothing loads, nobody is asked")), []);
}

#[test]
fn ea_files() {
    let d = parse_installerdata(
        "<DiPManifest><contentIDs><contentID> 71867 </contentID></contentIDs><gameTitles>\
         <gameTitle locale=\"fr_FR\">Jeu®</gameTitle></gameTitles></DiPManifest>",
    );
    assert_eq!(d, InstallerData { content_ids: vec!["71867".into()], title: Some("Jeu".into()), launcher: None });
    assert_eq!(parse_installerdata("not xml"), InstallerData::default());
    assert_eq!(
        parse_mfst("?id=OFB-EAST%3a109552677&dipinstallpath=C%3a%5cGames%5cX%5c&x=%zz%"),
        Some(("OFB-EAST:109552677".into(), Some("C:\\Games\\X\\".into())))
    );
    assert_eq!(parse_mfst("?currentstate=kReadyToStart"), None);
    assert_eq!(clean_title("Battlefield™  2042"), "Battlefield 2042");
}

#[test]
fn riot_and_hoyoplay_games() {
    let (_t, home) = fixture();
    let pfx = home.join(".local/share/bottles/bottles/Riot");
    let r = riot_hoyo::riot(&PrefixData::new(&pfx));
    assert_eq!(
        ids(&r),
        vec![
            s(Source::Riot, "league_of_legends", "League of Legends"),
            s(Source::Riot, "valorant", "VALORANT"),
            s(Source::Riot, "bacon", "Legends of Runeterra"),
        ]
    );
    assert_eq!(r[0].exe, pfx.join("drive_c/Riot Games/Riot Client/RiotClientServices.exe"));
    assert_eq!(r[1].args, vec!["--launch-product=valorant".to_string(), "--launch-patchline=live".into()]);
    assert_eq!(r[1].install_dir, pfx.join("drive_c/Riot Games/VALORANT/live"));

    let pfx = home.join("Games/Heroic/Prefixes/default/HoYo/pfx");
    let h = riot_hoyo::hoyoplay(&PrefixData::new(&pfx));
    assert_eq!(
        ids(&h),
        vec![
            s(Source::HoYoPlay, "hk4e_global", "Genshin Impact"),
            s(Source::HoYoPlay, "nap_global", "Zenless Zone Zero"),
            s(Source::HoYoPlay, "hkrpg_global", "Honkai: Star Rail"),
        ]
    );
    let hy = pfx.join("drive_c/Program Files/HoYoPlay");
    assert_eq!(h[0].exe, hy.join("games/Genshin Impact game/GenshinImpact.exe"));
    assert_eq!(h[1].exe, hy.join("launcher.exe")); // game exe missing → the launcher
    assert!(h.iter().all(|f| f.args.is_empty()));
}

// ---------------------------------------------------------------------------------------------
// Whole scan

#[test]
fn scan_all_prefixes() {
    let (_t, home) = fixture();
    let ctx = crate::scan::winprefix::tests::ctx(&home);
    let mut games = scan(&ctx).unwrap();
    // What a store only names as not installed comes last.
    let left = games.pop().unwrap();
    assert_eq!((left.source_id.as_str(), left.loading, left.installed), ("S2", Loading::Left, false));
    let got: Vec<(Source, &str)> = games.iter().map(|g| (g.source, g.source_id.as_str())).collect();
    let steam_pfx = home.join(".local/share/Steam/steamapps/compatdata/3000000001/pfx");
    let dup = format!("Pro@{}", winprefix::prefix_hash(&steam_pfx));
    assert_eq!(
        got,
        vec![
            (Source::BattleNet, "Pro"),
            (Source::BattleNet, "Fen"),
            (Source::BattleNet, "ZZZ"),
            (Source::Ea, "Origin.OFR.50.0000557"),
            (Source::Ea, "196749"),
            (Source::Ubisoft, "5595"),
            (Source::Ubisoft, "635"),
            (Source::Rockstar, "gta5"),
            (Source::Rockstar, "mp3"),
            (Source::Riot, "league_of_legends"),
            (Source::Riot, "valorant"),
            (Source::Riot, "bacon"),
            (Source::HoYoPlay, "hk4e_global"),
            (Source::HoYoPlay, "nap_global"),
            (Source::HoYoPlay, "hkrpg_global"),
            (Source::BattleNet, dup.as_str()),
        ]
    );
    for g in &games {
        assert!(g.installed && g.platform.as_deref() == Some("windows"), "{}", g.name);
        assert!(g.install_dir.as_ref().is_some_and(|d| d.is_dir()), "{}", g.name);
        // Every launcher game goes through Lodestar's store-client helper (client_launch.rs):
        // a request handed over through a new umu-run never reaches a running client.
        let Some(LaunchSpec::Command { program, args, env, .. }) = &g.launch else { panic!("{}", g.name) };
        assert_eq!(program, crate::client_launch::SELF_PROGRAM, "{}", g.name);
        assert!(env.is_empty(), "{}: {env:?}", g.name);
        let a = helper(args);
        assert!(a.prefix.join("drive_c").is_dir(), "{}: {:?}", g.name, a.prefix);
        assert!(a.exe.is_file(), "{}: {:?}", g.name, a.exe);
        match g.source {
            Source::BattleNet => {
                assert_eq!(a.kind, crate::client_launch::Kind::BattleNet);
                // A copy in a second prefix has `@<prefix hash>` in its id; the code stays plain.
                assert_eq!(a.code, g.source_id.split('@').next().unwrap_or_default(), "{args:?}");
            }
            Source::Ea if a.kind == crate::client_launch::Kind::Ea => assert!(!a.ids.is_empty()),
            src => {
                assert_eq!(a.kind, crate::client_launch::Kind::Generic, "{}", g.name);
                assert_eq!(Some(a.client.as_str()), crate::client_launch::client_name(src), "{}", g.name);
            }
        }
    }
    // Wine runner from Lutris for the Ubisoft prefix; the link goes to Ubisoft Connect.
    let ac = games.iter().find(|g| g.source_id == "635").unwrap();
    let a = launch_helper(ac);
    assert_eq!(
        a.runner,
        crate::scan::winprefix::Runner::Wine {
            path: home.join(".local/share/lutris/runners/wine/wine-ge-8-26-x86_64/bin/wine")
        }
    );
    assert_eq!(a.args, vec!["uplay://launch/635/0".to_string()]);
    assert_eq!(a.prefix, home.join("Games/ubisoft"));
    assert!(!a.exe_is_game);
    assert_eq!(a.exe.file_name().unwrap(), "UbisoftConnect.exe");
    // Proton (Heroic, pfx layout); HoYoPlay games start their own exe.
    let gi = games.iter().find(|g| g.source_id == "hk4e_global").unwrap();
    let a = launch_helper(gi);
    assert!(
        matches!(&a.runner, crate::scan::winprefix::Runner::Proton { path } if path.ends_with("Fixture-Proton")),
        "{:?}",
        a.runner
    );
    assert!(a.prefix.starts_with(home.join("Games/Heroic/Prefixes/default/HoYo")), "{:?}", a.prefix);
    assert!(a.exe_is_game);
    assert_eq!(a.client, "hoyoplay");
}

fn helper(args: &[String]) -> crate::client_launch::Args {
    assert_eq!(args[0], "--client-launch", "{args:?}");
    let kind = crate::client_launch::Kind::parse(&args[1]).unwrap();
    crate::client_launch::parse_kind_args(kind, &mut args[2..].iter().cloned()).unwrap()
}

fn launch_helper(g: &ScannedGame) -> crate::client_launch::Args {
    let Some(LaunchSpec::Command { args, .. }) = &g.launch else { panic!("{}", g.name) };
    helper(args)
}

#[test]
fn launcher_for_install_uninstall() {
    let (_t, home) = fixture();
    let ctx = crate::scan::winprefix::tests::ctx(&home);
    let Some(LaunchSpec::Command { args, .. }) = launcher_command(&ctx, Source::Ubisoft, "635", None) else { panic!() };
    let a = helper(&args);
    assert_eq!((a.kind, a.client.as_str()), (crate::client_launch::Kind::Open, "ubisoft"));
    assert_eq!(
        a.exe,
        home.join("Games/ubisoft/drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe")
    );
    assert!(a.args.is_empty(), "no game is asked for");
    // The copy in the second prefix opens that prefix's client.
    let steam_pfx = home.join(".local/share/Steam/steamapps/compatdata/3000000001/pfx");
    let id = format!("Pro@{}", winprefix::prefix_hash(&steam_pfx));
    let Some(LaunchSpec::Command { args, .. }) = launcher_command(&ctx, Source::BattleNet, &id, None) else { panic!() };
    assert!(args.iter().any(|a| a.starts_with(&*steam_pfx.to_string_lossy())), "{args:?}");
    // … also when that one has the plain id: the folder it is started in counts.
    let Some(LaunchSpec::Command { args, .. }) = launcher_command(&ctx, Source::BattleNet, "Pro", Some(&steam_pfx))
    else {
        panic!()
    };
    assert_eq!(helper(&args).prefix, steam_pfx);
    assert!(launcher_command(&ctx, Source::Ea, "nope", None).is_none());
    let ls: Vec<Source> = launchers_in(&home.join("Games/ubisoft")).into_iter().map(|(s, _)| s).collect();
    assert_eq!(ls, vec![Source::Ea, Source::Ubisoft, Source::Rockstar]);
}

#[test]
fn missing_everything_is_empty() {
    let t = tempfile::tempdir().unwrap();
    assert!(scan(&crate::scan::desktop::test_support::ctx(t.path())).unwrap().is_empty());
    let _ = Runner::Unknown;
}

/// The raw-header pre-check never drops a key `wanted_key` keeps (every fixture hive, plus
/// hand-written headers in both cases and with / without Wow6432Node).
#[test]
fn raw_prefilter_keeps_every_wanted_key() {
    use crate::scan::winprefix::registry::Registry;
    let extra = "WINE REGISTRY Version 2\n\n\
        [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher] 1\n\"InstallDir\"=\"C:\\\\x\"\n\n\
        [SOFTWARE\\\\EA Games\\\\Battlefield 1] 1\n\"Install Dir\"=\"C:\\\\bf1\"\n\n\
        [Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\Uplay Install 635] 1\n\"InstallLocation\"=\"C:\\\\ac\"\n\n\
        [Software\\\\Cognosphere\\\\HYP\\\\1_0\\\\hk4e_global] 1\n\"GameInstallPath\"=\"C:\\\\g\"\n\n\
        [Software\\\\Classes\\\\.exe] 1\n@=\"exefile\"\n\n\
        [Software\\\\Origin] 1\n\"ClientPath\"=\"C:\\\\o\"\n\n\
        [Software\\\\Maxis\\\\The Sims 4] 1\n\"Install Dir\"=\"C:\\\\s\"\n\n\
        [Software\\\\Maxis\\\\The Sims 4\\\\InstallOptSelect] 1\n@=\"1\"\n\n\
        [Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\{GUID}] 1\n\"InstallLocation\"=\"C:\\\\s\"\n";
    let (_tmp, home) = fixture();
    let mut texts = vec![extra.to_string()];
    fn walk(d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "reg") {
                out.push(std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    walk(&home, &mut texts);
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wine/ea_app"), &mut texts);
    assert!(texts.len() > 5);
    for t in &texts {
        let full = Registry::parse_filtered(t, wanted_key);
        let fast = Registry::parse_prefiltered(t, maybe_wanted_raw, wanted_key);
        assert_eq!(format!("{:?}", sorted(&full)), format!("{:?}", sorted(&fast)));
    }
    let r = Registry::parse_prefiltered(extra, maybe_wanted_raw, wanted_key);
    for k in [
        "Software\\Wow6432Node\\Ubisoft\\Launcher",
        "Software\\EA Games\\Battlefield 1",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Uplay Install 635",
        "Software\\Cognosphere\\HYP\\1_0\\hk4e_global",
        "Software\\Origin",
        "Software\\Maxis\\The Sims 4",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{GUID}",
    ] {
        assert!(r.key(k).is_some(), "{k}");
    }
    assert!(r.key("Software\\Classes\\.exe").is_none());
    assert!(r.key("Software\\Maxis\\The Sims 4\\InstallOptSelect").is_none());
}

fn sorted(r: &crate::scan::winprefix::registry::Registry) -> Vec<String> {
    let mut v: Vec<String> = r.debug_keys();
    v.sort();
    v
}

/// An EA app prefix laid out like a real one (Lutris `ea-app`, The Sims 4): the game's key is
/// under its publisher (`Maxis`), the offer id only in the client's logs.
#[test]
fn ea_app_real_layout() {
    let pfx = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wine/ea_app");
    let p = PrefixData::new(&pfx);
    let e = ea(&p);
    assert_eq!(
        ids(&e),
        vec![
            s(Source::Ea, "1015875", "The Sims 4"),
            s(Source::Ea, "196749", "Mass Effect Legendary Edition"),
            s(Source::Ea, "1031469", "Unravel"),
        ],
        "{e:#?}"
    );
    let client = pfx.join("drive_c/Program Files/Electronic Arts/EA Desktop/EA Desktop");
    // Offer id from `Logs/<offer>_install_log.txt`, launched through the origin2 handler.
    assert_eq!(e[0].exe, client.join("EALauncher.exe"));
    assert_eq!(e[0].args, vec!["origin2://game/launch?offerIds=1015875&autoDownload=1".to_string()]);
    // The EA app looks a link's ids up as content ids: content id first, the offer id to retry.
    assert_eq!(e[0].launch_ids, vec!["1015875".to_string(), "OFB-EAST:109552408".into()]);
    assert_eq!(e[0].install_dir, pfx.join("drive_c/Program Files/EA Games/The Sims 4"));
    // No offer id anywhere: the game's own (non-trial) launcher from installerdata.xml.
    assert_eq!(e[1].exe, pfx.join("drive_c/Games/EA/MELE/Game/Launcher/MassEffectLauncher.exe"));
    assert!(e[1].args.is_empty());
    // Found through InstallData + the library folder; offer from EADesktop.log.
    assert_eq!(e[2].args, vec!["origin2://game/launch?offerIds=1031469&autoDownload=1".to_string()]);
    assert_eq!(e[2].launch_ids, vec!["1031469".to_string(), "Origin.OFR.50.0001469".into()]);
    assert!(e[1].launch_ids.is_empty());
    assert_eq!(ea_launcher(&p), Some((client.join("EADesktop.exe"), true)));
    assert_eq!(launchers_in(&pfx), vec![(Source::Ea, client.join("EADesktop.exe"))]);
}

/// The EA app updates itself into a folder named after its version. It is found when the registry
/// still names one that is gone, or none at all, and no file is touched.
#[test]
fn the_ea_app_is_found_in_its_version_folder() {
    let t = tempfile::tempdir().unwrap();
    let pfx = t.path();
    let base = pfx.join("drive_c/Program Files/Electronic Arts/EA Desktop");
    let put = |dir: &str| {
        let d = base.join(dir).join("EA Desktop");
        std::fs::create_dir_all(&d).unwrap();
        for f in ["EADesktop.exe", "EALauncher.exe"] {
            std::fs::write(d.join(f), "").unwrap();
        }
        d.join("EADesktop.exe")
    };
    let registry = |version: Option<&str>| {
        let mut s = "WINE REGISTRY Version 2\n;; All keys relative to \\\\Machine\n\n#arch=win64\n".to_string();
        if let Some(v) = version {
            let dir = format!("C:\\\\Program Files\\\\Electronic Arts\\\\EA Desktop\\\\{v}\\\\EA Desktop");
            s += &format!(
                "\n[Software\\\\Wow6432Node\\\\Electronic Arts\\\\EA Desktop] 1700000000\n\"ClientPath\"=\"{dir}\\\\EADesktop.exe\"\n"
            );
        }
        std::fs::write(pfx.join("system.reg"), s).unwrap();
    };
    let found = || launchers_in(pfx).into_iter().find(|(s, _)| *s == Source::Ea).map(|(_, e)| e);
    let old = put("13.9.0.5900");
    registry(None);
    assert_eq!(found(), Some(old.clone()), "only a version folder, the registry says nothing");
    let new = put("13.10.0.6000");
    std::fs::create_dir_all(base.join("VC")).unwrap();
    registry(Some("13.5.0.5700"));
    assert_eq!(found(), Some(new.clone()), "the registry names one that is gone: the newest there is");
    registry(Some("13.9.0.5900"));
    assert_eq!(found(), Some(old), "one that is there is the one EA uses");
    // Opened the way EA's own shortcut does.
    let prefix = Prefix { path: pfx.into(), origin: String::new(), runner: winprefix::Runner::Unknown };
    assert_eq!(crate::stores::open_args(Source::Ea, &prefix, &new).exe, new.with_file_name("EALauncher.exe"));
    assert!(base.join("13.9.0.5900").is_dir() && !base.join("EA Desktop").exists(), "nothing moved");
}

#[test]
fn ea_logs_and_installerdata() {
    use super::ea::{client_log_installs, install_log_location};
    let d = parse_installerdata(
        "<DiPManifest><contentIDs><contentID>1</contentID><contentID>2</contentID><contentID>1</contentID></contentIDs>\
         <runtime><launcher><filePath>[HKEY_LOCAL_MACHINE\\SOFTWARE\\X\\Y\\Install Dir]a.exe</filePath>\
         <hidden>1</hidden></launcher><launcher><filePath>[K]b.exe</filePath></launcher></runtime></DiPManifest>",
    );
    assert_eq!(d.content_ids, vec!["1".to_string(), "2".into()]);
    assert_eq!(d.launcher.as_deref(), Some("[K]b.exe"));
    assert_eq!(install_log_location("x\r\n12:00  Install Location: C:\\G\\X\\\r\n"), Some("C:\\G\\X\\".into()));
    assert_eq!(
        client_log_installs(
            "a initiateDownload() called for offerId=[OFB-EAST:1] slug[s] installPath=[C:\\G\\S] x\n\
             b initiateDownload() called for offerId=[] installPath=[C:\\G]\nc other offerId=[9]"
        ),
        vec![("OFB-EAST:1".to_string(), "C:\\G\\S".to_string())]
    );
}

/// EA's games folder has a game's files from the start of its download. While its log says that the
/// game isn't installed, it isn't, whether the app is open or not.
#[test]
fn a_half_loaded_ea_game_is_not_installed() {
    let t = tempfile::tempdir().unwrap();
    let (pfx, c) = (t.path(), t.path().join("drive_c"));
    let put = |at: &str, text: &str| {
        let f = c.join(at);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    };
    std::fs::write(pfx.join("system.reg"), "WINE REGISTRY Version 2\n").unwrap();
    put("Program Files/Electronic Arts/EA Desktop/EA Desktop/EADesktop.exe", "");
    let xml = "<DiPManifest><contentIDs><contentID>77</contentID></contentIDs></DiPManifest>";
    put("Program Files/EA Games/Peggle/__Installer/installerdata.xml", xml);
    let log = |states: &[(bool, bool, &str)]| {
        let line = |&(installed, installing, status): &(bool, bool, &str)| {
            format!(
                "1\t[2026-11-21T22:24:38.675Z]\tVERBOSE\t(x)\tWe will emit onGameStatusUpdated signal to SPA: \
                 [{{\"gameStatus\":{{\"installed\":{installed},\"installing\":{installing}}},\"installInfo\":\
                 {{\"installStatusString\":\"{status}\"}},\"installPath\":\"C:\\\\Program Files\\\\EA Games\\\\Peggle\",\
                 \"offerId\":\"OFB-EAST:77\"}}]\r\nsomething else\r\n"
            )
        };
        put("ProgramData/EA Desktop/Logs/EADesktopVerbose.log", &states.iter().map(line).collect::<String>());
    };
    let app = |at: &Path| Proc {
        cmdline: vec!["C:\\Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EADesktop.exe".into()],
        env: vec![("WINEPREFIX".into(), at.display().to_string())],
        ..Default::default()
    };
    let loads = |open: bool| {
        let (mut found, _) = scan_prefix(pfx);
        settle(pfx, &mut found, || if open { vec![app(pfx)] } else { vec![] });
        assert_eq!(found.len(), 1);
        found[0].loading
    };
    assert_eq!((loads(true), loads(false)), (Loading::Maybe, Loading::Closed), "the log says nothing");
    log(&[(false, false, "INVALID"), (false, true, "ACTIVE")]);
    assert_eq!((loads(true), loads(false)), (Loading::Yes, Loading::Yes));
    log(&[(false, true, "ACTIVE"), (false, true, "PAUSED")]);
    assert_eq!(loads(false), Loading::Yes, "paused");
    log(&[(false, true, "ACTIVE"), (false, false, "INVALID")]);
    assert_eq!(loads(false), Loading::Yes, "not even loading, but not installed either");
    log(&[(false, true, "ACTIVE"), (true, false, "INSTALLED")]);
    assert_eq!((loads(true), loads(false)), (Loading::No, Loading::No), "done");
}

#[test]
fn ea_skips_steam_copies() {
    use super::ea::in_steam_library;
    assert!(in_steam_library(Path::new("/home/u/.local/share/Steam/steamapps/common/Battlefield 2042")));
    assert!(!in_steam_library(Path::new("/home/u/Games/ea-app/drive_c/Program Files/EA Games/The Sims 4")));
}

/// Battle.net's list caught while it is written: its games stay as they are in the library, and the
/// other stores' update.
#[test]
fn a_half_written_battle_net_list_takes_no_game_away() {
    use crate::scan::{Part, ScanReport};
    let (_t, home) = crate::scan::winprefix::tests::fixture_home();
    let ctx = crate::scan::winprefix::tests::ctx(&home);
    let mut db = crate::db::Db::open_memory().unwrap();
    let merge = |ctx: &ScanContext, db: &mut crate::db::Db| {
        let mut report = ScanReport {
            games: scan(ctx).unwrap(),
            ok_sources: vec![Source::BattleNet, Source::Ubisoft],
            part_errors: ctx.part_errors.take(),
            ..Default::default()
        };
        db.keep_folders(&mut report).unwrap();
        db.merge_report(&report).unwrap();
        let games = db.load_all().unwrap();
        let there = |s: Source| games.iter().filter(|g| g.source == s && g.installed).count();
        let failed: Vec<Part> = report.part_errors.iter().map(|e| e.part).collect();
        (there(Source::BattleNet), there(Source::Ubisoft), failed)
    };
    let (bnet, ubisoft, failed) = merge(&ctx, &mut db);
    assert!(bnet > 0 && ubisoft > 0 && failed.is_empty());
    let list = home.join("Faugus/battlenet/drive_c/ProgramData/Battle.net/Agent/product.db");
    std::fs::remove_file(home.join("Games/ubisoft/system.reg")).unwrap();
    for half in [&[][..], &[0xff, 0xff]] {
        std::fs::write(&list, half).unwrap();
        assert_eq!(merge(&ctx, &mut db), (bnet, 0, vec![Part::BattleNetList]));
    }
    // Only that folder's: one in another folder goes when it is uninstalled there.
    let failed = |folder: &str| crate::scan::PartError {
        part: Part::BattleNetList,
        error: String::new(),
        folder: Some(home.join(folder)),
    };
    let games = db.load_all().unwrap();
    let g = games.iter().find(|g| g.source == Source::BattleNet).unwrap();
    assert!(failed("Faugus/battlenet").has(true, g.launch.as_ref(), &[]));
    assert!(!failed("Faugus/battlenet").has(false, g.launch.as_ref(), &[]), "nothing to lose");
    assert!(!failed("Games/other").has(true, g.launch.as_ref(), &[]));
}

/// A library with games of one store in several Windows folders: every game keeps its entry, with
/// its play time and choices, whatever a scan finds first.
struct Folders {
    dir: tempfile::TempDir,
    db: crate::db::Db,
}

impl Folders {
    fn new(names: &[&str]) -> Folders {
        let f = Folders { dir: tempfile::tempdir().unwrap(), db: crate::db::Db::open_memory().unwrap() };
        names.iter().for_each(|n| std::fs::create_dir_all(f.path(n)).unwrap());
        f
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Wow, in the folders in this order, as `scan` gives them their ids.
    fn found(&self, folders: &[&str]) -> Vec<ScannedGame> {
        let one = |(i, name): (usize, &&str)| {
            let folder = self.path(name);
            let id = if i == 0 { "WoW".to_string() } else { second_id("WoW", &folder) };
            let exe = folder.join("drive_c/Battle.net.exe");
            let kind = crate::client_launch::Kind::BattleNet;
            let args = crate::client_launch::Args::new(kind, &folder, &exe, &winprefix::Runner::Unknown);
            let mut g = ScannedGame::new(Source::BattleNet, &id, "World of Warcraft");
            g.launch = Some(args.spec());
            g
        };
        folders.iter().enumerate().map(one).collect()
    }

    /// Another game is always there: a store without any keeps everything.
    fn scan(&mut self, folders: &[&str]) {
        let mut games = self.found(folders);
        games.push(ScannedGame::new(Source::BattleNet, "OSI", "Diablo II"));
        let mut report = crate::scan::ScanReport { games, ok_sources: vec![Source::BattleNet], ..Default::default() };
        self.db.keep_folders(&mut report).unwrap();
        let once = report.games.iter().map(|g| g.source_id.clone()).collect::<Vec<_>>();
        self.db.keep_folders(&mut report).unwrap();
        assert_eq!(once, report.games.iter().map(|g| g.source_id.clone()).collect::<Vec<_>>(), "settled at once");
        self.db.merge_report(&report).unwrap();
    }

    /// The player marks the entry of the game in this folder: it is told by that later.
    fn mark(&mut self, folder: &str) {
        let g = self.entries().into_iter().find(|e| e.1 == folder).unwrap();
        self.db.set_user_name(g.0, Some(&format!("Mine in {folder}"))).unwrap();
    }

    /// The entries of the game: id, folder, shown name, installed.
    fn entries(&self) -> Vec<(GameId, String, String, bool)> {
        let name = |g: &Game| folder_of(g.launch.as_ref().unwrap()).unwrap().file_name().unwrap().to_owned();
        let games = self.db.load_all().unwrap().into_iter().filter(|g| g.launch.is_some());
        let mut v: Vec<_> =
            games.map(|g| (g.id, name(&g).into_string().unwrap(), g.display_name().to_string(), g.installed)).collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v
    }

    fn check(&self, want: &[(&str, &str, bool)]) {
        let got = self.entries();
        let got: Vec<_> = got.iter().map(|(_, f, n, i)| (f.as_str(), n.as_str(), *i)).collect();
        assert_eq!(got, want);
    }
}

#[test]
fn a_folder_found_earlier_takes_no_entry() {
    let mut f = Folders::new(&["old", "own"]);
    f.scan(&["old"]);
    f.mark("old");
    f.scan(&["own", "old"]);
    f.check(&[("old", "Mine in old", true), ("own", "World of Warcraft", true)]);
    f.mark("own");
    for order in [["old", "own"], ["own", "old"]] {
        f.scan(&order);
        f.check(&[("old", "Mine in old", true), ("own", "Mine in own", true)]);
    }
}

#[test]
fn a_game_uninstalled_in_one_folder_keeps_its_entry_there() {
    let mut f = Folders::new(&["a", "b"]);
    f.scan(&["a", "b"]);
    f.mark("a");
    f.mark("b");
    f.scan(&["b"]);
    f.check(&[("a", "Mine in a", false), ("b", "Mine in b", true)]);
    f.scan(&["b", "a"]);
    f.check(&[("a", "Mine in a", true), ("b", "Mine in b", true)]);
    // Never there before, and now installed while the first one's is gone.
    let mut f = Folders::new(&["a", "b"]);
    f.scan(&["a"]);
    f.mark("a");
    f.scan(&["b"]);
    f.check(&[("a", "Mine in a", false), ("b", "World of Warcraft", true)]);
}

#[test]
fn a_folder_that_moved_keeps_its_games_entries() {
    let mut f = Folders::new(&["a", "b"]);
    f.scan(&["a"]);
    f.mark("a");
    std::fs::rename(f.path("a"), f.path("c")).unwrap();
    f.scan(&["c"]);
    f.check(&[("c", "Mine in a", true)]);
    // One that has an entry already doesn't take the gone one's.
    f.scan(&["c", "b"]);
    f.mark("b");
    std::fs::remove_dir_all(f.path("c")).unwrap();
    f.scan(&["b"]);
    f.check(&[("b", "Mine in b", true), ("c", "Mine in a", false)]);
}

/// A library an earlier Lodestar left: the plain id went to whatever was found first.
#[test]
fn a_library_from_before_goes_on_as_it_is() {
    let mut f = Folders::new(&["a", "b"]);
    let before = f.found(&["b", "a"]);
    f.db.merge_scan(&before, &[Source::BattleNet]).unwrap();
    f.mark("a");
    f.mark("b");
    let ids: Vec<GameId> = f.entries().iter().map(|e| e.0).collect();
    f.scan(&["a", "b"]);
    f.check(&[("a", "Mine in a", true), ("b", "Mine in b", true)]);
    assert_eq!(f.entries().iter().map(|e| e.0).collect::<Vec<_>>(), ids);
}

#[test]
fn a_shortcut_follows_its_game_to_its_id() {
    let mut f = Folders::new(&["old", "own"]);
    f.scan(&["old"]);
    let games = f.found(&["own", "old"]);
    let into = |id: &str| crate::scan::DroppedShortcut {
        shortcut: (Source::Desktop, format!("{id}.desktop")),
        target: (Source::BattleNet, id.to_string()),
    };
    let old = second_id("WoW", &f.path("old"));
    let mut report =
        crate::scan::ScanReport { games, dropped_shortcuts: vec![into("WoW"), into(&old)], ..Default::default() };
    f.db.keep_folders(&mut report).unwrap();
    let own = second_id("WoW", &f.path("own"));
    let targets: Vec<&str> = report.dropped_shortcuts.iter().map(|d| d.target.1.as_str()).collect();
    assert_eq!(targets, [own.as_str(), "WoW"]);
}
