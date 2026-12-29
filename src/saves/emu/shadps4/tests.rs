use super::super::tests::{Home, home, write};
use super::*;
use crate::emulation::detect::InstallKind;
use crate::scan::emulation::tests::sfo;

const DATA: &str = ".local/share/shadPS4";

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/shadps4") }
}

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("sony_playstation4", "ps4/TEST12345/eboot.bin", &[]);
    h.install("shadps4", "shadPS4", kind(&h.home));
    let emu = h.game.emu.as_mut().unwrap();
    emu.rom.pop();
    says(&h, "TEST12345", &[("TITLE_ID", "TEST12345"), ("CONTENT_ID", "EP0000-TEST12345_00-QUEST")]);
    h
}

fn says(h: &Home, folder: &str, values: &[(&str, &str)]) {
    write(&h.home.join("roms/ps4").join(folder).join("sce_sys/param.sfo"), &sfo(values));
}

/// A save in each of these folders; what is found of them.
fn saves(h: &Home, folders: &[&str]) -> Vec<String> {
    let files = folders.iter().map(|f| format!("{f}/SLOT0/sce_sys/param.sfo"));
    files.inspect(|f| drop(write(&h.home.join(f), b"save"))).collect()
}

fn unknown() -> Option<Unplaced> {
    Some(Unplaced::Emulator("shadPS4".into()))
}

fn aged(h: &Home, file: &str, seconds: u64) {
    let f = std::fs::File::options().write(true).open(h.home.join(file)).unwrap();
    f.set_modified(SystemTime::now() - std::time::Duration::from_secs(seconds)).unwrap();
}

#[test]
fn every_users_save_of_the_game_is_found() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str); 3] = [
        (native, DATA),
        (
            |_| InstallKind::Flatpak { app_id: "net.shadps4.shadPS4".into() },
            ".var/app/net.shadps4.shadPS4/data/shadPS4",
        ),
        (
            |h| InstallKind::AppImage { path: h.join("Apps/shadps4.AppImage") },
            "Apps/shadps4.AppImage.home/.local/share/shadPS4",
        ),
    ];
    for (kind, data) in kinds {
        let h = quest(kind);
        std::fs::create_dir_all(h.home.join(data)).unwrap();
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let own =
            saves(&h, &[1000, 1001].map(|u| format!("{data}/home/{u}/savedata/TEST12345")).each_ref().map(|s| &**s));
        let beside =
            ["1000/savedata/TEST123456", "1000/savedata/TEST54321", "1000/trophy/TEST12345", "x/savedata/TEST12345"];
        saves(&h, &beside.map(|f| format!("{data}/home/{f}")).each_ref().map(|s| &**s));
        assert_eq!((h.found(), h.unplaced()), (own, None), "{data}");
    }
}

#[test]
fn the_folder_is_the_one_param_sfo_names() {
    let h = quest(native);
    let shared = saves(&h, &[&format!("{DATA}/home/1000/savedata/TEST99999")]);
    let own = saves(&h, &[&format!("{DATA}/home/1000/savedata/TEST12345")]);
    says(&h, "TEST12345", &[("TITLE_ID", "TEST12345"), ("INSTALL_DIR_SAVEDATA", "TEST99999")]);
    assert_eq!(h.found(), shared);
    says(&h, "TEST12345", &[("TITLE_ID", "TEST00000"), ("CONTENT_ID", "EP0000-TEST12345_00-QUEST")]);
    assert_eq!(h.found(), own);
    // An update that says another.
    says(&h, "TEST12345-UPDATE", &[("TITLE_ID", "TEST99999")]);
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("shadPS4".into()))));
    says(&h, "TEST12345-UPDATE", &[("TITLE_ID", "TEST12345")]);
    assert_eq!(h.found(), own);
}

#[test]
fn saves_of_a_version_before_users_are_found_in_its_folder() {
    let h = quest(native);
    let old = saves(&h, &[&format!("{DATA}/savedata/1/TEST12345")]);
    assert_eq!((h.found(), h.unplaced()), (old, None));
    write(&h.home.join(DATA).join("config.toml"), b"[GUI]\nsaveDataPath = \"/gone\"\n");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("shadPS4".into()))));
}

#[test]
fn with_saves_in_both_layouts_the_newer_ones_count() {
    let h = quest(native);
    let old = saves(&h, &[&format!("{DATA}/savedata/1/TEST12345")]);
    std::fs::create_dir_all(h.home.join(DATA).join("home/1000/savedata")).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "not moved over");
    let new = saves(&h, &[&format!("{DATA}/home/1000/savedata/TEST12345")]);
    aged(&h, &old[0], 60);
    assert_eq!((h.found(), h.unplaced()), (new.clone(), None), "copied over");
    // A backup from before has no place now.
    let place = h.emu().saves(&[]).place(
        &h.home.join(DATA).join("savedata"),
        &["1/TEST12345/SLOT0/a".into()],
        &["shadPS4".into()],
    );
    assert!(place.unwrap_err().contains("another kind of folder"));
    aged(&h, &new[0], 120);
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "played in the older version since");
    // Moved, with a link left behind.
    std::fs::remove_dir_all(h.home.join(DATA).join("savedata/1")).unwrap();
    std::os::unix::fs::symlink(h.home.join(DATA).join("home/1000/savedata"), h.home.join(DATA).join("savedata/1"))
        .unwrap();
    assert_eq!((h.found(), h.unplaced()), (new, None));
}

#[test]
fn older_saves_that_cant_be_looked_at_are_said() {
    let h = quest(native);
    std::fs::create_dir_all(h.home.join(DATA).join("home/1000/savedata")).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], None));
    let config = h.home.join(DATA).join("config.toml");
    for text in ["[GUI]\nsaveDataPath = \"/gone\"\n", "[GUI"] {
        write(&config, text.as_bytes());
        assert_eq!((h.found(), h.unplaced()), (vec![], unknown()), "{text}");
    }
    let new = saves(&h, &[&format!("{DATA}/home/1000/savedata/TEST12345")]);
    assert_eq!((h.found(), h.unplaced()), (new, None));
}

#[test]
fn users_on_another_drive_are_said() {
    let h = quest(native);
    saves(&h, &[&format!("{DATA}/savedata/1/TEST12345"), "drive/1000/savedata/TEST12345"]);
    std::fs::create_dir_all(h.home.join(DATA).join("home")).unwrap();
    std::os::unix::fs::symlink(h.home.join("drive/1000"), h.home.join(DATA).join("home/1000")).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()));
}

#[test]
fn a_moved_folder_of_users_and_one_that_is_gone() {
    let h = quest(native);
    saves(&h, &[&format!("{DATA}/home/1000/savedata/TEST12345")]);
    let own = saves(&h, &["ps4home/1000/savedata/TEST12345"]);
    let set = |dir: &Path| {
        let json = serde_json::json!({ "General": { "home_dir": dir } }).to_string();
        write(&h.home.join(DATA).join("config.json"), json.as_bytes());
    };
    set(&h.home.join("ps4home"));
    assert_eq!((h.found(), h.unplaced()), (own, None));
    set(&h.home.join("gone"));
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Away("shadPS4".into()))));
    write(&h.home.join(DATA).join("config.json"), b"{\"General\": ");
    assert_eq!((h.found(), h.unplaced()), (vec![], unknown()));
}

#[test]
fn a_user_that_is_gone_gets_no_save_back() {
    let h = quest(native);
    let users = h.home.join(DATA).join("home");
    std::fs::create_dir_all(users.join("1001")).unwrap();
    let place = |user: &str| {
        let file = PathBuf::from(format!("{user}/savedata/TEST12345/SLOT0/a"));
        h.emu().saves(&[]).place(&users, &[file], &["shadPS4".into()])
    };
    assert_eq!(place("1001"), Ok(users.clone()));
    assert!(place("1000").unwrap_err().contains("isn't in shadPS4 any more"));
}
