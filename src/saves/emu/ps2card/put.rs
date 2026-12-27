//! Writing a memory card.

use super::{PAGE, RAW_PAGE};

/// The parity of the bits in `b`.
const fn odd(b: u8) -> u8 {
    (b.count_ones() & 1) as u8
}

/// For each byte: in bit 7 its parity, in the others that of parts of it.
const COLUMNS: [u8; 256] = {
    let parts = [0x55, 0x33, 0x0f, 0, 0xaa, 0xcc, 0xf0, 0xff];
    let mut out = [0; 256];
    let mut b = 0;
    while b < 256 {
        let mut i = 0;
        while i < parts.len() {
            out[b] |= odd(b as u8 & parts[i]) << i;
            i += 1;
        }
        b += 1;
    }
    out
};

/// The 16 bytes a card keeps after a page: three for each 128 of it, so that one wrong bit can be put right.
pub fn check_data(page: &[u8]) -> [u8; RAW_PAGE - PAGE] {
    let mut out = [0; RAW_PAGE - PAGE];
    for (part, to) in page.chunks(128).zip(out.chunks_mut(3)) {
        let (mut column, mut low, mut high) = (0u8, 0u8, 0u8);
        for (i, b) in part.iter().enumerate() {
            let c = COLUMNS[usize::from(*b)];
            column ^= c;
            if c & 0x80 != 0 {
                low ^= !(i as u8);
                high ^= i as u8;
            }
        }
        to.copy_from_slice(&[!column & 0x77, !low & 0x7f, !high & 0x7f]);
    }
    out
}

#[cfg(test)]
mod tests;
