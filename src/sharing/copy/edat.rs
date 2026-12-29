//! A PS3 game's `.edat` files: most are data like any other, some need a licence. That is told by what is in them, on
//! both PCs. The licences themselves (`.rap`, `.rif`) never go, whatever is in them.
//!
//! As RPCS3 reads them (`sceNp.cpp`'s `npDrmIsAvailable` and `unedat.cpp`, read December 2026): "NPD\0", and at 8 the kind
//! of licence as a big-endian number. For kind 3 it needs none, for any other it wants the content's `.rap`. What begins
//! with neither that nor "SCE\0" it takes as it is.

use std::path::Path;

/// So much of the beginning tells: the two headers.
pub const HEAD: usize = 0x90;
/// Shorter than that nothing is told, not even that it isn't protected. (A `.rap` is 16 bytes, under any name.)
const SHORTEST: u64 = 17;
/// Protected in another way, or a licence itself: a program, a PSP's (as PPSSPP's `scePspNpDrm_user.cpp` knows it),
/// and the inside of an unlock (see [`is_an_unlock`]).
const NOT_THESE: &[&[u8]] = &[b"SCE\0", b"\0PSPEDAT", b"\0PGD", b"GOMA"];
/// The folder consoles keep licences in.
const LICENCES: &str = "exdata";

/// Whether what is in the file at `path` decides, rather than its name.
pub fn is_one(path: &str) -> bool {
    // (By the last dot, also where nothing is before it.)
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').is_some_and(|(_, ending)| ending.eq_ignore_ascii_case("edat"))
}

/// Whether one may be in a game that is copied, before anything is known of what is in it.
pub fn may_be(path: &str, size: u64) -> bool {
    size >= SHORTEST && !path.split('/').any(|p| p.eq_ignore_ascii_case(LICENCES))
}

/// Whether it is data like any other: it needs no licence, and is none. `head`: its first [`HEAD`] bytes, or all of it.
pub fn is_data(path: &str, head: &[u8]) -> bool {
    if !may_be(path, head.len() as u64) || NOT_THESE.iter().any(|m| head.starts_with(m)) {
        return false;
    }
    if !head.starts_with(b"NPD\0") {
        return true;
    }
    head.len() >= HEAD && head[8..12] == 3u32.to_be_bytes() && !is_an_unlock(path, head)
}

/// What makes a full game of a trial: it needs no licence, as it is one. RPCS3 looks for it by the content's id, which
/// is in it too.
fn is_an_unlock(path: &str, head: &[u8]) -> bool {
    let id = head[0x10..0x40].split(|b| *b == 0).next().unwrap_or_default();
    let name = Path::new(path).file_stem().unwrap_or_default().as_encoded_bytes();
    !id.is_empty() && name.eq_ignore_ascii_case(id)
}

#[cfg(test)]
pub(in crate::sharing) mod tests {
    use super::*;

    /// A made-up one: its licence's kind, the content's id, and something after the headers.
    pub fn made_up(kind: u32, id: &str) -> Vec<u8> {
        let mut b = b"NPD\0\0\0\0\x04".to_vec();
        b.extend(kind.to_be_bytes());
        b.extend(1u32.to_be_bytes());
        b.extend(id.as_bytes());
        b.resize(HEAD + 40, 0);
        b
    }

    const ID: &str = "XX0000-TEST00000_00-0000000000000000";

    #[test]
    fn data_goes_and_what_needs_a_licence_stays() {
        let of = |kind| is_data("Q/USRDIR/a.edat", &made_up(kind, ID));
        assert!(of(3));
        // (The last is 3 the wrong way round.)
        for kind in [0, 1, 2, 4, 7, u32::MAX, 3 << 24] {
            assert!(!of(kind), "{kind}");
        }
        assert!(is_data("a.EDAT", b"just some data of the game"), "not protected at all");
        for start in NOT_THESE {
            assert!(!is_data("a.edat", &[start, &[7; 200][..]].concat()), "{start:?}");
        }
    }

    #[test]
    fn what_cant_be_told_stays() {
        let whole = made_up(3, ID);
        assert!(is_data("a.edat", &whole[..HEAD]));
        for n in [0, 4, 12, 16, HEAD - 1] {
            assert!(!is_data("a.edat", &whole[..n]), "{n}");
        }
        assert!(!is_data("a.edat", b"short") && !is_data("a.edat", &[7; 16]), "as long as a .rap");
    }

    #[test]
    fn a_licence_among_them_stays() {
        let unlock = made_up(3, ID);
        for name in [format!("Q/{ID}.edat"), format!("{}.EDAT", ID.to_lowercase())] {
            assert!(!is_data(&name, &unlock), "{name}");
        }
        for path in ["exdata/a.edat", "Q/ExData/x/a.edat"] {
            assert!(!is_data(path, &unlock) && !may_be(path, 500), "{path}");
        }
        assert!(is_data("Q/exdata2/a.edat", &unlock));
    }

    #[test]
    fn only_these_are_told_by_what_is_in_them() {
        assert!(["a.edat", "d/A.EDAT", "d/.edat"].iter().all(|p| is_one(p)));
        assert!(!["a.rap", "a.rif", "edat", "a.edat.rap", "d.edat/a"].iter().any(|p| is_one(p)));
    }
}
