//! A game's own video (`Art::video`): bringing a file into Lodestar's art folder.
//!
//! The file goes to `<art_dir>/user/<game>/video-<n>.<ext>`, beside the user's pictures, so
//! moving, renaming or deleting the original changes nothing for Lodestar. Each import gets a
//! new name (`<n>`: the time it was made), so nothing that remembered an earlier file of the game
//! (the renderer's look-ups, the image cache) takes the new one for the old. On the same drive
//! it is a hard link (the same file under a second name: no extra space, and removing either
//! name leaves the other); across drives, or where a link is refused, a copy. Unlike pictures
//! there is no size cap: videos are as big as they are, and the screens show sizes. The
//! contents are only checked to be a video container ffmpeg reads (MP4 / MOV, Matroska /
//! WebM, AVI, Ogg); nothing is decoded here.
//!
//! CONTRACT:
//!   pub const EXTS: [&str; _]          file types offered in pickers and matched by name
//!   pub fn is_video_name(&Path) -> bool
//!   pub fn sniff(head: &[u8], own_ext: Option<&str>) -> Option<&'static str>   the extension to keep
//!   pub fn import(art_dir, game, src) -> Result<PathBuf>
//!   pub fn is_user_video(art_dir, game, path) -> bool   a file `import` made (Lodestar may delete it)
//!   pub fn remove_others(art_dir, game, keep)            other `video.*` files of the game
//!   pub fn shares_space(path) -> bool                    a hard link: no space of its own
//!   pub fn esde_video_dirs(home) -> Vec<PathBuf>        ES-DE's `<system>/videos` folders
//!   pub fn clips_dir(art_dir) -> PathBuf                 downloaded store clips (not the user's)
//!   pub fn is_store_clip(art_dir, path) -> bool          a video there: not the user's own

use super::user_art_dir;
use crate::model::GameId;
use anyhow::{Context as _, Result, bail};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// File types taken as videos (by name; the contents are checked by `sniff`).
pub const EXTS: [&str; 8] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "ogv", "ogg"];

/// The name a game's video file starts with in its art folder.
const STEM: &str = "video";

pub fn is_video_name(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The extension a video with these first bytes is kept under (its own when that fits the
/// container), or None when it isn't a video container Lodestar knows.
pub fn sniff(head: &[u8], own_ext: Option<&str>) -> Option<&'static str> {
    let own = own_ext.map(str::to_ascii_lowercase);
    let keep = |choices: &[&'static str], default: &'static str| {
        own.as_deref().and_then(|o| choices.iter().copied().find(|c| *c == o)).unwrap_or(default)
    };
    // ISO base media (MP4, M4V, QuickTime): a box size, then its type.
    if head.len() >= 8 && matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip") {
        return Some(keep(&["mp4", "m4v", "mov"], "mp4"));
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(keep(&["mkv", "webm"], "mkv"));
    }
    if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"AVI " {
        return Some("avi");
    }
    if head.starts_with(b"OggS") {
        return Some(keep(&["ogv", "ogg"], "ogv"));
    }
    None
}

/// Bring `src` into the game's art folder (hard link, else copy); returns the new path. A
/// symlink is followed first: the link or copy is of the video itself, so deleting or moving
/// the user's file later changes nothing.
pub fn import(art_dir: &Path, game: GameId, src: &Path) -> Result<PathBuf> {
    let given = src;
    let src = &std::fs::canonicalize(src).with_context(|| format!("can't open {}", src.display()))?;
    let meta = std::fs::metadata(src).with_context(|| format!("can't open {}", src.display()))?;
    if !meta.is_file() {
        bail!("{} is not a file", src.display());
    }
    let mut head = [0u8; 16];
    let n = std::fs::File::open(src)
        .and_then(|mut f| f.read(&mut head))
        .with_context(|| format!("can't read {}", src.display()))?;
    let own = src.extension().and_then(|e| e.to_str());
    let Some(ext) = sniff(&head[..n], own) else {
        bail!("{} is not a video Lodestar can play (MP4, MKV, WebM, MOV, AVI or OGV)", src.display());
    };
    let dir = user_art_dir(art_dir, game);
    if is_user_video(art_dir, game, given) {
        return Ok(given.to_path_buf());
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    // A name of its own for every import, made new (never a file that is already there), so
    // two imports for one game at once never write into each other's file or the user's.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!("{TMP}{}-{n}.tmp", std::process::id()));
    if std::fs::hard_link(src, &tmp).is_err() {
        // Another drive, or a link the system refuses: a copy (on a copy-on-write drive the
        // system may share the blocks all the same).
        if let Err(e) = copy_new(src, &tmp) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| format!("can't copy {} into {}", src.display(), dir.display()));
        }
    }
    let placed = place(&tmp, &dir, ext);
    let _ = std::fs::remove_file(&tmp);
    placed
}

/// Temporary files of an import in progress (a quit midway leaves one; art tidy removes it).
pub const TMP: &str = ".video-import-";

/// Copy `src` to `dest`, which must not exist yet.
fn copy_new(src: &Path, dest: &Path) -> std::io::Result<()> {
    let mut from = std::fs::File::open(src)?;
    let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
    std::io::copy(&mut from, &mut to)?;
    to.sync_all()
}

/// Give the finished file `tmp` its lasting name, `video-<ms>.<ext>`, taking a name no other
/// file has (a link refuses a name that exists). A drive without links (a USB stick's exFAT)
/// gets a rename to a name that isn't taken.
fn place(tmp: &Path, dir: &Path, ext: &str) -> Result<PathBuf> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    for n in 0..1000 {
        let name = if n == 0 { format!("{STEM}-{stamp}.{ext}") } else { format!("{STEM}-{stamp}-{n}.{ext}") };
        let dest = dir.join(name);
        match std::fs::hard_link(tmp, &dest) {
            Ok(()) => return Ok(dest),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) if !dest.exists() => {
                std::fs::rename(tmp, &dest).with_context(|| format!("can't write {}", dest.display()))?;
                return Ok(dest);
            }
            Err(_) => continue,
        }
    }
    bail!("can't name the video in {}", dir.display())
}

/// A video file `import` made for `game` (so Lodestar may delete it).
pub fn is_user_video(art_dir: &Path, game: GameId, path: &Path) -> bool {
    path.parent() == Some(user_art_dir(art_dir, game).as_path())
        && path.file_name().and_then(|s| s.to_str()).is_some_and(|n| n.starts_with(&format!("{STEM}-")))
}

/// Delete the game's other video files (an earlier one of another type, or all with None).
pub fn remove_others(art_dir: &Path, game: GameId, keep: Option<&Path>) {
    let Ok(rd) = std::fs::read_dir(user_art_dir(art_dir, game)) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if is_user_video(art_dir, game, &p) && Some(p.as_path()) != keep {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// The file shares its space with another name (a hard link to the user's original).
pub fn shares_space(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.nlink() > 1)
}

/// Where the store clips downloaded for games are kept (`metadata::store_clip`). They are
/// the fetched art's video, never the user's own.
pub fn clips_dir(art_dir: &Path) -> PathBuf {
    art_dir.join("clips")
}

/// `path` is a downloaded store clip, not a video the user gave the game.
pub fn is_store_clip(art_dir: &Path, path: &Path) -> bool {
    path.starts_with(clips_dir(art_dir))
}

/// The `<system>/videos` folders of ES-DE's downloaded media (where its settings say, else
/// `~/ES-DE/downloaded_media`), each holding videos named after the ROMs; empty without them.
/// Only the folder names are read here: the Add videos screen reads the files.
pub fn esde_video_dirs(home: &Path) -> Vec<PathBuf> {
    let Some(media) = crate::scan::emulation::roots::esde_media_dir(home) else { return vec![] };
    let Ok(systems) = std::fs::read_dir(&media) else { return vec![] };
    let mut dirs: Vec<PathBuf> = systems
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path().join("videos"))
        .filter(|v| v.is_dir())
        .collect();
    dirs.sort();
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    const MP4: &[u8] = b"\0\0\0\x20ftypisom\0\0\x02\0";
    const MKV: &[u8] = &[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81];

    #[test]
    fn containers_are_known_by_their_first_bytes() {
        assert_eq!(sniff(MP4, Some("MP4")), Some("mp4"));
        assert_eq!(sniff(MP4, Some("mov")), Some("mov"));
        assert_eq!(sniff(MP4, Some("webm")), Some("mp4"), "the name doesn't decide the type");
        assert_eq!(sniff(MKV, Some("webm")), Some("webm"));
        assert_eq!(sniff(MKV, None), Some("mkv"));
        assert_eq!(sniff(b"RIFF\0\0\0\0AVI LIST", Some("avi")), Some("avi"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt ", Some("avi")), None);
        assert_eq!(sniff(b"OggS\0\x02", Some("ogg")), Some("ogg"));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n", Some("mp4")), None);
        assert_eq!(sniff(b"", Some("mp4")), None);
        assert!(is_video_name(Path::new("/x/Halo Trailer.MKV")));
        assert!(!is_video_name(Path::new("/x/cover.png")));
    }

    #[test]
    fn a_video_on_the_same_drive_is_linked_and_survives_its_original() {
        let tmp = tempfile::tempdir().unwrap();
        let art = tmp.path().join("art");
        let src = tmp.path().join("Halo trailer.MP4");
        std::fs::write(&src, MP4).unwrap();
        let got = import(&art, 7, &src).unwrap();
        assert_eq!(got.parent(), Some(art.join("user/7").as_path()));
        assert!(got.file_name().unwrap().to_str().unwrap().starts_with("video-"), "{got:?}");
        assert_eq!(got.extension().unwrap(), "mp4");
        assert!(shares_space(&got), "same drive: a hard link");
        assert!(is_user_video(&art, 7, &got));
        assert!(!is_user_video(&art, 8, &got));
        assert!(!is_user_video(&art, 7, &art.join("user/7/cover.png")));
        // Moving or deleting the original changes nothing for Lodestar.
        std::fs::remove_file(&src).unwrap();
        assert_eq!(std::fs::read(&got).unwrap(), MP4);
        assert!(!shares_space(&got));
        // Importing its own file again is a no-op; nothing temporary is left behind.
        assert_eq!(import(&art, 7, &got).unwrap(), got);
        let names: Vec<_> = std::fs::read_dir(art.join("user/7")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, vec![got.file_name().unwrap().to_os_string()]);
    }

    #[test]
    fn a_linked_file_brings_in_the_video_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let art = tmp.path().join("art");
        let media = tmp.path().join("media");
        std::fs::create_dir_all(media.join("videos")).unwrap();
        let real = media.join("real.mp4");
        std::fs::write(&real, MP4).unwrap();
        // ES-DE folders may be made of links, relative ones too.
        let link = media.join("videos/Halo.mp4");
        std::os::unix::fs::symlink("../real.mp4", &link).unwrap();
        let got = import(&art, 2, &link).unwrap();
        assert!(!got.symlink_metadata().unwrap().file_type().is_symlink());
        std::fs::remove_file(&real).unwrap();
        assert_eq!(std::fs::read(&got).unwrap(), MP4, "the user's file can go");
        // The same file brought in twice gets two names, and nothing temporary stays.
        std::fs::write(&real, MP4).unwrap();
        let again = import(&art, 2, &real).unwrap();
        assert_ne!(got, again);
        let left: Vec<_> = std::fs::read_dir(art.join("user/2"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_new_video_of_another_type_replaces_the_old_one() {
        let tmp = tempfile::tempdir().unwrap();
        let art = tmp.path().join("art");
        std::fs::create_dir_all(art.join("user/3")).unwrap();
        std::fs::write(art.join("user/3/cover.png"), b"p").unwrap();
        let a = tmp.path().join("a.mp4");
        let b = tmp.path().join("b.webm");
        std::fs::write(&a, MP4).unwrap();
        std::fs::write(&b, MKV).unwrap();
        let first = import(&art, 3, &a).unwrap();
        let second = import(&art, 3, &b).unwrap();
        assert_ne!(first, second, "a new name for each import");
        assert_eq!(second.extension().unwrap(), "webm");
        remove_others(&art, 3, Some(&second));
        assert!(!first.exists() && second.exists());
        assert!(art.join("user/3/cover.png").exists(), "pictures are not videos");
        remove_others(&art, 3, None);
        assert!(!second.exists() && a.exists() && b.exists(), "the originals stay");
    }

    #[test]
    fn esde_video_folders_are_found_per_system() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        assert!(esde_video_dirs(h).is_empty(), "no ES-DE");
        let media = h.join("ES-DE/downloaded_media");
        for d in ["snes/videos", "snes/covers", "n64/covers", "psx/videos", ".cache/videos"] {
            std::fs::create_dir_all(media.join(d)).unwrap();
        }
        assert_eq!(esde_video_dirs(h), [media.join("psx/videos"), media.join("snes/videos")]);
        // Where ES-DE's settings put the media.
        let elsewhere = h.join("Games/media");
        std::fs::create_dir_all(elsewhere.join("gba/videos")).unwrap();
        std::fs::create_dir_all(h.join("ES-DE/settings")).unwrap();
        let set = format!("<string name=\"MediaDirectory\" value=\"{}\" />\n", elsewhere.display());
        std::fs::write(h.join("ES-DE/settings/es_settings.xml"), set).unwrap();
        assert_eq!(esde_video_dirs(h), [elsewhere.join("gba/videos")]);
    }

    #[test]
    fn what_isnt_a_video_is_refused_with_its_name() {
        let tmp = tempfile::tempdir().unwrap();
        let art = tmp.path().join("art");
        let png = tmp.path().join("clip.mp4");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        let e = format!("{:#}", import(&art, 1, &png).unwrap_err());
        assert!(e.contains("clip.mp4") && e.contains("not a video"), "{e}");
        assert!(import(&art, 1, tmp.path()).is_err(), "a folder");
        assert!(import(&art, 1, &tmp.path().join("missing.mp4")).is_err());
        assert!(!art.join("user/1").exists());
    }
}
