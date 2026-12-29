use super::*;
use crate::emulation::detect::InstallKind;
use crate::test_support::write_file;

fn emu(def: &str, kind: InstallKind) -> Emulator {
    Emulator {
        id: def.into(),
        def: def.into(),
        name: def.into(),
        kind,
        how: String::new(),
        user: false,
        cores: vec![],
        args: String::new(),
        auto: true,
        blocked: false,
        missing: false,
        problem: None,
        replaces: vec![],
        launcher: None,
    }
}

fn flatpak(def: &str) -> Emulator {
    emu(def, InstallKind::Flatpak { app_id: "org.test.Emu".into() })
}

const GAME: u64 = 0x0100_ABCD_0001_2000;

fn eden(emu: &Emulator, home: &Path) -> Option<Folder> {
    switch_saves(emu, home, GAME)
}

/// The Flatpak's folder, a portable copy's program and an AppImage with a home of its own.
struct Homes {
    _t: tempfile::TempDir,
    home: PathBuf,
    app: PathBuf,
    program: PathBuf,
    image: PathBuf,
}

fn homes() -> Homes {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let (program, image) = (t.path().join("copy/emulator"), t.path().join("images/Emu.AppImage"));
    write_file(&program, b"");
    write_file(&image, b"");
    std::fs::create_dir_all(t.path().join("images/Emu.AppImage.home")).unwrap();
    Homes { app: home.join(".var/app/org.test.Emu"), home, program, image, _t: t }
}

impl Homes {
    /// Where `of` finds the folder in a Flatpak, an AppImage with a home of its own, and a
    /// portable copy with `marker` beside its program.
    fn usual(&self, def: &str, marker: &str, of: fn(&Emulator, &Path) -> Option<Folder>) -> [String; 3] {
        std::fs::create_dir_all(self.program.parent().unwrap().join(marker)).unwrap();
        let all = [
            (flatpak(def), &self.app),
            (emu(def, InstallKind::AppImage { path: self.image.clone() }), &self.image.with_extension("AppImage.home")),
            (emu(def, InstallKind::Binary { path: self.program.clone() }), &self.program.with_file_name("")),
        ];
        all.map(|(e, root)| {
            let f = of(&e, &self.home).unwrap();
            assert!(!f.moved && !f.away(), "{def}: {f:?}");
            f.path.strip_prefix(root).unwrap().to_string_lossy().into_owned()
        })
    }

    fn set(&self, file: &str, text: &str) {
        write_file(&self.app.join(file), text.as_bytes());
    }

    fn dir(&self, name: &str) -> PathBuf {
        let d = self.home.join(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

#[test]
fn each_install_has_its_own_folder() {
    let h = homes();
    let user = h.usual("azahar", "user", azahar_sd);
    assert_eq!(user, ["data/azahar-emu/sdmc", ".local/share/azahar-emu/sdmc", "user/sdmc"]);
    assert_eq!(h.usual("citra", "user", azahar_sd)[0], "data/citra-emu/sdmc");
    assert_eq!(h.usual("lime3ds", "user", azahar_sd)[0], "data/lime3ds-emu/sdmc");
    let user = h.usual("eden", "user", eden);
    assert_eq!(user, ["data/eden/nand", ".local/share/eden/nand", "user/nand"]);
    let user = h.usual("cemu", "portable", cemu_mlc);
    assert_eq!(user, ["data/Cemu/mlc01", ".local/share/Cemu/mlc01", "portable/mlc01"]);
    let user = h.usual("dolphin", "portable.txt", dolphin_wii);
    assert_eq!(user, ["data/dolphin-emu/Wii", ".local/share/dolphin-emu/Wii", "User/Wii"]);
    let user = h.usual("shadps4", "user", shadps4_home);
    assert_eq!(user, ["data/shadPS4/home", ".local/share/shadPS4/home", "user/home"]);

    for of in [azahar_sd, eden, cemu_mlc, dolphin_wii, shadps4_home] {
        assert_eq!(of(&flatpak("pcsx2"), &h.home), None, "another emulator");
    }
}

#[test]
fn azahars_sd_card_moves_only_with_custom_storage_on() {
    let h = homes();
    let sd = h.dir("Spiele é/sd");
    let ask = |lines: &str| {
        h.set("config/azahar-emu/qt-config.ini", &format!("[UI]\nsdmc_directory=/other\n\n[Data%20Storage]\n{lines}"));
        azahar_sd(&flatpak("azahar"), &h.home).unwrap()
    };
    let set = format!("sdmc_directory\\default=false\nsdmc_directory={}/\n", sd.display());
    let on = "use_custom_storage\\default=false\nuse_custom_storage=true\n";
    assert_eq!(ask(&format!("{on}{set}")), Folder { path: sd.clone(), moved: true });
    assert!(!ask(&set).moved, "off");
    assert!(!ask(&format!("use_custom_storage\\default=true\nuse_custom_storage=true\n{set}")).moved);
    assert!(!ask(&format!("{on}sdmc_directory\\default=true\nsdmc_directory=/gone\n")).moved);
    assert!(!ask(&format!("{on}sdmc_directory=\n")).moved);
    // Older ones write other letters as numbers.
    let old = format!("{on}sdmc_directory=\"{}\"\n", sd.display().to_string().replace('é', "\\xe9"));
    assert_eq!(ask(&old).path, sd);

    let gone = ask(&format!("{on}sdmc_directory=/gone/sd\n"));
    assert!(gone.away(), "never the usual folder instead: {gone:?}");
    assert!(ask(&format!("{on}sdmc_directory=sd\n")).away(), "a path from who knows where");
}

#[test]
fn edens_saves_can_have_a_folder_of_their_own() {
    let h = homes();
    let (nand, saves) = (h.dir("nand"), h.dir("my, saves"));
    let ask = |def: &str, lines: &str| {
        h.set(&format!("config/{def}/qt-config.ini"), &format!("[Data%20Storage]\n{lines}[WebService]\n"));
        switch_saves(&flatpak(def), &h.home, GAME).unwrap()
    };
    let nand_set = format!("nand_directory\\default=false\nnand_directory={}\n", nand.display());
    let save_set = format!("save_directory\\default=false\nsave_directory=\"{}\"\n", saves.display());
    assert_eq!(ask("eden", &nand_set), Folder { path: nand.clone(), moved: true });
    assert_eq!(ask("eden", &format!("{nand_set}{save_set}")), Folder { path: saves.clone(), moved: true });
    assert_eq!(ask("eden", &format!("{nand_set}save_directory=\n")).path, nand);
    assert!(ask("eden", &format!("{nand_set}save_directory=/gone\n")).away(), "not the NAND's old saves");
    assert!(ask("eden", "nand_directory=/gone\n").away());

    // Marked as the default: used all the same if it is there.
    let marked = nand_set.replace("false", "true");
    assert_eq!(ask("eden", &marked).path, nand);
    assert_eq!(ask("citron", &marked).path, nand);
    let stale = ask("eden", "nand_directory\\default=true\nnand_directory=/gone\n");
    assert_eq!(stale, Folder::usual(h.app.join("data/eden/nand")));
}

#[test]
fn citron_can_give_all_games_or_one_a_folder() {
    let h = homes();
    let (all, one) = (h.dir("all"), h.dir("one"));
    let ask = |lines: &str, title: u64| {
        h.set("config/citron/qt-config.ini", lines);
        switch_saves(&flatpak("citron"), &h.home, title)
    };
    let global = |on: bool| {
        let path = format!("global_custom_save_path\\default=false\nglobal_custom_save_path={}\n", all.display());
        format!(
            "[Data%20Storage]\nglobal_custom_save_path_enabled\\default=false\nglobal_custom_save_path_enabled={on}\n{path}"
        )
    };
    let list = |name: &str, path: &Path| {
        let other = "1\\title_id\\default=false\n1\\title_id=5\n1\\path=/other\n";
        format!("[{name}]\n{other}2\\title_id\\default=false\n2\\title_id={GAME}\n2\\path={}\nsize=2\n", path.display())
    };
    let nand = Folder::usual(h.app.join("data/citron/nand"));
    assert_eq!(ask(&global(true), GAME), Some(Folder { path: all.clone(), moved: true }));
    assert_eq!(ask(&global(false), GAME), Some(nand.clone()));

    let custom = global(true) + &list("CustomSavePaths", &one);
    assert_eq!(ask(&custom, GAME), Some(Folder { path: one.clone(), moved: true }), "its own counts first");
    assert_eq!(ask(&custom, GAME + 0x2000).unwrap().path, all, "another game");
    let gone = ask(&list("CustomSavePaths", Path::new("/gone")), GAME);
    assert!(gone.unwrap().away(), "not the old saves in the usual folder");

    let mirrored = list("MirroredSaves", &one);
    assert_eq!(ask(&mirrored, GAME), None, "a restored save would be undone");
    assert_eq!(ask(&mirrored, GAME + 0x2000), Some(nand));
}

#[test]
fn cemus_storage_is_read_from_its_settings() {
    let h = homes();
    let mlc = h.dir("wiiu & more/mlc");
    let ask = |xml: &str| {
        h.set("config/Cemu/settings.xml", xml);
        cemu_mlc(&flatpak("cemu"), &h.home).unwrap()
    };
    let path = mlc.display().to_string().replace('&', "&amp;");
    let xml =
        |v: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<content>\n<mlc_path>{v}</mlc_path></content>");
    assert_eq!(ask(&xml(&path)), Folder { path: mlc, moved: true });
    assert!(ask(&xml("/gone/mlc")).away());
    assert!(!ask(&xml("")).moved);
    assert!(!ask("<content><GameCache><mlc_path>/other</mlc_path></GameCache></content>").moved);
    h.set("config/Cemu/settings.xml", "<content><mlc_path>/cut");
    assert_eq!(cemu_mlc(&flatpak("cemu"), &h.home), None, "it may name another");
}

#[test]
fn dolphins_wii_storage_is_read_from_its_settings() {
    let h = homes();
    let wii = h.dir("wii");
    let ask = |text: &str| {
        h.set("config/dolphin-emu/Dolphin.ini", text);
        dolphin_wii(&flatpak("dolphin"), &h.home).unwrap()
    };
    assert_eq!(ask(&format!("[General]\nNANDRootPath = {}/\n", wii.display())), Folder { path: wii, moved: true });
    assert!(ask("[General]\nNANDRootPath = /gone\n").away());
    assert!(!ask("[General]\nNANDRootPath = \n[Core]\nNANDRootPath = /other\n").moved);
    // Its usual one written out: it isn't there before the first Wii game, which is no fault.
    let usual = h.app.join("data/dolphin-emu/Wii");
    assert_eq!(ask(&format!("[General]\nNANDRootPath = {}/\n", usual.display())), Folder::usual(usual));
}

#[test]
fn shadps4s_users_are_read_from_its_settings() {
    let h = homes();
    let users = h.dir("ps4/home");
    let ask = |json: &str| {
        h.set("data/shadPS4/config.json", json);
        shadps4_home(&flatpak("shadps4"), &h.home).unwrap()
    };
    let json = |v: &str| format!("{{\"General\": {{\"home_dir\": {v}, \"volume\": 3}}, \"Network\": {{\"x\": 1}}}}");
    assert_eq!(ask(&json(&format!("{:?}", users.display().to_string()))), Folder { path: users, moved: true });
    assert!(ask(&json("\"/gone\"")).away());
    for other in [json("\"\""), json("null"), "{}".into()] {
        assert!(!ask(&other).moved, "{other}");
    }
    h.set("data/shadPS4/config.json", "{\"General\": ");
    assert_eq!(shadps4_home(&flatpak("shadps4"), &h.home), None, "it may name another folder");
    // Before version 0.16.
    let before = |toml: &str| {
        h.set("data/shadPS4/config.toml", toml);
        shadps4_before(&flatpak("shadps4"), &h.home)
    };
    assert_eq!(before("[GUI]\nsaveDataPath = \"\"\n"), Some(Folder::usual(h.app.join("data/shadPS4/savedata"))));
    assert!(before("[General]\nuserName = \"x\"\n[GUI]\nsaveDataPath = \"/gone\"\n").unwrap().away());
    assert_eq!(before("[GUI\n"), None);
}

#[test]
fn a_login_in_the_same_file_goes_nowhere() {
    let h = homes();
    let secret = "s3cret-token";
    h.set(
        "config/eden/qt-config.ini",
        &format!("[WebService]\ntoken={secret}\n[Data%20Storage]\nnand_directory=/gone\n"),
    );
    h.set("config/Cemu/settings.xml", &format!("<content><token>{secret}</token><mlc_path>/gone</mlc_path></content>"));
    h.set(
        "data/shadPS4/config.json",
        &format!("{{\"General\": {{\"home_dir\": \"/gone\", \"token\": \"{secret}\"}}}}"),
    );
    let all = [
        eden(&flatpak("eden"), &h.home),
        cemu_mlc(&flatpak("cemu"), &h.home),
        shadps4_home(&flatpak("shadps4"), &h.home),
    ];
    assert!(all.iter().all(|f| f.as_ref().is_some_and(Folder::away)), "read: {all:?}");
    assert!(!format!("{all:?}").contains(secret));
}

#[test]
fn settings_that_cant_be_read_are_no_reason_for_the_usual_folder() {
    let h = homes();
    let files = [
        "config/eden/qt-config.ini",
        "config/azahar-emu/qt-config.ini",
        "config/Cemu/settings.xml",
        "config/dolphin-emu/Dolphin.ini",
        "data/shadPS4/config.json",
        "config/rpcs3/vfs.yml",
    ];
    // (A folder of that name can't be read as a file.)
    files.iter().for_each(|f| std::fs::create_dir_all(h.app.join(f)).unwrap());
    let all = [
        eden(&flatpak("eden"), &h.home),
        switch_nand(&flatpak("eden"), &h.home),
        azahar_sd(&flatpak("azahar"), &h.home),
        cemu_mlc(&flatpak("cemu"), &h.home),
        dolphin_wii(&flatpak("dolphin"), &h.home),
        shadps4_home(&flatpak("shadps4"), &h.home),
        rpcs3_hdd0(&flatpak("rpcs3"), &h.home),
    ];
    assert_eq!(all, [const { None }; 7]);
}
