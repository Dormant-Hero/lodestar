//! A theme's own font file, for telling what drawing text in it takes.

use super::check::LetterSize;
use egui::FontData;
use skrifa::MetadataProvider;
use skrifa::charmap::Charmap;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The file, and what the check saw in it.
pub struct OwnFont {
    /// What the letters drawn with glyphs out of the ordinary take, in the letters' order. Every
    /// letter shown is looked up here in every frame: finding its glyph in the file can take as
    /// long as the file is.
    large: Vec<(char, LetterSize)>,
    pub(super) file: PathBuf,
    /// Whether it is too heavy for controller views (`check`).
    pub(super) heavy: bool,
    /// What its texts in desktop parts took in this frame that counts for every frame, and whether
    /// they took too long (`guard`).
    pub(super) spent: Cell<Duration>,
    pub(super) slow: Cell<bool>,
}

impl OwnFont {
    /// `large` has the glyphs out of the ordinary.
    pub(in crate::theme) fn new(file: &Path, data: &FontData, large: &HashMap<u32, LetterSize>) -> OwnFont {
        let font = skrifa::FontRef::from_index(data.bytes(), data.index).ok().filter(|_| !large.is_empty());
        let size = |letters: &Charmap, c| large.get(&letters.map(c)?.to_u32()).map(|size| (c, *size));
        let large = font.map_or(vec![], |font| {
            let letters = font.charmap();
            ('\0'..=char::MAX).filter_map(|c| size(&letters, c)).collect()
        });
        OwnFont { large, heavy: false, file: file.into(), spent: Cell::default(), slow: Cell::default() }
    }

    /// What drawing `c` takes. The font may swap it for another glyph by the letters around it,
    /// which this doesn't see.
    pub fn size(&self, c: char) -> LetterSize {
        let found = self.large.binary_search_by_key(&c, |(letter, _)| *letter);
        found.map_or(LetterSize::ORDINARY, |i| self.large[i].1)
    }
}
