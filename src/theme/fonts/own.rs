//! A theme's own font file, for counting what drawing text in it takes.

use super::check::LetterSize;
use egui::FontData;
use harfrust::{BufferFlags, ShapeOptions, ShaperData, UnicodeBuffer};
use skrifa::MetadataProvider;
use std::collections::HashMap;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// The most glyphs a text may become, for each of its characters and past them. Real fonts take
/// five for some, a font may ask for 65,536.
const GROWTH: usize = 8;

/// What is drawn for a text: one of the font's own glyphs, or a letter of another font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Drawn {
    Glyph(u32),
    Letter(char),
}

/// The file as it is shaped, and what the check saw in it.
pub struct OwnFont {
    data: Arc<FontData>,
    shaper: Box<ShaperData>,
    /// What the glyphs out of the ordinary take.
    large: HashMap<u32, LetterSize>,
}

impl OwnFont {
    pub(in crate::theme) fn new(data: Arc<FontData>, large: HashMap<u32, LetterSize>) -> Option<OwnFont> {
        let shaper = Box::new(ShaperData::new(&font(&data)?));
        Some(OwnFont { data, shaper, large })
    }

    /// What drawing one of `text`'s glyphs or letters takes.
    pub fn size(&self, drawn: Drawn) -> LetterSize {
        match drawn {
            Drawn::Glyph(id) => self.large.get(&id).copied().unwrap_or(LetterSize::ORDINARY),
            Drawn::Letter(_) => LetterSize::ORDINARY,
        }
    }

    /// What egui draws for `text` and the "…" it may be cut short with, each with the character it
    /// is drawn for. A font may swap a
    /// letter for any glyphs, by the letters around it, so the text is shaped as egui does it:
    /// line by line, in runs of what this font draws. `elsewhere` tells whether any font of the
    /// family has a character. None when the text becomes too many glyphs.
    pub fn drawn(&self, text: &str, mut elsewhere: impl FnMut(char) -> bool) -> Option<Vec<(Drawn, char)>> {
        let font = font(&self.data)?;
        let charmap = font.charmap();
        let mut own = |cluster: &str| {
            let c = match cluster.chars().next().unwrap_or_default() {
                '\t' | '\u{2009}' | '\u{202f}' => ' ',
                c => c,
            };
            is_invisible(c) || charmap.map(c).is_some_and(|g| g.to_u32() != 0) || !elsewhere(c)
        };
        let shaper = self.shaper.shaper(&font).build();
        let mut drawn = vec![];
        for line in text.split('\n').chain(["…"]) {
            let mut runs: Vec<(bool, usize, usize)> = vec![];
            for (at, cluster) in line.grapheme_indices(true) {
                let (own, end) = (own(cluster), at + cluster.len());
                match runs.last_mut() {
                    Some(run) if run.0 == own => run.2 = end,
                    _ => runs.push((own, at, end)),
                }
            }
            let last = runs.len().saturating_sub(1);
            for (i, (own, from, to)) in runs.into_iter().enumerate() {
                let run = &line[from..to];
                if !own {
                    drawn.extend(run.chars().map(|c| (Drawn::Letter(c), c)));
                    continue;
                }
                let mut buffer = UnicodeBuffer::new();
                let mut flags = BufferFlags::empty();
                flags.set(BufferFlags::BEGINNING_OF_TEXT, i == 0);
                flags.set(BufferFlags::END_OF_TEXT, i == last);
                buffer.set_flags(flags);
                buffer.push_str(run);
                buffer.guess_segment_properties();
                let glyphs = shaper.shape(buffer, ShapeOptions::new());
                if glyphs.len() > GROWTH * (run.chars().count() + 1) {
                    return None;
                }
                drawn.extend(glyphs.glyph_infos().iter().map(|g| {
                    let c = run.get(g.cluster as usize..).and_then(|s| s.chars().next()).unwrap_or_default();
                    (Drawn::Glyph(g.glyph_id), c)
                }));
            }
        }
        Some(drawn)
    }
}

fn font(data: &FontData) -> Option<skrifa::FontRef<'_>> {
    skrifa::FontRef::from_index(data.bytes(), data.index).ok()
}

/// The characters egui draws nothing for, in the first font of a family.
fn is_invisible(c: char) -> bool {
    matches!(c, '\r' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::super::font_that_swaps_a_for;
    use super::*;

    /// What is drawn for `text`, for each letter of it, in a font that swaps "a" for `glyphs`
    /// and doesn't have "\u{3042}", which another font has.
    fn drawn(glyphs: &[u16], text: &str) -> Option<Vec<(Drawn, char)>> {
        let own = OwnFont::new(Arc::new(FontData::from_owned(font_that_swaps_a_for(glyphs))), HashMap::new());
        own.unwrap().drawn(text, |c| c == '\u{3042}').map(|mut drawn| {
            assert!(matches!(drawn.pop(), Some((Drawn::Glyph(_), '…'))));
            drawn
        })
    }

    #[test]
    fn a_text_is_drawn_with_what_the_font_swaps_its_letters_for() {
        let glyph = |g, c| (Drawn::Glyph(g), c);
        assert_eq!(drawn(&[420], "aa").unwrap(), [glyph(420, 'a'), glyph(420, 'a')]);
        assert_eq!(drawn(&[420, 7], "a\na").unwrap().len(), 4);
        let mixed = drawn(&[420, 7], "a\u{3042}a").unwrap();
        assert_eq!(mixed[1..4], [glyph(7, 'a'), (Drawn::Letter('\u{3042}'), '\u{3042}'), glyph(420, 'a')]);
        assert_eq!(drawn(&[420], "\u{e123}").unwrap(), [glyph(0, '\u{e123}')], "no font has it");
    }

    #[test]
    fn a_text_that_becomes_too_many_glyphs_has_none() {
        assert_eq!(drawn(&[7; 8], "aaaa").unwrap().len(), 32);
        assert_eq!(drawn(&[7; 11], "aaaa"), None);
    }
}
