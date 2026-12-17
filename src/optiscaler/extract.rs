//! Unpacking the checked archive into a staging folder in Lodestar's cache. The archive is
//! treated as untrusted all the same: every entry's path is checked, links are refused, sizes
//! and counts are capped, and nothing is ever written outside the staging folder. Scripts and
//! programs in it (OptiScaler's own `.bat` installer and remover) are never unpacked or run.

use crate::game_files::guard::plain_rel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// How much an archive may hold.
#[derive(Clone, Copy, Debug)]
struct Limits {
    entries: usize,
    total: u64,
    file: u64,
}

const LIMITS: Limits = Limits { entries: 5_000, total: 1024 * 1024 * 1024, file: 512 * 1024 * 1024 };
/// Memory a decoder may use (KiB): 7-Zip's "ultra" uses a 64 MiB dictionary.
const MAX_MEMORY_KB: usize = 512 * 1024;
const MARKER: &str = ".lodestar-staged.json";

/// Files of these kinds are never unpacked: Lodestar copies files itself and runs nothing.
const NEVER: &[&str] = &["bat", "cmd", "ps1", "sh", "exe", "vbs", "reg", "msi", "com", "scr"];

/// The unpacked release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payload {
    /// The folder holding `OptiScaler.dll` (the archive's own root, or the one folder in it).
    pub root: PathBuf,
    /// Relative to `root`.
    pub dll: PathBuf,
    pub ini: Option<PathBuf>,
    /// Every other file, relative to `root`.
    pub files: Vec<PathBuf>,
}

/// What the marker records: the archive it came from and each file's hash, so a staging folder
/// is reused only while it is exactly what was unpacked.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Marker {
    archive_sha256: String,
    files: BTreeMap<PathBuf, String>,
}

/// Unpack `archive` (already checked against `sha256`) into `dir`, or reuse what an earlier
/// unpack left there when every file still matches. Errors are plain sentences.
pub fn stage(archive: &Path, sha256: &str, dir: &Path) -> Result<Payload, String> {
    if let Some(p) = reuse(dir, sha256) {
        return Ok(p);
    }
    let part = part_of(dir);
    let _ = std::fs::remove_dir_all(&part);
    let _ = std::fs::remove_dir_all(dir);
    let r = unpack(archive, &part).and_then(|files| {
        let marker = Marker { archive_sha256: sha256.into(), files };
        let bytes = serde_json::to_vec_pretty(&marker).map_err(|e| e.to_string())?;
        crate::fsutil::write_atomic(&part.join(MARKER), &bytes)
            .map_err(|e| format!("Couldn't save in the cache: {e}"))?;
        std::fs::rename(&part, dir).map_err(|e| format!("Couldn't save in the cache: {e}"))?;
        Ok(marker)
    });
    match r {
        Ok(m) => payload(dir, &m),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&part);
            Err(e)
        }
    }
}

/// `<dir>.part`, where an unpack is written before it is complete.
fn part_of(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dir.with_file_name(name)
}

fn reuse(dir: &Path, sha256: &str) -> Option<Payload> {
    let m: Marker = serde_json::from_slice(&std::fs::read(dir.join(MARKER)).ok()?).ok()?;
    if m.archive_sha256 != sha256 {
        return None;
    }
    for (rel, sha) in &m.files {
        if super::fetch::sha_file(&dir.join(rel)).as_deref() != Some(sha.as_str()) {
            return None;
        }
    }
    payload(dir, &m).ok()
}

/// Every file into `out` (a new folder); returns each unpacked file's hash.
fn unpack(archive: &Path, out: &Path) -> Result<BTreeMap<PathBuf, String>, String> {
    unpack_with(archive, out, LIMITS)
}

fn unpack_with(archive: &Path, out: &Path, lim: Limits) -> Result<BTreeMap<PathBuf, String>, String> {
    use sevenz_rust2::{ArchiveReader, Password};
    let bad = |e: &dyn std::fmt::Display| {
        log::warn!("optiscaler: unpacking {}: {e}", archive.display());
        "The OptiScaler archive couldn't be unpacked.".to_string()
    };
    let file = std::fs::File::open(archive).map_err(|e| bad(&e))?;
    let mut reader =
        ArchiveReader::new_with_memory_limit(file, Password::empty(), MAX_MEMORY_KB).map_err(|e| bad(&e))?;
    let entries = &reader.archive().files;
    if entries.len() > lim.entries {
        return Err("The OptiScaler archive has far more files than expected, so it wasn't used.".into());
    }
    let total: u64 = entries.iter().map(|e| e.size()).sum();
    if total > lim.total || entries.iter().any(|e| e.size() > lim.file) {
        return Err("The OptiScaler archive is far bigger than expected, so it wasn't used.".into());
    }
    // Check every path before writing anything.
    let mut names = std::collections::HashSet::new();
    for e in entries {
        if e.is_anti_item() {
            continue;
        }
        let rel = entry_path(e.name()).ok_or_else(|| {
            log::warn!("optiscaler: archive entry with an unsafe path: {:?}", e.name());
            "The OptiScaler archive has a file with an unsafe path, so it wasn't used.".to_string()
        })?;
        if is_link(e.windows_attributes()) {
            return Err("The OptiScaler archive has a link in it, so it wasn't used.".into());
        }
        if !e.is_directory() && !names.insert(rel.to_string_lossy().to_lowercase()) {
            return Err("The OptiScaler archive names a file twice, so it wasn't used.".into());
        }
    }
    std::fs::create_dir_all(out).map_err(|e| format!("Couldn't make a folder in Lodestar's cache: {e}"))?;
    let mut hashes = BTreeMap::new();
    let mut written = 0u64;
    let mut fail: Option<String> = None;
    reader
        .for_each_entries(|entry, data| {
            if entry.is_anti_item() || entry.is_directory() || !entry.has_stream() && entry.size() > 0 {
                return Ok(true);
            }
            let Some(rel) = entry_path(entry.name()) else { return Ok(true) };
            if never(&rel) {
                return Ok(true);
            }
            let dest = out.join(&rel);
            let r = (|| -> std::io::Result<String> {
                use std::os::unix::fs::OpenOptionsExt;
                if let Some(p) = dest.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o644)
                    .custom_flags(libc::O_NOFOLLOW)
                    .open(&dest)?;
                let sha = copy_capped(data, &mut f, &mut written, lim)?;
                f.sync_all()?;
                Ok(sha)
            })();
            match r {
                Ok(sha) => {
                    hashes.insert(rel, sha);
                    Ok(true)
                }
                Err(e) => {
                    fail = Some(format!("Couldn't unpack OptiScaler into Lodestar's cache: {e}"));
                    Err(sevenz_rust2::Error::Other(e.to_string().into()))
                }
            }
        })
        .map_err(|e| fail.clone().unwrap_or_else(|| bad(&e)))?;
    if let Some(f) = fail {
        return Err(f);
    }
    Ok(hashes)
}

/// Copy one entry, hashing it, and stop as soon as it (or the archive so far, `written`) is
/// bigger than allowed: a header can understate a size.
fn copy_capped(
    src: &mut dyn std::io::Read,
    dst: &mut dyn Write,
    written: &mut u64,
    lim: Limits,
) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n_file = 0u64;
    loop {
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        n_file += n as u64;
        *written += n as u64;
        if n_file > lim.file || *written > lim.total {
            return Err(std::io::Error::other("bigger than its header says"));
        }
        h.update(&buf[..n]);
        dst.write_all(&buf[..n])?;
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The payload of an unpacked archive: the one folder holding `OptiScaler.dll`.
fn payload(dir: &Path, m: &Marker) -> Result<Payload, String> {
    let dlls: Vec<&PathBuf> = m
        .files
        .keys()
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("optiscaler.dll")))
        .collect();
    let [dll] = dlls.as_slice() else {
        return Err(
            "The OptiScaler archive isn't laid out as expected (no single OptiScaler.dll), so it wasn't used.".into()
        );
    };
    let base = dll.parent().unwrap_or(Path::new("")).to_path_buf();
    if base.components().count() > 1 {
        return Err("The OptiScaler archive isn't laid out as expected, so it wasn't used.".into());
    }
    let mut files = vec![];
    let mut ini = None;
    for p in m.files.keys() {
        let Ok(rel) = p.strip_prefix(&base) else { continue };
        let name = rel.to_string_lossy().to_lowercase();
        if name == "optiscaler.dll" {
            continue;
        }
        if name == "optiscaler.ini" {
            ini = Some(rel.to_path_buf());
            continue;
        }
        files.push(rel.to_path_buf());
    }
    Ok(Payload { root: dir.join(&base), dll: dll.strip_prefix(&base).unwrap_or(dll).to_path_buf(), ini, files })
}

/// An archive name as a safe relative path (`\` taken as a separator, as 7-Zip writes them on
/// Windows). None for anything absolute, with `..`, a drive letter or an empty part.
fn entry_path(name: &str) -> Option<PathBuf> {
    let n = name.replace('\\', "/");
    if n.starts_with('/') || n.contains(':') || n.contains('\0') {
        return None;
    }
    let p: PathBuf = n.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    (plain_rel(&p) && n.split('/').all(|s| s != "..")).then_some(p)
}

/// A link (Unix mode in the high half of the attributes, or a Windows reparse point).
fn is_link(attrs: u32) -> bool {
    const UNIX_EXTENSION: u32 = 0x8000;
    const REPARSE_POINT: u32 = 0x400;
    (attrs & UNIX_EXTENSION != 0 && (attrs >> 16) & 0o170000 == 0o120000) || attrs & REPARSE_POINT != 0
}

fn never(rel: &Path) -> bool {
    rel.extension().is_some_and(|e| NEVER.iter().any(|n| e.eq_ignore_ascii_case(n)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};

    /// A 7z archive of `files` (name, bytes), written with the crate's own writer.
    pub(crate) fn make_7z(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = ArchiveWriter::create(path).unwrap();
        for (name, bytes) in files {
            w.push_archive_entry(ArchiveEntry::new_file(name), Some(*bytes)).unwrap();
        }
        w.finish().unwrap();
    }

    pub(crate) fn release_files() -> Vec<(&'static str, &'static [u8])> {
        vec![
            ("OptiScaler.dll", b"opti dll"),
            (
                "OptiScaler.ini",
                b"[Upscalers]\r\nDx12Upscaler=auto\r\nDx11Upscaler=auto\r\n[FrameGen]\r\nFGType=auto\r\n",
            ),
            ("D3D12_Optiscaler/D3D12Core.dll", b"agility"),
            ("Licenses/OptiScaler.txt", b"GPL-3.0"),
            ("libxess.dll", b"xess"),
            ("OptiScaler Setup.bat", b"@echo off"),
            ("Remove OptiScaler.bat", b"@echo off"),
        ]
    }

    #[test]
    fn unpacks_the_payload_without_its_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("o.7z");
        make_7z(&a, &release_files());
        let out = dir.path().join("staged");
        let p = stage(&a, "abc", &out).unwrap();
        assert_eq!(p.root, out);
        assert_eq!(p.dll, PathBuf::from("OptiScaler.dll"));
        assert_eq!(p.ini, Some(PathBuf::from("OptiScaler.ini")));
        let mut files = p.files.clone();
        files.sort();
        assert_eq!(
            files,
            [
                PathBuf::from("D3D12_Optiscaler/D3D12Core.dll"),
                PathBuf::from("Licenses/OptiScaler.txt"),
                PathBuf::from("libxess.dll")
            ]
        );
        assert!(!out.join("OptiScaler Setup.bat").exists());
        // Reused while intact; unpacked again once a file changed.
        assert_eq!(stage(&a, "abc", &out).unwrap(), p);
        std::fs::write(out.join("libxess.dll"), b"tampered").unwrap();
        assert!(reuse(&out, "abc").is_none());
        stage(&a, "abc", &out).unwrap();
        assert_eq!(std::fs::read(out.join("libxess.dll")).unwrap(), b"xess");
    }

    #[test]
    fn a_release_inside_one_folder_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("o.7z");
        make_7z(&a, &[("Opti 0.9.5/OptiScaler.dll", b"d"), ("Opti 0.9.5/OptiScaler.ini", b"i")]);
        let p = stage(&a, "x", &dir.path().join("s")).unwrap();
        assert_eq!(p.root, dir.path().join("s/Opti 0.9.5"));
        assert!(p.files.is_empty());
    }

    #[test]
    fn unsafe_names_stop_the_unpack_with_nothing_written() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["../evil.dll", "/etc/evil.dll", "C:\\evil.dll", "a\\..\\..\\evil.dll"] {
            let a = dir.path().join("o.7z");
            make_7z(&a, &[("OptiScaler.dll", b"d"), (bad, b"x")]);
            let out = dir.path().join("s");
            assert!(stage(&a, "x", &out).is_err(), "{bad}");
            assert!(!out.exists() && !part_of(&out).exists());
            assert!(!dir.path().join("evil.dll").exists());
        }
    }

    #[test]
    fn an_archive_without_optiscaler_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("o.7z");
        make_7z(&a, &[("readme.txt", b"hi")]);
        assert!(stage(&a, "x", &dir.path().join("s")).is_err());
        std::fs::write(&a, b"not an archive").unwrap();
        assert!(stage(&a, "x", &dir.path().join("s2")).is_err());
    }

    #[test]
    fn a_link_in_the_archive_stops_the_unpack_with_nothing_written() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("o.7z");
        let mut w = ArchiveWriter::create(&a).unwrap();
        w.push_archive_entry(ArchiveEntry::new_file("OptiScaler.dll"), Some(&b"d"[..])).unwrap();
        // A Unix symlink as 7-Zip stores it: its target as the content, the mode in the high half.
        let mut link = ArchiveEntry::new_file("libxess.dll");
        link.has_windows_attributes = true;
        link.windows_attributes = 0x8000 | (0o120777 << 16);
        w.push_archive_entry(link, Some(&b"/home/someone/.ssh/id_rsa"[..])).unwrap();
        w.finish().unwrap();
        let out = dir.path().join("s");
        let e = stage(&a, "x", &out).unwrap_err();
        assert!(e.contains("link"), "{e}");
        assert!(!out.exists() && !part_of(&out).exists());
    }

    #[test]
    fn an_archive_bigger_than_allowed_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("o.7z");
        make_7z(&a, &[("OptiScaler.dll", &[7u8; 3000]), ("b.dll", &[8u8; 3000])]);
        let out = dir.path().join("s");
        let tight = |entries, total, file| Limits { entries, total, file };
        assert!(unpack_with(&a, &out, tight(1, 1 << 20, 1 << 20)).unwrap_err().contains("more files"));
        assert!(unpack_with(&a, &out, tight(10, 5000, 1 << 20)).unwrap_err().contains("bigger"));
        assert!(unpack_with(&a, &out, tight(10, 1 << 20, 2000)).unwrap_err().contains("bigger"));
        assert!(!out.exists());
        assert!(unpack_with(&a, &out, tight(10, 1 << 20, 1 << 20)).is_ok());
    }

    #[test]
    fn an_entry_longer_than_its_header_says_is_cut_off() {
        let lim = Limits { entries: 10, total: 1000, file: 100 };
        let mut out = vec![];
        // Within the limits.
        let mut written = 0;
        assert!(copy_capped(&mut &[1u8; 100][..], &mut out, &mut written, lim).is_ok());
        // One file too long.
        let mut written = 0;
        assert!(copy_capped(&mut &[1u8; 101][..], &mut out, &mut written, lim).is_err());
        // The archive as a whole too long.
        let mut written = 950;
        assert!(copy_capped(&mut &[1u8; 60][..], &mut out, &mut written, lim).is_err());
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(entry_path("a\\b.dll"), Some(PathBuf::from("a/b.dll")));
        assert_eq!(entry_path("./a.dll"), Some(PathBuf::from("a.dll")));
        assert_eq!(entry_path("a/../b"), None);
        assert!(is_link(0x8000 | (0o120777 << 16)));
        assert!(!is_link(0x8000 | (0o100644 << 16)));
    }
}
