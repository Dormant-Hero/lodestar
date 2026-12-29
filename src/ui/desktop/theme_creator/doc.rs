//! The theme being edited: its file, where it lives, undo / redo, and what is saved.

use super::fields::{self, Row, Widget};
use super::ops::{self, Layer};
use crate::theme::paths::ThemeFolder;
use crate::theme::render::expr::{each_written, newer_form};
use crate::theme::render::merge_element;
use crate::theme::{Element, Note, ThemeFile, ViewKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Undo steps kept.
const MAX_UNDO: usize = 300;

#[derive(Clone)]
struct Step {
    file: ThemeFile,
    label: String,
    /// Where the creator was after the change and where taking the step leads it back to, when
    /// the change moved it.
    moved: Option<(Place, Place)>,
}

/// Where changes go to, and the variant the preview shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub layer: Layer,
    pub variant: Option<String>,
}

impl Place {
    /// This place of `before` in `after`, the theme after a change. What a variant that is gone
    /// was changed in is the whole theme.
    fn follow(&self, before: &ThemeFile, after: &ThemeFile) -> Place {
        let variant = self.variant.clone().and_then(|v| Layer::Variant(v).follow(before, after));
        Place {
            layer: self.layer.follow(before, after).unwrap_or_default(),
            variant: match variant {
                Some(Layer::Variant(v)) => Some(v),
                _ => None,
            },
        }
    }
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
    /// The file was written for an older Lodestar (its `[theme] format` is older than today's,
    /// or it has none): saving writes it in today's format. Until it is first saved.
    pub older: bool,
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
        let older = older(&raw);
        let saved = file.clone();
        Ok(Doc { serial, key, folder, saved, file, raw, undo, redo, last_tag, rev: 1, opened, filled, older })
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
            self.undo.push(Step { file: before, label: label.to_string(), moved: None });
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
        self.redo.push(Step { file: now, label: step.label, moved: None });
        self.refill();
        self.last_tag = None;
        self.rev += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else { return false };
        let now = std::mem::replace(&mut self.file, step.file);
        self.undo.push(Step { file: now, label: step.label, moved: None });
        self.refill();
        self.last_tag = None;
        self.rev += 1;
        true
    }

    /// Undo with the creator at `place`: where it is then. None when there is nothing to undo.
    pub fn undo_from(&mut self, place: &Place) -> Option<Place> {
        let moved = self.undo.last()?.moved.clone();
        self.undo();
        Some(moved_on(place, moved, &self.file, self.redo.last_mut()?))
    }

    /// The same for redo.
    pub fn redo_from(&mut self, place: &Place) -> Option<Place> {
        let moved = self.redo.last()?.moved.clone();
        self.redo();
        Some(moved_on(place, moved, &self.file, self.undo.last_mut()?))
    }

    /// The last change led the creator from `before` to `now`.
    pub fn note_move(&mut self, before: Place, now: Place) {
        if let Some(step) = self.undo.last_mut() {
            step.moved = (now != before).then_some((now, before));
        }
    }

    /// Where the creator is after the last change, made at `place`.
    pub fn follow_change(&mut self, place: &Place) -> Place {
        match self.undo.last_mut() {
            Some(step) => moved_on(place, None, &self.file, step),
            None => place.clone(),
        }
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

    /// The text to save (`text_of`).
    pub fn text(&self) -> anyhow::Result<String> {
        text_of(&self.file, &self.raw)
    }

    /// The text was written: that is what's on disk now.
    pub fn mark_saved(&mut self, file: ThemeFile) {
        self.saved = file;
        self.older = false;
    }
}

/// Where the creator goes from `place` with the change to `after` that `back` takes back, which
/// notes it. `moved` is where the same change led to earlier: a variant that was gone meanwhile
/// is what changes go to again, unless something else was chosen since.
fn moved_on(place: &Place, moved: Option<(Place, Place)>, after: &ThemeFile, back: &mut Step) -> Place {
    let mut to = place.follow(&back.file, after);
    if let Some((from, there)) = moved {
        if place.layer == from.layer {
            to.layer = there.layer;
        }
        if place.variant == from.variant {
            to.variant = there.variant;
        }
    }
    back.moved = (to != *place).then(|| (to.clone(), place.clone()));
    to
}

/// The text `file`, read from the table `raw`, is saved as. Its `[theme] needs` names the newest
/// Lodestar a key it uses, or the way one of its texts is written, came with, when that is newer
/// than the first one that read its format; one the author typed that is newer still is kept.
pub fn text_of(file: &ThemeFile, raw: &toml::Table) -> anyhow::Result<String> {
    let text = file.to_theme_toml(Some(raw))?;
    // Past the size a theme may be, saving refuses it anyway.
    let Ok(written) = crate::theme::load::read_table(&text) else { return Ok(text) };
    let texts = newer_texts(file).then_some(fields::LISTS_RELEASE);
    match needs(newest(fields::rows_for_file(), &written), texts, &file.theme.needs) {
        None => Ok(text),
        Some(needs) => {
            let mut file = file.clone();
            file.theme.needs = needs;
            file.to_theme_toml(Some(raw))
        }
    }
}

/// The theme file as read, `raw`, is of an older format than this Lodestar writes. A file with
/// no `format` is: every format-3 file says so.
fn older(raw: &toml::Table) -> bool {
    let format = raw.get("theme").and_then(|t| t.get("format")).and_then(toml::Value::as_integer);
    format.is_none_or(|f| f < i64::from(crate::theme::model::FORMAT))
}

/// The `needs` a theme is to be saved with, when it changes: the later of the releases its
/// `keys` and the way its `texts` are written came with, if later than the release that first
/// read its format and than `typed`, the one the author gave.
fn needs(keys: Option<&'static str>, texts: Option<&'static str>, typed: &str) -> Option<String> {
    let newest = keys.into_iter().chain(texts).reduce(|a, b| if later(b, a) { b } else { a })?;
    (later(newest, fields::FORMAT_3_RELEASE) && later(newest, typed)).then(|| newest.to_string())
}

/// A text of the theme's elements, as they are or as a layer changes them, is written in a way
/// only `fields::LISTS_RELEASE` reads.
fn newer_texts(file: &ThemeFile) -> bool {
    let mut newer = false;
    let mut look = |e: &Element| each_written(e, &mut |_, text, how| newer |= newer_form(text, how));
    file.each_element(&mut |_, e| look(e));
    let views = [ViewKind::Collections, ViewKind::Games, ViewKind::Details, ViewKind::Home];
    for layer in file.variants.values().chain(file.aspects.values()).chain(file.overrides.values()) {
        for (kind, view) in views.iter().filter_map(|kind| Some((*kind, file.view(*kind)?))) {
            let patches = ops::tables(layer, kind);
            let changed = view.elements.iter().filter_map(|e| merge_element(e, patches.get(&e.common().id)?).ok());
            changed.for_each(|e| e.for_each_nested(&mut look));
        }
    }
    newer
}

/// The newest `since` among the keys of `t` that `rows` describe, nested tables and elements
/// included.
fn newest(rows: &[Row], t: &toml::Table) -> Option<&'static str> {
    let mut out: Option<&'static str> = None;
    let mut take = |since: &'static str| {
        if out.is_none_or(|o| later(since, o)) {
            out = Some(since);
        }
    };
    for (k, v) in t {
        let Some(row) = rows.iter().find(|r| r.path == k).or_else(|| rows.iter().find(|r| r.path == "*")) else {
            continue;
        };
        take(row.since);
        let inner = match (row.widget, v) {
            (Widget::Children, toml::Value::Array(els)) => {
                for e in els.iter().filter_map(toml::Value::as_table) {
                    let kind = e.get("type").and_then(toml::Value::as_str).unwrap_or("");
                    let rows: Vec<Row> = fields::rows_for_kind(kind).into_iter().copied().collect();
                    newest(&rows, e).into_iter().for_each(&mut take);
                }
                None
            }
            (Widget::Map(entry), toml::Value::Table(t)) => {
                entry.table().map(|sub| t.values().filter_map(|e| newest(sub, e.as_table()?)).collect::<Vec<_>>())
            }
            (w, toml::Value::Table(t)) => w.table().map(|sub| newest(sub, t).into_iter().collect()),
            _ => None,
        };
        inner.into_iter().flatten().for_each(&mut take);
    }
    out
}

/// Release `a` ("0.19.1") is later than `b` ("0.18"); anything is later than "".
fn later(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u32> { v.split('.').map(|n| n.trim().parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

#[cfg(test)]
mod tests;
