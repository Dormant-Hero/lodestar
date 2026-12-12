//! The pictures and clips of rich descriptions on disk: `<art_dir>/desc/<cache_stem>.<ext>`,
//! shared by every game that shows the same one. Clips are kept only where ffmpeg can play
//! them (`clips_wanted`). Named by a hash of the address, never by text from
//! the store.
//!
//! The folder is a cache: kept within `BUDGET` by removing the files downloaded longest ago
//! (`keep_within`); a picture removed that way is downloaded again when its page is opened.
//! A picture or clip the server refused, or that isn't one, is remembered for `RETRY_AFTER`
//! (`<stem>.failed`, empty) so it isn't asked for on every visit.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// Most bytes the folder keeps.
pub const BUDGET: u64 = 256 * 1024 * 1024;
/// Most bytes one description's downloads may take: the rest of the folder keeps room for
/// other games' pages.
pub const PER_DESCRIPTION: u64 = BUDGET / 4;
/// Most pictures downloaded for one description (store pages have a dozen or so).
pub const MAX_PICTURES: usize = 24;
/// Most clips downloaded for one description.
pub const MAX_CLIPS: usize = 8;
/// Largest clip kept (store clips are a few MB; a trailer-sized file is skipped).
pub const MAX_CLIP_BYTES: u64 = 25 * 1024 * 1024;
/// How long a picture that failed isn't asked for again.
const RETRY_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);
/// A dot file (a write in progress) older than this was left by a write that was cut off.
const LEFTOVER_AFTER: Duration = Duration::from_secs(3600);
/// Longest an AVIF conversion may take.
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(20);

/// The folder of the downloaded pictures.
pub fn dir(art_dir: &Path) -> PathBuf {
    art_dir.join("desc")
}

/// The downloaded copy of the picture at `url`, if there is one.
pub fn picture(dir: &Path, url: &str) -> Option<PathBuf> {
    crate::metadata::existing(dir, &cache_stem(url))
}

/// The picture at `url` isn't on disk, and didn't fail lately: downloading it is worth a try.
pub fn wanted(dir: &Path, url: &str) -> bool {
    picture(dir, url).is_none() && !failed_recently(dir, &cache_stem(url)) && !waits_for_ffmpeg(url)
}

/// An AVIF picture (by its address) while ffmpeg isn't installed: not downloaded, as it couldn't
/// be shown, and not remembered as failed either, so installing ffmpeg brings it at the next
/// visit. (One served as AVIF under another name fails as it comes.)
pub fn waits_for_ffmpeg(url: &str) -> bool {
    url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase().ends_with(".avif")
        && crate::media::ffmpeg().is_none()
}

/// Clips are worth downloading: ffmpeg is there to play them.
pub fn clips_wanted() -> bool {
    crate::media::ffmpeg().is_some()
}

/// Where the clip at `url` is kept (None: not a clip container the player knows).
pub fn clip_path(dir: &Path, url: &str) -> Option<PathBuf> {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    let ext = ["webm", "mp4", "m4v", "mov"].into_iter().find(|e| path.ends_with(&format!(".{e}")))?;
    Some(dir.join(format!("{}.{ext}", cache_stem(url))))
}

/// The downloaded copy of the clip at `url`, if there is one.
pub fn clip(dir: &Path, url: &str) -> Option<PathBuf> {
    clip_path(dir, url).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0))
}

/// The clip at `url` isn't on disk, and didn't fail lately (see `wanted`).
pub fn clip_wanted(dir: &Path, url: &str) -> bool {
    clip_path(dir, url).is_some() && clip(dir, url).is_none() && !failed_recently(dir, &cache_stem(url))
}

/// A WebM / Matroska file (EBML header) or an MP4-family one (an `ftyp` box that isn't AVIF).
pub fn is_video(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) || (bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && !is_avif(bytes))
}

fn failed_marker(dir: &Path, stem: &str) -> PathBuf {
    dir.join(format!("{stem}.failed"))
}

/// The download of `stem` failed less than `RETRY_AFTER` ago.
pub fn failed_recently(dir: &Path, stem: &str) -> bool {
    std::fs::metadata(failed_marker(dir, stem))
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < RETRY_AFTER))
}

/// Remember that `stem` failed (see `failed_recently`).
pub fn mark_failed(dir: &Path, stem: &str) {
    if let Err(e) = crate::fsutil::write_atomic(&failed_marker(dir, stem), b"") {
        log::info!("{}: {e}", dir.display());
    }
}

/// An AVIF picture (an ISO media `ftyp` box with the `avif` / `avis` brand).
pub fn is_avif(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis")
}

/// Convert an AVIF picture to a PNG at `dest` with the desktop's ffmpeg (Steam serves newer
/// description pictures as AVIF, and the image decoder is built without it so that no C library
/// is linked). Written beside `dest` and renamed, so a cut-off conversion leaves nothing behind.
pub fn avif_to_png(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let ffmpeg = crate::media::ffmpeg().ok_or("ffmpeg isn't installed")?;
    let dir = dest.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Dot names: `keep_within` leaves them to their writer.
    let input = dir.join(format!(".{name}.{}.avif", std::process::id()));
    let output = dir.join(format!(".{name}.{}.png", std::process::id()));
    let result = std::fs::write(&input, bytes).map_err(|e| e.to_string()).and_then(|()| {
        run_ffmpeg(ffmpeg, &input, &output)?;
        match std::fs::metadata(&output) {
            Ok(m) if m.len() > 0 => std::fs::rename(&output, dest).map_err(|e| e.to_string()),
            _ => Err("ffmpeg wrote no picture".into()),
        }
    });
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);
    result
}

fn run_ffmpeg(ffmpeg: &Path, input: &Path, output: &Path) -> Result<(), String> {
    let mut child = Command::new(ffmpeg)
        .args(["-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-frames:v", "1"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => return Err(format!("ffmpeg failed ({st})")),
            Ok(None) if start.elapsed() > FFMPEG_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("ffmpeg took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Keep the folder within `budget` bytes: the files downloaded longest ago go first, except
/// `keep` (the description just fetched). A failure marker stays until it expires: it takes no
/// room, and removing it would have the failed download asked for again. A dot file is a write
/// in progress, its writer's, unless it is older than `LEFTOVER_AFTER`: then a write was cut off
/// and it goes.
pub fn keep_within(dir: &Path, budget: u64, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = vec![];
    for e in entries.flatten() {
        let Some(m) = e.metadata().ok().filter(|m| m.is_file()) else { continue };
        let modified = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let age = modified.elapsed().unwrap_or_default();
        let name = e.file_name().to_string_lossy().into_owned();
        let expired = if name.starts_with('.') {
            age > LEFTOVER_AFTER
        } else if name.ends_with(".failed") {
            age >= RETRY_AFTER
        } else {
            files.push((modified, m.len(), e.path()));
            continue;
        };
        if expired {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= budget {
            break;
        }
        if !keep.contains(&path) && std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// A stable file name stem for the downloaded copy of a picture or clip: 16 hex digits of FNV-1a
/// over the address without its query (stores add a cache-busting `?t=` that changes). The same
/// address gives the same stem in every run and version, so the downloader and the game page
/// agree, and a file name never carries text from the store. So a picture the store replaces
/// under the same address keeps its old copy until the folder's budget removes it.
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

    fn age(path: &Path, secs: u64) {
        let t = SystemTime::now() - Duration::from_secs(secs);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn failures_are_remembered_for_a_while() {
        let tmp = tempfile::tempdir().unwrap();
        let url = "https://shared.akamai.steamstatic.com/gone.jpg";
        assert!(wanted(tmp.path(), url));
        mark_failed(tmp.path(), &cache_stem(url));
        assert!(!wanted(tmp.path(), url), "not asked again at once");
        age(&tmp.path().join(format!("{}.failed", cache_stem(url))), RETRY_AFTER.as_secs() + 60);
        assert!(wanted(tmp.path(), url), "asked again after a while");
    }

    #[test]
    fn the_folder_keeps_within_its_budget() {
        let tmp = tempfile::tempdir().unwrap();
        let file = |name: &str, len: usize, secs: u64| {
            let p = tmp.path().join(name);
            std::fs::write(&p, vec![0u8; len]).unwrap();
            age(&p, secs);
            p
        };
        let old = file("a.png", 400, 300);
        let kept = file("b.png", 400, 200);
        let newer = file("c.png", 400, 100);
        let writing = file(".d.png.1.tmp", 400, 400);
        let cut_off = file(".e.png.1.tmp", 400, LEFTOVER_AFTER.as_secs() + 60);
        let failed = file("f.failed", 0, 500);
        let expired = file("g.failed", 0, RETRY_AFTER.as_secs() + 60);
        keep_within(tmp.path(), 1200, &[]);
        assert!(old.exists() && kept.exists() && newer.exists(), "within the budget");
        assert!(!cut_off.exists() && !expired.exists(), "a cut-off write and an expired marker go");
        keep_within(tmp.path(), 900, std::slice::from_ref(&kept));
        assert!(!old.exists() && kept.exists() && newer.exists(), "oldest first, the kept one stays");
        assert!(writing.exists(), "a file being written is its writer's");
        assert!(failed.exists(), "a failure marker stays while it counts");
        keep_within(&tmp.path().join("none"), 0, &[]);
    }

    #[test]
    fn clips_are_known_by_their_container() {
        let dir = Path::new("/d");
        let p = clip_path(dir, "https://c/x.WEBM?t=1").unwrap();
        assert_eq!(p, dir.join(format!("{}.webm", cache_stem("https://c/x.WEBM"))));
        assert_eq!(clip_path(dir, "https://c/x.avif"), None);
        assert_eq!(clip_path(dir, "https://c/x.gif"), None);
        assert!(is_video(&[0x1A, 0x45, 0xDF, 0xA3, 1]));
        assert!(is_video(b"\0\0\0\x18ftypmp42\0\0\0\0"));
        assert!(!is_video(b"\0\0\0\x1cftypavif\0\0\0\0"));
        assert!(!is_video(b"<html>"));
    }

    #[test]
    fn avif_needs_ffmpeg_and_garbage_fails_cleanly() {
        assert!(is_avif(b"\0\0\0\x1cftypavif\0\0\0\0"));
        assert!(!is_avif(b"\0\0\0\x1cftypmp42\0\0\0\0"));
        assert!(!is_avif(b"short"));
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("x.png");
        assert!(avif_to_png(b"not an avif", &dest).is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "nothing left behind");
        let url = "https://shared.akamai.steamstatic.com/a.AVIF?t=1";
        let ffmpeg = crate::media::ffmpeg().is_some();
        assert_eq!(waits_for_ffmpeg(url), !ffmpeg);
        assert_eq!(wanted(tmp.path(), url), ffmpeg, "without ffmpeg an AVIF waits, not marked failed");
        assert!(!failed_recently(tmp.path(), &cache_stem(url)));
        assert!(!waits_for_ffmpeg("https://shared.akamai.steamstatic.com/a.png"));
    }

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
