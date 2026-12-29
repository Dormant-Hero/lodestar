//! Made-up headers: no game's own bytes.

use super::*;
use std::path::PathBuf;

/// A file with `parts` at their places, zeros between.
fn file(dir: &Path, name: &str, parts: &[(usize, &[u8])]) -> PathBuf {
    let mut b = vec![0u8; parts.iter().map(|(at, v)| at + v.len()).max().unwrap_or(0).max(0x200)];
    for (at, v) in parts {
        b[*at..at + v.len()].copy_from_slice(v);
    }
    let p = dir.join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b).unwrap();
    p
}

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn a_3ds_cartridge_and_a_program_alone_say_their_title() {
    let t = temp();
    let id = 0x0004_0000_0012_3400u64.to_le_bytes();
    let other = 0x0004_0000_0099_9900u64.to_le_bytes();
    let (unit, program): (&[u8], &[u8]) = (&2u32.to_le_bytes(), b"NCCH");
    let cart = [(0x100, &b"NCSD"[..]), (0x108, &other), (0x120, unit), (0x500, program), (0x518, &id)];
    assert_eq!(three_ds(&file(t.path(), "a.3ds", &cart)), Some(0x0004_0000_0012_3400), "the program's own counts");
    let no_program = file(t.path(), "b.cci", &cart[..3]);
    assert_eq!(three_ds(&no_program), Some(0x0004_0000_0099_9900));
    assert_eq!(three_ds(&file(t.path(), "c.cxi", &[(0x100, program), (0x118, &id)])), Some(0x0004_0000_0012_3400));

    let update = 0x0004_000E_0012_3400u64.to_le_bytes();
    assert_eq!(three_ds(&file(t.path(), "d.cxi", &[(0x100, program), (0x118, &update)])), None, "an update");
    assert_eq!(three_ds(&file(t.path(), "e.3dsx", &[(0, b"3DSX")])), None);
    std::fs::write(t.path().join("short.3ds"), b"NCSD").unwrap();
    assert_eq!(three_ds(&t.path().join("short.3ds")), None);
    assert_eq!(three_ds(&t.path().join("gone.3ds")), None);
}

#[test]
fn a_wii_u_folder_says_its_title() {
    let t = temp();
    let xml = |id: &str| format!("<?xml version=\"1.0\"?><app><title_id type=\"hexBinary\">{id}</title_id></app>");
    let both = t.path().join("both");
    file(&both, "code/app.xml", &[]);
    std::fs::write(both.join("code/app.xml"), xml("0005000010101C00")).unwrap();
    file(&both, "meta/meta.xml", &[]);
    std::fs::write(both.join("meta/meta.xml"), xml("0005000010109900")).unwrap();
    let rpx = file(&both, "code/game.rpx", &[]);
    assert_eq!(wiiu(&both), Some(0x0005_0000_1010_1C00), "app.xml counts first");
    assert_eq!(wiiu(&rpx), Some(0x0005_0000_1010_1C00), "the program in it");
    std::fs::remove_file(both.join("code/app.xml")).unwrap();
    assert_eq!(wiiu(&both), Some(0x0005_0000_1010_9900));

    let alone = file(t.path(), "homebrew/game.rpx", &[]);
    assert_eq!(wiiu(&alone), None);
    let tmd = file(t.path(), "nus/title.tmd", &[(0x18C, &0x0005_000E_1010_1C00u64.to_be_bytes())]);
    assert_eq!(wiiu(&tmd), Some(0x0005_0000_1010_1C00), "an update's saves are its game's");
    assert_eq!(wiiu(tmd.parent().unwrap()), Some(0x0005_0000_1010_1C00));
    let demo = file(t.path(), "demo/title.tmd", &[(0x18C, &0x0005_0002_1010_1C00u64.to_be_bytes())]);
    assert_eq!(wiiu(&demo), Some(0x0005_0002_1010_1C00), "a demo has its own");
    let system = file(t.path(), "sys/title.tmd", &[(0x18C, &0x0005_0010_1004_0200u64.to_be_bytes())]);
    assert_eq!(wiiu(&system), None, "a system title");
    assert_eq!(wiiu(&file(t.path(), "game.wud", &[(0, b"WUP-P-ALZE")])), None);
}

/// A ZArchive with these folders in it.
fn archive(names: &[&str]) -> Vec<u8> {
    let (mut table, mut tree) = (vec![], vec![]);
    tree.extend([0x7FFF_FFFFu32, 1, names.len() as u32, 0].iter().flat_map(|n| n.to_be_bytes()));
    for n in names {
        tree.extend([table.len() as u32, 0, 0, 0].iter().flat_map(|n| n.to_be_bytes()));
        table.push(n.len() as u8);
        table.extend(n.as_bytes());
    }
    let mut out = vec![0u8; 64];
    let mut parts = [(0u64, 64u64); 6];
    parts[2] = (out.len() as u64, table.len() as u64);
    out.extend(table);
    parts[3] = (out.len() as u64, tree.len() as u64);
    out.extend(tree);
    let size = out.len() as u64 + 144;
    out.extend(parts.iter().flat_map(|(at, len)| [at.to_be_bytes(), len.to_be_bytes()].concat()));
    out.extend([0u8; 32]);
    out.extend(size.to_be_bytes());
    out.extend(0x61BF_3A01u32.to_be_bytes());
    out.extend(0x169F_52D6u32.to_be_bytes());
    out
}

#[test]
fn a_wii_u_archive_says_its_first_game() {
    let t = temp();
    let p = t.path().join("game.wua");
    let of = |b: &[u8]| {
        std::fs::write(&p, b).unwrap();
        wiiu(&p)
    };
    let update_first = ["0005000e10101c00_v16", "0005000010101c00_v0", "0005000010109900_v0"];
    assert_eq!(of(&archive(&update_first)), Some(0x0005_0000_1010_1C00));
    assert_eq!(of(&archive(&["0005000e10101c00_v16"])), None, "an update alone");
    assert_eq!(of(&archive(&["content", "0005000010101c00", "0005000010101c00-v0"])), None);
    assert_eq!(of(&archive(&[])), None);

    // Cut short, or with any byte of its end changed: never more than a None.
    let whole = archive(&["0005000010101c00_v0"]);
    for n in 0..whole.len() {
        assert_eq!(of(&whole[..n]), None, "{n} bytes");
    }
    for i in whole.len() - 144 - 32..whole.len() {
        let mut b = whole.clone();
        b[i] = 0xFF;
        of(&b);
    }
}

#[test]
fn a_wii_disc_says_its_title_or_its_code_gives_two() {
    let t = temp();
    let head = |at: usize| [(0usize, &b"RFNE01"[..]), (at, &[0x5D, 0x1C, 0x9E, 0xA3])];
    let (n, list, at) = (2u32.to_be_bytes(), (0x40020u32 >> 2).to_be_bytes(), (0x50000u32 >> 2).to_be_bytes());
    let (update, id) = (1u32.to_be_bytes(), 0x0001_0004_5246_4E45u64.to_be_bytes());
    let mut disc = head(0x18).to_vec();
    disc.extend([(0x40000, &n[..]), (0x40004, &list), (0x40024, &update), (0x40028, &at), (0x501DC, &id)]);
    assert_eq!(wii(&file(t.path(), "a.iso", &disc), "RFNE01"), [0x0001_0004_5246_4E45]);

    let two = [0x0001_0000_5246_4E45, 0x0001_0004_5246_4E45];
    assert_eq!(wii(&file(t.path(), "b.rvz", &[(0, b"RVZ\x01")]), "RFNE01"), two);
    assert_eq!(wii(&t.path().join("gone.wbfs"), "RFNE01"), two);
    assert_eq!(wii(&t.path().join("gone.wbfs"), "RF"), [0u64; 0]);
    assert_eq!(wii(&t.path().join("gone.wbfs"), "R/..01"), [0u64; 0]);
}

/// A PFS0 with files of these names.
fn nsp(names: &[&str]) -> Vec<u8> {
    let table: Vec<u8> = names.iter().flat_map(|n| [n.as_bytes(), b"\0"].concat()).collect();
    let mut b = b"PFS0".to_vec();
    b.extend((names.len() as u32).to_le_bytes());
    b.extend((table.len() as u32).to_le_bytes());
    b.extend([0; 4]);
    b.extend(vec![0; names.len() * 0x18]);
    b.extend(table);
    b
}

#[test]
fn a_switch_game_says_its_title_by_its_ticket_or_name() {
    let t = temp();
    let put = |name: &str, names: &[&str]| {
        std::fs::write(t.path().join(name), nsp(names)).unwrap();
        switch(&t.path().join(name))
    };
    let tik = "0100abcd00012000000000000000000b.tik";
    assert_eq!(put("Game.nsp", &["a.nca", tik]), Some(0x0100_ABCD_0001_2000));
    assert_eq!(put("Game [0100FFFF00010000].nsp", &[tik]), Some(0x0100_ABCD_0001_2000), "the ticket counts first");
    assert_eq!(put("Game [0100FFFF00010000].nsz", &["a.nca"]), Some(0x0100_FFFF_0001_0000));
    assert_eq!(put("Update.nsp", &["0100abcd00012800000000000000000b.tik"]), Some(0x0100_ABCD_0001_2000));
    assert_eq!(put("Extra.nsp", &["0100abcd00013001000000000000000b.tik"]), Some(0x0100_ABCD_0001_2000), "DLC");
    assert_eq!(put("Game.nsp", &["a.nca"]), None);
    assert_eq!(switch(Path::new("/gone/Game [0100FFFF00010000][v0].xci")), Some(0x0100_FFFF_0001_0000));
    assert_eq!(switch(Path::new("/gone/Game.xci")), None);
    assert_eq!(switch(Path::new("/gone/System [0100000000001000].xci")), None);
    assert_eq!(switch(Path::new("/gone/Save [8000000000000010].xci")), None);
}

#[test]
fn a_param_sfo_names_the_save_folder() {
    let of = |v: &[(&str, &str)]| {
        sfo_save_folder(&v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>())
    };
    assert_eq!(of(&[("TITLE_ID", "CUSA00001")]).as_deref(), Some("CUSA00001"));
    let shared = [("TITLE_ID", "CUSA00001"), ("INSTALL_DIR_SAVEDATA", "CUSA00002")];
    assert_eq!(of(&shared).as_deref(), Some("CUSA00002"));
    assert_eq!(of(&[("TITLE_ID", "PCSE00001"), ("INSTALL_DIR_SAVEDATA", "")]).as_deref(), Some("PCSE00001"));
    assert_eq!(of(&[("TITLE_ID", "CUSA00001"), ("INSTALL_DIR_SAVEDATA", "../trophy")]), None);
    assert_eq!(of(&[("TITLE_ID", "..")]), None);
    assert_eq!(of(&[("TITLE", "Game")]), None);
}

/// The first sector of a made-up Dreamcast game, as a file of whole sectors (2352) or of their text alone.
fn dreamcast_track(number: &str, whole: bool) -> Vec<u8> {
    let mut text = vec![b' '; 2048];
    text[..16].copy_from_slice(b"SEGA SEGAKATANA ");
    text[0x40..0x40 + number.len()].copy_from_slice(number.as_bytes());
    let before = vec![0; if whole { 16 } else { 0 }];
    [before, text, vec![0; if whole { 288 } else { 0 }]].concat()
}

#[test]
fn a_dreamcast_disc_says_its_number() {
    let t = tempfile::tempdir().unwrap();
    let put = |name: &str, b: &[u8]| std::fs::write(t.path().join(name), b).unwrap();
    let read = |name: &str| dreamcast(&t.path().join(name));
    put("track01.bin", &dreamcast_track("WRONG", true));
    put("track 03.bin", &dreamcast_track("T-12345N", true));
    put("track03.iso", &[vec![7; 2048], dreamcast_track("MK 51000", false)].concat());
    put("a.gdi", b"3\n1 0 4 2352 track01.bin 0\n 2 756 0 2352 track02.raw 0\n3 45000 4 2352 \"track 03.bin\" 0\n");
    put("b.gdi", b"3\r\n1 0 4 2352 track01.bin 0\r\n2 756 0 2352 track02.raw 0\r\n3 45000 4 2048 track03.iso 2048\r\n");
    assert_eq!((read("a.gdi"), read("b.gdi")), (Some("T-12345N".into()), Some("MK 51000".into())));
    let first = "REM SINGLE-DENSITY AREA\nFILE \"track01.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n";
    let game = "REM HIGH-DENSITY AREA\nFILE \"track 03.bin\" BINARY\n  TRACK 03 MODE1/2352\n    INDEX 01 00:00:00\n";
    put("c.cue", format!("{first}{game}").as_bytes());
    put("cd.cue", first.as_bytes());
    assert_eq!((read("c.cue"), read("cd.cue")), (Some("T-12345N".into()), None));
    // The number of discs without one of their own, one that is none, and no Dreamcast game.
    for number in ["T0000", "T0000M", "", "T\u{7}1"] {
        put("track 03.bin", &dreamcast_track(number, true));
        assert_eq!(read("a.gdi"), None, "{number:?}");
    }
    put("track 03.bin", &[b' '; 2352]);
    assert_eq!((read("a.gdi"), read("track 03.bin"), read("gone.gdi")), (None, None, None));
}
