//! A folder held open, and what is done in it. Its paths come from another PC, so none is ever opened the usual
//! way: Linux itself keeps each beneath the folder (`openat2`), follows no link on the way and leaves the drive
//! nowhere, whatever is put in its place meanwhile. What can't be done that way (folders, links, renames,
//! removals) is done with one plain name in a folder that was opened so.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

pub struct Dir(OwnedFd);

/// What a name stands for. The number is the file's own, but some drives (FAT, exFAT) give it another one each time
/// they are plugged in. The time is when it was last written to, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File { size: u64, time: i64, number: u64 },
    Folder { number: u64 },
    Link { number: u64 },
    Other,
}

fn odd() -> io::Error {
    io::Error::from_raw_os_error(libc::EINVAL)
}

/// One plain name.
fn plain(name: &OsStr) -> io::Result<CString> {
    let mut parts = Path::new(name).components();
    drives::holds(name)?;
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(n)), None) if n == name => CString::new(name.as_bytes()).map_err(|_| odd()),
        _ => Err(odd()),
    }
}

fn done(r: libc::c_int) -> io::Result<()> {
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Again when a signal came in between.
fn whole(mut f: impl FnMut() -> libc::c_long) -> io::Result<RawFd> {
    loop {
        let r = f();
        if r >= 0 {
            return RawFd::try_from(r).map_err(|_| odd());
        }
        let e = io::Error::last_os_error();
        // (EAGAIN: something was renamed on the way, and Linux couldn't tell where that leads.)
        if !matches!(e.raw_os_error(), Some(libc::EINTR | libc::EAGAIN)) {
            return Err(e);
        }
    }
}

fn open_beneath(at: RawFd, path: &Path, flags: libc::c_int, mode: libc::mode_t) -> io::Result<OwnedFd> {
    // (An empty path is refused by Linux; one with `..` or a root in it never comes this far.)
    if path.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(odd());
    }
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| odd())?;
    // SAFETY: all zero is a valid `open_how`.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC) as u64;
    how.mode = u64::from(mode);
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS | libc::RESOLVE_NO_XDEV;
    // SAFETY: `path` is a valid C string and `how` a struct of the size given; both are only read.
    let fd = whole(|| unsafe {
        libc::syscall(libc::SYS_openat2, at, path.as_ptr(), &raw const how, size_of::<libc::open_how>())
    })?;
    // SAFETY: a new descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn rename(from: &Dir, to: &Dir, name: &CString, flags: libc::c_uint) -> io::Result<()> {
    // SAFETY: valid C strings, only read.
    done(unsafe { libc::renameat2(from.0.as_raw_fd(), name.as_ptr(), to.0.as_raw_fd(), name.as_ptr(), flags) })
}

/// What the tests take away, as the drive they run on can do all of it.
#[cfg(not(test))]
pub(super) mod drives {
    pub fn renames() -> bool {
        true
    }

    pub fn links() -> bool {
        true
    }

    pub fn number(number: u64) -> u64 {
        number
    }

    pub fn holds(_: &std::ffi::OsStr) -> std::io::Result<()> {
        Ok(())
    }

    pub fn symlinks() -> bool {
        true
    }

    pub fn programs() -> bool {
        true
    }

    /// Where the tests cut a copy off.
    pub fn cut_here() {}
}

#[cfg(test)]
pub(super) mod drives {
    use std::cell::Cell;

    thread_local! {
        /// (renames that don't replace, two names for one file)
        pub static CAN: Cell<(bool, bool)> = const { Cell::new((true, true)) };
        /// (links, programs that can be started)
        pub static KEEPS: Cell<(bool, bool)> = const { Cell::new((true, true)) };
        /// Whether two names of one file have the same number, and the longest name.
        pub static SAME_NUMBER: Cell<bool> = const { Cell::new(true) };
        pub static LONGEST: Cell<usize> = const { Cell::new(255) };
        static NUMBER: Cell<u64> = const { Cell::new(0) };
        /// At which of the next `cut_here` this thread is cut off.
        pub static CUT: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub fn cut_here() {
        CUT.with(|c| match c.get() {
            Some(0) => {
                c.set(None);
                panic!("cut off, as the test wants");
            }
            left => c.set(left.map(|n| n - 1)),
        });
    }

    /// (Another one each time it is looked at.)
    pub fn number(number: u64) -> u64 {
        if SAME_NUMBER.get() {
            return number;
        }
        NUMBER.set(NUMBER.get() + 1);
        NUMBER.get()
    }

    pub fn holds(name: &std::ffi::OsStr) -> std::io::Result<()> {
        let fits = name.len() <= LONGEST.get();
        fits.then_some(()).ok_or_else(|| std::io::Error::from_raw_os_error(libc::ENAMETOOLONG))
    }

    pub fn renames() -> bool {
        CAN.get().0
    }

    pub fn links() -> bool {
        CAN.get().1
    }

    pub fn symlinks() -> bool {
        KEEPS.get().0
    }

    pub fn programs() -> bool {
        KEEPS.get().1
    }
}

const FOLDER: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY;

impl Dir {
    /// A folder of this PC's own: the player's path, links and all.
    pub fn open(path: &Path) -> io::Result<Dir> {
        use std::os::unix::fs::OpenOptionsExt;
        Ok(Dir(std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY).open(path)?.into()))
    }

    /// Whether this Linux can keep to a folder (from 5.6 on).
    pub fn can(&self) -> bool {
        self.dir(Path::new(".")).is_ok()
    }

    pub fn dir(&self, path: &Path) -> io::Result<Dir> {
        open_beneath(self.0.as_raw_fd(), path, FOLDER, 0).map(Dir)
    }

    /// The folder `path` is in, and its name there.
    fn parent<'a>(&self, path: &'a Path) -> io::Result<(Dir, &'a OsStr)> {
        let name = path.file_name().ok_or_else(odd)?;
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Ok((self.dir(dir)?, name))
    }

    /// `path` and the folders on the way, as far as they aren't there.
    pub fn make_dirs(&self, path: &Path) -> io::Result<Dir> {
        let mut at = self.dir(Path::new("."))?;
        for part in path.components() {
            let Component::Normal(name) = part else { return Err(odd()) };
            match at.make_dir(name) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => at = at.dir(Path::new(name))?,
            }
        }
        Ok(at)
    }

    /// A new folder right in this one.
    pub fn make_dir(&self, name: &OsStr) -> io::Result<()> {
        let name = plain(name)?;
        // SAFETY: a valid C string, only read.
        done(unsafe { libc::mkdirat(self.0.as_raw_fd(), name.as_ptr(), 0o777) })
    }

    /// A new, empty file right in this folder. `program`: it may be started.
    pub fn create(&self, name: &OsStr, program: bool) -> io::Result<File> {
        plain(name)?;
        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW;
        let mode = if program { 0o777 } else { 0o666 };
        open_beneath(self.0.as_raw_fd(), Path::new(name), flags, mode).map(File::from)
    }

    /// A file that is there, to read and write. (Not a pipe or a device: opening one could wait for ever.)
    pub fn file(&self, path: &Path) -> io::Result<File> {
        let flags = libc::O_RDWR | libc::O_NOFOLLOW | libc::O_NONBLOCK;
        let file = File::from(open_beneath(self.0.as_raw_fd(), path, flags, 0)?);
        if file.metadata()?.is_file() { Ok(file) } else { Err(odd()) }
    }

    /// The same, only to read.
    pub fn read(&self, path: &Path) -> io::Result<File> {
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK;
        let file = File::from(open_beneath(self.0.as_raw_fd(), path, flags, 0)?);
        if file.metadata()?.is_file() { Ok(file) } else { Err(odd()) }
    }

    /// Whether the file `name` right in this folder can be started. (Not where the drive doesn't keep that of a file,
    /// or was plugged in so that nothing on it may be.)
    pub fn starts(&self, name: &OsStr) -> io::Result<bool> {
        let name = plain(name)?;
        // SAFETY: a valid C string, only read.
        match done(unsafe { libc::faccessat(self.0.as_raw_fd(), name.as_ptr(), libc::X_OK, 0) }) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(false),
            other => other.map(|()| drives::programs()),
        }
    }

    /// A link `name` right in this folder that says `to`.
    pub fn link(&self, to: &str, name: &OsStr) -> io::Result<()> {
        let (to, name) = (CString::new(to).map_err(|_| odd())?, plain(name)?);
        if !drives::symlinks() {
            return Err(io::Error::from_raw_os_error(libc::EPERM));
        }
        // SAFETY: valid C strings, only read.
        done(unsafe { libc::symlinkat(to.as_ptr(), self.0.as_raw_fd(), name.as_ptr()) })
    }

    /// What the link `path` says.
    pub fn link_says(&self, path: &Path) -> io::Result<std::ffi::OsString> {
        use std::os::unix::ffi::OsStringExt;
        let (dir, name) = self.parent(path)?;
        let name = plain(name)?;
        let mut buf = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: a valid C string, and a buffer of the length given.
        let n = unsafe { libc::readlinkat(dir.0.as_raw_fd(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        buf.truncate(usize::try_from(n).map_err(|_| io::Error::last_os_error())?);
        Ok(std::ffi::OsString::from_vec(buf))
    }

    /// What is at `path`, a link as itself. None: nothing (also when a folder on the way isn't there).
    pub fn kind(&self, path: &Path) -> io::Result<Option<Kind>> {
        let gone = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
        let (dir, name) = match self.parent(path) {
            Err(e) if gone(&e) => return Ok(None),
            other => other?,
        };
        let name = plain(name)?;
        // SAFETY: all zero is a valid `stat`; the call fills it, and only reads the C string.
        let (r, s) = unsafe {
            let mut s: libc::stat = std::mem::zeroed();
            (libc::fstatat(dir.0.as_raw_fd(), name.as_ptr(), &mut s, libc::AT_SYMLINK_NOFOLLOW), s)
        };
        match done(r) {
            Err(e) if gone(&e) => return Ok(None),
            other => other?,
        }
        let number = drives::number(s.st_ino);
        Ok(Some(match s.st_mode & libc::S_IFMT {
            libc::S_IFREG => {
                let time = s.st_mtime.saturating_mul(1_000_000_000).saturating_add(s.st_mtime_nsec);
                Kind::File { size: u64::try_from(s.st_size).unwrap_or(0), time, number }
            }
            libc::S_IFDIR => Kind::Folder { number },
            libc::S_IFLNK => Kind::Link { number },
            _ => Kind::Other,
        }))
    }

    /// Move `path` to the same path in `to`, a folder on the same drive. Never replaces anything, except an empty
    /// folder by a folder. `Unsupported`: the drive has no way for that, only [`Dir::claim_and_move`]. `twice`: the
    /// file is under both its names next, which is to be written down before.
    pub fn move_to(&self, to: &Dir, path: &Path, twice: &mut dyn FnMut() -> io::Result<()>) -> io::Result<()> {
        let Some(kind) = self.kind(path)? else { return Err(io::ErrorKind::NotFound.into()) };
        let ((from, name), (to, _)) = (self.parent(path)?, to.parent(path)?);
        let c = plain(name)?;
        let r = if drives::renames() { rename(&from, &to, &c, libc::RENAME_NOREPLACE) } else { Err(odd()) };
        match r {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP)) => {}
            other => return other,
        }
        if matches!(kind, Kind::Folder { .. }) {
            // (Linux itself moves a folder only to where nothing or an empty one is.)
            return rename(&from, &to, &c, 0);
        }
        // Under both names for a moment: a cut in between leaves it whole. (Not every drive tells by the number that
        // it is one file.)
        twice()?;
        // SAFETY: valid C strings, only read.
        let linked = done(unsafe { libc::linkat(from.0.as_raw_fd(), c.as_ptr(), to.0.as_raw_fd(), c.as_ptr(), 0) });
        match linked {
            Ok(()) if drives::links() => {
                drives::cut_here();
                from.remove_file(name)
            }
            Ok(()) => to.remove_file(name).and(Err(io::ErrorKind::Unsupported.into())),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    /// … where nothing has that name in `to`, and nobody else puts anything there: the hidden folder of a copy.
    pub fn move_back(&self, to: &Dir, path: &Path) -> io::Result<()> {
        let ((from, name), (to, _)) = (self.parent(path)?, to.parent(path)?);
        rename(&from, &to, &plain(name)?, 0)
    }

    /// … a file, on a drive that knows neither renames that don't replace nor two names for one file: the name is
    /// taken first, with an empty file of our own, and the file moved onto that. After a cut in between the empty
    /// one is there, so the caller writes down before that it may be.
    pub fn claim_and_move(&self, to: &Dir, path: &Path) -> io::Result<()> {
        let ((from, name), (to, _)) = (self.parent(path)?, to.parent(path)?);
        drop(to.create(name, false)?);
        drives::cut_here();
        rename(&from, &to, &plain(name)?, 0).inspect_err(|_| {
            if let Ok(Some(Kind::File { size: 0, .. })) = to.kind(Path::new(name)) {
                let _ = to.remove_file(name);
            }
        })
    }

    pub fn remove_file(&self, name: &OsStr) -> io::Result<()> {
        self.unlink(name, 0)
    }

    /// Only an empty one.
    pub fn remove_dir(&self, name: &OsStr) -> io::Result<()> {
        self.unlink(name, libc::AT_REMOVEDIR)
    }

    fn unlink(&self, name: &OsStr, flags: libc::c_int) -> io::Result<()> {
        let name = plain(name)?;
        // SAFETY: a valid C string, only read.
        done(unsafe { libc::unlinkat(self.0.as_raw_fd(), name.as_ptr(), flags) })
    }

    /// Remove the file, link or empty folder at `path`. Nothing there is fine.
    pub fn remove(&self, path: &Path) -> io::Result<()> {
        let Some(kind) = self.kind(path)? else { return Ok(()) };
        let (dir, name) = self.parent(path)?;
        if matches!(kind, Kind::Folder { .. }) { dir.remove_dir(name) } else { dir.remove_file(name) }
    }

    /// The largest file its drive can hold.
    pub fn largest_file(&self) -> u64 {
        // SAFETY: all zero is a valid `statfs`; the call fills it.
        let fat = unsafe {
            let mut s: libc::statfs = std::mem::zeroed();
            libc::fstatfs(self.0.as_raw_fd(), &mut s) == 0 && s.f_type == libc::MSDOS_SUPER_MAGIC
        };
        if fat { u64::from(u32::MAX) } else { u64::MAX }
    }

    /// Everything written to its drive so far is on it for good.
    pub fn sync(&self) -> io::Result<()> {
        // SAFETY: takes only the descriptor.
        done(unsafe { libc::syncfs(self.0.as_raw_fd()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::symlink;

    fn p(s: &str) -> &Path {
        Path::new(s)
    }

    fn n(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    /// A folder with something beside it that must stay out of reach.
    fn place() -> (tempfile::TempDir, Dir) {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("in/sub")).unwrap();
        std::fs::write(t.path().join("secret"), "mine").unwrap();
        let dir = Dir::open(&t.path().join("in")).unwrap();
        assert!(dir.can());
        (t, dir)
    }

    #[test]
    fn files_and_folders_are_made_and_found() {
        let (t, dir) = place();
        dir.make_dirs(p("a/b")).unwrap().create(n("game.sh"), true).unwrap().write_all(b"hello").unwrap();
        dir.make_dirs(p("a/b")).unwrap();
        assert!(matches!(dir.kind(p("a/b/game.sh")).unwrap(), Some(Kind::File { size: 5, .. })));
        assert!(matches!(dir.kind(p("a")).unwrap(), Some(Kind::Folder { .. })));
        assert_eq!(dir.kind(p("x/y")).unwrap(), None);
        let mut s = String::new();
        dir.file(p("a/b/game.sh")).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello");
        use std::os::unix::fs::PermissionsExt;
        let mode = |f: &str| std::fs::metadata(t.path().join("in").join(f)).unwrap().permissions().mode();
        assert_eq!(mode("a/b/game.sh") & 0o7100, 0o100);
        dir.create(n("rom"), false).unwrap();
        assert_eq!(mode("rom") & 0o7111, 0);
        assert!(dir.create(n("rom"), false).is_err(), "only new files");
        assert!(dir.remove(p("a")).is_err(), "not empty");
        for f in ["a/b/game.sh", "a/b", "a", "never/there"] {
            dir.remove(p(f)).unwrap();
        }
        assert_eq!(dir.kind(p("a")).unwrap(), None);
    }

    /// Whatever the path or the name: nothing outside is opened, made, moved or removed.
    #[test]
    fn no_path_leads_out() {
        let (t, dir) = place();
        let outside = t.path().join("secret");
        for path in ["../secret", "sub/../../secret", "/etc/passwd", outside.to_str().unwrap(), "", "..", "a\0b"] {
            assert!(dir.file(p(path)).is_err(), "{path}");
            assert!(dir.dir(p(path)).is_err(), "{path}");
            assert!(dir.make_dirs(p(path)).is_err() || path.is_empty(), "{path}");
            assert!(!matches!(dir.kind(p(path)), Ok(Some(_))), "{path}");
            assert!(dir.remove(p(path)).is_err(), "{path}");
        }
        for name in ["../new", "/tmp/new", "sub/new", "", ".", "..", "new/", "a\0b"] {
            assert!(dir.create(n(name), false).is_err(), "{name}");
            assert!(dir.make_dir(n(name)).is_err(), "{name}");
            assert!(dir.link("x", n(name)).is_err(), "{name}");
            assert!(dir.remove_file(n(name)).is_err(), "{name}");
            assert!(dir.remove_dir(n(name)).is_err(), "{name}");
        }
        assert_eq!(std::fs::read_to_string(outside).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 2);
    }

    /// A link on the way isn't followed, wherever it leads, also when it took a folder's place meanwhile.
    #[test]
    fn no_link_is_followed() {
        let (t, dir) = place();
        dir.link("..", n("up")).unwrap();
        dir.link("sub", n("same")).unwrap();
        dir.link("../secret", n("file")).unwrap();
        assert!(dir.file(p("file")).is_err());
        assert!(dir.create(n("file"), false).is_err());
        for path in ["up/secret", "same/new"] {
            assert!(dir.file(p(path)).is_err(), "{path}");
            assert!(dir.kind(p(path)).is_err(), "{path}");
            assert!(dir.remove(p(path)).is_err(), "{path}");
        }
        assert!(dir.make_dirs(p("up/new")).is_err());
        assert!(dir.make_dirs(p("same/new")).is_err());
        assert!(matches!(dir.kind(p("up")).unwrap(), Some(Kind::Link { .. })), "a link is itself");
        assert_eq!(dir.link_says(p("up")).unwrap(), "..");
        std::fs::remove_dir(t.path().join("in/sub")).unwrap();
        symlink("..", t.path().join("in/sub")).unwrap();
        assert!(dir.make_dirs(p("sub/new")).is_err());
        dir.remove(p("up")).unwrap();
        assert_eq!(std::fs::read_to_string(t.path().join("secret")).unwrap(), "mine");
        assert!(!t.path().join("new").exists());
    }

    /// On each kind of drive.
    #[test]
    fn moving_never_replaces_anything() {
        for can in [(true, true), (false, true), (false, false)] {
            drives::CAN.set(can);
            moves_and_never_replaces(!can.0 && !can.1);
        }
        drives::CAN.set((true, true));
    }

    fn moves_and_never_replaces(claims: bool) {
        let (t, dir) = place();
        let move_to = |from: &Dir, path: &str| match from.move_to(&dir, p(path), &mut || Ok(())) {
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                assert!(claims);
                from.claim_and_move(&dir, p(path))
            }
            other => other,
        };
        std::fs::create_dir(t.path().join("in/stage")).unwrap();
        let stage = dir.dir(p("stage")).unwrap();
        for f in ["new", "taken"] {
            stage.create(n(f), false).unwrap().write_all(b"theirs").unwrap();
        }
        stage.make_dirs(p("sub/more")).unwrap();
        stage.make_dirs(p("folder/more")).unwrap();
        dir.create(n("taken"), false).unwrap().write_all(b"mine").unwrap();
        std::fs::write(t.path().join("in/sub/mine"), "mine").unwrap();
        let before = stage.kind(p("new")).unwrap();
        move_to(&stage, "new").unwrap();
        assert_eq!(dir.kind(p("new")).unwrap(), before, "the same file");
        move_to(&stage, "folder").unwrap();
        assert!(t.path().join("in/folder/more").is_dir());
        assert!(move_to(&stage, "taken").is_err());
        assert!(move_to(&stage, "sub").is_err());
        assert_eq!(std::fs::read_to_string(t.path().join("in/taken")).unwrap(), "mine");
        move_to(&stage, "sub/more").unwrap();
        assert!(t.path().join("in/sub/more").is_dir());
    }

    /// A pipe where a file should be doesn't hold the copy up.
    #[test]
    fn only_a_plain_file_is_opened() {
        let (t, dir) = place();
        let pipe = CString::new(t.path().join("in/pipe").as_os_str().as_bytes()).unwrap();
        // SAFETY: a valid C string.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert!(dir.file(p("pipe")).is_err());
        assert_eq!(dir.kind(p("pipe")).unwrap(), Some(Kind::Other));
        assert!(dir.file(p("sub")).is_err());
    }
}
