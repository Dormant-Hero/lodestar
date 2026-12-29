//! The id an emulator names a game's save folder by, read from the game's own file: a few hundred
//! bytes of a header, never with a key. The library keeps only one serial for a game, which for
//! the 3DS and the Wii U is the product code, so it is read here again.
//!
//! None: the file doesn't say. Nothing is guessed then.

use super::{chd, gc_wii_header, is_chd, names, pfs0_title_id, read_at, u32be, u32le, u64be, u64le, wiiu_tmd};
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

fn parse(hex: &str) -> Option<u64> {
    let hex = hex.trim();
    (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u64::from_str_radix(hex, 16).ok())?
}

/// The title id of a Nintendo 3DS game: of a cartridge's first program (`.3ds`, `.cci`), or of a
/// program alone (`.cxi`, `.app`). These headers are plain in encrypted dumps too.
pub fn three_ds(rom: &Path) -> Option<u64> {
    let f = File::open(rom).ok()?;
    let head = read_at(&f, 0, 0x200)?;
    let program = |ncch: &[u8]| (ncch.get(0x100..0x104)? == b"NCCH").then(|| u64le(ncch, 0x118))?;
    let id = match head.get(0x100..0x104)? {
        b"NCSD" => {
            let unit = 0x200u64 << head.get(0x18E).copied()?.min(8);
            let first = read_at(&f, u32le(&head, 0x120)? as u64 * unit, 0x200)?;
            program(&first).or_else(|| u64le(&head, 0x108))
        }
        _ => program(&head),
    }?;
    // A game or a demo. An update's or DLC's own id names no save.
    matches!(id >> 32, 0x0004_0000 | 0x0004_0002).then_some(id)
}

/// The Wii U title whose saves `id` uses: an update and DLC have those of their game.
fn wiiu_game(id: u64) -> Option<u64> {
    match id >> 32 {
        // (A game, a demo.)
        0x0005_0000 | 0x0005_0002 => Some(id),
        0x0005_000C | 0x0005_000E => Some(0x0005_0000 << 32 | id & 0xFFFF_FFFF),
        _ => None,
    }
}

/// The title id of a Wii U game: an unpacked folder or the program in it, `title.tmd`, `.wua`.
/// Not of a `.wud` or `.wux`: all but its product code is encrypted.
pub fn wiiu(rom: &Path) -> Option<u64> {
    if rom.is_dir() {
        return wiiu_folder(rom);
    }
    match names::ext(&rom.file_name()?.to_string_lossy()).as_str() {
        "wua" => wua(&File::open(rom).ok()?),
        "tmd" => tmd(rom),
        "rpx" => {
            let code = rom.parent()?;
            let named = code.file_name()?.eq_ignore_ascii_case("code");
            named.then(|| wiiu_folder(code.parent()?))?
        }
        _ => None,
    }
}

fn tmd(file: &Path) -> Option<u64> {
    wiiu_game(parse(&wiiu_tmd(file)?.0)?)
}

/// As Cemu: `code/app.xml` counts before `meta/meta.xml`.
fn wiiu_folder(dir: &Path) -> Option<u64> {
    let of = |file: &str| {
        let text = crate::scan::util::read_text(dir.join(file)).ok()?;
        let doc = roxmltree::Document::parse(&text).ok()?;
        parse(doc.descendants().find(|e| e.has_tag_name("title_id"))?.text()?)
    };
    match of("code/app.xml").or_else(|| of("meta/meta.xml")) {
        Some(id) => wiiu_game(id),
        None => tmd(&dir.join("title.tmd")),
    }
}

/// A Wii U archive (ZArchive) has a folder for each title, `<title id>_v<version>`. As Cemu, the
/// first game in it counts. The list of names isn't compressed: only its first folder is read.
fn wua(f: &File) -> Option<u64> {
    const FOOTER: u64 = 144;
    let size = f.metadata().ok()?.len();
    let foot = read_at(f, size.checked_sub(FOOTER)?, FOOTER as usize)?;
    if u32be(&foot, 140)? != 0x169F_52D6 || u32be(&foot, 136)? != 0x61BF_3A01 || u64be(&foot, 128)? != size {
        return None;
    }
    // Six parts, each its place and size: the third has the names, the fourth the files.
    let part = |n: usize| {
        let (at, len) = (u64be(&foot, n * 16)?, u64be(&foot, n * 16 + 8)?);
        at.checked_add(len).is_some_and(|end| end <= size).then_some((at, len))
    };
    let ((names, names_len), (tree, tree_len)) = (part(2)?, part(3)?);
    let entries = |from: u64, count: u64| {
        let end = from.checked_add(count)?.checked_mul(16)?;
        (end <= tree_len).then(|| read_at(f, tree + from * 16, count as usize * 16))?
    };
    let root = entries(0, 1)?;
    let (first, count) = (u32be(&root, 4)? as u64, u32be(&root, 8)? as u64);
    let dirs = entries(first, count.min(64))?;
    dirs.as_chunks::<16>().0.iter().find_map(|e| {
        // (The top bit marks a file.)
        let at = u32be(e, 0).filter(|n| n >> 31 == 0)? as u64;
        let name = (at < names_len).then(|| read_at(f, names + at, 1 + 16 + 2))??;
        let len = *name.first()?;
        // (A name of 128 letters or more has a length of two bytes: not one of these.)
        let ours = (19..0x80).contains(&len) && name.get(17..19)? == b"_v";
        let id = parse(std::str::from_utf8(name.get(1..17)?).ok()?).filter(|_| ours)?;
        (wiiu_game(id) == Some(id)).then_some(id)
    })
}

/// The title ids the saves of a Wii disc may be under: one when the disc says it (an `.iso`),
/// else the two a disc with the game code `code` can have. (`00010004`: a game that also puts a
/// channel of its own on the Wii, such as Wii Fit.)
pub fn wii(rom: &Path, code: &str) -> Vec<u64> {
    if let Some(id) = File::open(rom).ok().and_then(|f| wii_disc(&f)) {
        return vec![id];
    }
    match code.as_bytes() {
        [a, b, c, d, ..] if code.bytes().all(|c| c.is_ascii_alphanumeric()) => {
            let low = u32::from_be_bytes([*a, *b, *c, *d]) as u64;
            vec![0x0001_0000 << 32 | low, 0x0001_0004 << 32 | low]
        }
        _ => vec![],
    }
}

/// From the ticket of the disc's game partition, which is plain.
fn wii_disc(f: &File) -> Option<u64> {
    if gc_wii_header(&read_at(f, 0, 0x80)?)?.1 != "nintendo_wii" {
        return None;
    }
    let groups = read_at(f, 0x40000, 0x20)?;
    (0..4).find_map(|g| {
        let count = u32be(&groups, g * 8)?.min(32) as usize;
        let list = read_at(f, (u32be(&groups, g * 8 + 4)? as u64) << 2, count * 8)?;
        let game = list.as_chunks::<8>().0.iter().find(|p| u32be(*p, 4) == Some(0))?;
        let id = u64be(&read_at(f, ((u32be(game, 0)? as u64) << 2) + 0x1DC, 8)?, 0)?;
        matches!(id >> 32, 0x0001_0000 | 0x0001_0004).then_some(id)
    })
}

/// The title id of a Switch game: of the ticket in an `.nsp` or `.nsz`, else the one in the
/// file's name. An update's or DLC's is that of its game.
pub fn switch(rom: &Path) -> Option<u64> {
    let name = rom.file_name()?.to_string_lossy();
    let ticket = || {
        let f = File::open(rom).ok()?;
        pfs0_title_id(&f, &read_at(&f, 0, 0x200)?)
    };
    let inside = matches!(names::ext(&name).as_str(), "nsp" | "nsz").then(ticket).flatten();
    let id = parse(&inside.or_else(|| names::switch_title_id(names::stem(&name)))?)?;
    // (0100…: a game's. A system title has a save of its own, never one of a game.)
    (id >> 56 == 1).then(|| names::switch_base(id)).filter(|id| *id >= 0x0100_0000_0001_0000)
}

/// The folder a PS4 or PS Vita game saves in, by its `param.sfo`: the one it names, which may be
/// another game's, else its own title id.
pub fn sfo_save_folder(sfo: &HashMap<String, String>) -> Option<String> {
    // (Where the first is there but empty, the emulators use no folder of the game's own.)
    let name = sfo.get("INSTALL_DIR_SAVEDATA").or_else(|| sfo.get("TITLE_ID"))?.trim();
    // (It becomes part of a path.)
    let plain =
        (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    plain.then(|| name.to_string())
}

/// The product number of a Dreamcast game, as its disc has it ("T-12345N"): of a `.gdi`, or a `.cue` or `.chd` of a
/// GD-ROM. Not of a `.cdi`. None too for a number that many discs have.
pub fn dreamcast(rom: &Path) -> Option<String> {
    if is_chd(rom) {
        return match chd::number(rom)? {
            chd::Number::Dreamcast(n) => Some(n),
            chd::Number::Sony(_) => None,
        };
    }
    let sheet = std::fs::metadata(rom).ok().filter(|m| m.is_file() && m.len() < 64 * 1024).map(|_| rom)?;
    let text = crate::scan::util::read_text(sheet).ok()?;
    let (track, at) = match names::ext(&rom.file_name()?.to_string_lossy()).as_str() {
        "gdi" => gdi_game(&text)?,
        "cue" => cue_game(&text)?,
        _ => return None,
    };
    dreamcast_number(&read_at(&File::open(rom.parent()?.join(track)).ok()?, at, 0x4A)?)
}

/// … from the first sector of the disc's game.
pub fn dreamcast_number(head: &[u8]) -> Option<String> {
    let number = std::str::from_utf8(head.get(0x40..0x4A)?).ok().filter(|_| head.starts_with(b"SEGA SEGAKATANA "))?;
    let number = number.trim_end().split('\0').next()?;
    let plain = !number.is_empty() && number.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
    (plain && !matches!(number, "T0000" | "T0000M")).then(|| number.to_string())
}

/// The file with a GD-ROM's game in it (always track 3, from sector 45000), and where its first sector's text starts.
fn gdi_game(text: &str) -> Option<(String, u64)> {
    text.lines().skip(1).find_map(|line| {
        // (Number, sector, kind, sector size, then the file, maybe in quotes, and where it starts in it.)
        let mut rest = line.trim_start();
        let mut word = || {
            let (word, more) = rest.split_once(char::is_whitespace)?;
            rest = more.trim_start();
            Some(word)
        };
        let [number, sector, kind, size] = [word()?, word()?, word()?, word()?];
        let (file, start) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => rest.split_once(char::is_whitespace)?,
        };
        let game = number.parse() == Ok(3) && sector == "45000" && kind == "4";
        let start: u64 = start.trim().parse().ok()?;
        game.then_some((file.to_string(), start.checked_add(in_sector(size)?)?))
    })
}

/// [`gdi_game`] of a cue sheet: the first track after the line that starts the disc's large area.
fn cue_game(text: &str) -> Option<(String, u64)> {
    let mut lines = text.lines().map(str::trim).skip_while(|l| !l.starts_with("REM HIGH-DENSITY")).skip(1);
    let file = lines.next()?.strip_prefix("FILE ")?.trim_start();
    let file = match file.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.0,
        None => file.split_once(char::is_whitespace)?.0,
    };
    let track = lines.next()?.strip_prefix("TRACK 03 MODE1/")?;
    let at = in_sector(track)?;
    (lines.next()? == "INDEX 01 00:00:00").then(|| (file.to_string(), at))
}

/// Where a sector of `size` bytes has its text.
fn in_sector(size: &str) -> Option<u64> {
    match size {
        "2048" => Some(0),
        "2352" => Some(16),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
