//! File-system helpers shared by every area that saves files.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace `dest` with `bytes` so that no reader (and no crash or full disk) ever sees half a
/// file: write a temporary file next to it, flush it to disk, then rename it over `dest`.
/// Creates the parent folder. On failure the temporary file is removed and `dest` is unchanged.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_mode(dest, bytes, 0o666)
}

/// [`write_atomic`] for a file only the user's account may read or write (mode 0600 from the
/// start, so it is never readable by others, not even for a moment). A missing folder is made
/// private too (0700).
pub fn write_atomic_private(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = dest.parent() {
        create_private_dir(dir)?;
    }
    write_atomic_mode(dest, bytes, 0o600)
}

/// Create `dir` (and missing parents) as 0700. A folder that already exists keeps its mode.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if dir.as_os_str().is_empty() || dir.is_dir() {
        return Ok(());
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// Make `path` readable by its owner only (0600) when it is a file of the user's own that others
/// can read or write. Changing the mode needs no write access to the folder, so this works where
/// nothing can be saved. A link to such a file (dotfiles managers link settings files) makes the
/// file it points to private; a link to anything else is left alone, and so is a missing file.
pub fn make_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_file() && meta.uid() == uid() && meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn uid() -> u32 {
    // SAFETY: getuid() takes nothing, touches no memory and can't fail.
    unsafe { libc::getuid() }
}

/// A settings file that may be a link, as dotfiles managers such as stow set them up.
#[derive(Debug, PartialEq, Eq)]
pub enum Link {
    /// Not a link, or nothing there yet.
    None,
    /// A link to a regular file of the user's own, in a folder they can write: written
    /// through, so the link stays.
    Own(PathBuf),
    /// Any other link: to someone else's file, to something that isn't a regular file (or to
    /// nothing), or into a folder the user can't write. Writing replaces the link with a file
    /// of its own; the file it points to keeps what it holds.
    Other(PathBuf),
}

/// What is at `path`, when it is a link.
pub fn link_at(path: &Path) -> Link {
    use std::os::unix::fs::MetadataExt;
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Link::None;
    }
    let Ok(target) = std::fs::canonicalize(path) else {
        let to = std::fs::read_link(path).unwrap_or_default();
        return Link::Other(path.parent().map(|dir| dir.join(&to)).unwrap_or(to));
    };
    let own_file = std::fs::metadata(&target).is_ok_and(|m| m.is_file() && m.uid() == uid());
    if own_file && target.parent().is_some_and(dir_writable) { Link::Own(target) } else { Link::Other(target) }
}

/// [`write_atomic_private`] for a settings file that may be a link: a link to a file of the
/// user's own is written through (the file it points to is replaced in its own folder, 0600)
/// and stays a link; any other link is replaced like a file. Returns the file written.
pub fn write_private_keeping_link(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dest = match link_at(path) {
        Link::Own(target) => target,
        Link::None | Link::Other(_) => path.to_path_buf(),
    };
    write_atomic_private(&dest, bytes)?;
    Ok(dest)
}

/// `path` is a file with more than one name (hard links): replacing it under one name leaves
/// what it held under the others.
pub fn has_other_names(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.nlink() > 1)
}

/// Whether this process may create and replace files in `dir`.
pub fn dir_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: access() on a NUL-terminated path we own.
    unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// `mode` goes through the umask like any new file's.
fn write_atomic_mode(dest: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = dest.parent().ok_or_else(|| std::io::Error::other("no parent"))?;
    if !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = temp_path(dir, dest);
    // A leftover of an earlier run with the same name would keep its own mode.
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, dest)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `.<name>.<pid>.<n>.tmp` in `dir`: hidden, and unique per process and call, because two threads
/// may write the same file at once (an interactive artwork pick and a bulk run). Cache pruning
/// recognises the `.tmp` ending and removes leftovers.
fn temp_path(dir: &Path, dest: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dir.join(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

/// Remove the temporary files that writes of `names` in `dir` left behind when a process was
/// cut off between writing and renaming (a crash, a power cut). Only those of processes that
/// are gone: another running Lodestar may be writing one right now.
pub fn remove_stale_temp_files(dir: &Path, names: &[&str]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let file = e.file_name();
        let Some(pid) = file.to_str().and_then(|f| names.iter().find_map(|n| temp_owner(f, n))) else { continue };
        if pid != std::process::id()
            && !Path::new(&format!("/proc/{pid}")).exists()
            && let Err(err) = std::fs::remove_file(e.path())
        {
            log::warn!("couldn't remove {}: {err}", e.path().display());
        }
    }
}

/// The process that wrote `file`, when it is a temporary file of `name` (see `temp_path`).
fn temp_owner(file: &str, name: &str) -> Option<u32> {
    let rest = file.strip_prefix('.')?.strip_prefix(name)?.strip_prefix('.')?.strip_suffix(".tmp")?;
    let (pid, n) = rest.split_once('.')?;
    n.parse::<u64>().ok()?;
    pid.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn replaces_the_file_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sub/config.toml");
        write_atomic(&dest, b"one").unwrap();
        write_atomic(&dest, b"two").unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"two");
        assert_eq!(entries(&dir.path().join("sub")), ["config.toml"]);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        // The destination is a non-empty folder: the rename fails.
        let dest = dir.path().join("taken");
        std::fs::create_dir_all(dest.join("inside")).unwrap();
        assert!(write_atomic(&dest, b"x").is_err());
        assert!(dest.join("inside").is_dir());
        assert_eq!(entries(dir.path()), ["taken"]);
    }

    #[test]
    fn private_files_and_new_folders_are_for_the_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("new/keys.toml");
        write_atomic_private(&dest, b"one").unwrap();
        assert_eq!(mode(&dest), 0o600);
        assert_eq!(mode(&dir.path().join("new")), 0o700);
        // Replacing a file others could read leaves a private one.
        let open = dir.path().join("config.toml");
        std::fs::write(&open, "x").unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&open, b"two").unwrap();
        assert_eq!(mode(&open), 0o600);
        // A folder that exists keeps its own mode.
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        write_atomic_private(&dir.path().join("other.toml"), b"x").unwrap();
        assert_eq!(mode(dir.path()), 0o755);
    }

    #[test]
    fn a_users_own_file_is_made_private_also_through_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o664)).unwrap();
        make_private(&file).unwrap();
        assert_eq!(mode(&file), 0o600);
        // A dotfiles manager's link: the file it points to is made private.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let link = dir.path().join("link.toml");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        make_private(&link).unwrap();
        assert_eq!(mode(&file), 0o600);
        // A link to anything but a file is left alone.
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let to_folder = dir.path().join("folder.toml");
        std::os::unix::fs::symlink(&folder, &to_folder).unwrap();
        make_private(&to_folder).unwrap();
        assert_eq!(mode(&folder), 0o755);
        make_private(&dir.path().join("missing")).unwrap();
    }

    #[test]
    fn a_link_to_the_users_own_file_is_written_through() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let dots = dir.path().join("dotfiles");
        let settings = dir.path().join("settings");
        std::fs::create_dir_all(&dots).unwrap();
        std::fs::create_dir_all(&settings).unwrap();
        let target = dots.join("lodestar.toml");
        std::fs::write(&target, "old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        let link = settings.join("config.toml");
        std::os::unix::fs::symlink("../dotfiles/lodestar.toml", &link).unwrap();
        assert_eq!(link_at(&link), Link::Own(target.canonicalize().unwrap()));
        assert_eq!(write_private_keeping_link(&link, b"new").unwrap(), target.canonicalize().unwrap());
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays");
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(mode(&target), 0o600);
        assert_eq!(entries(&dots), ["lodestar.toml"]);
        // Not links.
        assert_eq!(link_at(&target), Link::None);
        assert_eq!(link_at(&settings.join("missing.toml")), Link::None);
        // A link to a folder, and one to nothing, are someone else's business.
        let to_folder = settings.join("folder.toml");
        std::os::unix::fs::symlink(&dots, &to_folder).unwrap();
        assert!(matches!(link_at(&to_folder), Link::Other(_)));
        let dangling = settings.join("dangling.toml");
        std::os::unix::fs::symlink(dots.join("gone.toml"), &dangling).unwrap();
        assert_eq!(link_at(&dangling), Link::Other(dots.join("gone.toml")));
        // A link into a folder the user can't write: written as a file of its own instead, and
        // the file it points to is left as it was.
        std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o500)).unwrap();
        let other = link_at(&link);
        let written = write_private_keeping_link(&link, b"newer");
        std::fs::set_permissions(&dots, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(other, Link::Other(target.canonicalize().unwrap()));
        assert_eq!(written.unwrap(), link);
        assert!(std::fs::symlink_metadata(&link).unwrap().is_file());
        assert_eq!(std::fs::read(&link).unwrap(), b"newer");
        assert_eq!(mode(&link), 0o600);
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
    }

    #[test]
    fn concurrent_writers_never_share_a_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("cover.png");
        std::thread::scope(|s| {
            for i in 0..8u8 {
                let dest = &dest;
                s.spawn(move || write_atomic(dest, &[i; 4096]).unwrap());
            }
        });
        let got = std::fs::read(&dest).unwrap();
        assert_eq!(got.len(), 4096);
        assert!(got.iter().all(|&b| b == got[0]), "one writer's bytes, whole");
        assert_eq!(entries(dir.path()), ["cover.png"]);
    }

    #[test]
    fn leftovers_of_gone_processes_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        // pid_max is at most 2^22: no process has this one.
        let gone = 4_194_305;
        for f in [
            format!(".config.toml.{gone}.0.tmp"),
            format!(".config.toml.bak.{gone}.3.tmp"),
            format!(".config.toml.{me}.1.tmp"),
            ".config.toml.1.0.tmp".into(),
            format!(".other.toml.{gone}.0.tmp"),
            "config.toml".into(),
        ] {
            std::fs::write(dir.path().join(f), "x").unwrap();
        }
        remove_stale_temp_files(dir.path(), &["config.toml", "config.toml.bak"]);
        let mut want = vec![
            ".config.toml.1.0.tmp".to_string(),
            format!(".config.toml.{me}.1.tmp"),
            format!(".other.toml.{gone}.0.tmp"),
            "config.toml".into(),
        ];
        want.sort();
        assert_eq!(entries(dir.path()), want);
    }
}
