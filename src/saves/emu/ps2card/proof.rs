//! Whether a card made by [`super::put`] is right, told from its bytes alone: only the chosen folders are as in
//! the backup, and all else is what was on the card before, byte for byte. This reads cards in its own way and
//! works the check data out in its own way, and uses nothing of the writer's or of the other reader's, so that a
//! mistake there isn't made here too. Anything it can't follow is a no.

use std::collections::{BTreeMap, HashMap, HashSet};

/// Why not, for the log: no names, no contents.
pub type Wrong = &'static str;

/// The numbers at the start of a card.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    /// Bytes from one page to the next.
    step: usize,
    clusters: usize,
    /// The first cluster of the files, how many there are, and the root's among them.
    data: usize,
    used: usize,
    root: usize,
}

struct Reader<'a> {
    bytes: &'a [u8],
    shape: Shape,
    /// The clusters the FAT is in, in order.
    table: Vec<usize>,
    /// The clusters its lists are in.
    lists: Vec<usize>,
}

fn word(b: &[u8], at: usize) -> Result<u32, Wrong> {
    let four = b.get(at..at + 4).ok_or("a number past the end")?;
    Ok(four.iter().rev().fold(0, |n, b| n << 8 | u32::from(*b)))
}

fn half(b: &[u8], at: usize) -> u16 {
    u16::from(b[at]) | u16::from(b[at + 1]) << 8
}

/// The check data after `page` is what it is defined to be: for every bit that is set, by its place in its 128
/// bytes, whether an odd number of them has each digit of the place set, and clear; all of it inverted.
fn checked(page: &[u8], after: &[u8]) -> bool {
    let of_part = |part: &[u8]| {
        let mut odd = [[false; 2]; 10];
        for place in (0..part.len() * 8).filter(|p| part[p / 8] >> (p % 8) & 1 == 1) {
            for (digit, odd) in odd.iter_mut().enumerate() {
                let set = place >> digit & 1;
                odd[set] = !odd[set];
            }
        }
        // (The first three digits are the bit's place in its byte.)
        let bits = |set: usize, digits: std::ops::Range<usize>| {
            digits.clone().filter(|d| !odd[*d][set]).map(|d| 1u8 << (d - digits.start)).sum::<u8>()
        };
        [bits(0, 0..3) | bits(1, 0..3) << 4, bits(0, 3..10), bits(1, 3..10)]
    };
    let want: Vec<u8> = page.chunks(128).flat_map(of_part).chain([0; 4]).collect();
    want == after
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Reader<'a>, Wrong> {
        let clusters = word(bytes, 48)? as usize;
        let step = match bytes.len().checked_div(clusters) {
            Some(1024) => 512,
            Some(1056) => 528,
            _ => return Err("another size than it says"),
        };
        if bytes.len() != clusters * 2 * step || half(bytes, 40) != 512 || half(bytes, 42) != 2 {
            return Err("another size than it says");
        }
        let (data, used, root) = (word(bytes, 52)? as usize, word(bytes, 56)? as usize, word(bytes, 60)? as usize);
        if data + used > clusters || root >= used {
            return Err("the files are past the end");
        }
        let shape = Shape { step, clusters, data, used, root };
        let mut out = Reader { bytes, shape, table: vec![], lists: vec![] };
        while out.table.len() * 256 < used {
            let list = word(bytes, 80 + out.lists.len() * 4)? as usize;
            out.lists.push(list);
            let listed = out.logical(list)?;
            for i in 0..256 {
                if out.table.len() * 256 < used {
                    out.table.push(word(&listed, i * 4)? as usize);
                }
            }
        }
        Ok(out)
    }

    /// The cluster `n` as it is in the file.
    fn whole(&self, n: usize) -> Result<&'a [u8], Wrong> {
        let size = 2 * self.shape.step;
        self.bytes.get(n * size..(n + 1) * size).ok_or("a cluster past the end")
    }

    /// … and its 1024 bytes without the check data.
    fn logical(&self, n: usize) -> Result<Vec<u8>, Wrong> {
        let whole = self.whole(n)?;
        Ok([&whole[..512], &whole[self.shape.step..self.shape.step + 512]].concat())
    }

    /// The FAT's numbers.
    fn fat(&self) -> Result<Vec<u32>, Wrong> {
        let mut out = vec![];
        for t in &self.table {
            let c = self.logical(*t)?;
            for i in 0..256 {
                out.push(word(&c, i * 4)?);
            }
        }
        Ok(out)
    }
}

/// A file or folder on a card.
struct Item {
    /// Its 512 bytes in the folder it is in, and which entry there that is.
    entry: Vec<u8>,
    place: usize,
    /// Its clusters, in order.
    clusters: Vec<usize>,
}

impl Item {
    fn length(&self) -> usize {
        word(&self.entry, 4).map_or(0, |n| n as usize)
    }

    fn is_folder(&self) -> bool {
        half(&self.entry, 0) & 0x20 != 0
    }

    /// Its entry but for the bytes in `but`.
    fn entry_but(&self, but: &[std::ops::Range<usize>]) -> Vec<u8> {
        let mut e = self.entry.clone();
        for r in but {
            e[r.clone()].fill(0);
        }
        e
    }
}

/// Everything on a card.
struct Tree<'a> {
    card: Reader<'a>,
    fat: Vec<u32>,
    root: Item,
    /// The root's entries, also the deleted ones.
    entries: Vec<Vec<u8>>,
    /// By path: the names from the root on.
    items: BTreeMap<Vec<Vec<u8>>, Item>,
    /// Whose each cluster is: the name of the folder or file in the root, or the root's own (None).
    owner: HashMap<usize, Option<Vec<u8>>>,
}

fn name_of(entry: &[u8]) -> Vec<u8> {
    entry[64..96].iter().copied().take_while(|b| *b != 0).collect()
}

/// A name as Lodestar shows it.
fn shown(name: &[u8]) -> String {
    name.iter().map(|b| if (0x21..0x7f).contains(b) { char::from(*b) } else { '?' }).collect()
}

const CLUSTER_AT: std::ops::Range<usize> = 16..20;
const LENGTH_AT: std::ops::Range<usize> = 4..8;

impl<'a> Tree<'a> {
    fn read(bytes: &'a [u8]) -> Result<Tree<'a>, Wrong> {
        let card = Reader::new(bytes)?;
        let fat = card.fat()?;
        let at = card.shape.root;
        let root = Item { entry: vec![0; 512], place: 0, clusters: vec![] };
        let mut t = Tree { card, fat, root, entries: vec![], items: BTreeMap::new(), owner: HashMap::new() };
        t.root.clusters = t.follow(at, None)?;
        t.root.entry = t.listed(&t.root.clusters, 1)?.remove(0);
        t.entries = t.listed(&t.root.clusters, t.root.length())?;
        // Folders still to be looked in: their path, and what they list.
        type Open = (Vec<Vec<u8>>, Vec<Vec<u8>>);
        let mut open: Vec<Open> = vec![(vec![], t.entries.clone())];
        while let Some((path, entries)) = open.pop() {
            for (place, entry) in entries.into_iter().enumerate().skip(2) {
                if half(&entry, 0) & 0x8000 == 0 {
                    continue;
                }
                let path: Vec<Vec<u8>> = path.iter().cloned().chain([name_of(&entry)]).collect();
                let mut item = Item { entry, place, clusters: vec![] };
                if item.is_folder() || item.length() > 0 {
                    let first = word(&item.entry, 16)? as usize;
                    item.clusters = t.follow(first, path.first().cloned())?;
                }
                if item.is_folder() {
                    open.push((path.clone(), t.listed(&item.clusters, item.length())?));
                } else if item.clusters.len() * 1024 < item.length() {
                    return Err("a file longer than its clusters");
                }
                if t.items.insert(path, item).is_some() {
                    return Err("two of one name");
                }
            }
        }
        Ok(t)
    }

    /// The clusters from `at` on, `whose` from now on. None may be another's already.
    fn follow(&mut self, at: usize, whose: Option<Vec<u8>>) -> Result<Vec<usize>, Wrong> {
        let mut out = vec![];
        let mut at = Some(at);
        while let Some(n) = at {
            if n >= self.card.shape.used {
                return Err("a file leads past the end");
            }
            if self.owner.insert(n, whose.clone()).is_some() {
                return Err("a cluster with two owners");
            }
            out.push(n);
            at = match self.fat[n] {
                0xffff_ffff => None,
                next if next >= 0x8000_0000 => Some((next - 0x8000_0000) as usize),
                _ => return Err("a file leads into free room"),
            };
        }
        Ok(out)
    }

    fn listed(&self, clusters: &[usize], count: usize) -> Result<Vec<Vec<u8>>, Wrong> {
        let mut out = vec![];
        for n in clusters {
            let c = self.card.logical(self.card.shape.data + n)?;
            out.extend([c[..512].to_vec(), c[512..].to_vec()]);
        }
        if out.len() < count {
            return Err("a folder longer than its clusters");
        }
        out.truncate(count);
        Ok(out)
    }

    /// Whether both have the same contents, each read through its own card's lists.
    fn same_contents(&self, mine: &Item, other: &Tree, theirs: &Item) -> Result<bool, Wrong> {
        let mut left = mine.length();
        if left != theirs.length() {
            return Ok(false);
        }
        for (a, b) in mine.clusters.iter().zip(&theirs.clusters) {
            let part = left.min(1024);
            let a = self.card.logical(self.card.shape.data + a)?;
            let b = other.card.logical(other.card.shape.data + b)?;
            if a[..part] != b[..part] {
                return Ok(false);
            }
            left -= part;
        }
        Ok(left == 0)
    }

    /// The entries of the folder `name` in the root, "." and ".." too.
    fn list_of(&self, name: &Vec<u8>) -> Result<Vec<Vec<u8>>, Wrong> {
        let folder = self.items.get(std::slice::from_ref(name)).ok_or("a folder is missing")?;
        self.listed(&folder.clusters, folder.length())
    }

    /// The names of what is in the folder `name`, with their items.
    fn inside<'t>(&'t self, name: &'t [u8]) -> impl Iterator<Item = (&'t [Vec<u8>], &'t Item)> {
        self.items.iter().filter(move |(p, _)| p[0] == name && p.len() > 1).map(|(p, i)| (&p[1..], i))
    }

    /// The folder `name` has the same files here as there: names, dates and contents.
    fn same_files(&self, other: &Tree, name: &[u8]) -> Result<bool, Wrong> {
        let (mine, theirs): (Vec<_>, Vec<_>) = (self.inside(name).collect(), other.inside(name).collect());
        if mine.len() != theirs.len() {
            return Ok(false);
        }
        for ((p, a), (q, b)) in mine.into_iter().zip(theirs) {
            if p != q || a.is_folder() || b.is_folder() {
                return Ok(false);
            }
            let same = a.entry_but(&[CLUSTER_AT]) == b.entry_but(&[CLUSTER_AT]);
            if !same || !self.same_contents(a, other, b)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The names on the card that are shown as one of `chosen`.
    fn named(&self, chosen: &[String]) -> HashSet<Vec<u8>> {
        let tops = self.items.keys().filter(|p| p.len() == 1).map(|p| p[0].clone());
        tops.filter(|n| chosen.contains(&shown(n))).collect()
    }
}

fn sure(is: bool, or: Wrong) -> Result<(), Wrong> {
    if is { Ok(()) } else { Err(or) }
}

/// The folders `chosen` are the same on both cards already.
pub fn is_there(here: &[u8], backup: &[u8], chosen: &[String]) -> Result<bool, Wrong> {
    let (here, backup) = (Tree::read(here)?, Tree::read(backup)?);
    let names = backup.named(chosen);
    if names.len() != chosen.len() || here.named(chosen) != names {
        return Ok(false);
    }
    for n in &names {
        let (a, b) = (&here.items[std::slice::from_ref(n)], &backup.items[std::slice::from_ref(n)]);
        let entry = |i: &Item| i.entry_but(&[LENGTH_AT, CLUSTER_AT]);
        if entry(a) != entry(b) || !here.same_files(&backup, n)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `after` is the card `before` with the folders `chosen` as `backup` has them, and nothing else is different.
pub fn check(before: &[u8], backup: &[u8], after: &[u8], chosen: &[String]) -> Result<(), Wrong> {
    sure(before.len() == after.len(), "another size")?;
    let (was, from, is) = (Tree::read(before)?, Tree::read(backup)?, Tree::read(after)?);
    sure(was.card.shape == is.card.shape && was.card.table == is.card.table, "laid out in another way")?;
    let shape = was.card.shape;
    let chosen_names = from.named(chosen);
    sure(!chosen.is_empty() && chosen_names.len() == chosen.len(), "the backup hasn't all of them")?;

    // Around the files: nothing but the FAT is different, and of it only what is of files.
    let table: HashSet<usize> = was.card.table.iter().copied().collect();
    let files = shape.data..shape.data + shape.used;
    for n in (0..shape.clusters).filter(|n| !files.contains(n) && !table.contains(n)) {
        sure(was.card.whole(n)? == is.card.whole(n)?, "something around the files is different")?;
    }
    sure(was.fat[shape.used..] == is.fat[shape.used..], "the FAT behind the files is different")?;

    // Whose each cluster was: all but the chosen folders', the root's and the free ones are the same bytes.
    let is_chosen = |o: Option<&Option<Vec<u8>>>| matches!(o, Some(Some(n)) if chosen_names.contains(n));
    let root_end = was.root.clusters.last().copied();
    for n in 0..shape.used {
        let (whose, in_use) = (was.owner.get(&n), was.fat[n] >= 0x8000_0000);
        let same_bytes = || Ok::<bool, Wrong>(was.card.whole(shape.data + n)? == is.card.whole(shape.data + n)?);
        match whose {
            Some(None) => {
                let grown = Some(n) == root_end && is.root.clusters.len() > was.root.clusters.len();
                sure(was.fat[n] == is.fat[n] || grown, "the root's clusters are others")?;
                sure(is.owner.get(&n) == Some(&None), "the root's cluster is another's")?;
            }
            Some(Some(_)) if is_chosen(whose) => {}
            Some(Some(_)) => {
                sure(same_bytes()?, "another game's bytes are different")?;
                sure(was.fat[n] == is.fat[n], "another game's clusters are others")?;
                sure(is.owner.get(&n) == whose, "another game's cluster changed hands")?;
            }
            // In use, and nobody's: left as it was.
            None if in_use => {
                sure(same_bytes()? && was.fat[n] == is.fat[n], "an unknown cluster is different")?;
                sure(!is.owner.contains_key(&n), "an unknown cluster was taken")?;
            }
            None => {}
        }
        // Those in use now are somebody's, or were nobody's before.
        let lost = whose.is_none() && in_use;
        let now = is.fat[n] >= 0x8000_0000;
        sure(now == (is.owner.contains_key(&n) || lost), "a cluster is in use for nothing")?;
    }

    // The root: every entry at its place, but for the chosen ones'.
    let (then, now) = (&was.entries, &is.entries);
    sure(now.len() >= then.len() && now.len() <= then.len() + chosen.len(), "the root has another length")?;
    sure(is.root.length() == now.len(), "the root says another length")?;
    let but_length = |i: &Item| i.entry_but(&[LENGTH_AT]);
    sure(but_length(&was.root) == but_length(&is.root) && then[1] == now[1], "the root's own entries are different")?;
    let live = |e: &Vec<u8>| half(e, 0) & 0x8000 != 0;
    for (i, e) in now.iter().enumerate().skip(2) {
        let old = then.get(i);
        let its = live(e) && chosen_names.contains(&name_of(e));
        // (In its own place, a deleted one's, or at the end.)
        let may = old.is_none_or(|o| !live(o) || name_of(o) == name_of(e));
        sure(if its { may } else { old == Some(e) }, "another entry of the root is different")?;
    }

    // Read again through the new card's lists: the others are as before …
    let of_others =
        |t: &Tree| -> Vec<Vec<Vec<u8>>> { t.items.keys().filter(|p| !chosen_names.contains(&p[0])).cloned().collect() };
    sure(of_others(&was) == of_others(&is), "other files are missing or new")?;
    for p in of_others(&was) {
        let (a, b) = (&was.items[&p], &is.items[&p]);
        sure(a.entry == b.entry && a.place == b.place && a.clusters == b.clusters, "another file is different")?;
        sure(was.same_contents(a, &is, b)?, "another file's contents are different")?;
    }

    // … and the chosen folders as in the backup.
    sure(is.named(chosen) == chosen_names, "a chosen folder is missing")?;
    for n in &chosen_names {
        let (a, b) = (&is.items[std::slice::from_ref(n)], &from.items[std::slice::from_ref(n)]);
        let entry = |i: &Item| i.entry_but(&[LENGTH_AT, CLUSTER_AT]);
        sure(a.is_folder() && entry(a) == entry(b), "the folder isn't the backup's")?;
        sure(is.same_files(&from, n)?, "the folder's files aren't the backup's")?;
        sure(a.length() == is.inside(n).count() + 2, "the folder says another length")?;
        let empty = |i: &Item| i.length() > 0 || word(&i.entry, 16) == Ok(u32::MAX);
        sure(is.inside(n).all(|(_, i)| empty(i)), "an empty file has a cluster")?;
        // "." says where it is.
        let (mine, theirs) = (is.list_of(n)?, from.list_of(n)?);
        let same = |i: usize| {
            let e = |l: &[Vec<u8>]| [&l[i][..16], &l[i][24..]].concat();
            e(&mine) == e(&theirs) && name_of(&mine[i]) == [&b"."[..], b".."][i]
        };
        sure(same(0) && same(1) && mine[1] == theirs[1], "the folder's own entries aren't the backup's")?;
        let up = (word(&mine[0], 16)? as usize, word(&mine[0], 20)? as usize);
        sure(up == (shape.root, a.place), "the folder says it is elsewhere")?;
    }

    // The clusters it took are ones the console takes.
    let bad: HashSet<u32> = (0..32).map(|i| word(before, 208 + i * 4)).collect::<Result<_, _>>()?;
    for n in is.owner.keys().filter(|n| was.fat[**n] < 0x8000_0000) {
        let block = ((shape.data + n) / 8) as u32;
        sure(*n <= shape.clusters / 1000 * 1000 && !bad.contains(&block), "a cluster the console leaves alone")?;
    }

    // The check data of all that was written, and of all that is the game's.
    if shape.step == 528 {
        let its: HashSet<usize> =
            is.owner.iter().filter(|(_, o)| is_chosen(Some(o))).map(|(n, _)| shape.data + n).collect();
        for n in 0..shape.clusters {
            let (then, now) = (was.card.whole(n)?, is.card.whole(n)?);
            for (a, b) in then.chunks(528).zip(now.chunks(528)) {
                if a != b || its.contains(&n) {
                    sure(checked(&b[..512], &b[512..]), "wrong check data")?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
