//! Reading a theme: the one way text from a `theme.toml` becomes a `ThemeFile`.
//!
//! A file written for an older Lodestar is upgraded first (upgrade.rs). Every section is read
//! leniently (lenient.rs): a value that can't be read costs that value,
//! never the theme. Top-level keys this Lodestar doesn't know are left to the writer, which
//! carries them over from the table the theme was read from.

use super::lenient::{Unread, read_map};
use super::{ThemeFile, upgrade};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use toml::{Table, Value};

impl ThemeFile {
    pub fn parse(text: &str) -> anyhow::Result<ThemeFile> {
        ThemeFile::deserialize_table(&toml::from_str(text)?)
    }

    /// Parse an already-read table.
    pub fn deserialize_table(t: &Table) -> anyhow::Result<ThemeFile> {
        let mut t = t.clone();
        if upgrade::needed(&t) {
            upgrade::upgrade(&mut t);
        }
        Ok(ThemeFile::from_root(t))
    }

    fn from_root(t: Table) -> ThemeFile {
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
                _ => {}
            }
        }
        f.unread = unread;
        f
    }
}

/// Read one top-level value into `slot`; a value that can't be read leaves the default and is
/// kept in `unread`.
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
