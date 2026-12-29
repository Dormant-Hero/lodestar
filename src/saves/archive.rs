//! One backup = one zip: the files under `files/<root>/<relative path>` and an index,
//! `lodestar-backup.json`, with the game, when and why it was made, the save folders, and every
//! file's size, time, mode and SHA-256.
//!
//! Writing never touches the game's files: each is opened read-only without following a link,
//! and read once while it is hashed and compressed. A file that changes while it is read fails
//! the backup ([`Error::Changing`]). The zip is written as `<name>.part`, flushed to disk, read
//! back and checked against the hashes, and only then renamed to its name, so a half-written or
//! damaged backup never looks like a backup (a crash leaves only a `.part`).
//!
//! Reading never uses an entry's name as a path: restore takes the index's relative paths, which
//! must be plain (`plain_rel`), and checks every byte against the index's hash.

use super::emu::users;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

pub const INDEX_NAME: &str = "lodestar-backup.json";

/// A note for a person who opens the zip, at its top (Lodestar never reads it back).
pub const README_NAME: &str = "README.txt";

/// The note's words (`name`: the game's).
pub fn readme(name: &str) -> String {
    format!(
        "Lodestar save backup: {name}\n\n\
         files/ holds the game's save files as they were when this backup was made, one numbered folder per save \
         folder.\n\
         lodestar-backup.json tells Lodestar where each file goes back, with its size and checksum.\n\n\
         To put these saves back, use Lodestar: Menu → Save backups, or right-click the game → Save backups…, then \
         Restore. Lodestar backs up the saves you have now first, and checks every file before it replaces one.\n"
    )
}
/// The index's format. A newer one is listed but never restored by this version. 2: with folders that are only put
/// back whole ([`Index::whole`]), which a Lodestar that knows no such folders would put back file by file. All other
/// backups are still written as 1.
pub const FORMAT: u32 = 2;
/// The largest index read (a backup of 50 000 files is a few MB).
const MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;

/// Why a backup was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// When the game closed.
    AfterPlay,
    /// Its day or week was up (`rules::When`).
    Timed,
    /// Back up saves now (a game, a category or everything).
    #[default]
    Manual,
    /// The saves that were there when a backup was restored (the restore's undo).
    BeforeRestore,
    /// A kind from a newer Lodestar.
    #[serde(other)]
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::AfterPlay => "After playing",
            Kind::Timed => "On schedule",
            Kind::Manual => "Backed up by you",
            Kind::BeforeRestore => "Before a restore",
            Kind::Other => "Backup",
        }
    }
}

/// The game a backup belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameRef {
    /// `Source::key()`.
    pub source: String,
    pub source_id: String,
    pub name: String,
}

impl GameRef {
    /// `<source>-<source id>`: the folder's key (names change, this doesn't).
    pub fn key(&self) -> String {
        format!("{}-{}", self.source, self.source_id)
    }
}

/// A save folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootRec {
    /// The folder as found (no links in it).
    pub path: String,
    /// The same with the parts that differ between computers named (`<home>/…`,
    /// `<prefix>/drive_c/…`, `<base>/…`), for restoring on another computer later.
    #[serde(default)]
    pub portable: String,
    /// The player added it to the game's save folders (not in older backups).
    #[serde(default, skip_serializing_if = "Added::no")]
    pub added: Added,
}

/// Whether a save folder is one the player added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Added {
    /// The folder, or one it is in.
    Folder,
    /// Its files, one by one.
    Files,
    /// (Or what a newer Lodestar says.)
    #[default]
    #[serde(other)]
    No,
}

impl Added {
    fn no(&self) -> bool {
        *self == Added::No
    }
}

/// A file in the backup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRec {
    /// Index into `roots`.
    pub root: usize,
    /// Relative to its root, `/`-separated.
    pub rel: String,
    pub size: u64,
    /// Unix seconds and nanoseconds of its last change.
    pub mtime: i64,
    #[serde(default)]
    pub mtime_nsec: u32,
    /// Permission bits.
    pub mode: u32,
    /// Lower-case hex.
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub format: u32,
    pub game: GameRef,
    /// Unix seconds.
    pub created: i64,
    pub kind: Kind,
    /// The Lodestar version that made it.
    #[serde(default)]
    pub lodestar: String,
    pub roots: Vec<RootRec>,
    pub files: Vec<FileRec>,
    /// Links, special files and unreadable names that were left out.
    #[serde(default)]
    pub skipped: Vec<String>,
    /// The save-location list's name for the game, when it knew the game: a game added to the
    /// library again (another id) still finds its backups by it. Older backups have none (an
    /// older Lodestar reading this one passes it by).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// An emulated game's console (`EmuRef::platform`): a game of the same name on another console,
    /// or on the PC, isn't it. Empty for other games, and in the copy a restore keeps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub console: String,
    /// The RetroArch cores its saves may be of: another core may not read them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cores: Vec<String>,
    /// It has only the game's settings: no saves of it were found.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settings: bool,
    /// The name its launcher gives the game, when the player gave it another (`game.name`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub store_name: String,
    /// A folder of its saves couldn't be read, so what is in it isn't here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// The copy kept when saves of another PC came (`received`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_pc: Option<OtherPc>,
    /// Folders that are one game's save each and go back whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub whole: Vec<WholeRec>,
    /// What the clock said when it was made, if it is dated later than that: such a copy comes after the game's newest
    /// backup, whatever the clock said then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<i64>,
}

/// One of [`Index::whole`]: every file of the backup in it is all there was in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeRec {
    /// The save folder it is in ([`Index::roots`]), and its place there.
    pub root: usize,
    pub rel: String,
    /// The folders in it with nothing in them, by their places in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empty: Vec<String>,
    /// The user or profile of the emulator whose it was, as the player is told. Empty: it has none, or the Lodestar that
    /// made the backup didn't note it. (Another name alone makes no other backup: [`Index::same_saves`].)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub who: String,
}

/// The same, before the backup is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Whole {
    pub dir: PathBuf,
    /// By their places in it.
    pub empty: Vec<PathBuf>,
    pub who: String,
}

/// The saves that were here when those of another PC were put in their place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OtherPc {
    /// The player was asked first: both had changed, or something looked odd. Such a copy is never
    /// removed by the limits.
    pub asked: bool,
    /// The files that came and weren't here before: going back to this copy puts them away again.
    pub came: Vec<String>,
}

/// What a backup says of its game besides its id and name, all empty when not known.
#[derive(Clone, Debug, Default)]
pub struct About {
    /// [`Index::list`].
    pub list: String,
    /// [`Index::console`].
    pub console: String,
    /// [`Index::cores`].
    pub cores: Vec<String>,
    /// [`Index::settings`].
    pub settings: bool,
    /// [`Index::store_name`].
    pub store_name: String,
    /// [`Index::partial`].
    pub partial: bool,
    /// [`RootRec::added`], for the folders that aren't `No`.
    pub added: Vec<(PathBuf, Added)>,
    /// The backup folder has to be there: it isn't made (its drive may have gone just now).
    pub there: bool,
    /// [`Index::other_pc`].
    pub other_pc: Option<OtherPc>,
    /// [`Index::whole`].
    pub whole: Vec<Whole>,
    /// It goes to another PC: of the folders' paths here only their last names are told.
    pub for_other_pc: bool,
}

impl Index {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Same folders, not known to be other users' now, and the same files with the same contents.
    pub fn same_saves(&self, other: &Index) -> bool {
        let set = |i: &Index| {
            let mut v: Vec<(String, String, String)> = i
                .files
                .iter()
                .map(|f| {
                    let root = i.roots.get(f.root).map(|r| r.path.clone()).unwrap_or_default();
                    (root, f.rel.clone(), f.sha256.clone())
                })
                .collect();
            v.sort();
            v
        };
        let roots = |i: &Index| {
            let mut v: Vec<String> = i.roots.iter().map(|r| r.path.clone()).collect();
            v.sort();
            v
        };
        let whole = |i: &Index| {
            let root = |w: &WholeRec| i.roots.get(w.root).map(|r| r.path.clone()).unwrap_or_default();
            let mut v: Vec<_> = i.whole.iter().map(|w| (root(w), w.rel.clone(), w.empty.clone())).collect();
            v.sort();
            v
        };
        roots(self) == roots(other)
            && set(self) == set(other)
            && whole(self) == whole(other)
            && users::same_owners(&users::owners(self), &users::owners(other))
    }

    /// The destination of a file: its root joined with its (checked) relative path.
    pub fn dest(&self, f: &FileRec) -> Option<PathBuf> {
        Some(Path::new(&self.roots.get(f.root)?.path).join(plain_rel(&f.rel)?))
    }
}

/// The zip entry of a file.
pub fn entry_name(f: &FileRec) -> String {
    format!("files/{}/{}", f.root, f.rel)
}

/// A relative path made only of plain names (no `..`, `.`, root, empty or NUL parts).
pub fn plain_rel(rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') || rel.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        if part.is_empty() {
            return None;
        }
        let mut c = Path::new(part).components();
        match (c.next(), c.next()) {
            (Some(Component::Normal(n)), None) => out.push(n),
            _ => return None,
        }
    }
    Some(out)
}

#[derive(Debug)]
pub enum Error {
    /// A save file changed while it was read (the game is writing it).
    Changing(PathBuf),
    /// A save file couldn't be read.
    Read(PathBuf, std::io::Error),
    /// The backup couldn't be written (full drive, no permission …).
    Write(std::io::Error),
    /// The written backup didn't read back the same.
    Damaged(String),
    /// No save file could be put in it (every one had a name a backup can't store): nothing is
    /// kept.
    Empty,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Changing(p) => write!(f, "{} changed while it was copied (is the game still running?)", p.display()),
            Error::Read(p, e) => write!(f, "couldn't read {}: {e}", p.display()),
            Error::Write(e) if e.raw_os_error() == Some(libc::ENOSPC) => {
                write!(f, "the backup folder's drive is full")
            }
            Error::Write(e) => write!(f, "couldn't write the backup: {e}"),
            Error::Damaged(why) => write!(f, "the backup didn't read back correctly ({why})"),
            Error::Empty => write!(f, "nothing to back up: none of its save files has a name a backup can store"),
        }
    }
}

impl std::error::Error for Error {}

fn zerr(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(io) => Error::Write(io),
        other => Error::Write(std::io::Error::other(other.to_string())),
    }
}

/// A save folder to back up and its files (relative to it).
#[derive(Clone, Debug)]
pub struct RootIn {
    pub path: PathBuf,
    pub portable: String,
    pub files: Vec<PathBuf>,
}

/// What a backup is of, before it is written.
pub struct Plan {
    pub game: GameRef,
    pub kind: Kind,
    pub created: i64,
    pub roots: Vec<RootIn>,
    pub skipped: Vec<String>,
}

/// `<dest>.part`: the name a backup has until it is complete and checked.
pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// [`write_about`], saying no more than its id and name.
#[cfg(test)]
pub fn write(dest: &Path, plan: &Plan) -> Result<Index, Error> {
    write_about(dest, plan, &About::default())
}

/// Write `plan` as the zip `dest` (see the module notes), saying more of the game. `dest` must not
/// exist. On any failure nothing is left behind.
pub fn write_about(dest: &Path, plan: &Plan, about: &About) -> Result<Index, Error> {
    write_in(dest, plan, about, |f| f)
}

/// [`write`] with the file wrapped (tests put a writer that fails part-way, like a full drive).
#[cfg(test)]
pub fn write_with<W: Write + Seek>(
    dest: &Path,
    plan: &Plan,
    wrap: impl FnOnce(std::fs::File) -> W,
) -> Result<Index, Error> {
    write_in(dest, plan, &About::default(), wrap)
}

fn write_in<W: Write + Seek>(
    dest: &Path,
    plan: &Plan,
    about: &About,
    wrap: impl FnOnce(std::fs::File) -> W,
) -> Result<Index, Error> {
    let part = part_path(dest);
    if let Some(dir) = dest.parent() {
        let made = match about.there {
            true => std::fs::create_dir(dir).or_else(|e| if dir.is_dir() { Ok(()) } else { Err(e) }),
            false => std::fs::create_dir_all(dir),
        };
        made.map_err(Error::Write)?;
    }
    if dest.exists() {
        return Err(Error::Write(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "a backup of that name")));
    }
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(Error::Write)?;
    let done = (|| {
        let index = write_zip(wrap(file), plan, about)?;
        // On disk (fsync through any descriptor flushes the file), then read back before it
        // gets its name.
        std::fs::File::open(&part).and_then(|f| f.sync_all()).map_err(Error::Write)?;
        let back = verify(&part).map_err(|e| Error::Damaged(e.to_string()))?;
        if back != index {
            return Err(Error::Damaged("its index differs".into()));
        }
        std::fs::rename(&part, dest).map_err(Error::Write)?;
        sync_dir(dest.parent());
        Ok(index)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn write_zip<W: Write + Seek>(w: W, plan: &Plan, about: &About) -> Result<Index, Error> {
    let mut zip = zip::ZipWriter::new(w);
    let mut index = Index {
        format: if about.whole.is_empty() { 1 } else { FORMAT },
        game: plan.game.clone(),
        created: plan.created,
        kind: plan.kind,
        lodestar: env!("CARGO_PKG_VERSION").to_string(),
        roots: vec![],
        files: vec![],
        skipped: plan.skipped.clone(),
        list: about.list.clone(),
        console: about.console.clone(),
        cores: about.cores.clone(),
        settings: about.settings,
        store_name: about.store_name.clone(),
        partial: about.partial,
        other_pc: about.other_pc.clone(),
        whole: whole_in(plan, &about.whole).ok_or_else(|| Error::Write(std::io::Error::other("a folder's name")))?,
        clock: about.other_pc.as_ref().map(|_| crate::model::now_unix()).filter(|now| *now < plan.created),
    };
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(README_NAME, opts).map_err(zerr)?;
    zip.write_all(readme(&plan.game.name).as_bytes()).map_err(Error::Write)?;
    for (ri, root) in plan.roots.iter().enumerate() {
        let added = about.added.iter().find(|(p, _)| *p == root.path).map(|(_, a)| *a).unwrap_or_default();
        let told = root.path.file_name().filter(|_| about.for_other_pc).map(Path::new).unwrap_or(&root.path);
        let path = told.to_string_lossy().into_owned();
        index.roots.push(RootRec { path, portable: root.portable.clone(), added });
        if root.path.to_str().is_none() {
            index.skipped.push(format!("{} (a folder name Lodestar can't store)", root.path.display()));
            continue;
        }
        for rel in &root.files {
            let src = root.path.join(rel);
            let Some(rel_s) = rel.to_str().filter(|s| plain_rel(s).is_some()) else {
                index.skipped.push(format!("{} (a file name Lodestar can't store)", src.display()));
                continue;
            };
            let rec = add_file(&mut zip, ri, rel_s, &src)?;
            index.files.push(rec);
        }
    }
    // A backup with no saves in it is never kept (only its index: a person opening it finds
    // nothing).
    if index.files.is_empty() {
        return Err(Error::Empty);
    }
    let json = serde_json::to_vec_pretty(&index).map_err(|e| Error::Write(std::io::Error::other(e)))?;
    zip.start_file(INDEX_NAME, opts).map_err(zerr)?;
    zip.write_all(&json).map_err(Error::Write)?;
    let mut w = zip.finish().map_err(zerr)?;
    w.flush().map_err(Error::Write)?;
    Ok(index)
}

/// `whole` by their places in the plan's folders. None: one is in none of them, or has a name that can't be stored.
fn whole_in(plan: &Plan, whole: &[Whole]) -> Option<Vec<WholeRec>> {
    let text = |p: &Path| p.to_str().filter(|s| plain_rel(s).is_some()).map(str::to_string);
    let of = |w: &Whole| {
        let within = plan.roots.iter().enumerate().filter_map(|(i, r)| Some((i, w.dir.strip_prefix(&r.path).ok()?)));
        // (Its files are in one of them, which needn't be the nearest.)
        let has = |i: usize, rel: &Path| plan.roots[i].files.iter().any(|f| f.starts_with(rel));
        let (root, rel) = within.min_by_key(|(i, rel)| (!has(*i, rel), rel.components().count()))?;
        let empty = w.empty.iter().map(|e| text(e)).collect::<Option<Vec<_>>>()?;
        Some(WholeRec { root, rel: text(rel)?, empty, who: w.who.clone() })
    };
    whole.iter().map(of).collect()
}

/// Open a save file for reading only, never through a link.
pub fn open_nofollow(p: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NOCTTY | libc::O_NONBLOCK).open(p)
}

fn add_file<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    root: usize,
    rel: &str,
    src: &Path,
) -> Result<FileRec, Error> {
    let mut f = open_nofollow(src).map_err(|e| Error::Read(src.to_path_buf(), e))?;
    let before = f.metadata().map_err(|e| Error::Read(src.to_path_buf(), e))?;
    if !before.file_type().is_file() {
        return Err(Error::Read(src.to_path_buf(), std::io::Error::other("not a plain file")));
    }
    let mut rec = FileRec {
        root,
        rel: rel.to_string(),
        size: before.len(),
        mtime: before.mtime(),
        mtime_nsec: before.mtime_nsec() as u32,
        mode: before.mode() & 0o7777,
        sha256: String::new(),
    };
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(before.len() >= u32::MAX as u64 / 2)
        .unix_permissions(rec.mode);
    zip.start_file(entry_name(&rec), opts).map_err(zerr)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut read = 0u64;
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Read(src.to_path_buf(), e)),
        };
        hash.update(&buf[..n]);
        zip.write_all(&buf[..n]).map_err(Error::Write)?;
        read += n as u64;
    }
    let after = f.metadata().map_err(|e| Error::Read(src.to_path_buf(), e))?;
    if read != before.len()
        || after.len() != before.len()
        || after.mtime() != before.mtime()
        || after.mtime_nsec() != before.mtime_nsec()
    {
        return Err(Error::Changing(src.to_path_buf()));
    }
    rec.sha256 = hex(&hash.finalize());
    Ok(rec)
}

/// A file's SHA-256 (lower-case hex), never through a link; None when it can't be read.
pub fn sha_file(p: &Path) -> Option<String> {
    let mut f = open_nofollow(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(hex(&h.finalize()))
}

impl Plan {
    /// Whether the files this plan would store hold, as they are now, the same saves as `idx`
    /// (the same folders, files and contents). Read and hashed, nothing written; a file that
    /// can't be read counts as a change (writing the backup then says why).
    pub fn same_as(&self, idx: &Index) -> bool {
        let mut roots: Vec<String> = self.roots.iter().map(|r| r.path.to_string_lossy().into_owned()).collect();
        let mut theirs: Vec<String> = idx.roots.iter().map(|r| r.path.clone()).collect();
        roots.sort();
        theirs.sort();
        if roots != theirs {
            return false;
        }
        // The files `write_zip` would store: plain names only.
        let files: Vec<(&str, &str, PathBuf)> = self
            .roots
            .iter()
            .filter_map(|r| r.path.to_str().map(|root| (r, root)))
            .flat_map(|(r, root)| {
                r.files.iter().filter_map(move |f| {
                    let rel = f.to_str().filter(|s| plain_rel(s).is_some())?;
                    Some((root, rel, r.path.join(f)))
                })
            })
            .collect();
        if files.len() != idx.files.len() {
            return false;
        }
        let mut want: Vec<(&str, &str, &str)> = idx
            .files
            .iter()
            .map(|f| (idx.roots.get(f.root).map_or("", |r| r.path.as_str()), f.rel.as_str(), f.sha256.as_str()))
            .collect();
        want.sort();
        let mut have = vec![];
        for (root, rel, path) in &files {
            let Some(sha) = sha_file(path) else { return false };
            have.push((*root, *rel, sha));
        }
        have.sort();
        have.iter().map(|(a, b, c)| (*a, *b, c.as_str())).eq(want.iter().copied())
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// fsync a folder, so a rename in it is on disk (best effort).
pub fn sync_dir(dir: Option<&Path>) {
    if let Some(d) = dir
        && let Ok(f) = std::fs::File::open(d)
    {
        let _ = f.sync_all();
    }
}

/// An opened backup.
pub struct Reader {
    zip: zip::ZipArchive<std::fs::File>,
}

impl Reader {
    pub fn open(path: &Path) -> std::io::Result<Reader> {
        let f = std::fs::File::open(path)?;
        let zip = zip::ZipArchive::new(f).map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(Reader { zip })
    }

    pub fn index(&mut self) -> std::io::Result<Index> {
        let e = self.zip.by_name(INDEX_NAME).map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut bytes = vec![];
        e.take(MAX_INDEX_BYTES).read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes).map_err(|e| std::io::Error::other(e.to_string()))
    }

    /// The first `len` bytes of a file of the backup, not checked against its checksum.
    pub fn head(&mut self, rec: &FileRec, len: usize) -> std::io::Result<Vec<u8>> {
        let mut e = self.zip.by_name(&entry_name(rec)).map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut head = vec![0; len];
        e.read_exact(&mut head)?;
        Ok(head)
    }

    /// Stream one file of the backup into `out`, checking its size and SHA-256 against `rec`.
    pub fn extract(&mut self, rec: &FileRec, out: &mut dyn Write) -> std::io::Result<()> {
        let mut e = self.zip.by_name(&entry_name(rec)).map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut n_total = 0u64;
        loop {
            let n = match e.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            n_total += n as u64;
            if n_total > rec.size {
                return Err(std::io::Error::other(format!("{} is longer than recorded", rec.rel)));
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        if n_total != rec.size || hex(&hash.finalize()) != rec.sha256 {
            return Err(std::io::Error::other(format!("{} doesn't match its checksum", rec.rel)));
        }
        Ok(())
    }
}

/// Read a backup's index.
pub fn read_index(path: &Path) -> std::io::Result<Index> {
    Reader::open(path)?.index()
}

/// The most a zip of another PC may hold, unpacked.
pub const RECEIVED_BYTES: u64 = 16 << 30;
/// … and the most save folders.
const RECEIVED_ROOTS: usize = 1000;

/// How many files a zip says it holds, from its end alone: a list of millions isn't read at all. None: it isn't a zip
/// as [`write`] makes them, with its list right before its end (else another list further up may be the one read).
fn zip_entries(path: &Path) -> std::io::Result<Option<u64>> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    // The end (22 bytes, no comment), before it in a large zip the way to a longer one (20 bytes).
    let mut end = vec![0u8; len.min(42) as usize];
    f.seek(SeekFrom::Start(len - end.len() as u64))?;
    f.read_exact(&mut end)?;
    let Some(at) = end.len().checked_sub(22).filter(|at| end[*at..].starts_with(b"PK\x05\x06")) else {
        return Ok(None);
    };
    let number = |b: &[u8]| b.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
    // How many, how long the list is, where it begins.
    let short = [(10, 12), (12, 16), (16, 20)].map(|(from, to)| number(&end[at + from..at + to]));
    if at < 20 || !end.starts_with(b"PK\x06\x07") {
        return Ok((short[1] + short[2] == len - 22).then_some(short[0]));
    }
    let long_at = number(&end[8..16]);
    let mut rec = [0u8; 56];
    f.seek(SeekFrom::Start(long_at))?;
    f.read_exact(&mut rec)?;
    let long = [32, 40, 48].map(|n| number(&rec[n..n + 8]));
    // (What fits stands in the short one too, else its largest number.)
    let agree = short.iter().zip(long).zip([0xffff, 0xffff_ffff, 0xffff_ffff]).all(|((s, l), m)| *s == l || *s == m);
    let whole = rec.starts_with(b"PK\x06\x06") && long[1].checked_add(long[2]) == Some(long_at);
    Ok((whole && agree).then_some(long[0]))
}

/// [`verify`] for a zip another PC made: nothing in it may keep this one busy for long.
pub fn verify_received(path: &Path) -> std::io::Result<Index> {
    let refuse = |why: &str| Err(std::io::Error::other(why.to_string()));
    // (The index and a note for people are in it too.)
    let most = super::walk::MAX_FILES;
    if !zip_entries(path)?.is_some_and(|n| n <= most as u64 + 8) {
        return refuse("it holds too many files, or isn't a backup");
    }
    let mut r = Reader::open(path)?;
    let index = r.index()?;
    if index.files.len() > most || index.roots.len() > RECEIVED_ROOTS {
        return refuse("it holds too many files");
    }
    let mut names = std::collections::HashSet::new();
    if !index.files.iter().all(|f| names.insert((f.root, &f.rel))) {
        return refuse("it names a file twice");
    }
    if index.files.iter().try_fold(0u64, |n, f| n.checked_add(f.size)).is_none_or(|n| n > RECEIVED_BYTES) {
        return refuse("it is too large");
    }
    check_files(&mut r, index)
}

/// Read every file of a backup and check it against the index (nothing is written).
pub fn verify(path: &Path) -> std::io::Result<Index> {
    let mut r = Reader::open(path)?;
    let index = r.index()?;
    check_files(&mut r, index)
}

fn check_files(r: &mut Reader, index: Index) -> std::io::Result<Index> {
    for f in &index.files {
        if plain_rel(&f.rel).is_none() || f.root >= index.roots.len() {
            return Err(std::io::Error::other(format!("{} isn't a plain path", f.rel)));
        }
        r.extract(f, &mut std::io::sink())?;
    }
    Ok(index)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    pub fn game() -> GameRef {
        GameRef { source: "steam".into(), source_id: "1145360".into(), name: "Made-up Game".into() }
    }

    pub fn plan_of(root: &Path, files: &[&str]) -> Plan {
        Plan {
            game: game(),
            kind: Kind::Manual,
            created: 1_766_000_000,
            roots: vec![RootIn {
                path: root.to_path_buf(),
                portable: "<home>/saves".into(),
                files: files.iter().map(PathBuf::from).collect(),
            }],
            skipped: vec![],
        }
    }

    #[test]
    fn writes_reads_and_verifies() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.sav"), b"slot one").unwrap();
        fs::write(root.join("sub/b.sav"), vec![7u8; 300_000]).unwrap();
        let before = fs::read(root.join("a.sav")).unwrap();
        let dest = t.path().join("out/2026.zip");
        let idx = write(&dest, &plan_of(&root, &["a.sav", "sub/b.sav"])).unwrap();
        assert!(dest.is_file());
        assert!(!part_path(&dest).exists());
        assert_eq!(idx.files.len(), 2);
        assert_eq!(idx.bytes(), 8 + 300_000);
        assert_eq!(verify(&dest).unwrap(), idx);
        let mut r = Reader::open(&dest).unwrap();
        let mut out = vec![];
        r.extract(&idx.files[0], &mut out).unwrap();
        assert_eq!(out, b"slot one");
        // The game's files are as they were.
        assert_eq!(fs::read(root.join("a.sav")).unwrap(), before);
        assert!(idx.same_saves(&verify(&dest).unwrap()));
    }

    /// What another PC's zip says of itself is looked at before its list is read.
    #[test]
    fn a_zip_with_two_lists_or_too_many_files_isnt_opened() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.sav"), b"slot one").unwrap();
        let dest = t.path().join("a.zip");
        let idx = write(&dest, &plan_of(&root, &["a.sav"])).unwrap();
        assert_eq!(verify_received(&dest).unwrap(), idx);
        let good = fs::read(&dest).unwrap();
        // Another end behind it, with a small count and a list that isn't there.
        let mut two = good.clone();
        two.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0\x2e\0\0\0\0\0\0\0\0\0");
        // A count that is too large.
        let mut many = good.clone();
        let n = many.len();
        many[n - 12..n - 10].copy_from_slice(&60_000u16.to_le_bytes());
        for bad in [two, many, good[..n - 5].to_vec(), b"PK".to_vec(), vec![]] {
            fs::write(&dest, bad).unwrap();
            assert!(verify_received(&dest).is_err());
        }
    }

    /// The longer kind of end, as a zip with very many files has.
    #[test]
    fn a_large_zip_says_how_many_files_it_holds() {
        use std::io::Write;
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("many.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        for n in 0..66_000 {
            z.start_file(n.to_string(), zip::write::SimpleFileOptions::default()).unwrap();
        }
        z.finish().unwrap().flush().unwrap();
        assert_eq!(zip_entries(&p).unwrap(), Some(66_000));
        assert!(verify_received(&p).unwrap_err().to_string().contains("too many files"));
    }

    /// A person opening the zip finds a note on what it holds, and the saves in files/; the note
    /// changes nothing for a restore (only the entries the index names are read).
    #[test]
    fn a_backup_carries_a_note_for_a_person_who_opens_it() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.sav"), b"slot one").unwrap();
        let dest = t.path().join("out/2026.zip");
        let idx = write(&dest, &plan_of(&root, &["a.sav"])).unwrap();
        let mut z = zip::ZipArchive::new(fs::File::open(&dest).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        assert_eq!(names, [README_NAME, "files/0/a.sav", INDEX_NAME]);
        let mut note = String::new();
        z.by_name(README_NAME).unwrap().read_to_string(&mut note).unwrap();
        assert!(note.starts_with("Lodestar save backup: Made-up Game\n"), "{note}");
        assert!(note.contains("files/") && note.contains("lodestar-backup.json") && note.contains("Restore"));
        assert_eq!(verify(&dest).unwrap(), idx);
    }

    /// No save file could go in: no backup is kept, and it says there was nothing to back up.
    #[test]
    fn a_backup_with_no_saves_in_it_is_never_kept() {
        use std::os::unix::ffi::OsStrExt;
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        let odd = std::ffi::OsStr::from_bytes(b"bad\xffname.sav");
        fs::write(root.join(odd), b"x").unwrap();
        let mut plan = plan_of(&root, &[]);
        plan.roots[0].files = vec![PathBuf::from(odd)];
        let dest = t.path().join("out/2026.zip");
        let e = write(&dest, &plan).unwrap_err();
        assert!(matches!(e, Error::Empty));
        assert!(e.to_string().starts_with("nothing to back up"));
        assert!(!dest.exists() && !part_path(&dest).exists());
        // A plan with no files at all: the same.
        assert!(matches!(write(&dest, &plan_of(&root, &[])), Err(Error::Empty)));
    }

    #[test]
    fn a_failing_write_leaves_nothing_behind() {
        struct Full {
            f: fs::File,
            left: usize,
        }
        impl Write for Full {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.left < b.len() {
                    return Err(std::io::Error::from_raw_os_error(libc::ENOSPC));
                }
                self.left -= b.len();
                self.f.write(b)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                self.f.flush()
            }
        }
        impl Seek for Full {
            fn seek(&mut self, p: std::io::SeekFrom) -> std::io::Result<u64> {
                self.f.seek(p)
            }
        }
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        // Bytes that don't compress.
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let noise: Vec<u8> = (0..2_000_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        fs::write(root.join("big.sav"), noise).unwrap();
        let dest = t.path().join("out/x.zip");
        let e = write_with(&dest, &plan_of(&root, &["big.sav"]), |f| Full { f, left: 10_000 }).unwrap_err();
        assert!(e.to_string().contains("full"), "{e}");
        assert!(!dest.exists() && !part_path(&dest).exists());
        assert!(root.join("big.sav").is_file());
    }

    #[test]
    fn links_are_refused_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(t.path().join("elsewhere"), b"x").unwrap();
        std::os::unix::fs::symlink(t.path().join("elsewhere"), root.join("l.sav")).unwrap();
        let dest = t.path().join("o.zip");
        assert!(matches!(write(&dest, &plan_of(&root, &["l.sav"])), Err(Error::Read(..))));
        assert!(!dest.exists() && !part_path(&dest).exists());
    }

    #[test]
    fn a_damaged_backup_fails_its_check() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.sav"), b"slot one, a longer text that deflates ok").unwrap();
        let dest = t.path().join("o.zip");
        let mut idx = write(&dest, &plan_of(&root, &["a.sav"])).unwrap();
        // A wrong checksum in a copy of the index.
        idx.files[0].sha256 = "00".repeat(32);
        let mut r = Reader::open(&dest).unwrap();
        assert!(r.extract(&idx.files[0], &mut std::io::sink()).is_err());
        // Bytes flipped in the file on disk.
        let mut bytes = fs::read(&dest).unwrap();
        // In the save file's bytes (its local header names it), not the note before it.
        let at = (0..bytes.len() - 36)
            .find(|&i| bytes[i..i + 4] == *b"PK\x03\x04" && bytes[i + 30..].starts_with(b"files/"))
            .unwrap()
            + 60;
        bytes[at] ^= 0xff;
        fs::write(&dest, &bytes).unwrap();
        assert!(verify(&dest).is_err());
    }

    #[test]
    fn only_plain_relative_paths() {
        assert_eq!(plain_rel("a/b.sav"), Some(PathBuf::from("a/b.sav")));
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "a//b", "./a", "a/.", "a\0b"] {
            assert_eq!(plain_rel(bad), None, "{bad:?}");
        }
    }

    /// The drive with the backup folder goes just before a backup is written: the folder isn't made anew.
    #[test]
    fn a_backup_folder_that_went_is_not_made() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.sav"), b"one").unwrap();
        let folder = t.path().join("backups");
        let dest = folder.join("Made-up Quest (steam-1)/a.zip");
        let about = About { there: true, ..Default::default() };
        let write = || write_about(&dest, &plan_of(&root, &["a.sav"]), &about);
        assert!(matches!(write(), Err(Error::Write(_))));
        assert!(!folder.exists());
        fs::create_dir(&folder).unwrap();
        write().unwrap();
        fs::remove_file(&dest).unwrap();
        write().unwrap();
    }

    /// The save-location list's name is kept in the index when known; an index without it (made
    /// by 0.18.21) still reads, and one with it has nothing else changed (0.18.21 passes it by).
    #[test]
    fn the_lists_name_is_kept_and_older_indexes_read() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("saves");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.sav"), b"slot one").unwrap();
        let dest = t.path().join("out/2026.zip");
        let about = About { list: "Made-up Quest".into(), ..Default::default() };
        let idx = write_about(&dest, &plan_of(&root, &["a.sav"]), &about).unwrap();
        assert_eq!(read_index(&dest).unwrap().list, "Made-up Quest");
        let mut json = serde_json::to_value(&idx).unwrap();
        json.as_object_mut().unwrap().remove("list");
        let old: Index = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(old, Index { list: String::new(), ..idx.clone() });
        // Without a name, none is written.
        assert!(!serde_json::to_string(&old).unwrap().contains("\"list\""));
        // The fields 0.18.21 reads are the same.
        let new = serde_json::to_value(&idx).unwrap();
        for (k, v) in json.as_object().unwrap() {
            assert_eq!(new.get(k), Some(v), "{k}");
        }
    }

    #[test]
    fn unknown_kinds_still_read() {
        let k: Kind = serde_json::from_str("\"changed-files\"").unwrap();
        assert_eq!(k, Kind::Other);
        assert_eq!(serde_json::to_string(&Kind::BeforeRestore).unwrap(), "\"before-restore\"");
    }
}
