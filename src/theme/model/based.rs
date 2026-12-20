//! A table whose keys may come from another by name: which keys the file set itself.
//!
//! `style = "strong"` means "the text style named strong", and
//! `style = { based_on = "strong", color = "#fff" }` means "that style, with this colour". The
//! fields of such a table are plain values, so after reading, a `font_size` the file left out
//! looks exactly like one it set to the default — and "this table's own keys win over the base"
//! can't be told from "this table repeats a default". So a based table remembers which keys
//! were its own: fill takes the base's value for every other key, the writer writes the base's
//! name and the own keys only, and an edit in the creator joins them (spec §1.10, §9.1).
//!
//! `[text_styles]` arrives with F7c, so in this version a base name reaches nothing: the style
//! keeps its defaults and the Check page names the base. The own keys are already kept, so a
//! theme written now keeps meaning the same thing when the styles themselves arrive.

use std::collections::BTreeSet;
use toml::Table;

/// The keys a table set itself: behind a pointer, and only while there is one, as `Unread` is.
#[derive(Clone, Debug, Default)]
pub struct Own(Option<Box<Keys>>);

#[derive(Clone, Debug, Default, PartialEq)]
struct Keys(BTreeSet<&'static str>);

impl Own {
    /// The keys of `t` that are keys of the table's own kind (`fields`). A key the kind doesn't
    /// know is kept by `Unread` instead, and belongs to no base.
    pub(super) fn of(t: &Table, fields: &[&'static str]) -> Own {
        let keys: BTreeSet<_> = fields.iter().filter(|f| t.contains_key(**f)).copied().collect();
        Own((!keys.is_empty()).then(|| Box::new(Keys(keys))))
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.as_ref().is_some_and(|keys| keys.0.contains(key))
    }

    pub fn add(&mut self, key: &'static str) {
        self.0.get_or_insert_default().0.insert(key);
    }
}

/// Own keys are which keys the file set, so two tables that set the same keys are equal
/// whatever order they were read in.
impl PartialEq for Own {
    fn eq(&self, other: &Own) -> bool {
        self.0 == other.0
    }
}
