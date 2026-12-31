//! What keeps the tests off the PC they run on: the whole test program, and all it starts, can write only in the
//! folders for temporary files. Linux itself refuses the rest (Landlock), whichever way a test gets there: a drive under
//! `/mnt`, `/media` or `/run/media`, the home folder, the source. Reading stays possible, so what looks for folders on
//! drives has none of them in tests ([`crate::scan::emulation::roots::Env::real`], `emulation::roots::drive_bases`).
//! (Linux can't refuse a change of a file's rights or times this way.)

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Making, changing and removing files and folders of any kind: bits 1 (write) and 4 to 12, then 13 (move to another
/// folder) and 14 (cut a file), which Linux learnt later. (`linux/landlock.h`)
const WRITES: u64 = 1 << 1 | 0b1_1111_1111 << 4;
const MOVES: u64 = 1 << 13;
const CUTS: u64 = 1 << 14;
/// The oldest that can refuse all of it (Linux 6.2).
const NEEDED: libc::c_long = 3;

#[repr(C)]
struct Ruleset {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct Beneath {
    allowed_access: u64,
    parent_fd: libc::c_int,
}

/// Before anything else of the program, so that every thread has it.
#[used]
#[unsafe(link_section = ".init_array")]
static FIRST: extern "C" fn() = first;

extern "C" fn first() {
    // (`real_folders_cant_be_written` fails then.)
    if let Err(e) = keep_out() {
        eprintln!("The tests can write to the real folders of this PC: {e}");
    }
}

/// Where tests may write. (`/dev` and `/proc`: `/dev/null`, `/dev/shm`, what a program sets of itself.)
fn allowed() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = ["/tmp", "/var/tmp", "/dev", "/proc"].iter().map(PathBuf::from).collect();
    all.push(std::env::temp_dir());
    all
}

fn done(r: libc::c_long) -> io::Result<libc::c_int> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r as libc::c_int) }
}

fn keep_out() -> io::Result<()> {
    let all = WRITES | MOVES | CUTS;
    // SAFETY: plain system calls. The structs outlive them, have the layout of `linux/landlock.h` and are passed with
    // their size; every file descriptor is one that was just opened, and is closed once.
    unsafe {
        let version = libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<Ruleset>(), 0usize, 1u32);
        if version < NEEDED {
            return Err(io::Error::other("this Linux can't refuse it (Landlock, Linux 6.2 or newer)"));
        }
        let rules = Ruleset { handled_access_fs: all };
        let size = std::mem::size_of::<Ruleset>();
        let set = done(libc::syscall(libc::SYS_landlock_create_ruleset, &rules, size, 0u32))?;
        for dir in allowed() {
            let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else { continue };
            let fd = libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
            if fd < 0 {
                continue;
            }
            let rule = Beneath { allowed_access: all, parent_fd: fd };
            let added = done(libc::syscall(libc::SYS_landlock_add_rule, set, 1u32, &rule, 0u32));
            libc::close(fd);
            added?;
        }
        done(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        let kept = done(libc::syscall(libc::SYS_landlock_restrict_self, set, 0u32));
        libc::close(set);
        kept.map(drop)
    }
}

/// Where a test is about to put something: says at once which place it is, rather than "Permission denied" somewhere
/// later on.
#[track_caller]
pub(crate) fn only_temporary(path: &Path) {
    assert!(is_temporary(path), "a test wants to write to a real folder of this PC: {}", path.display());
}

fn is_temporary(path: &Path) -> bool {
    allowed().iter().any(|a| path.starts_with(a))
}

/// Neither by this program nor by one it starts, and also not where the check above isn't asked.
#[test]
fn real_folders_cant_be_written() {
    use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
    let name = format!("lodestar-test-guard-{}", std::process::id());
    // (The source first: that is ours. The others are only tried once it is known to hold.)
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut real = vec![source.to_path_buf()];
    real.extend(dirs::home_dir());
    real.extend(["/mnt", "/media", "/run/media"].map(PathBuf::from));
    let drives = std::fs::read_dir("/mnt").into_iter().flatten().flatten();
    real.extend(drives.map(|d| d.path()));
    real.retain(|d| d.is_dir() && !is_temporary(d));
    assert!(!real.is_empty());
    for dir in &real {
        let at = dir.join(&name);
        let file = std::fs::File::create_new(&at);
        if file.is_ok() {
            let _ = std::fs::remove_file(&at);
        }
        let why = file.unwrap_err().kind();
        // (A drive that is mounted read-only says so before Linux asks who may write. The source must be refused.)
        let refused = why == PermissionDenied || why == ReadOnlyFilesystem && dir != source;
        assert!(refused, "a file in {}: {why:?}", dir.display());
        assert!(std::fs::create_dir(&at).is_err(), "a folder in {}", dir.display());
    }
    let there = real[0].join(&name);
    let other = std::process::Command::new("touch").arg(&there).output().unwrap();
    assert!(!other.status.success() && !there.exists(), "a program that a test starts");
    if !is_temporary(source) {
        let kept = std::fs::OpenOptions::new().append(true).open(source.join("Cargo.toml"));
        assert_eq!(kept.unwrap_err().kind(), PermissionDenied, "a file that is there already");
    }
    let temporary = tempfile::tempdir().unwrap();
    std::fs::write(temporary.path().join(name), "x").unwrap();
}

#[test]
#[should_panic(expected = "a test wants to write to a real folder of this PC: /mnt/games/ps1")]
fn a_real_folder_is_named() {
    only_temporary(Path::new("/mnt/games/ps1"));
}
