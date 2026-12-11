//! The pictures of rich descriptions on disk: `<art_dir>/desc/<cache_stem>.<ext>`, shared by
//! every game that shows the same picture. Named by a hash of the address, never by text from
//! the store.

use std::path::{Path, PathBuf};

/// The folder of the downloaded pictures.
pub fn dir(art_dir: &Path) -> PathBuf {
    art_dir.join("desc")
}

/// The downloaded copy of the picture at `url`, if there is one.
pub fn picture(dir: &Path, url: &str) -> Option<PathBuf> {
    crate::metadata::existing(dir, &cache_stem(url))
}

/// A stable file name stem for the downloaded copy of a picture or clip: 16 hex digits of FNV-1a
/// over the address without its query (stores add a cache-busting `?t=` that changes). The same
/// address gives the same stem in every run and version, so the downloader and the game page
/// agree, and a file name never carries text from the store.
pub fn cache_stem(url: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in base.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_names_are_stable() {
        let a = cache_stem("https://cdn/x/a.avif?t=1");
        assert_eq!(a, cache_stem("https://cdn/x/a.avif?t=2"));
        assert_ne!(a, cache_stem("https://cdn/x/b.avif"));
        assert_eq!(a.len(), 16);
        // Fixed value: downloaded files are found by it, in every version.
        assert_eq!(cache_stem("a"), "af63dc4c8601ec8c");
    }

    #[test]
    fn pictures_are_found_by_their_address() {
        let tmp = tempfile::tempdir().unwrap();
        let url = "https://shared.akamai.steamstatic.com/a.gif?t=3";
        assert_eq!(picture(tmp.path(), url), None);
        let file = tmp.path().join(format!("{}.gif", cache_stem(url)));
        std::fs::write(&file, b"GIF89a").unwrap();
        assert_eq!(picture(tmp.path(), "https://shared.akamai.steamstatic.com/a.gif?t=4"), Some(file));
    }
}
