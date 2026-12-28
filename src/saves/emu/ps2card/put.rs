//! One game's folders of a memory card's backup put on the card there is now, in memory: the bytes of a new
//! card. Every other game's bytes stay where they are. The writing is [`put`]'s alone; whether it is right is
//! for [`super::proof`] to say, which shares nothing with this file.

use super::{CLUSTER, EXISTS, FOLDER, MAGIC, NUMBERS, PAGE, PAGES, RAW_PAGE, stride, u16_at, u32_at};
use std::collections::HashSet;

/// In the FAT: the cluster is in use, and the last one of its file.
const IN_USE: u32 = 0x8000_0000;
const LAST: u32 = u32::MAX;
/// Pages in a block, which is what a card writes at once.
const BLOCK: usize = 16;

/// Why a game can't be put on the card by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// So many bytes too few are free on the card.
    Room(u64),
    /// What is on the card here doesn't add up.
    Card,
    /// … in the backup.
    Backup,
    /// Something was being written on the card here when it stopped (`true`), or on the backup's.
    CutOff(bool),
    /// The game keeps folders in its folder.
    Folders,
}

impl No {
    /// What to say, before "Nothing was changed".
    pub fn line(&self) -> String {
        match self {
            No::Room(short) => format!(
                "The card has too little free room for this game's saves: {} more is needed. Delete a save you don't \
                 need first, in the console's own menu (Start BIOS in PCSX2).",
                crate::saves::size_label(*short)
            ),
            No::Card => "The card here is damaged, so one game alone can't be put on it safely. The whole card can \
                         still be restored."
                .into(),
            No::Backup => "The card in this backup is damaged, so one game alone can't be taken from it safely. The \
                           whole card can still be restored."
                .into(),
            No::CutOff(true) => "The last time something was saved on the card here, it was cut off. Start a game \
                                 with this card in PCSX2 once, which repairs it, close PCSX2 and try again."
                .into(),
            No::CutOff(false) => "Something was being saved on the card when this backup was made, so one game alone \
                                  can't be taken from it safely. Choose another backup, or restore the whole card."
                .into(),
            No::Folders => "This game's saves are kept in a way Lodestar can't put back alone. The whole card can \
                            still be restored."
                .into(),
        }
    }
}

/// The parity of the bits in `b`.
const fn odd(b: u8) -> u8 {
    (b.count_ones() & 1) as u8
}

/// For each byte: in bit 7 its parity, in the others that of parts of it.
const COLUMNS: [u8; 256] = {
    let parts = [0x55, 0x33, 0x0f, 0, 0xaa, 0xcc, 0xf0, 0xff];
    let mut out = [0; 256];
    let mut b = 0;
    while b < 256 {
        let mut i = 0;
        while i < parts.len() {
            out[b] |= odd(b as u8 & parts[i]) << i;
            i += 1;
        }
        b += 1;
    }
    out
};

/// The 16 bytes a card keeps after a page: three for each 128 of it, so that one wrong bit can be put right.
pub fn check_data(page: &[u8]) -> [u8; RAW_PAGE - PAGE] {
    let mut out = [0; RAW_PAGE - PAGE];
    for (part, to) in page.chunks(128).zip(out.chunks_mut(3)) {
        let (mut column, mut low, mut high) = (0u8, 0u8, 0u8);
        for (i, b) in part.iter().enumerate() {
            let c = COLUMNS[usize::from(*b)];
            column ^= c;
            if c & 0x80 != 0 {
                low ^= !(i as u8);
                high ^= i as u8;
            }
        }
        to.copy_from_slice(&[!column & 0x77, !low & 0x7f, !high & 0x7f]);
    }
    out
}

/// A folder's or a file's entry, as it is on the card.
type Entry = Vec<u8>;

fn mode(e: &[u8]) -> u16 {
    u16_at(e, 0)
}

fn length(e: &[u8]) -> usize {
    u32_at(e, 4)
}

fn first(e: &[u8]) -> usize {
    u32_at(e, 16)
}

fn is_folder(e: &[u8]) -> bool {
    mode(e) & FOLDER != 0
}

fn is_there(e: &[u8]) -> bool {
    mode(e) & EXISTS != 0
}

/// As [`super::Save::folder`] has it.
fn name(e: &[u8]) -> String {
    let name = e[64..96].split(|b| *b == 0).next().unwrap_or_default();
    name.iter().map(|b| if b.is_ascii_graphic() { *b as char } else { '?' }).collect()
}

fn set(e: &mut [u8], at: usize, n: usize) {
    e[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

/// A game's folder with all its files.
struct Folder {
    /// Its entry in the root.
    entry: Entry,
    /// "." and "..".
    dots: [Entry; 2],
    files: Vec<(Entry, Vec<Vec<u8>>)>,
}

impl Folder {
    fn list_clusters(&self) -> usize {
        (self.files.len() + 2).div_ceil(2)
    }

    fn clusters(&self) -> usize {
        self.list_clusters() + self.files.iter().map(|(_, c)| c.len()).sum::<usize>()
    }
}

/// A card in memory. None from any of its functions: it doesn't add up.
struct Image {
    b: Vec<u8>,
    stride: usize,
    /// The first cluster of the files, and how many there are.
    data: usize,
    used: usize,
    root: usize,
    /// The clusters of the FAT, in order.
    fat: Vec<usize>,
    /// Clusters are only taken before this one …
    end: usize,
    /// … and not in these blocks.
    bad: Vec<usize>,
    cut_off: bool,
}

impl Image {
    fn open(b: Vec<u8>) -> Option<Image> {
        let stride = stride(b.len() as u64)?;
        let clusters = b.len() / (stride * PAGES);
        let mut c = Image { b, stride, data: 0, used: 0, root: 0, fat: vec![], end: 0, bad: vec![], cut_off: false };
        // (Only its first page. In the second the console keeps something of its own from formatting the card, and
        // leaves the check data as it was.)
        let head = c.page(0)?.to_vec();
        let sizes = (u16_at(&head, 40), u16_at(&head, 42), u16_at(&head, 44), u32_at(&head, 48));
        if !head.starts_with(MAGIC) || sizes != (PAGE as u16, PAGES as u16, BLOCK as u16, clusters) {
            return None;
        }
        (c.data, c.used, c.root) = (u32_at(&head, 52), u32_at(&head, 56), u32_at(&head, 60));
        if c.data == 0 || c.data >= clusters || c.used == 0 || c.used > clusters - c.data || c.root >= c.used {
            return None;
        }
        // The spare block that says what was being written. (It is behind the files.)
        let spare = u32_at(&head, 68).checked_mul(BLOCK / PAGES)?;
        if spare < c.data + c.used || spare >= clusters {
            return None;
        }
        let spare = c.cluster(spare)?;
        c.cut_off = [0, PAGE].iter().any(|at| u32_at(&spare, *at) != LAST as usize);
        let lists = c.used.div_ceil(NUMBERS);
        for i in 0..lists.div_ceil(NUMBERS) {
            let listed = c.cluster(Some(u32_at(&head, 80 + i * 4)).filter(|n| (1..c.data).contains(n))?)?;
            c.fat.extend((0..NUMBERS.min(lists - i * NUMBERS)).map(|n| u32_at(&listed, n * 4)));
        }
        // (Each once: what is written in one isn't to change another's.)
        let once: HashSet<usize> = c.fat.iter().copied().filter(|n| (1..c.data).contains(n)).collect();
        if once.len() != lists {
            return None;
        }
        for n in c.fat.clone() {
            c.cluster(n)?;
        }
        // (The console leaves some alone: those over a full thousand.)
        c.end = c.used.min(clusters / 1000 * 1000 + 1);
        c.bad = (0..32).map(|i| u32_at(&head, 208 + i * 4)).filter(|n| *n < clusters).collect();
        Some(c)
    }

    /// Where the page `n` of the card is.
    fn page_at(&self, n: usize) -> usize {
        n * self.stride
    }

    /// The page `n` of the card, when its check data is right.
    fn page(&self, n: usize) -> Option<&[u8]> {
        let raw = self.b.get(self.page_at(n)..self.page_at(n + 1))?;
        let (page, check) = raw.split_at(PAGE);
        // (The last byte: the page was never written, and the console takes it as it is.)
        let right = check.last().is_none_or(|b| *b == 0xff) || check[..12] == check_data(page)[..12];
        right.then_some(page)
    }

    /// The cluster `n` of the card, when the check data of both its pages is right.
    fn cluster(&self, n: usize) -> Option<Vec<u8>> {
        Some([self.page(n * PAGES)?, self.page(n * PAGES + 1)?].concat())
    }

    fn write(&mut self, n: usize, bytes: &[u8]) {
        for (i, page) in bytes.chunks(PAGE).enumerate() {
            let at = self.page_at(n * PAGES + i);
            self.b[at..at + PAGE].copy_from_slice(page);
            if self.stride == RAW_PAGE {
                self.b[at + PAGE..at + RAW_PAGE].copy_from_slice(&check_data(page));
            }
        }
    }

    /// A cluster of a file.
    fn of_file(&self, n: usize) -> Option<Vec<u8>> {
        self.cluster(self.data + n)
    }

    /// The FAT's number of the cluster `n` of the files.
    fn next(&self, n: usize) -> Option<u32> {
        if n >= self.used {
            return None;
        }
        // (The check data of all of it was looked at.)
        let at = self.page_at(self.fat[n / NUMBERS] * PAGES + n % NUMBERS / (PAGE / 4)) + n % (PAGE / 4) * 4;
        Some(u32_at(&self.b, at) as u32)
    }

    fn set_next(&mut self, n: usize, next: u32) {
        let at = self.page_at(self.fat[n / NUMBERS] * PAGES + n % NUMBERS / (PAGE / 4));
        set(&mut self.b[at..], n % (PAGE / 4) * 4, next as usize);
        if self.stride == RAW_PAGE {
            let check = check_data(&self.b[at..at + PAGE]);
            self.b[at + PAGE..at + RAW_PAGE].copy_from_slice(&check);
        }
    }

    /// The clusters from `at` on, each in use.
    fn chain(&self, at: usize) -> Option<Vec<usize>> {
        let (mut out, mut at) = (vec![], at);
        loop {
            let next = self.next(at)?;
            // (More than there are: it leads back into itself.)
            if next & IN_USE == 0 || out.len() >= self.used {
                return None;
            }
            out.push(at);
            if next == LAST {
                return Some(out);
            }
            at = (next & !IN_USE) as usize;
        }
    }

    /// The first `count` entries of the folder in these clusters.
    fn entries(&self, clusters: &[usize], count: usize) -> Option<Vec<Entry>> {
        let mut out: Vec<Entry> = vec![];
        for n in clusters.iter().take(count.div_ceil(2)) {
            out.extend(self.of_file(*n)?.chunks(PAGE).map(<[u8]>::to_vec));
        }
        if out.len() < count {
            return None;
        }
        out.truncate(count);
        Some(out)
    }

    /// The root's clusters and entries.
    fn root(&self) -> Option<(Vec<usize>, Vec<Entry>)> {
        let clusters = self.chain(self.root)?;
        let count = self.entries(&clusters, 1).filter(|e| name(&e[0]) == "." && is_folder(&e[0]))?;
        let entries = self.entries(&clusters, length(&count[0]))?;
        (entries.len() >= 2).then_some((clusters, entries))
    }

    /// Every file and folder can be followed, and none has a cluster of another's: then the free ones are free.
    fn adds_up(&self) -> Option<()> {
        let (clusters, entries) = self.root()?;
        let mut taken = vec![false; self.used];
        let mut take = |clusters: &[usize]| clusters.iter().all(|n| !std::mem::replace(&mut taken[*n], true));
        if !take(&clusters) {
            return None;
        }
        let mut names = HashSet::new();
        let live = |all: Vec<Entry>| all.into_iter().skip(2).filter(|e| is_there(e));
        let mut left: Vec<Entry> = live(entries).collect();
        if !left.iter().all(|e| names.insert(name(e))) {
            return None;
        }
        while let Some(e) = left.pop() {
            // (An empty file has none.)
            if length(&e) == 0 && !is_folder(&e) {
                continue;
            }
            let mine = self.chain(first(&e)).filter(|c| take(c))?;
            if is_folder(&e) {
                left.extend(live(self.entries(&mine, length(&e))?));
            } else if mine.len() < length(&e).div_ceil(CLUSTER) {
                return None;
            }
        }
        Some(())
    }

    /// The folder with this entry in the root, and its clusters. Err(None): it doesn't add up.
    fn folder(&self, entry: &Entry) -> Result<(Folder, Vec<usize>), Option<No>> {
        let mut clusters = self.chain(first(entry)).ok_or(None)?;
        let mut all = self.entries(&clusters, length(entry)).ok_or(None)?.into_iter();
        let (Some(dot), Some(up)) = (all.next(), all.next()) else { return Err(None) };
        if (name(&dot).as_str(), name(&up).as_str()) != (".", "..") {
            return Err(None);
        }
        let mut files = vec![];
        for e in all.filter(|e| is_there(e)) {
            if is_folder(&e) {
                return Err(Some(No::Folders));
            }
            let mine = if length(&e) == 0 { vec![] } else { self.chain(first(&e)).ok_or(None)? };
            let its = mine.iter().take(length(&e).div_ceil(CLUSTER)).map(|n| self.of_file(*n));
            files.push((e, its.collect::<Option<Vec<_>>>().ok_or(None)?));
            clusters.extend(mine);
        }
        Ok((Folder { entry: entry.clone(), dots: [dot, up], files }, clusters))
    }

    /// The clusters that may be taken, the first first.
    fn free(&self) -> Vec<usize> {
        let bad = |n: &usize| self.bad.contains(&((self.data + n) / (BLOCK / PAGES)));
        (0..self.end).filter(|n| self.next(*n).is_some_and(|next| next & IN_USE == 0) && !bad(n)).collect()
    }

    /// `bytes` in new clusters out of `free`: the first one's number.
    fn add(&mut self, free: &mut std::vec::IntoIter<usize>, bytes: &[&[u8]]) -> Option<usize> {
        let mine: Vec<usize> = free.by_ref().take(bytes.len()).collect();
        if mine.len() < bytes.len() {
            return None;
        }
        for (i, (n, b)) in mine.iter().zip(bytes).enumerate() {
            self.write(self.data + n, b);
            self.set_next(*n, mine.get(i + 1).map_or(LAST, |next| *next as u32 | IN_USE));
        }
        mine.first().copied()
    }
}

/// `list` in clusters of two entries, the last one filled up with zeros.
fn in_clusters(list: &[Entry]) -> Vec<Vec<u8>> {
    let whole = |two: &[Entry]| {
        let mut c = two.concat();
        c.resize(CLUSTER, 0);
        c
    };
    list.chunks(2).map(whole).collect()
}

/// The card `here` with the folders `named` as they are on the card `backup`. The game's folders that the
/// backup doesn't have aren't to be named: they stay.
pub fn put(here: Vec<u8>, backup: Vec<u8>, named: &[String]) -> Result<Vec<u8>, No> {
    let from = Image::open(backup).ok_or(No::Backup)?;
    let mut card = Image::open(here).ok_or(No::Card)?;
    if card.cut_off || from.cut_off {
        return Err(No::CutOff(card.cut_off));
    }
    card.adds_up().ok_or(No::Card)?;
    from.adds_up().ok_or(No::Backup)?;
    let (_, there) = from.root().ok_or(No::Backup)?;
    let (mut root_clusters, mut root) = card.root().ok_or(No::Card)?;
    let find = |all: &[Entry], n: &String| {
        all.iter().skip(2).position(|e| is_there(e) && is_folder(e) && name(e) == *n).map(|i| i + 2)
    };
    // (Something else has the name.)
    if root.iter().skip(2).any(|e| is_there(e) && !is_folder(e) && named.contains(&name(e))) {
        return Err(No::Card);
    }
    // What goes back, and what that frees.
    let mut folders = vec![];
    for n in named {
        let i = find(&there, n).ok_or(No::Backup)?;
        folders.push(from.folder(&there[i]).map_err(|e| e.unwrap_or(No::Backup))?.0);
        if let Some(i) = find(&root, n) {
            for c in card.folder(&root[i]).map_err(|e| e.unwrap_or(No::Card))?.1 {
                let next = card.next(c).ok_or(No::Card)?;
                card.set_next(c, next & !IN_USE);
            }
        }
    }
    // Where each goes in the root: its own place, a deleted one's, or a new one at the end.
    let mut places = vec![];
    for n in named {
        let mut unused = (2..root.len()).filter(|i| !is_there(&root[*i]) && !places.contains(i));
        let i = find(&root, n).or_else(|| unused.next()).unwrap_or(root.len());
        if i == root.len() {
            root.push(vec![0; PAGE]);
        }
        places.push(i);
    }
    let longer = root.len().div_ceil(2).saturating_sub(root_clusters.len());
    let free = card.free();
    let needed = longer + folders.iter().map(Folder::clusters).sum::<usize>();
    if needed > free.len() {
        return Err(No::Room(((needed - free.len()) * CLUSTER) as u64));
    }
    let mut free = free.into_iter();
    for (folder, place) in folders.into_iter().zip(places) {
        let [mut dot, up] = folder.dots;
        set(&mut dot, 16, card.root);
        set(&mut dot, 20, place);
        let mut list = vec![dot, up];
        for (mut e, bytes) in folder.files {
            let bytes: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
            let at = if bytes.is_empty() { LAST as usize } else { card.add(&mut free, &bytes).ok_or(No::Card)? };
            set(&mut e, 16, at);
            list.push(e);
        }
        let mut entry = folder.entry;
        set(&mut entry, 4, list.len());
        let list = in_clusters(&list);
        let list: Vec<&[u8]> = list.iter().map(Vec::as_slice).collect();
        set(&mut entry, 16, card.add(&mut free, &list).ok_or(No::Card)?);
        root[place] = entry;
    }
    // The root, and how long it is.
    for _ in 0..longer {
        let new = card.add(&mut free, &[&[0; CLUSTER]]).ok_or(No::Card)?;
        let last = root_clusters.last().ok_or(No::Card)?;
        card.set_next(*last, new as u32 | IN_USE);
        root_clusters.push(new);
    }
    let count = root.len();
    set(&mut root[0], 4, count);
    let last_was = root_clusters.get((count - 1) / 2).and_then(|n| card.of_file(*n)).ok_or(No::Card)?;
    if count % 2 == 1 {
        // (What is behind the last entry stays as it is.)
        root.push(last_was[PAGE..].to_vec());
    }
    for (n, two) in root_clusters.iter().zip(root.chunks(2)) {
        let two = two.concat();
        if card.of_file(*n).as_ref() != Some(&two) {
            card.write(card.data + n, &two);
        }
    }
    Ok(card.b)
}

#[cfg(test)]
mod tests;
