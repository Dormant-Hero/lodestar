//! Reading a theme: the one way text from a `theme.toml` becomes a `ThemeFile`.

use super::ThemeFile;
use toml::{Table, Value};

impl ThemeFile {
    pub fn parse(text: &str) -> anyhow::Result<ThemeFile> {
        Ok(toml::from_str(text)?)
    }

    /// Parse an already-read table.
    pub fn deserialize_table(t: &Table) -> anyhow::Result<ThemeFile> {
        Ok(Value::Table(t.clone()).try_into()?)
    }
}
