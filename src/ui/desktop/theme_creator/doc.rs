//! The theme being edited: its file, where it lives, undo / redo, and what is saved.

use crate::theme::paths::ThemeFolder;
use crate::theme::{Note, ThemeFile};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Undo steps kept.
const MAX_UNDO: usize = 300;

#[derive(Clone)]
struct Step {
    file: ThemeFile,
    label: String,
}

pub(crate) struct Doc {
    /// Which document this is, apart from every other opened while Lodestar runs: `rev`
    /// starts at 1 for each, so the two together say which state of which theme is meant.
    pub serial: u64,
    /// The theme's folder name (its key in the config).
    pub key: String,
    folder: Arc<ThemeFolder>,
    pub file: ThemeFile,
    /// The table the theme was read from (keys Lodestar doesn't know, written back on save).
    pub raw: toml::Table,
    /// What is on disk now.
    pub saved: ThemeFile,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Changes with the same tag in a row are one undo step (typing in a field, one drag).
    last_tag: Option<String>,
    /// Bumped on every change (the preview rebuilds its theme).
    pub rev: u64,
    /// The values opening the theme changed (held to their ranges), for the Check page.
    pub opened: Vec<Note>,
    /// What the last fill of `file` found (palette names its palette hasn't got, palette
    /// numbers held to a key's range), for the Check page: the theme as it is now.
    pub filled: Vec<Note>,
}

impl Doc {
    pub fn new(key: String, dir: PathBuf, text: &str) -> anyhow::Result<Doc> {
        let raw = crate::theme::load::read_table(text)?;
        let (mut file, opened) = ThemeFile::read_held(&raw)?;
        let filled = crate::theme::fill::load(&mut file);
        let folder = ThemeFolder::open(dir);
        let (undo, redo) = (vec![], vec![]);
        let last_tag = None;
        static OPENED: AtomicU64 = AtomicU64::new(1);
        let serial = OPENED.fetch_add(1, Ordering::Relaxed);
        Ok(Doc { serial, key, folder, saved: file.clone(), file, raw, undo, redo, last_tag, rev: 1, opened, filled })
    }

    pub fn open(key: &str, dir: PathBuf) -> anyhow::Result<Doc> {
        let text = crate::theme::load::read_text(&dir, "theme.toml", crate::theme::load::THEME_FILE_LIMIT)
            .map_err(|e| anyhow::anyhow!("couldn't read its theme.toml ({e})"))?;
        Doc::new(key.to_string(), dir, &text).map_err(|e| anyhow::anyhow!("its theme.toml has a mistake: {e:#}"))
    }

    /// The theme's folder.
    pub fn dir(&self) -> &Path {
        self.folder.path()
    }

    pub fn folder(&self) -> &Arc<ThemeFolder> {
        &self.folder
    }

    /// The creator wrote the files `rels` into the folder: they join its index.
    pub fn add_files<'a>(&mut self, rels: impl IntoIterator<Item = &'a str>) {
        self.folder = self.folder.with_files(rels);
        self.rev += 1;
    }

    /// Change the theme as one undo step called `label`. False (and no step) when nothing
    /// changed.
    pub fn change(&mut self, label: &str, f: impl FnOnce(&mut ThemeFile)) -> bool {
        self.change_tagged(None, label, f)
    }

    /// Like `change`, but consecutive changes with the same `tag` merge into one undo step.
    pub fn change_merged(&mut self, tag: &str, label: &str, f: impl FnOnce(&mut ThemeFile)) -> bool {
        self.change_tagged(Some(tag), label, f)
    }

    /// Change the key `note_key` (as notes name it) as part of `gesture`: a drag, one stretch
    /// of typing in a field, one click. A gesture's changes to one key are one undo step. A
    /// value of that key that opening the theme held to its range is forgotten, since what the
    /// key holds now was set here.
    #[cfg_attr(not(test), expect(dead_code, reason = "the settings panel doesn't set keys by path yet"))]
    pub fn change_key(&mut self, note_key: &str, gesture: u64, label: &str, f: impl FnOnce(&mut ThemeFile)) -> bool {
        let within =
            |k: &str| k.strip_prefix(note_key).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']));
        self.opened.retain(|n| !within(&n.key));
        self.change_tagged(Some(&format!("{note_key}#{gesture}")), label, f)
    }

    fn change_tagged(&mut self, tag: Option<&str>, label: &str, f: impl FnOnce(&mut ThemeFile)) -> bool {
        let before = self.file.clone();
        f(&mut self.file);
        self.file.drop_edited_unread();
        // Every change is followed by a fill: a key that was given a palette entry's name gets
        // its value at once, an edit of a key that followed one stops following it, and an edit
        // of a palette entry reaches every key that names it (spec §1.10).
        self.filled = crate::theme::fill::load(&mut self.file);
        if self.file == before {
            return false;
        }
        if log::log_enabled!(log::Level::Debug) {
            let a = before.to_theme_toml(None).unwrap_or_default();
            let b = self.file.to_theme_toml(None).unwrap_or_default();
            let diff: Vec<String> =
                b.lines().filter(|l| !a.lines().any(|x| x == *l)).take(5).map(str::to_string).collect();
            log::debug!("theme creator change “{label}” (tag {tag:?}): {diff:?}");
        }
        let merge = tag.is_some() && self.last_tag.as_deref() == tag && !self.undo.is_empty();
        if !merge {
            self.undo.push(Step { file: before, label: label.to_string() });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.last_tag = tag.map(str::to_string);
        self.redo.clear();
        self.rev += 1;
        true
    }

    /// Replace the whole file (raw TOML edits, a template applied) as one step.
    pub fn replace(&mut self, label: &str, file: ThemeFile) -> bool {
        self.change(label, |f| *f = file)
    }

    /// The next change starts a new undo step even with the same tag (a new drag).
    pub fn break_merge(&mut self) {
        self.last_tag = None;
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        let now = std::mem::replace(&mut self.file, step.file);
        self.redo.push(Step { file: now, label: step.label });
        self.refill();
        self.last_tag = None;
        self.rev += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        let now = std::mem::replace(&mut self.file, step.file);
        self.undo.push(Step { file: now, label: step.label });
        self.refill();
        self.last_tag = None;
        self.rev += 1;
        true
    }

    /// The file was put back to an earlier state, which was filled when it was current: the
    /// fill finds the same values and only its notes are wanted.
    fn refill(&mut self) {
        self.filled = crate::theme::fill::load(&mut self.file);
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    pub fn dirty(&self) -> bool {
        self.file != self.saved
    }

    /// The text to save.
    pub fn text(&self) -> anyhow::Result<String> {
        self.file.to_theme_toml(Some(&self.raw))
    }

    /// The text was written: that is what's on disk now.
    pub fn mark_saved(&mut self, file: ThemeFile) {
        self.saved = file;
    }
}
