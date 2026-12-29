//! Made-up `.chd` files, for tests.

use super::{DATA, FRAME, SECTOR, crc16, whole};
use crate::scan::emulation::tests::{iso, raw_bin};
use std::io::Write;

/// A track: which kind of note tells of it, what that says, and its sectors, each with what is stored beside it.
pub struct Track(pub &'static [u8; 4], pub String, pub Vec<u8>);

/// … of these sectors of `size` bytes. `{}` in what is said of it: how many.
pub fn track(tag: &'static [u8; 4], said: &str, sectors: &[u8], size: usize) -> Track {
    let mut all = vec![];
    for s in sectors.chunks(size) {
        all.extend_from_slice(s);
        all.resize(all.len().next_multiple_of(FRAME), 0);
    }
    Track(tag, said.replace("{}", &(all.len() / FRAME).to_string()), all)
}

/// How its pieces are packed, and how many sectors are in one.
#[derive(Clone, Copy)]
pub struct Packing(pub [&'static [u8; 4]; 4], pub usize);

/// As `chdman` packs a CD.
pub const CD: Packing = Packing([b"cdlz", b"cdzl", b"cdfl", &[0; 4]], 8);
/// … and a DVD or UMD.
pub const DVD: Packing = Packing([b"lzma", b"zlib", b"huff", b"flac"], 2);

/// A Dreamcast game's disc.
pub fn dreamcast(number: &str) -> Vec<u8> {
    let mut game = vec![b' '; DATA];
    game[..16].copy_from_slice(b"SEGA SEGAKATANA ");
    game[0x40..0x40 + number.len()].copy_from_slice(number.as_bytes());
    gd(&game, CD)
}

pub fn gd(game: &[u8], packing: Packing) -> Vec<u8> {
    let said =
        |n, kind, more| format!("TRACK:{n} TYPE:{kind} SUBTYPE:NONE FRAMES:{{}} PAD:0 {more} PGSUB:NONE POSTGAP:0");
    let sound: Vec<u8> = (0..SECTOR * 5).map(|i| ((i * i) >> 7) as u8).collect();
    let tracks = [
        track(b"CHGD", &said(1, "MODE1", "PREGAP:0 PGTYPE:MODE1"), &[7; DATA * 9], DATA),
        track(b"CHGD", &said(2, "AUDIO", "PREGAP:2 PGTYPE:VAUDIO"), &sound, SECTOR),
        track(b"CHGD", &said(3, "MODE1", "PREGAP:150 PGTYPE:MODE1"), game, DATA),
    ];
    chd(&tracks, packing)
}

/// A PlayStation game's disc.
pub fn playstation(number: &str) -> Vec<u8> {
    let (letters, digits) = number.split_once('-').unwrap();
    let start = format!("BOOT = cdrom:\\{letters}_{}.{};1\r\n", &digits[..3], &digits[3..]);
    let said = "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:{} PREGAP:0 PGTYPE:MODE1 PGSUB:RW POSTGAP:0";
    chd(&[track(b"CHT2", said, &raw_bin(&iso(&[("SYSTEM.CNF", start.as_bytes())])), SECTOR)], CD)
}

/// A PSP game's disc.
pub fn psp(number: &str) -> Vec<u8> {
    dvd(&iso(&[("UMD_DATA.BIN", format!("{number}|0123456789ABCDEF|0001|G").as_bytes())]), DVD)
}

pub fn dvd(disc: &[u8], packing: Packing) -> Vec<u8> {
    file(disc, DATA, &[(b"DVD ", String::new())], packing)
}

pub fn chd(tracks: &[Track], packing: Packing) -> Vec<u8> {
    let mut all = vec![];
    let mut notes = vec![];
    for Track(tag, said, sectors) in tracks {
        all.extend_from_slice(sectors);
        all.resize(all.len().next_multiple_of(FRAME * 4), 0);
        notes.push((*tag, said.clone()));
    }
    file(&all, FRAME, &notes, packing)
}

fn file(disc: &[u8], sector: usize, notes: &[(&[u8; 4], String)], packing: Packing) -> Vec<u8> {
    let Packing(ways, each) = packing;
    let piece = sector * each;
    let mut out = vec![0; 124];
    let first = out.len() as u64;
    let plain = *ways[0] == [0; 4];
    // The pieces: each packed in the way that makes it smallest, if one does.
    let mut list: Vec<(u8, usize, u64, u16)> = vec![];
    let mut seen: Vec<Vec<u8>> = vec![];
    if plain {
        out.resize(piece, 0);
    }
    for p in disc.chunks(piece) {
        let mut p = p.to_vec();
        p.resize(piece, 0);
        let at = out.len() as u64;
        let same = seen.iter().position(|s| *s == p).filter(|_| !plain);
        if let Some(n) = same {
            list.push((5, 0, n as u64, 0));
        } else {
            let packed = ways.iter().enumerate().filter_map(|(i, w)| Some((i, pack(w, &p)?)));
            let best = packed.min_by_key(|(_, b)| b.len()).filter(|(_, b)| b.len() < piece);
            let (kind, b) = best.map_or((4, p.clone()), |(i, b)| (i as u8, b));
            list.push((kind, b.len(), at, crc16(0xFFFF, &p)));
            out.extend(b);
        }
        seen.push(p);
    }
    let map = out.len() as u64;
    if plain {
        out.extend(list.iter().flat_map(|l| ((l.2 / piece as u64) as u32).to_be_bytes()));
    } else {
        out.extend(packed_list(&list, first));
    }
    let meta = if notes.is_empty() { 0 } else { out.len() as u64 };
    for (i, (tag, said)) in notes.iter().enumerate() {
        let next = if i + 1 < notes.len() { out.len() as u64 + 17 + said.len() as u64 } else { 0 };
        out.extend_from_slice(*tag);
        // (The top byte is something else than the length.)
        out.extend((1 << 24 | (said.len() as u32 + 1)).to_be_bytes());
        out.extend(next.to_be_bytes());
        out.extend_from_slice(said.as_bytes());
        out.push(0);
    }
    let mut head = b"MComprHD".to_vec();
    head.extend([124u32, 5].iter().flat_map(|n| n.to_be_bytes()));
    ways.iter().for_each(|w| head.extend_from_slice(*w));
    head.extend([disc.len() as u64, map, meta].iter().flat_map(|n| n.to_be_bytes()));
    head.extend([piece as u32, sector as u32].iter().flat_map(|n| n.to_be_bytes()));
    out[..head.len()].copy_from_slice(&head);
    out
}

fn packed_list(list: &[(u8, usize, u64, u16)], first: u64) -> Vec<u8> {
    let mut bits = vec![];
    let mut put = |v: u32, n: u32| bits.extend((0..n).rev().map(|i| v >> i & 1 == 1));
    // Codes of 1, 2 … bits for the values below, the longest being 0: 0, 4, 5, 7, 8 and 1; then the rest none.
    let lengths = [1, 5, 0, 0, 2, 3, 0, 4, 5];
    for n in lengths {
        match n {
            1 => (0..2).for_each(|_| put(1, 4)),
            n => put(n, 4),
        }
    }
    // Seven more without one: said as a repetition.
    [1, 0, 7 - 3].into_iter().for_each(|n| put(n, 4));
    let code = |v: u8| match v {
        1 => (0b00000, 5),
        8 => (0b00001, 5),
        7 => (0b0001, 4),
        5 => (0b001, 3),
        4 => (0b01, 2),
        0 => (0b1, 1),
        _ => unreachable!(),
    };
    let mut i = 0;
    while i < list.len() {
        let kind = list[i].0;
        let run = list[i..].iter().take_while(|l| l.0 == kind).count();
        put(code(kind).0, code(kind).1);
        i += 1;
        // (A repetition's length is in the same codes: only these values can be said.)
        let (small, large) = (3 + 1, 19 + (4 << 4) + 5);
        let again = if run > large { large } else { small };
        if run > again {
            let said: &[u8] = if again == large { &[8, 4, 5] } else { &[7, 1] };
            said.iter().for_each(|v| put(code(*v).0, code(*v).1));
            i += again;
        }
    }
    for l in list {
        match l.0 {
            0..=3 => {
                put(l.1 as u32, 17);
                put(l.3 as u32, 16);
            }
            4 => put(l.3 as u32, 16),
            _ => put(l.2 as u32, 12),
        }
    }
    let packed: Vec<u8> =
        bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |b, (i, on)| b | (*on as u8) << (7 - i))).collect();
    let plain = |l: &(u8, usize, u64, u16)| {
        let mut e = vec![l.0];
        e.extend_from_slice(&(l.1 as u32).to_be_bytes()[1..]);
        e.extend_from_slice(&l.2.to_be_bytes()[2..]);
        e.extend(l.3.to_be_bytes());
        e
    };
    let crc = crc16(0xFFFF, &list.iter().flat_map(plain).collect::<Vec<_>>());
    let mut out = (packed.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&first.to_be_bytes()[2..]);
    out.extend(crc.to_be_bytes());
    out.extend([17, 12, 0, 0]);
    out.extend(packed);
    out
}

fn pack(way: &[u8; 4], piece: &[u8]) -> Option<Vec<u8>> {
    let deflate = |b: &[u8]| miniz_oxide::deflate::compress_to_vec(b, 9);
    match way {
        b"lzma" => Some(lzma(piece)),
        b"zlib" => Some(deflate(piece)),
        b"cdlz" | b"cdzl" => {
            let (mut main, mut beside, mut left_out) = (vec![], vec![], vec![0; (piece.len() / FRAME).div_ceil(8)]);
            for (i, s) in piece.chunks(FRAME).enumerate() {
                let mut sector = s[..SECTOR].to_vec();
                whole(&mut sector);
                if sector == s[..SECTOR] {
                    left_out[i / 8] |= 1 << (i % 8);
                    sector[..12].fill(0);
                    sector[2076..].fill(0);
                } else {
                    sector.copy_from_slice(&s[..SECTOR]);
                }
                main.extend(sector);
                beside.extend_from_slice(&s[SECTOR..]);
            }
            let main = if way == b"cdlz" { lzma(&main) } else { deflate(&main) };
            let len = (main.len() as u32).to_be_bytes();
            let len = &len[if piece.len() < 1 << 16 { 2 } else { 1 }..];
            Some([&left_out, len, &main, &deflate(&beside)].concat())
        }
        _ => None,
    }
}

fn lzma(b: &[u8]) -> Vec<u8> {
    let mut o = lzma_rust2::LzmaOptions::with_preset(6);
    (o.lc, o.lp, o.pb) = (3, 0, 2);
    let mut w = lzma_rust2::LzmaWriter::new_no_header(vec![], &o, false).unwrap();
    w.write_all(b).unwrap();
    w.finish().unwrap()
}
