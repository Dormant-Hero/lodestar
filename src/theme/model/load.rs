//! Reading a theme: the one way text from a `theme.toml` becomes a `ThemeFile`.
//!
//! * `read_text` is the one reader of a text file in a theme folder: `theme.toml` and
//!   Lodestar's own records beside it. A theme folder can come from anyone (a clone, an
//!   archive), and git checks out a symlink with any target, so the file must be a regular file
//!   inside the folder, and at most `limit` bytes are read whatever its size claims: a
//!   `theme.toml` that links to `/dev/zero`, a FIFO or a private file is refused, never read.
//! * `read_table` parses text within the size and nesting limits.
//! * `ThemeFile::parse` reads a whole theme, `header` only what the theme lists show.
//!
//! A file written for an older Lodestar is upgraded first (upgrade.rs). Every section is read
//! leniently (lenient.rs): a value that can't be read costs that value,
//! never the theme. Top-level keys this Lodestar doesn't know are left to the writer, which
//! carries them over from the table the theme was read from.

use super::lenient::{Unread, read_map};
use super::{ThemeFile, ThemeMeta, ViewKind, allow, upgrade};
use anyhow::{Context, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::io::Read;
use std::path::{Component, Path};
use toml::{Table, Value};

/// Largest `theme.toml`.
pub const THEME_FILE_LIMIT: u64 = 4 << 20;
/// Largest record Lodestar keeps beside a theme (`install.toml`, `playnite-import.toml` …):
/// it writes them itself, and they hold a few kilobytes.
pub const RECORD_LIMIT: u64 = 1 << 20;
/// Deepest nesting of tables and arrays in a theme file. (The `toml` crate already stops at 80
/// while parsing, so no file can overflow the stack.)
const MAX_DEPTH: usize = 64;

/// Read the text file `rel` of the folder `root`, refusing anything that isn't a regular file
/// inside it and anything longer than `limit` bytes. The error names the file and the rule,
/// never what the file holds.
pub fn read_text(root: &Path, rel: &str, limit: u64) -> anyhow::Result<String> {
    let rel_path = Path::new(rel);
    if rel.contains('\\') || rel.starts_with('~') || !rel_path.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("{rel} isn't a plain path inside the theme's folder");
    }
    let root = root.canonicalize().with_context(|| format!("the folder of {rel} can't be opened"))?;
    let path = root.join(rel_path);
    let real = match path.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("{rel} is missing"),
        Err(e) => bail!("{rel} can't be opened ({e})"),
    };
    if !real.starts_with(&root) {
        bail!("{rel} is a link to a file outside the theme's folder");
    }
    // Checked before opening, so a device or a FIFO is never opened…
    if !std::fs::metadata(&real).is_ok_and(|m| m.is_file()) {
        bail!("{rel} isn't a regular file");
    }
    // …and opened without blocking and checked again, in case it was swapped in between.
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&real)
        .with_context(|| format!("{rel} can't be opened"))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        bail!("{rel} isn't a regular file");
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).with_context(|| format!("{rel} can't be read"))?;
    if bytes.len() as u64 > limit {
        bail!("{rel} is larger than {} MB", limit >> 20);
    }
    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{rel} isn't text (UTF-8)"))
}

/// Parse theme text into a table, within the size and nesting limits.
pub fn read_table(text: &str) -> anyhow::Result<Table> {
    if text.len() as u64 > THEME_FILE_LIMIT {
        bail!("the theme file is larger than {} MB", THEME_FILE_LIMIT >> 20);
    }
    let t: Table = toml::from_str(text)?;
    check_depth(&t)?;
    Ok(t)
}

fn check_depth(t: &Table) -> anyhow::Result<()> {
    if 1 + t.values().map(depth).max().unwrap_or(0) > MAX_DEPTH {
        bail!("the theme file nests tables more than {MAX_DEPTH} deep");
    }
    Ok(())
}

fn depth(v: &Value) -> usize {
    match v {
        Value::Table(t) => 1 + t.values().map(depth).max().unwrap_or(0),
        Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// What the theme lists show of a theme, without reading its views: its `[theme]` table, read
/// leniently and upgraded like the whole file would be.
pub fn header(text: &str) -> anyhow::Result<ThemeMeta> {
    if text.len() as u64 > THEME_FILE_LIMIT {
        bail!("the theme file is larger than {} MB", THEME_FILE_LIMIT >> 20);
    }
    /// The file with only `[theme]` kept: serde skips the rest without building it, which is
    /// most of the work of a theme list.
    #[derive(Deserialize)]
    struct Head {
        theme: Option<Value>,
    }
    let head: Head = toml::from_str(text)?;
    let mut theme = match head.theme {
        Some(Value::Table(th)) => th,
        _ => Table::new(),
    };
    if upgrade::theme_needed(&theme) {
        upgrade::theme_table(&mut theme);
    }
    // The trait, not the strict reader the remote derive gives `ThemeMeta` itself.
    Ok(<ThemeMeta as Deserialize>::deserialize(Value::Table(theme))?)
}

impl ThemeFile {
    pub fn parse(text: &str) -> anyhow::Result<ThemeFile> {
        ThemeFile::deserialize_table(&read_table(text)?)
    }

    /// Parse an already-read table. Its depth is checked again: it may not have come from
    /// `read_table` (a table built from several files).
    pub fn deserialize_table(t: &Table) -> anyhow::Result<ThemeFile> {
        Ok(ThemeFile::read(t)?.0)
    }

    /// `deserialize_table`, with a note for each value held to its range or filled on the way.
    pub fn read(t: &Table) -> anyhow::Result<(ThemeFile, Vec<super::Note>)> {
        let (mut file, mut notes) = ThemeFile::read_held(t)?;
        notes.extend(crate::theme::fill::load(&mut file));
        Ok((file, notes))
    }

    /// `read` up to the fill: the model with its values held to their ranges, a note for each,
    /// and its references not filled yet.
    pub fn read_held(t: &Table) -> anyhow::Result<(ThemeFile, Vec<super::Note>)> {
        check_depth(t)?;
        let mut t = upgraded(t);
        let notes = super::limits::hold(&mut t);
        Ok((ThemeFile::from_root(t), notes))
    }

    /// Read a table of the current format.
    pub(super) fn from_root(t: Table) -> ThemeFile {
        let mut f = ThemeFile::default();
        let mut unread = Unread::default();
        for (k, v) in t {
            match k.as_str() {
                "theme" => read_into(&mut f.theme, k, v, &mut unread),
                "palette" => read_into(&mut f.palette, k, v, &mut unread),
                "fonts" => read_into(&mut f.fonts, k, v, &mut unread),
                "collections" => read_into(&mut f.collections, k, v, &mut unread),
                "games" => read_into(&mut f.games, k, v, &mut unread),
                "details" => read_into(&mut f.details, k, v, &mut unread),
                "home" => read_into(&mut f.home, k, v, &mut unread),
                "desktop" => read_into(&mut f.desktop, k, v, &mut unread),
                "music" => read_into(&mut f.music, k, v, &mut unread),
                "overrides" => f.overrides = read_map(&k, v, &mut unread),
                "variants" => f.variants = read_map(&k, v, &mut unread),
                "aspects" => f.aspects = read_map(&k, v, &mut unread),
                "sounds" => f.sounds = read_map(&k, v, &mut unread),
                "color_schemes" => f.color_schemes = read_map(&k, v, &mut unread),
                "collection_art" => f.collection_art = read_map(&k, v, &mut unread),
                "backdrop" => read_into(&mut f.backdrop, k, v, &mut unread),
                _ => {}
            }
        }
        f.unread = unread;
        for (kind, view) in [(ViewKind::Collections, Some(&mut f.collections)), (ViewKind::Games, Some(&mut f.games))]
            .into_iter()
            .chain([(ViewKind::Details, f.details.as_mut()), (ViewKind::Home, f.home.as_mut())])
        {
            if let Some(v) = view {
                allow::keep_out(kind, &mut v.elements);
            }
        }
        f
    }
}

/// `t` in the current format: upgraded when it was written for an older Lodestar.
pub(super) fn upgraded(t: &Table) -> Table {
    let mut t = t.clone();
    if upgrade::needed(&t) {
        upgrade::upgrade(&mut t);
    }
    t
}

/// Read one top-level value into `slot`; a value that can't be read leaves the default and is
/// kept in `unread`. `slot` is written only on success, and `ThemeFile::drop_edited_unread`
/// rests on that: a section still holding the default is one the creator hasn't set.
fn read_into<T: DeserializeOwned>(slot: &mut T, key: String, v: Value, unread: &mut Unread) {
    match T::deserialize(v.clone()) {
        Ok(x) => *slot = x,
        Err(e) => unread.insert(key, v, e.message().trim().to_string()),
    }
}

impl<'de> Deserialize<'de> for ThemeFile {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Table(t) => Ok(ThemeFile::from_root(t)),
            other => Err(serde::de::Error::custom(format!("expected a theme table, found {}", other.type_str()))),
        }
    }
}

#[cfg(test)]
mod tests;
