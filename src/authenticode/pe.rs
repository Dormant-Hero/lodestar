//! A Windows program's file: where its signature is, and the hash of everything else.

use super::Refused;
use super::cert::Hash;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// More than any signature needs (the stores' have 10 to 15 KB).
const MOST: u64 = 1 << 20;

pub struct Signed {
    /// The signature, as it is written.
    pub block: Vec<u8>,
    /// What the signature can't cover, because it is filled in after signing: a checksum, and
    /// where the signature itself is.
    checksum: u64,
    place: u64,
    /// The signature starts here, and goes to the end of the file.
    end: u64,
}

impl Signed {
    pub fn read(f: &mut File) -> Result<Signed, Refused> {
        let len = f.metadata().map_err(|_| Refused::Unreadable)?.len();
        let dos = bytes(f, 0, 64)?;
        if !dos.starts_with(b"MZ") {
            return Err(Refused::NotSigned);
        }
        let head = u32_at(&dos, 0x3c) as u64;
        let nt = bytes(f, head, 26)?;
        if !nt.starts_with(b"PE\0\0") {
            return Err(Refused::NotSigned);
        }
        let opt = head + 24;
        // 32-bit, 64-bit: how long the part before the list of tables is.
        let list = match (nt[24], nt[25]) {
            (0x0b, 1) => 96,
            (0x0b, 2) => 112,
            _ => return Err(Refused::NotSigned),
        };
        let size = u16::from_le_bytes([nt[20], nt[21]]) as u64;
        // The fifth table is the signature.
        let place = opt + list + 4 * 8;
        if size < list + 5 * 8 || u32_at(&bytes(f, opt + list - 4, 4)?, 0) < 5 {
            return Err(Refused::NotSigned);
        }
        let at = bytes(f, place, 8)?;
        let (start, long) = (u32_at(&at, 0) as u64, u32_at(&at, 4) as u64);
        if start == 0 || long == 0 {
            return Err(Refused::NotSigned);
        }
        // It is the last thing in the file: whatever came after it would be covered by nothing.
        if start < opt + size || long <= 8 || long > MOST || start + long != len {
            return Err(Refused::BadSignature);
        }
        let table = bytes(f, start, long as usize)?;
        // One signature of the usual kind (version 2, PKCS #7), filled up to 8 bytes.
        let own = u32_at(&table, 0) as u64;
        if own <= 8 || own.next_multiple_of(8) != long || table[4..8] != [0, 2, 2, 0] {
            return Err(Refused::BadSignature);
        }
        Ok(Signed { block: without_filling(&table[8..])?.to_vec(), checksum: opt + 64, place, end: start })
    }

    /// The hash of the program without the parts a signature can't cover.
    pub fn hash(&self, f: &mut File, with: Hash) -> Result<Vec<u8>, Refused> {
        let mut hash = ring::digest::Context::new(with.with());
        let mut buf = vec![0; 1 << 16];
        for (from, to) in [(0, self.checksum), (self.checksum + 4, self.place), (self.place + 8, self.end)] {
            f.seek(SeekFrom::Start(from)).map_err(|_| Refused::Unreadable)?;
            let mut left = to - from;
            while left > 0 {
                let part = &mut buf[..left.min(1 << 16) as usize];
                f.read_exact(part).map_err(|_| Refused::Unreadable)?;
                hash.update(part);
                left -= part.len() as u64;
            }
        }
        Ok(hash.finish().as_ref().to_vec())
    }
}

/// The signature without the zeros after it. Anything else there is covered by nothing, and an
/// installer may read it: refused.
fn without_filling(b: &[u8]) -> Result<&[u8], Refused> {
    let mut r = super::Reader::new(b);
    r.any()?;
    let filling = r.rest();
    if filling.len() >= 8 || filling.iter().any(|x| *x != 0) {
        return Err(Refused::BadSignature);
    }
    Ok(&b[..b.len() - filling.len()])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// So many bytes from there. A file that ends before is no signed program.
fn bytes(f: &mut File, at: u64, n: usize) -> Result<Vec<u8>, Refused> {
    let mut b = vec![0; n];
    f.seek(SeekFrom::Start(at)).map_err(|_| Refused::Unreadable)?;
    match f.read_exact(&mut b) {
        Ok(()) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Err(Refused::NotSigned),
        Err(_) => Err(Refused::Unreadable),
    }
}
