use super::super::tests::{Home, home, write};
use super::*;
use crate::emulation::detect::InstallKind;

const TITLE: &str = "0100ABCD00012000";
const ONE: Profile = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0xAB];
const TWO: Profile = [0x22; 16];

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/eden") }
}

fn quest(def: &str, name: &str, kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("nintendo_switch", &format!("switch/Quest [{TITLE}].xci"), &[]);
    h.install(def, name, kind(&h.home));
    h
}

fn has(h: &Home, nand: &str, all: &[Profile]) {
    let mut b = vec![0; 0x650];
    for (n, p) in all.iter().enumerate() {
        b[0x10 + n * 0xC8..][..16].copy_from_slice(p);
        b[0x38 + n * 0xC8..][..5].copy_from_slice(format!("Eve {n}").as_bytes());
    }
    write(&h.home.join(nand).join("system/save/8000000000000010/su/avators/profiles.dat"), &b);
}

fn save(h: &Home, dir: &str) -> String {
    let f = format!("{dir}/progress.bin");
    write(&h.home.join(&f), b"save");
    f
}

#[test]
fn every_profiles_save_of_the_game_is_found() {
    assert_eq!(old(&ONE), "0000000000000000/AB0F0E0D0C0B0A090807060504030201");
    type Kind = fn(&Path) -> InstallKind;
    let flatpak: Kind = |_| InstallKind::Flatpak { app_id: "org.test.Emu".into() };
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/eden.AppImage") };
    let all: [(&str, &str, Kind, &str); 5] = [
        ("eden", "Eden", native, ".local/share/eden"),
        ("eden", "Eden", flatpak, ".var/app/org.test.Emu/data/eden"),
        ("eden", "Eden", appimage, "Apps/eden.AppImage.home/.local/share/eden"),
        ("citron", "Citron", native, ".local/share/citron"),
        ("sudachi", "Sudachi", native, ".local/share/sudachi"),
    ];
    for (def, name, kind, data) in all {
        let h = quest(def, name, kind);
        let nand = format!("{data}/nand");
        has(&h, &nand, &[ONE, TWO]);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let of = |p: &Profile, title: &str| save(&h, &format!("{nand}/user/save/{}/{title}", old(p)));
        // (A second program of the game.)
        let more = of(&ONE, "0100ABCD00012001");
        let mut own = [CONSOLE, TWO, ONE].map(|p| of(&p, TITLE)).to_vec();
        own.push(more);
        own.sort();
        of(&ONE, "0100ABCD00012800");
        of(&ONE, "0100ABCD00014000");
        save(&h, &format!("{nand}/user/save/cache/{TITLE}"));
        assert_eq!((h.found(), h.unplaced()), (own, None), "{data}");
    }
}

#[test]
fn the_newer_layout_counts_where_it_is_there() {
    let h = quest("eden", "Eden", native);
    let dir = ".local/share/eden/nand/user/save";
    has(&h, ".local/share/eden/nand", &[ONE, TWO]);
    for p in [CONSOLE, ONE] {
        save(&h, &format!("{dir}/{}/{TITLE}", old(&p)));
    }
    let own = [
        save(&h, &format!("{dir}/{}/{TITLE}", old(&TWO))),
        save(&h, &format!("{dir}/account/{}/{TITLE}/0", hex(&ONE))),
        save(&h, &format!("{dir}/device/{TITLE}/0")),
    ];
    assert_eq!((h.found(), h.unplaced()), (own.to_vec(), None));
    // A backup of the older one has no place now.
    let file = PathBuf::from(format!("{}/{TITLE}/progress.bin", old(&ONE)));
    let place = h.emu().saves(&[]).place(&h.home.join(dir), &[file], &["Eden".into()]);
    assert!(place.unwrap_err().contains("another kind of folder"));
}

#[test]
fn saves_of_a_profile_that_is_gone_are_left_alone() {
    let h = quest("eden", "Eden", native);
    let (nand, dir) = (".local/share/eden/nand", ".local/share/eden/nand/user/save");
    let gone = Some(Unplaced::Profile("Eden".into()));
    let second = save(&h, &format!("{dir}/{}/0100ABCD00012003", old(&ONE)));
    assert_eq!((h.found(), h.unplaced()), (vec![], gone.clone()), "of a second program alone");
    let own = save(&h, &format!("{dir}/{}/{TITLE}", old(&ONE)));
    assert_eq!((h.found(), h.unplaced()), (vec![], gone.clone()), "no profiles at all");
    has(&h, nand, &[TWO]);
    assert_eq!((h.found(), h.unplaced()), (vec![], gone));
    // Nor does one of its backups go to another profile.
    let base = h.home.join(dir);
    let place = |p: &Profile| {
        let file = PathBuf::from(format!("{}/{TITLE}/progress.bin", old(p)));
        h.emu().saves(&[]).place(&base, &[file], &["Eden".into()])
    };
    assert!(place(&ONE).unwrap_err().contains("isn't in Eden any more"));
    assert_eq!(place(&TWO), Ok(base.clone()));
    // One of the newer layout, for a profile that has no such folder.
    let file = PathBuf::from(format!("account/{}/{TITLE}/0/progress.bin", hex(&TWO)));
    let place = h.emu().saves(&[]).place(&base, &[file], &["Eden".into()]);
    assert!(place.unwrap_err().contains("another kind of folder"));
    has(&h, nand, &[TWO, ONE]);
    assert_eq!((h.found(), h.unplaced()), (vec![own, second], None));
}

#[test]
fn a_folder_for_saves_alone_and_one_that_is_gone() {
    let h = quest("eden", "Eden", native);
    has(&h, ".local/share/eden/nand", &[ONE]);
    save(&h, &format!(".local/share/eden/nand/user/save/{}/{TITLE}", old(&ONE)));
    let own = save(&h, &format!("mine/user/save/{}/{TITLE}", old(&ONE)));
    let set = |dir: &Path| {
        let text = format!("[Data%20Storage]\nsave_directory\\default=false\nsave_directory={}\n", dir.display());
        write(&h.home.join(".config/eden/qt-config.ini"), text.as_bytes());
    };
    set(&h.home.join("mine"));
    assert_eq!((h.found(), h.unplaced()), (vec![own], None));
    set(&h.home.join("gone"));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("Eden".into()))));
}

#[test]
fn a_game_that_doesnt_say_its_title_or_other_settings_are_said() {
    let mut h = quest("eden", "Eden", native);
    h.reg.emulators[0].args = "-c /elsewhere.ini".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    h.reg.emulators[0].args.clear();
    let own = Some(crate::model::LaunchOverride { cwd: Some("/elsewhere".into()), ..Default::default() });
    h.game.launch_override = own;
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
    h.game.launch_override = None;
    let profiles = ".local/share/eden/nand/system/save/8000000000000010/su/avators/profiles.dat";
    std::fs::create_dir_all(h.home.join(profiles)).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Eden".into()))));
    std::fs::remove_dir(h.home.join(profiles)).unwrap();
    h.game.emu.as_mut().unwrap().rom = write(&h.home.join("roms/switch/Quest.xci"), b"rom");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Eden".into()))));
}
