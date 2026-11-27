//! Colour schemes (`[color_schemes.<name>]`): a theme offers a few sets of colours ("Dark",
//! "Light", "Sunset" …) the player picks in Settings without editing files.
//!
//! ```toml
//! [color_schemes.light]
//! label = "Light"                       # shown in Settings ("" = the key)
//! palette = { dark = false, background = "#f3f4f6", text = "#1b1e24", accent = "#e0533d" }
//! ```
//!
//! How a scheme recolours a theme (`ThemeFile::with_color_scheme`): its `palette` keys are one
//! more layer over the theme's own, and every key that names a palette entry (`"@accent"`,
//! §1.7) is filled from the layered palette again. So an element follows the scheme exactly
//! where the theme says it follows the palette; a colour the theme wrote out stays as it is.
//!
//! Master matched by colour instead (every colour whose red, green and blue equalled a palette
//! colour that changed followed it) and had a `swap` table for the rest. Both are gone: the
//! match recoloured colours that only happened to equal the accent, and a theme can say what
//! it means now.

use super::{Color, Palette, ThemeFile, Unread};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct ColorScheme {
    /// Name shown to the player ("" = the key).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Palette keys that change (`dark`, `background`, `accent` …).
    #[serde(skip_serializing_if = "toml::Table::is_empty")]
    pub palette: toml::Table,
    /// Kept as they are: keys of a newer Lodestar, and 0.18's `swap`.
    #[serde(flatten)]
    pub extra: toml::Table,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(ColorScheme);

impl ColorScheme {
    /// The name to show for scheme `key`.
    pub fn label_or<'a>(&'a self, key: &'a str) -> &'a str {
        if self.label.trim().is_empty() { key } else { self.label.trim() }
    }
}

/// The palette's eleven colour slots, in the order the creator lists them.
pub const SLOT_ORDER: [&str; 11] = [
    "accent",
    "selection",
    "text",
    "text_dim",
    "accent_text",
    "favorite",
    "danger",
    "background",
    "surface",
    "surface_alt",
    "border",
];

/// A palette colour by key (`SLOT_ORDER`).
pub fn palette_slot(p: &Palette, key: &str) -> Option<Color> {
    Some(match key {
        "accent" => p.accent,
        "selection" => p.selection,
        "text" => p.text,
        "text_dim" => p.text_dim,
        "accent_text" => p.accent_text,
        "favorite" => p.favorite,
        "danger" => p.danger,
        "background" => p.background,
        "surface" => p.surface,
        "surface_alt" => p.surface_alt,
        "border" => p.border,
        _ => return None,
    })
}

/// Set a palette colour by key; false for an unknown key.
pub fn set_palette_slot(p: &mut Palette, key: &str, c: Color) -> bool {
    let slot = match key {
        "accent" => &mut p.accent,
        "selection" => &mut p.selection,
        "text" => &mut p.text,
        "text_dim" => &mut p.text_dim,
        "accent_text" => &mut p.accent_text,
        "favorite" => &mut p.favorite,
        "danger" => &mut p.danger,
        "background" => &mut p.background,
        "surface" => &mut p.surface,
        "surface_alt" => &mut p.surface_alt,
        "border" => &mut p.border,
        _ => return false,
    };
    *slot = c;
    true
}

impl ThemeFile {
    /// The theme with colour scheme `key` applied (unchanged when it has no such scheme). The
    /// schemes themselves are kept, so another one can be applied to the original later.
    pub fn with_color_scheme(&self, key: &str) -> ThemeFile {
        let Some(scheme) = self.color_schemes.get(key) else {
            return self.clone();
        };
        self.recolored(&scheme.palette).unwrap_or_else(|e| {
            log::warn!("colour scheme {key:?} of theme {:?} not applied: {e:#}", self.theme.name);
            self.clone()
        })
    }

    /// The theme with `palette` laid over its own palette and every reference filled from the
    /// two together (spec §1.10, step 3: in D0a the base palette and the scheme).
    pub fn recolored(&self, palette: &toml::Table) -> anyhow::Result<ThemeFile> {
        let toml::Value::Table(mut pal) = toml::Value::try_from(&self.palette)? else {
            anyhow::bail!("palette did not serialise to a table");
        };
        for (k, v) in palette {
            pal.insert(k.clone(), v.clone());
        }
        let mut out = self.clone();
        out.palette = toml::Value::Table(pal).try_into()?;
        let layered = out.palette.clone();
        crate::theme::fill::fill(&mut out, &layered);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::model::notes::{Note, NoteKind};

    const SRC: &str = r##"
[theme]
name = "S"
[palette]
accent = "#4c8dff"
text = "#ffffff"
accent_text = "#ffffff"
glass = "#4c8dff80"
[games]
[[games.elements]]
type = "rect"
name = "bar"
id = "bar"
color = "@accent/80"
border_color = "#4c8dff"
[[games.elements]]
type = "text"
name = "title"
text = "#4c8dff"
style = { color = "@text" }
[color_schemes.warm]
label = "Warm"
palette = { accent = "#ff8a3d", text = "#fff4e0", dark = false }
swap = { "#123456" = "#654321" }
"##;

    #[test]
    fn a_colour_scheme_moves_the_colours_the_theme_takes_from_the_palette() {
        let (t, notes) = ThemeFile::load(SRC).unwrap();
        let w = t.with_color_scheme("warm");
        assert_eq!(w.palette.accent, Color::parse("#ff8a3d").unwrap());
        assert!(!w.palette.dark);
        // The scheme sets `text` and leaves `accent_text`, which happened to be the same
        // colour: only the key that names an entry the scheme changed follows it.
        assert_eq!(w.palette.accent_text, Color::WHITE);
        let crate::theme::Element::Rect { color, border_color, .. } = &w.games.elements[0] else { panic!() };
        assert_eq!(color.average().to_hex(), "#ff8a3d80", "the accent at its own transparency");
        assert_eq!(border_color.as_ref().unwrap().get().to_hex(), "#4c8dff", "a colour written out stays");
        let crate::theme::Element::Text { text, style, .. } = &w.games.elements[1] else { panic!() };
        assert_eq!(text, "#4c8dff", "text that looks like a colour is text");
        assert_eq!(style.color.get().to_hex(), "#fff4e0");
        // The references are still references: another scheme, or none, starts from the file.
        assert_eq!(w.references(), t.references());
        assert_eq!(t.with_color_scheme("nope"), t);
        assert_eq!(w.color_schemes["warm"].label_or("warm"), "Warm");
        // 0.18's `swap` is kept in the file and named on the Check page.
        assert!(t.color_schemes["warm"].extra.contains_key("swap"));
        let swap: Vec<&Note> = notes.iter().filter(|n| n.key == "[color_schemes.warm] swap").collect();
        assert!(matches!(swap[..], [Note { kind: NoteKind::Unused { .. }, .. }]), "{notes:?}");
        assert!(t.to_theme_toml(None).unwrap().contains("swap"));
    }
}
