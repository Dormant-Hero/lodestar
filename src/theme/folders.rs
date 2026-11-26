//! Finding the themes in the themes folder.
//!
//! A theme is a folder with a `theme.toml` at its top. A folder without one is a repository
//! holding several themes, each in its own subfolder; it is searched one level deeper, never
//! further, so `git clone` works for both layouts. The key of such a theme is
//! `<folder>/<subfolder>` (`/` can't be part of one folder name, so keys stay unique), and
//! `themes_dir.join(key)` is its folder.
//!
//! Hidden entries are never themes (`.git`, and the work folders Lodestar itself leaves there
//! for a moment while it replaces a theme). A symlink is followed at the top only: that is the
//! player's own doing, while one inside a repository came with it and could make any folder
//! on the disk a "theme". What can't be listed is kept with the reason, so the theme lists can
//! say why a theme is missing instead of leaving it out.

use super::model::ThemeMeta;
use super::model::load::{THEME_FILE_LIMIT, header, read_text};
use std::path::{Path, PathBuf};

/// A theme found in the themes folder.
pub struct Found {
    pub key: String,
    pub dir: PathBuf,
    pub meta: ThemeMeta,
}

/// A folder that looks like a theme but can't be listed, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Unreadable {
    /// Its key, for Remove; None when its name isn't text, so no key could reach it.
    pub key: Option<String>,
    /// What to call it (the folder name, made readable).
    pub name: String,
    pub reason: String,
}

/// Every theme under `themes_dir`, and what couldn't be read.
pub fn scan(themes_dir: &Path) -> (Vec<Found>, Vec<Unreadable>) {
    let mut found = vec![];
    let mut unreadable = vec![];
    for (name, path) in entries(themes_dir, &mut unreadable) {
        if !path.is_dir() {
            continue;
        }
        if has_theme_file(&path) {
            read(name, path, &mut found, &mut unreadable);
            continue;
        }
        let before = (found.len(), unreadable.len());
        for (sub, sub_path) in entries(&path, &mut unreadable) {
            let key = format!("{name}/{sub}");
            let is_link = std::fs::symlink_metadata(&sub_path).is_ok_and(|m| m.file_type().is_symlink());
            if is_link && sub_path.is_dir() {
                unreadable.push(Unreadable {
                    reason: format!("“{sub}” is a link; Lodestar follows links only at the top of the themes folder"),
                    key: Some(key.clone()),
                    name: key,
                });
            } else if !is_link && sub_path.is_dir() && has_theme_file(&sub_path) {
                read(key, sub_path, &mut found, &mut unreadable);
            }
        }
        if (found.len(), unreadable.len()) == before {
            unreadable.push(Unreadable {
                key: Some(name.clone()),
                name,
                reason: "no theme.toml here or in its subfolders".into(),
            });
        }
    }
    (found, unreadable)
}

/// The entries of `dir` that could be themes, by name: hidden ones left out, and names that
/// aren't text listed as unreadable.
fn entries(dir: &Path, unreadable: &mut Vec<Unreadable>) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = vec![];
    for e in rd.flatten() {
        let raw = e.file_name();
        if raw.as_encoded_bytes().first() == Some(&b'.') {
            continue;
        }
        match raw.into_string() {
            Ok(name) => out.push((name, e.path())),
            Err(raw) if e.path().is_dir() => {
                let name = raw.to_string_lossy().into_owned();
                unreadable.push(Unreadable {
                    key: None,
                    reason: format!("the folder name “{name}” isn't valid text; rename it in your file manager"),
                    name,
                });
            }
            Err(_) => {}
        }
    }
    out.sort();
    out
}

/// Whether `dir` has a `theme.toml` of any kind (a link or a special file included: reading it
/// is what decides whether it can be used).
fn has_theme_file(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir.join("theme.toml")).is_ok()
}

fn read(key: String, dir: PathBuf, found: &mut Vec<Found>, unreadable: &mut Vec<Unreadable>) {
    match read_text(&dir, "theme.toml", THEME_FILE_LIMIT).and_then(|text| header(&text)) {
        Ok(meta) => found.push(Found { key, dir, meta }),
        Err(e) => {
            log::warn!("theme {}: {e:#}", dir.display());
            unreadable.push(Unreadable { key: Some(key.clone()), name: key, reason: format!("{e:#}") });
        }
    }
}

#[cfg(test)]
mod tests;
