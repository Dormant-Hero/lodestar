//! What is on a memory card in one of its backups.

use super::super::foldercard;
use super::super::ps2card::{self, Save};
use super::{Kept, Maker};
use crate::saves::archive::{FileRec, Index, Reader};
use std::path::{Path, PathBuf};

/// The card in a backup.
pub struct Saved {
    pub kept: Kept,
    pub saves: Vec<Save>,
    /// What of it looks half written (known only of one that is a folder).
    pub damage: foldercard::Damage,
    /// It has the card's own first block.
    pub block: bool,
}

/// The card in the backup at `path`, to go to `card`. None: which saves are on it can't be told.
pub fn saved_in(path: &Path, card: &Path, m: &Maker) -> Option<Saved> {
    let mut zip = Reader::open(path).ok()?;
    let index = zip.index().ok()?;
    if m.folders() && foldercard::in_backup(card, &index).is_some() {
        let rel = |f: &FileRec| Some(Path::new(&f.rel).strip_prefix(card.file_name()?).ok()?.to_path_buf());
        let files: Vec<(PathBuf, &FileRec)> = index.files.iter().filter_map(|f| Some((rel(f)?, f))).collect();
        let saves = foldercard::saves(files.iter().map(|(rel, f)| (rel.as_path(), f.size, f.sha256.as_str())));
        let read = |rel: &Path| {
            let (_, f) = files.iter().find(|(r, f)| r == rel && f.size <= foldercard::MAX_NOTE)?;
            let mut out = vec![];
            zip.extract(f, &mut out).ok().map(|_| out)
        };
        let places: Vec<PathBuf> = files.iter().map(|(rel, _)| rel.clone()).collect();
        let (damage, block) = (foldercard::damage(&places, read), foldercard::has_block(&places));
        return Some(Saved { kept: Kept::Folder, saves, damage, block });
    }
    let saves = saves_in(&mut zip, &index, m)?;
    Some(Saved { kept: Kept::File, saves, damage: Default::default(), block: true })
}

/// The saves on the card that is the one file of a backup.
fn saves_in(zip: &mut Reader, index: &Index, m: &Maker) -> Option<Vec<Save>> {
    let [file] = index.files.as_slice() else { return None };
    if !(m.format.is_size)(file.size) {
        return None;
    }
    let mut bytes = Vec::with_capacity(file.size as usize);
    zip.extract(file, &mut bytes).ok()?;
    match (m.format.read)(&bytes) {
        Ok(ps2card::Card::Saves(v)) => v,
        Ok(ps2card::Card::Blank) => Some(vec![]),
        _ => None,
    }
}

/// The card in the backup at `path`, made under `key` (`GameRef::key`), and whose such cards are. None: it can't be
/// told.
pub fn of_backup(path: &Path, key: &str) -> Option<(Saved, &'static Maker)> {
    let index = Reader::open(path).ok()?.index().ok()?;
    let its = index.cores.iter().find_map(|c| super::maker_with(c));
    let m = its.or_else(|| super::maker_by_name(&index.game.name))?;
    Some((saved_in(path, Path::new(&super::file_name(key)?), m)?, m))
}
