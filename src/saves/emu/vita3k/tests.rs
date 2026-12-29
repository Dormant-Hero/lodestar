use super::super::tests::{Home, home, unread_settings_are_said, write};
use super::*;
use crate::emulation::detect::InstallKind;
use crate::scan::emulation::tests::sfo;

const DATA: &str = ".local/share/Vita3K/Vita3K";

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/Vita3K") }
}

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("sony_vita", "vita/Quest.vpk", &[]);
    h.install("vita3k", "Vita3K", kind(&h.home));
    h.game.emu.as_mut().unwrap().serial = Some("TEST12345".into());
    h
}

fn installed(h: &Home, data: &str, values: &[(&str, &str)]) {
    write(&h.home.join(data).join("ux0/app/TEST12345/sce_sys/param.sfo"), &sfo(values));
}

fn fill(h: &Home, data: &str, id: &str) -> Vec<String> {
    let own = ["00", "01"].map(|u| format!("{data}/ux0/user/{u}/savedata/{id}/data.bin"));
    let beside =
        ["user/00/savedata/TEST123456/a", "user/00/trophy/TEST12345/a", "license/TEST12345/a.rif", "user/00/user.xml"];
    for f in own.iter().cloned().chain(beside.map(|f| format!("{data}/ux0/{f}"))) {
        write(&h.home.join(f), b"save");
    }
    own.to_vec()
}

#[test]
fn every_users_save_of_the_game_is_found() {
    type Kind = fn(&Path) -> InstallKind;
    let kinds: [(Kind, &str); 3] = [
        (native, DATA),
        (
            |_| InstallKind::Flatpak { app_id: "org.vita3k.Vita3K".into() },
            ".var/app/org.vita3k.Vita3K/data/Vita3K/Vita3K",
        ),
        (
            |h| InstallKind::AppImage { path: h.join("Apps/Vita3K.AppImage") },
            "Apps/Vita3K.AppImage.home/.local/share/Vita3K/Vita3K",
        ),
    ];
    for (kind, data) in kinds {
        let h = quest(kind);
        installed(&h, data, &[("TITLE_ID", "TEST12345")]);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{data}: known, and nothing saved yet");
        let own = fill(&h, data, "TEST12345");
        assert_eq!((h.found(), h.unplaced()), (own, None), "{data}");
    }
}

#[test]
fn the_folder_is_the_one_param_sfo_names() {
    let h = quest(native);
    fill(&h, DATA, "TEST12345");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Number("Vita3K".into()))), "nothing says it");
    installed(&h, DATA, &[("TITLE_ID", "TEST12345"), ("INSTALL_DIR_SAVEDATA", "TEST99999")]);
    let own = fill(&h, DATA, "TEST99999");
    assert_eq!((h.found(), h.unplaced()), (own, None));
    let user = h.home.join(DATA).join("ux0/user/00");
    assert_eq!(called(&user, "00"), "user 00");
    write(&user.join("user.xml"), b"<?xml version=\"1.0\"?><user id=\"00\" name=\"Eve\"/>");
    assert_eq!(called(&user, "00"), "Eve (user 00)");
}

#[test]
fn its_folder_can_be_moved() {
    let mut h = quest(native);
    installed(&h, DATA, &[("TITLE_ID", "TEST12345")]);
    fill(&h, DATA, "TEST12345");
    installed(&h, "vita", &[("TITLE_ID", "TEST12345")]);
    let own = fill(&h, "vita", "TEST12345");
    let away = Some(Unplaced::Away("Vita3K".into()));
    let set = |h: &Home, v: &str| {
        let text = format!("---\nuser-id: 00\npref-path: {v}\nshadnet-token: made-up\n");
        write(&h.home.join(".config/Vita3K/config.yml"), text.as_bytes());
    };
    set(&h, &h.home.join("vita").display().to_string());
    assert_eq!((h.found(), h.unplaced()), (own, None));
    unread_settings_are_said(&h, ".config/Vita3K/config.yml");
    set(&h, "/gone");
    assert_eq!((h.found(), h.unplaced()), (vec![], away));
    set(&h, "../vita");
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Vita3K".into()))));
    set(&h, "\"\"");
    assert_eq!(h.found().len(), 2);
    // An older one's settings, beside the program: read where there are no others.
    let beside = h.home.join("bin/config.yml");
    write(&beside, b"pref-path: ../vita\n");
    assert_eq!(h.found().len(), 2);
    std::fs::remove_file(h.home.join(".config/Vita3K/config.yml")).unwrap();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Emulator("Vita3K".into()))));
    std::fs::remove_file(beside).unwrap();
    h.reg.emulators[0].args = "--config-location=/elsewhere".into();
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(Unplaced::Arguments)));
}
