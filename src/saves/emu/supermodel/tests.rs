use super::super::tests::{Home, home, write};
use crate::emulation::detect::InstallKind;
use std::path::Path;

fn quest(kind: impl Fn(&Path) -> InstallKind) -> Home {
    let mut h = home("arcade", "model3/quest2.zip", &[]);
    h.install("supermodel", "Supermodel", kind(&h.home));
    h
}

fn native(home: &Path) -> InstallKind {
    InstallKind::Binary { path: home.join("bin/supermodel") }
}

#[test]
fn a_games_memory_is_the_file_with_its_sets_name() {
    type Kind = fn(&Path) -> InstallKind;
    let flatpak: Kind = |_| InstallKind::Flatpak { app_id: "com.supermodel3.Supermodel".into() };
    let appimage: Kind = |h| InstallKind::AppImage { path: h.join("Apps/supermodel.AppImage") };
    let kinds: [(Kind, &str); 5] = [
        (native, ".local/share/supermodel"),
        (native, ".supermodel"),
        (appimage, ".local/share/supermodel"),
        (flatpak, ".supermodel"),
        (flatpak, ".var/app/com.supermodel3.Supermodel/data/supermodel"),
    ];
    for (kind, dir) in kinds {
        let h = quest(kind);
        assert_eq!((h.found(), h.unplaced()), (vec![], None), "{dir}: known, and nothing saved yet");
        for f in ["NVRAM/quest2.nv", "NVRAM/quest.nv", "NVRAM/quest21.nv", "Saves/quest2.st0", "Config/Supermodel.ini"]
        {
            write(&h.home.join(dir).join(f), b"x");
        }
        assert_eq!((h.found(), h.unplaced()), (vec![format!("{dir}/NVRAM/quest2.nv")], None), "{dir}");
    }
}

#[test]
fn the_older_folder_comes_first_while_it_is_there() {
    let h = quest(native);
    write(&h.home.join(".local/share/supermodel/NVRAM/quest2.nv"), b"x");
    write(&h.home.join(".supermodel/NVRAM/quest2.nv"), b"x");
    assert_eq!(h.found(), [".supermodel/NVRAM/quest2.nv"]);
}

#[test]
fn a_zip_not_named_like_a_set_is_said() {
    let mut h = home("arcade", "model3/Quest 2 (USA).zip", &[]);
    h.install("supermodel", "Supermodel", native(&h.home));
    write(&h.home.join(".supermodel/NVRAM/Quest 2 (USA).nv"), b"x");
    let unknown = super::super::Unplaced::Emulator("Supermodel".into());
    assert_eq!((h.found(), h.unplaced()), (vec![], Some(unknown)));
}
