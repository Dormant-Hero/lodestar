//! A theme's own font file, for telling what drawing text in it takes.

use super::check::LetterSize;
use egui::FontData;
use skrifa::MetadataProvider;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The file, and what the check saw in it.
pub struct OwnFont {
    data: Arc<FontData>,
    /// What the glyphs out of the ordinary take.
    large: HashMap<u32, LetterSize>,
    pub(super) file: PathBuf,
    /// What its texts in desktop parts took in this frame that counts for every frame, and whether
    /// they took too long (`guard`).
    pub(super) spent: Cell<Duration>,
    pub(super) slow: Cell<bool>,
}

impl OwnFont {
    pub(in crate::theme) fn new(file: &Path, data: Arc<FontData>, large: HashMap<u32, LetterSize>) -> OwnFont {
        OwnFont { data, large, file: file.into(), spent: Cell::default(), slow: Cell::default() }
    }

    /// What drawing `c` takes. The font may swap it for another glyph by the letters around it,
    /// which this doesn't see.
    pub fn size(&self, c: char) -> LetterSize {
        let glyph = || skrifa::FontRef::from_index(self.data.bytes(), self.data.index).ok()?.charmap().map(c);
        let large = if self.large.is_empty() { None } else { glyph() };
        large.and_then(|g| self.large.get(&g.to_u32())).copied().unwrap_or(LetterSize::ORDINARY)
    }
}
