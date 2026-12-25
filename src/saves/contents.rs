//! What a backup holds, as the Save backups page shows it: its save folders and, in each, the
//! folders and files right in it (a folder with how many files it holds and their size). Read
//! from the backup's own index (`lodestar-backup.json`, names and sizes): no save file is
//! opened or unpacked.

use super::archive::Index;
use std::path::PathBuf;

/// The most entries shown in one save folder; the rest are counted ("and 4 more").
pub const SHOWN: usize = 12;

/// A backup's contents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub folders: Vec<Folder>,
    pub files: usize,
    pub bytes: u64,
    /// Links and special files that were left out when it was made.
    pub skipped: usize,
}

/// One save folder in a backup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// Where it was when the backup was made.
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
    /// The folders first, then the files, each by name.
    pub entries: Vec<Entry>,
    /// The entries past [`SHOWN`]: how many, and the files and bytes they hold.
    pub more: Option<(usize, usize, u64)>,
}

/// A folder or a file right in a save folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// The files it holds (1 for a file).
    pub files: usize,
    pub bytes: u64,
}

/// A backup's contents, from its index.
pub fn of(idx: &Index) -> Holds {
    let mut folders: Vec<Folder> =
        idx.roots.iter().map(|r| Folder { path: PathBuf::from(&r.path), ..Default::default() }).collect();
    // By save folder, then by the first part of each file's path.
    let mut parts: Vec<std::collections::BTreeMap<(bool, String, String), Entry>> =
        vec![Default::default(); folders.len()];
    for f in &idx.files {
        let (Some(folder), Some(part)) = (folders.get_mut(f.root), parts.get_mut(f.root)) else { continue };
        folder.files += 1;
        folder.bytes += f.size;
        let (first, rest) = f.rel.split_once('/').unwrap_or((&f.rel, ""));
        let dir = !rest.is_empty();
        // Folders before files (false sorts first), then by name whatever its case.
        let e = part.entry((!dir, first.to_lowercase(), first.to_string())).or_insert_with(|| Entry {
            name: first.to_string(),
            dir,
            ..Default::default()
        });
        e.files += 1;
        e.bytes += f.size;
    }
    for (folder, part) in folders.iter_mut().zip(parts) {
        let all: Vec<Entry> = part.into_values().collect();
        if all.len() > SHOWN {
            let rest = &all[SHOWN..];
            folder.more = Some((rest.len(), rest.iter().map(|e| e.files).sum(), rest.iter().map(|e| e.bytes).sum()));
        }
        folder.entries = all.into_iter().take(SHOWN).collect();
    }
    Holds { files: idx.files.len(), bytes: idx.bytes(), skipped: idx.skipped.len(), folders }
}

/// "3 files" / "1 file".
pub fn files_label(n: usize) -> String {
    if n == 1 { "1 file".to_string() } else { format!("{n} files") }
}

#[cfg(test)]
mod tests {
    use super::super::archive::{FileRec, RootRec};
    use super::*;

    fn file(root: usize, rel: &str, size: u64) -> FileRec {
        FileRec { root, rel: rel.into(), size, ..Default::default() }
    }

    #[test]
    fn a_backup_holds_its_folders_and_what_is_in_them() {
        let idx = Index {
            roots: vec![
                RootRec {
                    path: "/h/.local/share/Game".into(),
                    portable: "<home>/.local/share/Game".into(),
                    ..Default::default()
                },
                RootRec { path: "/h/.config/Game".into(), portable: String::new(), ..Default::default() },
            ],
            files: vec![
                file(0, "slot2.sav", 20),
                file(0, "Saves/b.sav", 5),
                file(0, "Saves/deep/c.sav", 7),
                file(0, "slot1.sav", 10),
                file(0, "profiles/p.dat", 1),
                file(1, "settings.ini", 3),
            ],
            skipped: vec!["link".into()],
            ..Default::default()
        };
        let h = of(&idx);
        assert_eq!((h.files, h.bytes, h.skipped), (6, 46, 1));
        assert_eq!(h.folders.len(), 2);
        let f = &h.folders[0];
        assert_eq!((f.path.to_str().unwrap(), f.files, f.bytes, f.more), ("/h/.local/share/Game", 5, 43, None));
        let shown: Vec<(&str, bool, usize, u64)> =
            f.entries.iter().map(|e| (e.name.as_str(), e.dir, e.files, e.bytes)).collect();
        // Folders first, then files, by name whatever the case.
        assert_eq!(
            shown,
            [
                ("profiles", true, 1, 1),
                ("Saves", true, 2, 12),
                ("slot1.sav", false, 1, 10),
                ("slot2.sav", false, 1, 20)
            ]
        );
        assert_eq!(h.folders[1].entries[0].name, "settings.ini");
    }

    #[test]
    fn a_long_folder_shows_the_first_and_counts_the_rest() {
        let idx = Index {
            roots: vec![RootRec { path: "/s".into(), portable: String::new(), ..Default::default() }],
            files: (0..SHOWN + 3).map(|i| file(0, &format!("f{i:02}.sav"), 2)).chain([file(5, "x", 9)]).collect(),
            ..Default::default()
        };
        let h = of(&idx);
        let f = &h.folders[0];
        assert_eq!(f.entries.len(), SHOWN);
        assert_eq!(f.more, Some((3, 3, 6)));
        // A file of a folder the index doesn't have is counted in all, never shown.
        assert_eq!((h.files, f.files), (SHOWN + 4, SHOWN + 3));
        assert_eq!(files_label(1), "1 file");
        assert_eq!(files_label(2), "2 files");
    }
}
