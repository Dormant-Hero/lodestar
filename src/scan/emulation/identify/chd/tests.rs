use super::made::{CD, DVD, Packing, Track, chd, dvd, gd, track};
use super::*;
use crate::scan::emulation::tests::{iso, sfo};

fn put(dir: &Path, name: &str, b: &[u8]) -> PathBuf {
    std::fs::write(dir.join(name), b).unwrap();
    dir.join(name)
}

const NONE: [&[u8; 4]; 4] = [&[0; 4]; 4];

fn said(b: &[u8]) -> Option<Number> {
    let t = tempfile::tempdir().unwrap();
    number(&put(t.path(), "a.chd", b))
}

fn sony(n: &str) -> Option<Number> {
    Some(Number::Sony(n.into()))
}

/// Bytes that don't get smaller.
fn noise(len: usize) -> Vec<u8> {
    let mut n = 1u64;
    let mut next = || {
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (n >> 56) as u8
    };
    (0..len).map(|_| next()).collect()
}

#[test]
fn a_disc_says_its_number() {
    assert_eq!(said(&made::dreamcast("T-12345N")), Some(Number::Dreamcast("T-12345N".into())));
    assert_eq!(said(&made::playstation("SLUS-12345")), sony("SLUS-12345"));
    assert_eq!(said(&made::psp("TEST-12345")), sony("TEST-12345"));
    // A PSP game packed as a CD.
    let disc = iso(&[("UMD_DATA.BIN", b"TEST-12345|0123456789ABCDEF|0001|G")]);
    let cd = track(b"CHTR", "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:{}", &disc, DATA);
    assert_eq!(said(&chd(&[cd], CD)), sony("TEST-12345"));
    // Its label says another number than the game itself, which counts for its saves.
    let own = sfo(&[("DISC_ID", "TEST12345")]);
    let disc = iso(&[("UMD_DATA.BIN", b"TEST-54321|0123456789ABCDEF|0001|G"), ("PSP_GAME/PARAM.SFO", &own)]);
    assert_eq!(said(&dvd(&disc, DVD)), sony("TEST-12345"));
    // One without a number of its own.
    assert_eq!(said(&made::dreamcast("T0000")), None);
}

#[test]
fn every_way_to_pack_it_can_be_read() {
    let disc = [iso(&[("a", &[1; 5000])]), noise(DATA * 9), vec![0; DATA * 300], noise(DATA * 3)].concat();
    let one = |w: &'static [u8; 4]| [w, &[0; 4], &[0; 4], &[0; 4]];
    let t = tempfile::tempdir().unwrap();
    for (n, ways) in [DVD.0, one(b"lzma"), one(b"zlib"), NONE].into_iter().enumerate() {
        for each in [1, 2, 7] {
            let c = Chd::open(&put(t.path(), "a.chd", &dvd(&disc, Packing(ways, each)))).unwrap();
            for (i, s) in disc.chunks(DATA).enumerate() {
                assert!(c.sector(0, i as u32).as_deref() == Some(s), "{n}, {each}, sector {i}");
            }
            assert_eq!(c.sector(1, 0), None);
        }
    }
    let text = "TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:{} PREGAP:0 PGTYPE:MODE1 PGSUB:RW POSTGAP:0";
    // (From 27 sectors on, a length in a piece has three bytes.)
    for (n, ways) in [CD.0, one(b"cdlz"), one(b"cdzl"), NONE].into_iter().enumerate() {
        for each in [1, 8, 30] {
            let file = chd(&[track(b"CHT2", text, &disc, DATA)], Packing(ways, each));
            let c = Chd::open(&put(t.path(), "a.chd", &file)).unwrap();
            for (i, s) in disc.chunks(DATA).enumerate() {
                assert!(c.sector(0, i as u32).as_deref() == Some(s), "{n}, {each}, sector {i}");
            }
            assert_eq!(c.sector(0, disc.len() as u32 / DATA as u32), None);
        }
    }
}

#[test]
fn a_tracks_place_counts_the_ones_before() {
    let data = |n: u8| [vec![n; DATA], vec![n + 1; DATA], vec![n + 2; DATA]].concat();
    let text = |n, kind, gap| format!("TRACK:{n} TYPE:{kind} SUBTYPE:NONE FRAMES:{{}} {gap} PGSUB:RW POSTGAP:0");
    let tracks = [
        track(b"CHT2", &text(1, "MODE1", "PREGAP:0 PGTYPE:MODE1"), &data(1), DATA),
        // (Its pause is stored with it, and another's isn't.)
        track(b"CHT2", &text(2, "MODE1", "PREGAP:1 PGTYPE:VMODE1"), &data(11), DATA),
        track(b"CHT2", &text(3, "MODE1", "PREGAP:150 PGTYPE:MODE1"), &data(21), DATA),
        track(b"CHT2", &text(4, "AUDIO", "PREGAP:0 PGTYPE:MODE1"), &data(31), DATA),
    ];
    let t = tempfile::tempdir().unwrap();
    let c = Chd::open(&put(t.path(), "a.chd", &chd(&tracks, CD))).unwrap();
    let firsts: Vec<_> = (0..5).map(|t| c.sector(t, 0).map(|s| s[0])).collect();
    assert_eq!(firsts, [Some(1), Some(12), Some(21), None, None]);
    assert_eq!((c.sector(1, 1).map(|s| s[0]), c.sector(1, 2)), (Some(13), None));
}

/// The correction codes of a sector left out of the file: each row of bytes, these two included, adds up to
/// nothing, also when each is multiplied by one more 2 than the next.
#[test]
fn correction_codes_are_as_the_standard_has_them() {
    let twice = |b: u8| (b << 1) ^ if b & 0x80 != 0 { 0x1D } else { 0 };
    for mode in [1, 2] {
        let mut s = noise(SECTOR);
        s[15] = mode;
        whole(&mut s);
        assert_eq!((&s[..12], s[15]), (&b"\0\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\0"[..], mode));
        if mode == 2 {
            s[12..16].fill(0);
        }
        let adds_up = |row: Vec<u8>| {
            let sum = row.iter().fold(0, |a, b| a ^ b);
            (sum, row.iter().fold(0, |a, b| twice(a) ^ b)) == (0, 0)
        };
        for n in 0..86 {
            assert!(adds_up((0..26).map(|i| s[12 + n + 86 * i]).collect()), "mode {mode}, column {n}");
        }
        for n in 0..52 {
            let row = (0..43).map(|i| 12 + (n / 2 * 86 + n % 2 + 88 * i) % 2236);
            let row = row.chain([2248 + n, 2300 + n]).map(|i| s[i]).collect();
            assert!(adds_up(row), "mode {mode}, diagonal {n}");
        }
    }
    // A sector that has them comes back whole.
    let mut s = noise(SECTOR);
    s[15] = 1;
    s[16..].fill(3);
    whole(&mut s);
    let disc = Track(b"CHTR", "TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:1".into(), [&s[..], &[9; 96]].concat());
    let t = tempfile::tempdir().unwrap();
    let c = Chd::open(&put(t.path(), "a.chd", &chd(&[disc], CD))).unwrap();
    assert!(c.unit(0, FRAME).unwrap() == [&s[..], &[9; 96]].concat());
    assert_eq!(c.sector(0, 0), Some(vec![3; DATA]));
}

#[test]
fn what_cant_be_read_says_nothing() {
    let good = made::dreamcast("T-12345N");
    let with = |at: usize, b: &[u8]| {
        let mut f = good.clone();
        f[at..at + b.len()].copy_from_slice(b);
        said(&f)
    };
    assert!(with(0, b"M").is_some());
    let bad: [(&str, usize, &[u8]); 10] = [
        ("another kind of file", 0, b"X"),
        ("an older version", 12, &[0, 0, 0, 4]),
        ("packed in an unknown way", 16, b"cdzs"),
        ("no size", 32, &[0; 8]),
        ("larger than any disc", 32, &[255; 8]),
        ("a list outside the file", 40, &[255; 8]),
        ("notes outside the file", 48, &[255; 8]),
        ("no pieces", 56, &[0; 4]),
        ("very large pieces", 56, &[255; 4]),
        ("a part of another file", 104, &[1]),
    ];
    for (what, at, b) in bad {
        assert_eq!(with(at, b), None, "{what}");
    }
    assert_eq!((said(b""), said(b"MComprHD"), said(&good[..good.len() - 1])), (None, None, None));
    // Notes that go round in a circle.
    let first = u64::from_be_bytes(good[48..56].try_into().unwrap()) as usize;
    assert_eq!(with(first + 8, &good[48..56]), None);
    // (A CD, and one with too few tracks.)
    let cd = |said: &str| said_of(&[track(b"CHGD", said, &[7; DATA], DATA)]);
    fn said_of(t: &[Track]) -> Option<Number> {
        said(&chd(t, CD))
    }
    assert_eq!(cd("TRACK:1 TYPE:MODE1 SUBTYPE:NONE FRAMES:{} PAD:0"), None);
    for wrong in
        ["", "TRACK:2 TYPE:MODE1 FRAMES:1", "TRACK:1 TYPE:MODE1 FRAMES:-1", "TRACK:1 TYPE:MODE1", "TRACK:1 FRAMES:1"]
    {
        assert_eq!(cd(wrong), None, "{wrong}");
    }
}

/// Whatever is wrong with a file, it is read without an end or a fall, and never to another number.
#[test]
fn a_damaged_file_never_says_another_number() {
    let right = [Some(Number::Dreamcast("T-12345N".into())), sony("TEST-12345"), sony("SLUS-12345")];
    let mut game = noise(DATA);
    game[..16].copy_from_slice(b"SEGA SEGAKATANA ");
    game[0x40..0x4A].copy_from_slice(b"T-12345N  ");
    let files = [gd(&game, CD), made::psp("TEST-12345"), made::playstation("SLUS-12345")];
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("a.chd");
    let read = |b: &[u8]| {
        std::fs::write(&path, b).unwrap();
        Chd::open(&path).and_then(read_number)
    };
    for (good, right) in files.iter().zip(right) {
        assert_eq!(read(good), right);
        for n in 0..good.len().min(6000) {
            // (All of the beginning and the end, where the lists are, and some of the rest.)
            let at = if n < 3000 { n } else { good.len() - 1 - (n - 3000) };
            for change in [1 << (n % 8), 0xFF] {
                let mut b = good.clone();
                b[at] ^= change;
                let got = read(&b);
                assert!(got.is_none() || got == right, "byte {at}: {got:?}");
            }
        }
        for n in 0..200 {
            assert_eq!(read(&good[..good.len() * n / 200]), None, "cut off at {n}");
        }
    }
}

#[test]
fn a_changed_file_is_read_again() {
    let t = tempfile::tempdir().unwrap();
    let f = put(t.path(), "a.chd", &made::dreamcast("T-12345N"));
    assert_eq!(number(&f), Some(Number::Dreamcast("T-12345N".into())));
    put(t.path(), "a.chd", &made::psp("TEST-12345"));
    assert_eq!(number(&f), sony("TEST-12345"));
    std::fs::remove_file(&f).unwrap();
    assert_eq!(number(&f), None);
}
