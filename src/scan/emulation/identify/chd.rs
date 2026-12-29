//! Reads a few sectors of a `.chd`, a disc image packed in pieces ("hunks"), to learn the game's number. (The format
//! as in libchdr's `src/libchdr_chd.c`, `libchdr_cdrom.c` and `libchdr_huffman.c`, read December 2026.)
//!
//! Version 5 only, which is made since 2012, and the packings `chdman` uses for a game's data by itself: LZMA and
//! deflate. Not Zstandard, nor a file that needs a parent file.
//!
//! A damaged file gives None: nothing is read outside the file, every size has a limit, and a piece counts only when
//! its checksum is right.

use super::{Disc, Probe, dash_serial, disc_probe, read_at, sfo_values, title_id, u32be, u64be};
use parking_lot::Mutex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The most bytes in a piece (`chdman`'s own limit).
const MAX_PIECE: usize = 1 << 20;
/// The most pieces: a UMD in the smallest ones has 0.9 million.
const MAX_PIECES: u64 = 1 << 20;
/// The most links from one piece to another with the same content.
const MAX_LINKS: usize = 16;

/// A CD's sector, what is stored beside each, and both.
const SECTOR: usize = 2352;
const BESIDE: usize = 96;
const FRAME: usize = SECTOR + BESIDE;
/// The part of a sector that files are in.
const DATA: usize = 2048;
/// A track is filled up to a multiple of this many sectors.
const TRACK_STEP: u64 = 4;

/// One piece of the disc, as the list of them says.
#[derive(Clone, Copy, Default)]
struct Piece {
    /// 0 to 3: packed, in that one of the file's four ways.
    kind: u8,
    crc: u16,
    len: u32,
    /// Where in the file it is; for [`SAME`], the other's place in the list.
    at: u64,
}

const PLAIN: u8 = 4;
const SAME: u8 = 5;
/// (The next is one in a parent file.)
const PARENT: u8 = 6;

enum List {
    Packed(Vec<Piece>),
    /// Nothing is packed: where the list is, and how many are in it.
    Plain(u64, u64),
}

/// A track's place among the file's sectors.
struct Track {
    kind: String,
    /// Of a GD-ROM (Dreamcast).
    gd: bool,
    first: u64,
    count: u64,
}

pub struct Chd {
    file: File,
    size: u64,
    /// Bytes in a piece.
    piece: usize,
    /// How its pieces are packed.
    ways: [[u8; 4]; 4],
    list: List,
    /// None on a DVD or UMD, which is one row of sectors.
    tracks: Vec<Track>,
    /// The piece read last.
    last: RefCell<Option<(u64, Vec<u8>)>>,
}

impl Chd {
    pub fn open(path: &Path) -> Option<Chd> {
        let file = File::open(path).ok()?;
        let size = file.metadata().ok().filter(|m| m.is_file())?.len();
        let head = bytes(&file, size, 0, 124)?;
        let known = head.starts_with(b"MComprHD") && u32be(&head, 8)? == 124 && u32be(&head, 12)? == 5;
        let parent = head[104..124].iter().any(|b| *b != 0);
        let piece = u32be(&head, 56)? as usize;
        if !known || parent || !(DATA..=MAX_PIECE).contains(&piece) {
            return None;
        }
        let count = u64be(&head, 32)?.div_ceil(piece as u64);
        if !(1..=MAX_PIECES).contains(&count) {
            return None;
        }
        let tracks = tracks(&file, size, u64be(&head, 48)?)?;
        let sector = if tracks.is_empty() { DATA } else { FRAME };
        if u32be(&head, 60)? as usize != sector || !piece.is_multiple_of(sector) {
            return None;
        }
        let ways: [[u8; 4]; 4] = std::array::from_fn(|i| std::array::from_fn(|n| head[16 + i * 4 + n]));
        let at = u64be(&head, 40)?;
        let list = if ways[0] == [0; 4] {
            List::Plain(at, count)
        } else {
            let head = bytes(&file, size, at, 16)?;
            let len = u32be(&head, 0)? as u64;
            // (No piece needs more than a code, a length or place, and a checksum: under 8 bytes.)
            let packed = (len <= 64 + 8 * count).then(|| bytes(&file, size, at.checked_add(16)?, len as usize))??;
            List::Packed(pieces(&head, &packed, count as usize, piece as u32)?)
        };
        Some(Chd { file, size, piece, ways, list, tracks, last: RefCell::new(None) })
    }

    /// The part files are in of the sector `n` of a track (counted from 0; a DVD is all one track).
    pub fn sector(&self, track: usize, n: u32) -> Option<Vec<u8>> {
        if self.tracks.is_empty() {
            return self.unit(n as u64, DATA).filter(|_| track == 0);
        }
        let t = self.tracks.get(track).filter(|t| (n as u64) < t.count)?;
        let s = self.unit(t.first + n as u64, FRAME)?;
        let at = match t.kind.as_str() {
            "MODE1" | "MODE1/2048" | "MODE2_FORM1" | "MODE2/2048" => 0,
            "MODE2" | "MODE2/2336" | "MODE2_FORM_MIX" => 8,
            "MODE1_RAW" | "MODE1/2352" | "MODE2_RAW" | "MODE2/2352" | "CDI/2352" => {
                if s[15] == 2 {
                    24
                } else {
                    16
                }
            }
            // (Sound.)
            _ => return None,
        };
        s.get(at..at + DATA).map(<[u8]>::to_vec)
    }

    /// The `n`th part of `size` bytes, which divides a piece.
    fn unit(&self, n: u64, size: usize) -> Option<Vec<u8>> {
        let each = (self.piece / size) as u64;
        let (piece, from) = (n / each, (n % each) as usize * size);
        let mut last = self.last.borrow_mut();
        if last.as_ref().is_none_or(|(n, _)| *n != piece) {
            *last = Some((piece, self.piece(piece)?));
        }
        last.as_ref()?.1.get(from..from + size).map(<[u8]>::to_vec)
    }

    fn piece(&self, n: u64) -> Option<Vec<u8>> {
        let read = |at, len| bytes(&self.file, self.size, at, len);
        let list = match &self.list {
            List::Packed(list) => list,
            List::Plain(list, count) => {
                let entry = (n < *count).then(|| read(list.checked_add(n * 4)?, 4))??;
                return match u32be(&entry, 0)? as u64 {
                    0 => Some(vec![0; self.piece]),
                    at => read(at * self.piece as u64, self.piece),
                };
            }
        };
        let mut n = usize::try_from(n).ok()?;
        for _ in 0..MAX_LINKS {
            let p = list.get(n)?;
            let out = match p.kind {
                // (Always to an earlier one.)
                SAME if p.at < n as u64 => {
                    n = p.at as usize;
                    continue;
                }
                PLAIN => read(p.at, self.piece)?,
                0..=3 if p.len as usize <= self.piece => {
                    unpack(&self.ways[p.kind as usize], &read(p.at, p.len as usize)?, self.piece)?
                }
                _ => return None,
            };
            return (crc16(0xFFFF, &out) == p.crc).then_some(out);
        }
        None
    }
}

/// `len` bytes of the file, all of them there.
fn bytes(f: &File, size: u64, at: u64, len: usize) -> Option<Vec<u8>> {
    let inside = at.checked_add(len as u64).is_some_and(|end| end <= size);
    inside.then(|| read_at(f, at, len))?.filter(|b| b.len() == len)
}

/// The disc's tracks, from the notes in the file that say them, each of which names the place of the next.
fn tracks(f: &File, size: u64, mut at: u64) -> Option<Vec<Track>> {
    let mut out: Vec<Track> = vec![];
    let mut first = 0;
    for _ in 0..1000 {
        if at == 0 {
            return Some(out);
        }
        let head = bytes(f, size, at, 16)?;
        let gd = matches!(&head[..4], b"CHGD" | b"CHGT");
        if gd || matches!(&head[..4], b"CHT2" | b"CHTR") {
            let len = (u32be(&head, 4)? & 0xFF_FFFF) as usize;
            let text = bytes(f, size, at.checked_add(16)?, len.min(512))?;
            let text = String::from_utf8_lossy(text.split(|b| *b == 0).next()?).into_owned();
            let of = |key: &str| text.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix(':'));
            let number = |key: &str| of(key).map_or(Some(0), |n| n.parse::<u32>().ok());
            let (frames, pregap) = (of("FRAMES")?.parse::<u32>().ok()? as u64, number("PREGAP")? as u64);
            // (The pause before a track is among its sectors only when its kind starts with a V.)
            let before = if of("PGTYPE").is_some_and(|k| k.starts_with('V')) { pregap } else { 0 };
            if number("TRACK")? as usize != out.len() + 1 || out.len() == 99 {
                return None;
            }
            let count = frames.checked_sub(before)?;
            out.push(Track { kind: of("TYPE")?.into(), gd, first: first + before, count });
            first += frames.next_multiple_of(TRACK_STEP);
        }
        at = u64be(&head, 8)?;
    }
    None
}

/// The list of the pieces, unpacked: first the kind of each, then its length, or place, and checksum.
fn pieces(head: &[u8], packed: &[u8], count: usize, piece: u32) -> Option<Vec<Piece>> {
    let mut at = u64be(head, 2)? & 0xFFFF_FFFF_FFFF;
    let wanted = u16::from_be_bytes([head[10], head[11]]);
    let (len_bits, same_bits) = (head[12] as u32, head[13] as u32);
    if len_bits > 32 || same_bits > 32 {
        return None;
    }
    let mut bits = Bits { of: packed, at: 0 };
    let codes = Codes::read(&mut bits)?;
    let mut out = vec![Piece::default(); count];
    let (mut kind, mut again) = (0, 0);
    for p in &mut out {
        if again > 0 {
            again -= 1;
        } else {
            match codes.next(&mut bits)? {
                7 => again = 2 + codes.next(&mut bits)? as u32,
                8 => again = 18 + ((codes.next(&mut bits)? as u32) << 4) + codes.next(&mut bits)? as u32,
                k => kind = k,
            }
        }
        p.kind = kind;
    }
    let (mut same, mut crc) = (0u32, 0xFFFF);
    for p in &mut out {
        p.at = at;
        match p.kind {
            0..=3 => {
                p.len = bits.read(len_bits)?;
                p.crc = bits.read(16)? as u16;
                at += p.len as u64;
            }
            PLAIN => {
                p.len = piece;
                p.crc = bits.read(16)? as u16;
                at += piece as u64;
            }
            SAME => {
                same = bits.read(same_bits)?;
                p.at = same as u64;
            }
            // (The same as the last such one, or as the one after that.)
            9 | 10 => {
                same = same.checked_add(p.kind as u32 - 9)?;
                (p.kind, p.at) = (SAME, same as u64);
            }
            // In a parent file, or no kind there is.
            PARENT.. => return None,
        }
        let (len, place) = (p.len.to_be_bytes(), p.at.to_be_bytes());
        crc = crc16(crc, &[p.kind, len[1], len[2], len[3]]);
        crc = crc16(crc, &place[2..]);
        crc = crc16(crc, &p.crc.to_be_bytes());
    }
    (crc == wanted).then_some(out)
}

/// Bits, the highest of each byte first.
struct Bits<'a> {
    of: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n` (32 at most), with zeros after the end.
    fn peek(&self, n: u32) -> u32 {
        let from = (self.at / 8).min(self.of.len());
        let rest = &self.of[from..];
        let mut eight = [0; 8];
        let len = rest.len().min(8);
        eight[..len].copy_from_slice(&rest[..len]);
        let v = u64::from_be_bytes(eight) << (self.at % 8);
        if n == 0 { 0 } else { (v >> (64 - n)) as u32 }
    }

    /// None: they aren't all there.
    fn skip(&mut self, n: u32) -> Option<()> {
        self.at += n as usize;
        (self.at <= self.of.len() * 8).then_some(())
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        let v = self.peek(n);
        self.skip(n).map(|()| v)
    }
}

/// The codes of 16 values, 8 bits long at most: for each 8 bits that can come next, the value and how many are its.
struct Codes([(u8, u8); 256]);

impl Codes {
    fn read(bits: &mut Bits) -> Option<Codes> {
        let mut lengths = vec![];
        while lengths.len() < 16 {
            match bits.read(4)? {
                // A 1 says that something is repeated; two of them are a 1.
                1 => match bits.read(4)? {
                    1 => lengths.push(1),
                    n => {
                        let times = bits.read(4)? as usize + 3;
                        lengths.extend(std::iter::repeat_n(n, times));
                    }
                },
                n => lengths.push(n),
            }
        }
        if lengths.len() != 16 || lengths.iter().any(|n| *n > 8) {
            return None;
        }
        // The longest codes come first, counted up from 0.
        let mut table = [(0, 0); 256];
        let mut from = 0usize;
        for len in (1..=8).rev() {
            let wide = 1usize << (8 - len);
            for (value, _) in lengths.iter().enumerate().filter(|(_, n)| **n == len) {
                table.get_mut(from..from + wide)?.fill((value as u8, len as u8));
                from += wide;
            }
            // (The next shorter ones start at a whole one of theirs.)
            if len > 1 && !from.is_multiple_of(wide * 2) {
                return None;
            }
        }
        Some(Codes(table))
    }

    fn next(&self, bits: &mut Bits) -> Option<u8> {
        let (value, len) = self.0[bits.peek(8) as usize];
        (len > 0).then(|| bits.skip(len as u32))??;
        Some(value)
    }
}

/// Unpack a piece of `size` bytes.
fn unpack(way: &[u8; 4], packed: &[u8], size: usize) -> Option<Vec<u8>> {
    match way {
        b"lzma" => lzma(packed, size),
        b"zlib" => deflate(packed, size),
        b"cdlz" => sectors(lzma, packed, size),
        b"cdzl" => sectors(deflate, packed, size),
        _ => None,
    }
}

fn deflate(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(packed, size).ok().filter(|b| b.len() == size)
}

fn lzma(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = vec![0; size];
    // (It is always packed with these three, and nothing in the file says so.)
    let r = lzma_rust2::LzmaReader::new(packed, size as u64, 3, 0, 2, size.max(4096) as u32, None);
    r.ok()?.read_exact(&mut out).ok()?;
    Some(out)
}

/// A piece of CD sectors: a bit for each whose beginning and correction codes are left out, the length of the packed
/// sectors, those, and what is stored beside them, always as deflate.
fn sectors(unpack: fn(&[u8], usize) -> Option<Vec<u8>>, packed: &[u8], size: usize) -> Option<Vec<u8>> {
    let count = size / FRAME;
    let (left_out, rest) = packed.split_at_checked(count.div_ceil(8))?;
    let (len, rest) = rest.split_at_checked(if size < 1 << 16 { 2 } else { 3 })?;
    let len = len.iter().fold(0, |n, b| n << 8 | *b as usize);
    let (main, beside) = rest.split_at_checked(len)?;
    let (main, beside) = (unpack(main, count * SECTOR)?, deflate(beside, count * BESIDE)?);
    let mut out = Vec::with_capacity(size);
    for (i, (sector, more)) in main.as_chunks::<SECTOR>().0.iter().zip(beside.as_chunks::<BESIDE>().0).enumerate() {
        let from = out.len();
        out.extend_from_slice(sector);
        out.extend_from_slice(more);
        if left_out[i / 8] >> (i % 8) & 1 == 1 {
            whole(&mut out[from..from + SECTOR]);
        }
    }
    Some(out)
}

/// Put a sector's beginning and its correction codes back (ECMA-130, annex A).
fn whole(s: &mut [u8]) {
    s[..12].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0]);
    // (Mode 2: as if its address were zeros.)
    let address = [s[12], s[13], s[14], s[15]];
    if address[3] == 2 {
        s[12..16].fill(0);
    }
    codes(s, 86, 24, 2, 86, 2076);
    codes(s, 52, 43, 86, 88, 2248);
    s[12..16].copy_from_slice(&address);
}

/// The two correction bytes of each of `rows` rows of `len` bytes, which lie `step` apart, wrapping around.
fn codes(s: &mut [u8], rows: usize, len: usize, pair: usize, step: usize, to: usize) {
    // Times 2, and divided by 3, where bytes are polynomials (modulo 0x11D).
    const fn twice(b: u8) -> u8 {
        b << 1 ^ if b & 0x80 != 0 { 0x1D } else { 0 }
    }
    const THIRD: [u8; 256] = {
        let mut t = [0; 256];
        let mut i = 0;
        while i < 256 {
            t[(i as u8 ^ twice(i as u8)) as usize] = i as u8;
            i += 1;
        }
        t
    };
    for row in 0..rows {
        let mut at = row / 2 * pair + row % 2;
        let (mut a, mut b) = (0, 0);
        for _ in 0..len {
            let byte = s[12 + at];
            at = (at + step) % (rows * len);
            a = twice(a ^ byte);
            b ^= byte;
        }
        a = THIRD[(twice(a) ^ b) as usize];
        (s[to + row], s[to + rows + row]) = (a, a ^ b);
    }
}

/// CRC-16 with the polynomial 0x1021, going on from `crc`.
fn crc16(crc: u16, of: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut t = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = (i as u16) << 8;
            let mut bit = 0;
            while bit < 8 {
                c = c << 1 ^ if c & 0x8000 != 0 { 0x1021 } else { 0 };
                bit += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    of.iter().fold(crc, |c, b| c << 8 ^ TABLE[(c >> 8 ^ *b as u16) as usize])
}

/// The game's number, by the kind of disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Number {
    /// As the disc has it ("T-12345N").
    Dreamcast(String),
    /// A PlayStation, PS2 or PSP game's ("SLUS-12345").
    Sony(String),
}

/// The number of the game in the `.chd` at `path`. None: it doesn't say, or can't be read.
pub fn number(path: &Path) -> Option<Number> {
    /// The file's size and time, when it was read, and what it said.
    type Known = (u64, Option<SystemTime>, Instant, Option<Number>);
    // (Each look at a game asks again, and for other games that may have its number.)
    static KNOWN: Mutex<Option<HashMap<PathBuf, Known>>> = Mutex::new(None);
    // One that couldn't be read is tried again after a while: its drive may have been away.
    const AGAIN: Duration = Duration::from_secs(300);
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let (size, time) = (m.len(), m.modified().ok());
    if let Some((s, t, read, said)) = KNOWN.lock().as_ref().and_then(|k| k.get(path))
        && (*s, *t) == (size, time)
        && (said.is_some() || read.elapsed() < AGAIN)
    {
        return said.clone();
    }
    let said = Chd::open(path).and_then(read_number);
    KNOWN.lock().get_or_insert_default().insert(path.into(), (size, time, Instant::now(), said.clone()));
    said
}

fn read_number(chd: Chd) -> Option<Number> {
    // (A GD-ROM's game is always in track 3.)
    if chd.tracks.first().is_some_and(|t| t.gd) {
        return title_id::dreamcast_number(&chd.sector(2, 0)?).map(Number::Dreamcast);
    }
    let disc = Disc::Chd(Box::new(chd));
    // (PPSSPP goes by this one: its `Core/PSPLoaders.cpp`. The library takes the one on the disc's label first.)
    let psp = disc.file("PSP_GAME/PARAM.SFO", 0x4000).and_then(|b| sfo_values(&b).remove("DISC_ID"));
    if let Some(n) = psp.filter(|n| !n.trim().is_empty()) {
        return Some(Number::Sony(dash_serial(&n)));
    }
    let mut p = Probe::default();
    disc_probe(&disc, &mut p);
    p.serial.map(Number::Sony)
}

#[cfg(test)]
pub mod made;
#[cfg(test)]
mod tests;
