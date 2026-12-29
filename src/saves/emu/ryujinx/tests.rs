use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::saves::archive::{FileRec, Index, RootRec, WholeRec};
use crate::saves::emu::guard::{Guard, Refused};

const TITLE: u64 = 0x0100_ABCD_0001_2000;
const DATA: &str = ".config/Ryujinx";
const EVE: User = (0x1122_3344_5566_7788, 0x99AA_BBCC_DDEE_FF00);
const NO_ONE: User = (0, 0);

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/Ryujinx") }
}

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_switch", &format!("switch/Quest [{TITLE:016X}].xci"), &[]);
    h.install("ryujinx", "Ryujinx", kind(&h.home));
    h
}

/// A game whose file doesn't say its number.
fn unnumbered() -> Home {
    let mut h = home("nintendo_switch", "switch/Quest.xci", &[]);
    h.install("ryujinx", "Ryujinx", native(&h.home));
    h
}

/// A save in the index: whose, of what kind, of which title, its number.
type Made = (User, u8, u64, u64);

fn index(all: &[Made]) -> Vec<u8> {
    let mut b = [&b"IMKV\0\0\0\0"[..], &(all.len() as u32).to_le_bytes()].concat();
    for (user, kind, title, number) in all {
        b.extend([&b"IMEN"[..], &64u32.to_le_bytes(), &64u32.to_le_bytes()].concat());
        let mut one = [0; 128];
        one[..8].copy_from_slice(&title.to_le_bytes());
        one[8..16].copy_from_slice(&user.0.to_le_bytes());
        one[16..24].copy_from_slice(&user.1.to_le_bytes());
        one[0x20] = *kind;
        one[64..72].copy_from_slice(&number.to_le_bytes());
        b.extend(one);
    }
    b
}

fn has(h: &Home, data: &str, all: &[Made]) -> PathBuf {
    write(&h.home.join(data).join("bis/system/save/8000000000000000/0/imkvdb.arc"), &index(all))
}

fn users(h: &Home, data: &str) {
    let one =
        |(a, b): User, name: &str| format!("{{\"user_id\":\"{a:016x}{b:016x}\",\"name\":\"{name}\",\"image\":\"\"}}");
    let text = format!("{{\"profiles\":[{},{}],\"last_opened\":\"\"}}", one(FIRST, "RyuPlayer"), one(EVE, "Eve"));
    write(&h.home.join(data).join("system/Profiles.json"), text.as_bytes());
}

fn save(h: &Home, data: &str, number: u64, of: &str) -> String {
    let f = format!("{data}/bis/user/save/{number:016x}/{of}/progress.bin");
    write(&h.home.join(&f), b"save");
    write(&h.home.join(format!("{data}/bis/user/save/{number:016x}/ExtraData0")), b"notes");
    f
}

/// A game played in it, with its save in `0` and the working copy of that in `1`, and the save folder of its number.
pub(crate) fn played() -> (Home, PathBuf) {
    let mut h = quest(native);
    h.game.source_id = "quest".into();
    has(&h, DATA, &[(FIRST, 1, TITLE, 1)]);
    for of in ["0", "1"] {
        save(&h, DATA, 1, of);
    }
    let dir = h.home.join(DATA).join("bis/user/save/0000000000000001");
    (h, dir)
}

/// … where the game's file doesn't say its number, and the player added the folder.
pub(crate) fn added() -> Home {
    let mut h = unnumbered();
    h.game.source_id = "quest".into();
    has(&h, DATA, &[(FIRST, 1, TITLE, 1)]);
    let save = h.home.join(save(&h, DATA, 1, "0"));
    h.own = vec![save.parent().unwrap().to_path_buf()];
    h
}

/// Its index is lost.
pub(crate) fn forgets(h: &Home) {
    std::fs::remove_dir_all(h.home.join(DATA).join(INDEX)).unwrap();
}

/// That number is Eve's now, or another game's.
pub(crate) fn now(h: &Home, eves: bool) {
    users(h, DATA);
    has(h, DATA, &[if eves { (EVE, 1, TITLE, 1) } else { (FIRST, 1, TITLE + 0x1_0000, 1) }]);
}

#[test]
fn every_users_save_of_the_game_is_found_by_the_index() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str, &str); 4] = [
        (native, "", DATA),
        (native, "bin/portable/x", "bin/portable"),
        (|_| InstallKind::Flatpak { app_id: "org.test.Emu".into() }, "", ".var/app/org.test.Emu/config/Ryujinx"),
        (
            |h| InstallKind::AppImage { path: h.join("Apps/Ryujinx.AppImage") },
            "Apps/Ryujinx.AppImage.home/x",
            "Apps/Ryujinx.AppImage.home/.config/Ryujinx",
        ),
    ];
    for (kind, marker, data) in kinds {
        let h = quest(kind);
        if !marker.is_empty() {
            write(&h.home.join(marker), b"");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        users(&h, data);
        has(
            &h,
            data,
            &[
                (FIRST, 1, TITLE, 1),
                (EVE, 1, TITLE, 0x1f),
                (NO_ONE, 3, TITLE, 3),
                // (A second program of it.)
                (FIRST, 1, TITLE + 1, 4),
                // Another game's, what isn't a save, and the console's own.
                (FIRST, 1, TITLE + 0x1_0000, 5),
                (FIRST, 1, TITLE + 0x1000, 6),
                (NO_ONE, 2, TITLE, 7),
                (NO_ONE, 5, TITLE, 8),
                (NO_ONE, 0, 0, 0x8000_0000_0000_0010),
            ],
        );
        let own = [1, 3, 4, 0x1f].map(|n| save(&h, data, n, "0"));
        for n in [5, 6, 7, 8, 9] {
            save(&h, data, n, "0");
        }
        save(&h, data, 1, "1");
        assert_eq!((h.found(), h.unplaced()), (own.to_vec(), None), "{data}");
        let saves = h.emu().saves(&[]);
        let dir = h.home.join(data).join("bis/user/save");
        let who = |n: u64| saves.set_of(&dir.join(format!("{n:016x}/0"))).unwrap().who().to_string();
        let all = ["RyuPlayer (user 00000001)", "Eve (user 55667788)", "RyuPlayer (user 00000001), part 1"];
        assert_eq!([who(1), who(0x1f), who(4)], all, "{data}");
    }
}

#[test]
fn the_other_folder_counts_only_where_there_is_no_first() {
    let h = quest(native);
    has(&h, DATA, &[(FIRST, 1, TITLE, 1)]);
    let other = save(&h, DATA, 1, "1");
    assert_eq!((h.found(), h.unplaced()), (vec![other], None));
    let file = PathBuf::from("0000000000000001/0/progress.bin");
    let dir = h.home.join(DATA).join("bis/user/save");
    let why = h.emu().saves(&[]).place(&dir, &[file], &["Ryujinx".into()]).unwrap_err();
    assert!(why.contains("Start the game once"), "{why}");
    let own = save(&h, DATA, 1, "0");
    assert_eq!((h.found(), h.unplaced()), (vec![own], None));
}

#[test]
fn a_save_goes_back_only_to_the_number_the_game_has_now() {
    let h = quest(native);
    users(&h, DATA);
    let dir = h.home.join(DATA).join("bis/user/save");
    let place = |n: u64, of: &str| {
        let file = PathBuf::from(format!("{n:016x}/{of}/progress.bin"));
        h.emu().saves(&[]).place(&dir, &[file], &["Ryujinx".into()])
    };
    assert!(place(2, "0").unwrap_err().contains("Start the game once"), "not in the index yet");
    has(&h, DATA, &[(FIRST, 1, TITLE, 2), (EVE, 1, TITLE + 0x1_0000, 3)]);
    assert_eq!(place(2, "0"), Ok(dir.clone()));
    assert!(place(3, "0").unwrap_err().contains("Start the game once"), "another game's now");
    save(&h, DATA, 2, "0");
    assert!(place(2, "1").unwrap_err().contains("stopped while it saved"));
}

#[test]
fn a_save_never_goes_to_another_user_or_part() {
    let mut h = quest(native);
    users(&h, DATA);
    let dir = h.home.join(DATA).join("bis/user/save");
    let aim = |h: &Home, who: &str| {
        let rel = "0000000000000001/0";
        let index = Index {
            roots: vec![RootRec { path: dir.to_str().unwrap().into(), ..Default::default() }],
            files: vec![FileRec { rel: format!("{rel}/progress.bin"), size: 4, ..Default::default() }],
            whole: vec![WholeRec { rel: rel.into(), who: who.into(), ..Default::default() }],
            cores: vec!["Ryujinx".into()],
            ..Default::default()
        };
        crate::saves::aim::aim(&h.info(), &h.env(), None, &index).roots.map(|r| r[0].path.clone())
    };
    let (first, eve) = ("RyuPlayer (user 00000001)", "Eve (user 55667788)");
    let ok = || Ok(dir.to_str().unwrap().to_string());
    let part = format!("{eve}, part 1");
    let whose = [((EVE, 1, TITLE, 1), eve), ((NO_ONE, 3, TITLE, 1), EVERYONES), ((EVE, 1, TITLE + 1, 1), &part)];
    for (now, own) in whose {
        has(&h, DATA, &[now]);
        for then in [first, eve, EVERYONES, &part, ""] {
            let got = aim(&h, then);
            if then == own {
                assert_eq!(got.map_err(|e| e.to_string()), ok(), "{then}");
            } else {
                let why = got.unwrap_err().to_string();
                assert!(
                    why.contains("in \"0000000000000001/0\"") && why.contains(&format!("those of {own}.")),
                    "{why}"
                );
            }
        }
    }
    has(&h, DATA, &[(EVE, 1, TITLE, 1)]);
    let renamed = aim(&h, "Eva (user 55667788)");
    assert_eq!(renamed.map_err(|e| e.to_string()), ok(), "only the name was changed");
    h.off = vec![dir.join("0000000000000001/0")];
    assert_eq!(aim(&h, first).map_err(|e| e.to_string()), ok(), "left out: nothing is written there");
}

#[test]
fn the_index_is_never_backed_up_even_when_the_player_adds_it() {
    let mut h = quest(native);
    let file = has(&h, DATA, &[(FIRST, 1, TITLE, 1)]);
    let own = save(&h, DATA, 1, "0");
    h.own = vec![file.clone()];
    assert_eq!(h.found(), [own]);
    let refused = Guard::of(&h.emu(), &h.emu().saves(&h.own)).refuses(&file);
    assert_eq!(refused, Some(Refused::SystemFolder));
}

#[test]
fn a_file_the_player_adds_isnt_taken_from_a_numbered_folder() {
    let mut h = quest(native);
    let own = save(&h, DATA, 3, "0");
    let notes = h.home.join(DATA).join("bis/user/save/0000000000000003/ExtraData0");
    h.own = vec![h.home.join(&own), notes];
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Unlisted("Ryujinx".into()))));
    has(&h, DATA, &[(FIRST, 1, TITLE + 0x1_0000, 3)]);
    assert_eq!(h.found(), [""; 0], "another game's");
    has(&h, DATA, &[(FIRST, 1, TITLE, 3)]);
    assert_eq!(h.found(), [own], "the game's own");
}

/// The player says which folder is the game's: only one Ryujinx's own list doesn't give to another.
#[test]
fn a_folder_the_player_adds_is_checked_against_the_index() {
    // A file that doesn't say the game's number, and one that does.
    for (mut h, numbered) in [(unnumbered(), false), (quest(native), true)] {
        users(&h, DATA);
        let file = save(&h, DATA, 1, "0");
        let dir = h.home.join(&file).parent().unwrap().to_path_buf();
        h.own = vec![dir.clone()];
        let who = |h: &Home| h.emu().saves(&h.own).set_of(&dir).map(|s| s.who().to_string());
        assert_eq!((h.found(), who(&h)), (vec![file.clone()], Some(users::UNLISTED.into())), "not in the index");
        has(&h, DATA, &[(EVE, 1, TITLE, 1)]);
        let eves = if numbered { "Eve (user 55667788)" } else { "Eve (user 55667788), game 0100ABCD00012000" };
        assert_eq!((h.found(), who(&h)), (vec![file.clone()], Some(eves.into())));
        let mut not: Vec<Made> = vec![((5, 6), 1, TITLE, 1), (NO_ONE, 5, TITLE, 1), (NO_ONE, 0, 0, 1)];
        if numbered {
            not.push((EVE, 1, TITLE + 0x1_0000, 1));
        }
        for one in not {
            has(&h, DATA, &[one]);
            let saves = h.emu().saves(&h.own);
            assert_eq!((h.found(), saves.not_its[0].1.as_str()), (vec![], NOT_ITS), "{one:?}");
        }
        write(&h.home.join(DATA).join(INDEX).join("0/imkvdb.arc"), b"IMKV");
        assert_eq!(h.found(), [""; 0], "an index that can't be read");
        // By a link to it, the index still tells.
        let link = h.home.join("mine");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        h.own = vec![link];
        assert_eq!(h.found(), [""; 0]);
        has(&h, DATA, &[(EVE, 1, TITLE, 1)]);
        assert_eq!(h.found(), [file.as_str()]);
        // Beside a link to all save folders there is another list. (Of a game whose number is known, the first counts.)
        let all = h.home.join("other/bis/user/save");
        std::fs::create_dir_all(all.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(h.home.join(DATA).join("bis/user/save"), &all).unwrap();
        h.own = vec![all.join("0000000000000001/0")];
        assert_eq!(h.found(), [file.as_str()], "it has no list");
        has(&h, "other", &[(FIRST, 1, TITLE, 1)]);
        assert_eq!(h.found().is_empty(), !numbered, "they say different things");
        // … but not where only the way to one list differs: `bis` is a link.
        let (bis, elsewhere) = (h.home.join(DATA).join("bis"), h.home.join("drive/bis"));
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        std::fs::rename(&bis, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &bis).unwrap();
        h.own = vec![dir.clone()];
        let real = elsewhere.join("user/save/0000000000000001/0");
        let whose = h.emu().saves(&h.own).set_of(&real).map(|s| s.who().to_string());
        assert_eq!((h.found().len(), whose), (1, Some(eves.into())));
        std::fs::remove_file(&bis).unwrap();
        std::fs::rename(&elsewhere, &bis).unwrap();
        // Users that can't be read: by the number alone.
        write(&h.home.join(DATA).join(PROFILES), b"{");
        h.own = vec![dir.clone()];
        let by_number = if numbered { "user 55667788" } else { "user 55667788, game 0100ABCD00012000" };
        assert_eq!((h.found(), who(&h)), (vec![file], Some(by_number.into())));
    }
}

/// … and a backup of it doesn't go to the game that has the number later.
#[test]
fn a_folder_the_player_added_goes_back_only_while_it_is_the_same_save() {
    let mut h = unnumbered();
    users(&h, DATA);
    let file = h.home.join(save(&h, DATA, 1, "0"));
    let dir = file.parent().unwrap();
    h.own = vec![dir.to_path_buf()];
    let whole =
        |h: &Home| WholeRec { who: h.emu().saves(&h.own).set_of(dir).unwrap().who().into(), ..Default::default() };
    let another = |h: &Home, w: &WholeRec| users::anothers(&h.emu().saves(&h.own), w, dir).is_some();
    let mut before = vec![whole(&h)];
    for now in [(EVE, 1, TITLE, 1), (EVE, 1, TITLE + 0x1_0000, 1), (FIRST, 1, TITLE, 1), (NO_ONE, 3, TITLE, 1)] {
        has(&h, DATA, &[now]);
        assert!(before.iter().all(|w| another(&h, w)), "{now:?}");
        assert!(!another(&h, &whole(&h)), "{now:?}");
        before.push(whole(&h));
    }
    // The game's file says its number since then.
    let h = quest(native);
    users(&h, DATA);
    has(&h, DATA, &[(EVE, 1, TITLE, 1)]);
    let dir = h.home.join(DATA).join("bis/user/save/0000000000000001/0");
    let refused = |who: &str| {
        let w = WholeRec { who: who.into(), ..Default::default() };
        users::anothers(&h.emu().saves(&[]), &w, &dir).is_some()
    };
    assert!(!refused("Eve (user 55667788), game 0100ABCD00012000"));
    for who in ["Eve (user 55667788), game 0100ABCD00022000", "RyuPlayer (user 00000001), game 0100ABCD00012000"] {
        assert!(refused(who), "{who}");
    }
}

#[test]
fn saves_of_a_user_that_is_lost_are_said() {
    let h = quest(native);
    let dir = h.home.join(DATA).join("bis/user/save");
    has(&h, DATA, &[(EVE, 1, TITLE, 1), (FIRST, 1, TITLE, 2)]);
    write(&dir.join("0000000000000001/ExtraData0"), b"notes");
    assert_eq!((h.found(), h.unplaced()), (vec![], None), "it never saved");
    save(&h, DATA, 1, "0");
    let lost = || Some(Unplaced::LostUser("Ryujinx".into()));
    assert_eq!((h.found(), h.unplaced()), (vec![], lost()));
    let file = PathBuf::from("0000000000000001/0/progress.bin");
    let why = h.emu().saves(&[]).place(&dir, &[file], &["Ryujinx".into()]).unwrap_err();
    assert!(why.contains("Recover Lost Accounts"), "{why}");
    let own = save(&h, DATA, 2, "0");
    assert_eq!((h.found(), h.unplaced()), (vec![own], lost()), "found, and there are more");
    users(&h, DATA);
    assert_eq!((h.found().len(), h.unplaced()), (2, None));
    unread_settings_are_said(&h, &format!("{DATA}/system/Profiles.json"));
    write(&h.home.join(DATA).join("system/Profiles.json"), b"{\"profiles\":[{\"user_id\":\"x\"}]}");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Settings("Ryujinx".into()))));
}

#[test]
fn an_index_that_isnt_as_it_should_be_tells_nothing() {
    let h = quest(native);
    let unknown = || (vec![], Some(Unplaced::Unread("Ryujinx".into())));
    save(&h, DATA, 1, "0");
    let unlisted = || (vec![], Some(Unplaced::Unlisted("Ryujinx".into())));
    assert_eq!((h.found(), h.unplaced()), unlisted(), "saves without an index");
    has(&h, DATA, &[(FIRST, 1, TITLE + 0x1_0000, 7)]);
    assert_eq!((h.found(), h.unplaced()), unlisted(), "an index made anew");
    let one = (FIRST, 1, TITLE, 1);
    let file = has(&h, DATA, &[one]);
    // (Where the game's own is known, what else is there doesn't matter.)
    let link = h.home.join(DATA).join("bis/user/save/0000000000000099");
    std::os::unix::fs::symlink("/gone", link).unwrap();
    assert_eq!(h.found().len(), 1);
    let good = index(&[one]);
    // Only the copy it is written from is there.
    let copy = write(&file.parent().unwrap().with_file_name("1").join("imkvdb.arc"), &good);
    std::fs::remove_file(&file).unwrap();
    assert_eq!((h.found(), h.unplaced()), unknown(), "{}", copy.display());
    let with = |at: usize, v: u8| {
        let mut b = good.clone();
        b[at] = v;
        b
    };
    // (The entry's first byte is at 12, the save's kind at 24 + 0x20.)
    let bad = [
        vec![],
        good[..good.len() - 1].to_vec(),
        [&good[..], b"x"].concat(),
        with(0, b'X'),
        with(8, 2),
        with(12, b'X'),
        with(16, 65),
        with(24 + 0x18, 1),
        with(24 + 0x20, 9),
        with(24 + 0x21, 1),
        with(24 + 0x22, 1),
        with(24 + 0x30, 1),
        index(&[one, (FIRST, 1, TITLE, 2)]),
        index(&[one, (EVE, 1, TITLE + 0x1_0000, 1)]),
        index(&[(FIRST, 1, TITLE, 0)]),
        index(&[(NO_ONE, 1, TITLE, 1)]),
    ];
    for (n, b) in bad.iter().enumerate() {
        std::fs::write(&file, b).unwrap();
        assert_eq!((h.found(), h.unplaced()), unknown(), "{n}");
    }
    // (More is known of other kinds of saves than is written down.)
    let mut more = index(&[one, (NO_ONE, 5, TITLE, 2), (NO_ONE, 3, TITLE, 3)]);
    for n in [1, 2] {
        more[24 + n * 140 + 0x30] = 1;
    }
    for b in [good, more] {
        std::fs::write(&file, b).unwrap();
        assert_eq!((h.found().len(), h.unplaced()), (1, None));
    }
}

#[test]
fn a_portable_folder_counts_only_beside_the_program_itself() {
    let unknown = || (vec![], Some(Unplaced::Emulator("Ryujinx".into())));
    let made = |h: &Home, data: &str| {
        has(h, data, &[(FIRST, 1, TITLE, 1)]);
        save(h, data, 1, "0")
    };
    for name in ["Ryujinx.AppImage", "Ryujinx.appimage"] {
        let image = quest(|h| InstallKind::AppImage { path: h.join("Apps").join(name) });
        let program = quest(|h| InstallKind::Binary { path: h.join("Apps").join(name) });
        for h in [image, program] {
            let own = made(&h, DATA);
            assert_eq!((h.found(), h.unplaced()), (vec![own], None), "{name}");
            made(&h, "Apps/portable");
            assert_eq!((h.found(), h.unplaced()), unknown(), "{name}");
        }
    }
    // One without the ending, told by what is in it.
    let h = quest(native);
    write(&h.home.join("bin/Ryujinx"), b"\x7fELF\x02\x01\x01\x00AI\x02");
    made(&h, DATA);
    made(&h, "bin/portable");
    assert_eq!((h.found(), h.unplaced()), unknown());
    // A link to the program, with the folder beside one or the other.
    for data in ["bin/portable", "Emu/portable"] {
        let h = quest(native);
        let own = made(&h, DATA);
        write(&h.home.join("Emu/Ryujinx"), b"");
        std::fs::create_dir_all(h.home.join("bin")).unwrap();
        std::os::unix::fs::symlink(h.home.join("Emu/Ryujinx"), h.home.join("bin/Ryujinx")).unwrap();
        assert_eq!((h.found(), h.unplaced()), (vec![own], None));
        made(&h, data);
        assert_eq!((h.found(), h.unplaced()), unknown(), "{data}");
    }
}

#[test]
fn a_folder_of_the_players_own_and_a_game_without_an_id_are_said() {
    let mut h = quest(native);
    has(&h, DATA, &[(FIRST, 1, TITLE, 1)]);
    save(&h, DATA, 1, "0");
    for args in ["-r /x", "--root-data-dir /x"] {
        h.reg.emulators[0].args = args.into();
        assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)), "{args}");
    }
    h.reg.emulators[0].args = "--profile Eve".into();
    assert_eq!((h.found().len(), h.unplaced()), (1, None));
    h.game.emu.as_mut().unwrap().rom = write(&h.home.join("roms/switch/Quest.xci"), b"rom");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Ryujinx".into()))));
}
