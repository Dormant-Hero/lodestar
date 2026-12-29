//! Which games have saves on a PlayStation 2 memory card: the names, sizes and dates in the card's own
//! list of files. What is in the saves isn't read. A card may be damaged or made up, so every number in it is
//! checked, and nothing is followed further than the card is long.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub(super) const MAGIC: &[u8] = b"Sony PS2 Memory Card Format ";
const PAGE: usize = 512;
/// … and with the check data emulators keep after each page.
const RAW_PAGE: usize = 528;
const PAGES: usize = 2;
const CLUSTER: usize = PAGE * PAGES;
/// Numbers in a cluster.
const NUMBERS: usize = CLUSTER / 4;
const MB: u64 = 1024 * 1024;
/// The sizes of cards, in MB.
const SIZES: &[u64] = &[8, 16, 32, 64];
/// The largest there is.
pub const LARGEST: u64 = 64 * MB / PAGE as u64 * RAW_PAGE as u64;
/// More entries than any card has: a list that leads back into itself ends here.
const MAX_ENTRIES: usize = 20_000;

const EXISTS: u16 = 0x8000;
const FOLDER: u16 = 0x0020;

/// A game's save: a folder on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    /// Its folder ("BASLUS-12345SAVE").
    pub folder: String,
    /// Each file's name, size, and what tells one version of it from another: its date.
    pub(super) files: Vec<(String, u32, [u8; 8])>,
}

impl Save {
    /// The size of its files together.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| u64::from(f.1)).sum()
    }
}

/// The number of the game a folder on a card is of ("SLUS-12345"). None: it is named another way.
pub fn serial(folder: &str) -> Option<&str> {
    let s = folder.get(2..12)?;
    let b = s.as_bytes();
    let is = b[..4].iter().all(u8::is_ascii_uppercase) && b[4] == b'-' && b[5..].iter().all(u8::is_ascii_digit);
    is.then_some(s)
}

/// The console's own settings, no game's.
pub fn is_system(folder: &str) -> bool {
    folder.ends_with("-SYSTEM") || folder.ends_with("NETCNF")
}

/// What a file that may be a card is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// A card, with its saves by folder. None: its list can't be read.
    Saves(Option<Vec<Save>>),
    /// A card nothing was saved on yet: it isn't formatted.
    Blank,
    /// Not a card.
    Not,
}

pub const FORMAT: super::card::Format = super::card::Format {
    largest: LARGEST,
    is_size,
    read_file,
    read: |b| read(&mut std::io::Cursor::new(b), b.len() as u64),
    serial,
    is_system,
};

/// The bytes of a page in a card of `len` bytes, with the check data after it.
fn stride(len: u64) -> Option<usize> {
    let of = |page: usize| SIZES.iter().any(|mb| mb * MB / PAGE as u64 * page as u64 == len);
    [RAW_PAGE, PAGE].into_iter().find(|p| of(*p))
}

/// A card's file is one of a few sizes.
pub fn is_size(len: u64) -> bool {
    stride(len).is_some()
}

pub fn read_file(p: &Path) -> std::io::Result<Card> {
    let mut f = crate::saves::archive::open_nofollow(p)?;
    let len = f.metadata()?.len();
    read(&mut f, len)
}

/// The card `r`, `len` bytes long. Err: it couldn't be read from the disk.
pub fn read(r: &mut (impl Read + Seek), len: u64) -> std::io::Result<Card> {
    let Some(stride) = stride(len) else { return Ok(Card::Not) };
    let mut c = Reading { r, stride, clusters: (len / (stride * PAGES) as u64) as usize, data: 0, fat: vec![] };
    let head = c.cluster(0)?;
    if head[..MAGIC.len()].iter().all(|b| *b == 0xff) {
        return Ok(Card::Blank);
    }
    if !head.starts_with(MAGIC) {
        return Ok(Card::Not);
    }
    match c.saves(&head) {
        Ok(saves) => Ok(Card::Saves(Some(saves))),
        Err(Bad::Card) => Ok(Card::Saves(None)),
        Err(Bad::Disk(e)) => Err(e),
    }
}

enum Bad {
    Card,
    Disk(std::io::Error),
}

impl From<std::io::Error> for Bad {
    fn from(e: std::io::Error) -> Bad {
        Bad::Disk(e)
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

/// An entry of a folder on the card.
struct Entry {
    mode: u16,
    length: u32,
    cluster: usize,
    modified: [u8; 8],
    name: String,
}

struct Reading<'a, R> {
    r: &'a mut R,
    stride: usize,
    clusters: usize,
    /// The first cluster of the files; the numbers of clusters count from it.
    data: usize,
    /// For each cluster of a file, the next one.
    fat: Vec<u32>,
}

impl<R: Read + Seek> Reading<'_, R> {
    fn cluster(&mut self, n: usize) -> std::io::Result<Vec<u8>> {
        let mut out = vec![0; CLUSTER];
        for (i, page) in out.chunks_mut(PAGE).enumerate() {
            self.r.seek(SeekFrom::Start(((n * PAGES + i) * self.stride) as u64))?;
            self.r.read_exact(page)?;
        }
        Ok(out)
    }

    /// The numbers in the cluster `n`.
    fn numbers(&mut self, n: usize) -> Result<Vec<u32>, Bad> {
        if n == 0 || n >= self.clusters {
            return Err(Bad::Card);
        }
        let c = self.cluster(n)?;
        Ok((0..NUMBERS).map(|i| u32_at(&c, i * 4) as u32).collect())
    }

    fn saves(&mut self, head: &[u8]) -> Result<Vec<Save>, Bad> {
        let sizes = (u16_at(head, 40), u16_at(head, 42), u32_at(head, 48));
        if sizes != (PAGE as u16, PAGES as u16, self.clusters) {
            return Err(Bad::Card);
        }
        self.data = u32_at(head, 52);
        let (used, root) = (u32_at(head, 56), u32_at(head, 60));
        if self.data == 0 || self.data >= self.clusters || used == 0 || used > self.clusters - self.data {
            return Err(Bad::Card);
        }
        // Its clusters are listed in clusters that are listed in the first one.
        let lists = used.div_ceil(NUMBERS);
        for i in 0..lists.div_ceil(NUMBERS) {
            let listed = self.numbers(u32_at(head, 80 + i * 4))?;
            for n in listed.into_iter().take(lists - i * NUMBERS) {
                let next = self.numbers(n as usize)?;
                self.fat.extend(next);
            }
        }
        self.fat.truncate(used);
        let mut left = MAX_ENTRIES;
        let first = self.folder(root, 1, &mut left)?;
        let count = first.first().filter(|e| e.name == ".").map(|e| e.length as usize).ok_or(Bad::Card)?;
        let mut out = vec![];
        for e in self.folder(root, count, &mut left)? {
            if e.mode & EXISTS == 0 || e.mode & FOLDER == 0 || e.name == "." || e.name == ".." {
                continue;
            }
            let files = self.folder(e.cluster, e.length as usize, &mut left)?;
            let there = files.into_iter().filter(|f| f.mode & (EXISTS | FOLDER) == EXISTS);
            let mut files: Vec<_> = there.map(|f| (f.name, f.length, f.modified)).collect();
            files.sort();
            out.push(Save { folder: e.name, files });
        }
        out.sort_by(|a, b| a.folder.cmp(&b.folder));
        Ok(out)
    }

    /// The first `count` entries of the folder that starts at `cluster`.
    fn folder(&mut self, cluster: usize, count: usize, left: &mut usize) -> Result<Vec<Entry>, Bad> {
        *left = left.checked_sub(count).ok_or(Bad::Card)?;
        let (mut out, mut at) = (Vec::with_capacity(count), cluster);
        while out.len() < count {
            let next = *self.fat.get(at).ok_or(Bad::Card)?;
            let c = self.cluster(self.data + at)?;
            for e in c.chunks(PAGE).take(count - out.len()) {
                let name = e[64..96].split(|b| *b == 0).next().unwrap_or_default();
                out.push(Entry {
                    mode: u16_at(e, 0),
                    length: u32_at(e, 4) as u32,
                    cluster: u32_at(e, 16),
                    modified: e[24..32].try_into().unwrap_or_default(),
                    name: name.iter().map(|b| if b.is_ascii_graphic() { *b as char } else { '?' }).collect(),
                });
            }
            // (The top bit: in use. All of them: the last one.)
            at = match next {
                u32::MAX => usize::MAX,
                n if n >> 31 == 1 => (n & 0x7fff_ffff) as usize,
                _ => return Err(Bad::Card),
            };
        }
        Ok(out)
    }
}

/// Folders of saves on a card, as one was then and is now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compared {
    /// On both, and different.
    pub changed: Vec<Save>,
    /// Only on it now.
    pub new: Vec<Save>,
}

pub fn compare(then: &[Save], now: &[Save]) -> Compared {
    let mut out = Compared::default();
    for s in now {
        match then.iter().find(|t| t.folder == s.folder) {
            Some(t) if t == s => {}
            Some(_) => out.changed.push(s.clone()),
            None => out.new.push(s.clone()),
        }
    }
    out
}

/// How one game goes back on a card.
pub const ALONE: super::card::alone::Alone = super::card::alone::Alone {
    put: put::put,
    check: proof::check,
    is_there: proof::is_there,
    delete_in: "the console's own menu (Start BIOS in PCSX2)",
    folders: true,
};

pub mod proof;
pub mod put;

#[cfg(test)]
pub(crate) mod tests;
