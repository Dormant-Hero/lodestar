//! The installed themes as Add-ons lists them: built-in or a folder, and where each folder
//! came from (a theme list, a Playnite import, or the user's own).

use super::{Index, Record, read_record};
use crate::theme::model::{Color, Palette, ThemeFile};
use crate::theme::{ThemeInfo, builtin};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    BuiltIn,
    /// Installed from Browse (`install.toml` with an index).
    Catalog(Record),
    /// Imported from a Playnite theme (package / folder path, Playnite id).
    Playnite {
        source: String,
        playnite_id: String,
    },
    /// A Lodestar theme someone put in the themes folder.
    Own,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledTheme {
    pub key: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    /// Has controller-mode views (can be the controller theme).
    pub controller: bool,
    pub dir: Option<PathBuf>,
    pub from: From,
    /// Background, surface, accent and text colours (for a small preview).
    pub swatch: [Color; 4],
    /// Why it doesn't have the identity it claims (`ThemeInfo::identity_note`).
    pub identity_note: Option<String>,
}

impl InstalledTheme {
    pub fn builtin(&self) -> bool {
        self.dir.is_none()
    }

    /// "Built in", "From Playnite's theme list …", "Imported from a Playnite theme (…)" …
    pub fn origin_text(&self) -> String {
        match &self.from {
            From::BuiltIn => "Built in".into(),
            From::Catalog(r) => match r.index {
                Some(Index::Playnite) => "From Playnite's theme list, converted by Lodestar".into(),
                None => "Installed".into(),
            },
            From::Playnite { source, .. } if !source.is_empty() => {
                format!("Imported from a Playnite theme ({})", tidy_path(source))
            }
            From::Playnite { .. } => "Imported from a Playnite theme".into(),
            From::Own => "Lodestar theme in your themes folder".into(),
        }
    }
}

/// `/home/x/Downloads/a.pthm` → `~/Downloads/a.pthm`.
fn tidy_path(p: &str) -> String {
    if let Some(h) = dirs::home_dir()
        && let Ok(rest) = Path::new(p).strip_prefix(&h)
    {
        return format!("~/{}", rest.display());
    }
    p.to_string()
}

#[derive(serde::Deserialize, Default)]
struct PlayniteRecord {
    #[serde(default)]
    source: String,
    #[serde(default)]
    playnite_id: String,
}

fn swatch_of(p: &Palette) -> [Color; 4] {
    [p.background, p.surface_alt, p.accent, p.text]
}

/// Everything the theme manager lists (built-ins first), with origins and colours. Reads each
/// user theme's files: run it on a helper thread.
pub fn list(infos: &[ThemeInfo]) -> Vec<InstalledTheme> {
    let builtins = builtin::all();
    infos
        .iter()
        .map(|i| {
            let palette = match &i.dir {
                None => builtins.iter().find(|(k, _)| *k == i.key).map(|(_, f)| f.palette.clone()),
                Some(dir) => crate::theme::load::read_text(dir, "theme.toml", crate::theme::load::THEME_FILE_LIMIT)
                    .ok()
                    .and_then(|t| ThemeFile::parse(&t).ok())
                    .map(|f| f.palette),
            }
            .unwrap_or_default();
            let from = match &i.dir {
                None => From::BuiltIn,
                Some(dir) => origin_of(dir, &i.meta.origin),
            };
            InstalledTheme {
                key: i.key.clone(),
                name: i.meta.name.clone(),
                author: i.meta.author.clone(),
                version: i.meta.version.clone(),
                description: i.meta.description.clone(),
                controller: i.meta.controller_mode,
                dir: i.dir.clone(),
                from,
                swatch: swatch_of(&palette),
                identity_note: i.identity_note.clone(),
            }
        })
        .collect()
}

fn origin_of(dir: &Path, origin: &str) -> From {
    if let Some(r) = read_record(dir)
        && r.index.is_some()
    {
        return From::Catalog(r);
    }
    match origin {
        "playnite" => {
            let p: PlayniteRecord =
                crate::theme::load::read_text(dir, "playnite-import.toml", crate::theme::load::RECORD_LIMIT)
                    .ok()
                    .and_then(|t| toml::from_str(&t).ok())
                    .unwrap_or_default();
            From::Playnite { source: p.source, playnite_id: p.playnite_id }
        }
        _ => From::Own,
    }
}

/// Delete an installed theme's folder (`<themes_dir>/<key>`), also one that can't be read.
/// The key is a folder name, or two joined by `/` (a theme in a repository of several);
/// anything else, built-ins and paths out of the themes folder included, is refused. A
/// symlinked theme only loses the link. A theme inside a linked repository is refused: the
/// repository is the player's own folder elsewhere, and deleting in it would surprise them.
pub fn remove(themes_dir: &Path, key: &str) -> anyhow::Result<()> {
    let plain = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains('\\');
    let parts: Vec<&str> = key.split('/').collect();
    if parts.len() > 2 || !parts.iter().all(|p| plain(p)) {
        anyhow::bail!("not a theme folder name: {key}");
    }
    if parts.len() == 2 && std::fs::symlink_metadata(themes_dir.join(parts[0])).is_ok_and(|m| m.is_symlink()) {
        anyhow::bail!(
            "“{}” is a link to a folder elsewhere: remove the theme there, or remove the link from the themes folder",
            parts[0]
        );
    }
    let dir = themes_dir.join(key);
    let meta = std::fs::symlink_metadata(&dir).map_err(|e| anyhow::anyhow!("{}: {e}", dir.display()))?;
    if meta.file_type().is_symlink() {
        std::fs::remove_file(&dir)?;
        return Ok(());
    }
    if !meta.is_dir() {
        anyhow::bail!("{} isn't a theme folder", dir.display());
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
