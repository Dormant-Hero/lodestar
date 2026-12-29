//! The new card for one that PCSX2 keeps as a folder: a folder for each save, so a game is exchanged with its
//! folders, and no other file of the card is written.

use super::*;
use crate::saves::emu::foldercard::{Expected, Sums, damage_here, in_backup, list, sums, to_go};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

/// `rel`, a place on a card, is in one of the save folders `of`.
fn in_one(rel: &Path, of: &[String]) -> bool {
    rel.components().count() > 1 && of.iter().any(|f| rel.starts_with(f))
}

/// Err(why): `new` isn't the card `before` with the save folders `folders` as in the card `saved`. (Looked at from
/// the outcome, file by file, whatever way it was made.)
fn check(before: &Sums, saved: &Sums, new: &Sums, folders: &[String]) -> Result<(), &'static str> {
    let all: std::collections::BTreeSet<&PathBuf> = before.keys().chain(saved.keys()).chain(new.keys()).collect();
    for rel in all {
        let top = rel.iter().next().unwrap_or_default();
        let its = rel.iter().nth(1).is_some() && folders.iter().any(|f| top == f.as_str());
        match its {
            true if new.get(rel) != saved.get(rel) => return Err("the game isn't as in the backup"),
            false if new.get(rel) != before.get(rel) => return Err("something else on the card changed"),
            _ => {}
        }
    }
    let there = |f: &String| new.keys().any(|rel| rel.starts_with(f));
    folders.iter().all(there).then_some(()).ok_or("the game isn't on it")
}

/// The new card for the folder `card`. None: the game is on it as in the backup already.
pub(super) fn put(ask: &Ask, card: &Path, journal_dir: &Path) -> Result<Option<New>, String> {
    let (mut zip, index) = opened(ask)?;
    let saved = in_backup(card, &index).filter(|_| index.roots.len() == 1);
    let saved = saved.ok_or_else(|| {
        let name = card.file_name().unwrap_or_default().to_string_lossy();
        not(card::Kept::File.not_over(&name, &pcsx2::CARDS))
    })?;
    if !ask.folders.iter().all(|f| saved.keys().any(|rel| in_one(rel, std::slice::from_ref(f)))) {
        return Err(not(put::No::Backup.line()));
    }
    let unread = |_| not("Something on the memory card here can't be read.");
    let here = list(card).map_err(unread)?;
    let before = sums(card).map_err(unread)?;
    if damage_here(card).map_err(unread)?.card {
        return Err(not(format!("The memory card here is damaged, or was never formatted. {WHOLE}")));
    }
    let mut then: Sums = before.iter().filter(|(rel, _)| !in_one(rel, &ask.folders)).map(own).collect();
    then.extend(saved.iter().filter(|(rel, _)| in_one(rel, &ask.folders)).map(own));
    if then == before {
        return Ok(None);
    }

    let staged = |e: std::io::Error| restore::Error::Stage(e.to_string()).to_string();
    let name = PathBuf::from(card.file_name().unwrap_or_default());
    let of = |rel: &Path| index.files.iter().find(|f| Path::new(&f.rel) == name.join(rel));
    let size = |rel: &PathBuf| {
        if in_one(rel, &ask.folders) {
            of(rel).map_or(0, |f| f.size)
        } else {
            card.join(rel).metadata().map_or(0, |m| m.len())
        }
    };
    room(journal_dir, then.keys().map(size).sum())?;
    let mut made = Made::new(journal_dir).map_err(staged)?;
    for rel in then.keys() {
        let to = made.card().join(&name).join(rel);
        std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(staged)?;
        let (bytes, mode, at) = if in_one(rel, &ask.folders) {
            let f = of(rel).ok_or_else(|| not(put::No::Backup.line()))?;
            let mut bytes = Vec::with_capacity(f.size as usize);
            zip.extract(f, &mut bytes).map_err(|e| restore::Error::Unreadable(e.to_string()).to_string())?;
            (bytes, f.mode, (f.mtime, f.mtime_nsec))
        } else {
            let mut f = archive::open_nofollow(&card.join(rel)).map_err(staged)?;
            let m = f.metadata().map_err(staged)?;
            let mut bytes = vec![];
            std::io::Read::read_to_end(&mut f, &mut bytes).map_err(staged)?;
            (bytes, m.permissions().mode(), (m.mtime(), m.mtime_nsec() as u32))
        };
        #[cfg(test)]
        let bytes = if SPOILT.get() { [&bytes[..], b"x"].concat() } else { bytes };
        made.write(&name.join(rel), &bytes, mode).map_err(staged)?;
        // (PCSX2 goes by a file's own date where its notes have none.)
        let at = std::time::UNIX_EPOCH + std::time::Duration::new(at.0.max(0) as u64, at.1.min(999_999_999));
        let times = std::fs::FileTimes::new().set_modified(at);
        std::fs::File::open(&to).and_then(|f| f.set_times(times)).map_err(staged)?;
    }
    let new = sums(&made.card().join(&name)).map_err(staged)?;
    check(&before, &saved, &new, &ask.folders).map_err(unproven)?;
    made.sums = new.iter().map(|(rel, sum)| (name.join(rel), sum.clone())).collect();

    let go = to_go(&here, &new);
    let at = |v: Vec<PathBuf>| v.into_iter().filter(|p| ask.folders.iter().any(|f| p.starts_with(f)));
    let rest = restore::Rest {
        card: Some(card.to_path_buf()),
        files: at(go.files).map(|p| card.join(p)).collect(),
        folders: at(go.folders).map(|p| card.join(p)).collect(),
        ..Default::default()
    };
    let expected = Expected::new(card, &before, &new);
    let at = card.to_path_buf();
    Ok(Some(New {
        made,
        is_ours: Box::new(move || expected.holds()),
        was_put_back: Box::new(move || sums(&at).is_ok_and(|now| now == before)),
        rest: Some(rest),
    }))
}

fn own((rel, sum): (&PathBuf, &String)) -> (PathBuf, String) {
    (rel.clone(), sum.clone())
}

#[cfg(test)]
mod tests;
