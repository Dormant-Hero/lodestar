//! How many different letters the desktop parts of a window may draw in one frame. Each letter is
//! drawn once for every font and size it shows in, into a texture all the window's text shares,
//! and stays there. When one frame's letters don't fit, the texture is emptied and all of them
//! are drawn again in every frame. So what the parts ask for is counted before it is laid out,
//! and a part stops at the first text with a letter past the limit.

use super::draw::text_font;
use super::*;
use crate::theme::fonts::{Drawn, LetterSize, OwnFont};
use egui::{FontFamily, FontId};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::rc::Rc;

/// What new letters may take in a frame: each `LETTER` and the square pixels of its box, of
/// which one takes about a nanosecond to draw. A letter itself takes nearer 10,000: it counts for
/// less so that a window full of text is drawn whole, in twelve sizes and with Japanese names.
/// A glyph of a theme's own font may take more (`LetterSize`), each pixel of its outline `OUTLINE`.
pub(super) const LETTERS: usize = 64_000_000;
const LETTER: usize = 4_000;
const OUTLINE: f32 = 20.0;

/// How often egui draws a letter of one size: once for each quarter of a pixel it may start at.
const STARTS: u8 = 4;

/// The largest letter egui keeps in the texture, in pixels across or down, and the widest
/// texture it makes.
const LARGEST: usize = egui::epaint::text::MAX_GLYPH_SIZE;
const WIDEST: usize = 16_384;

#[derive(Debug, Default)]
pub struct Letters {
    left: Cell<usize>,
    /// For each order, `ASKED` and `PAINTED`.
    rows: Cell<[Rows; 2]>,
    /// The texts that fit so far in each order, by a hash of their words, font and size: each is
    /// asked for as it is measured and again as it is painted.
    fitted: RefCell<HashMap<u64, [bool; 2]>>,
    /// By the size, as its bits, and the family of their font.
    asked: RefCell<HashMap<(u32, FontFamily), Asked>>,
    /// What the texts in a theme's own font are drawn with, by their hash, kept while they are
    /// asked for in each frame.
    shaped: RefCell<HashMap<u64, Shaped>>,
    /// A text of the pass being made (`Frame::read_up_to`) didn't fit.
    pub(super) over: Cell<bool>,
}

/// Where egui puts letters in the texture, one after another: in rows from left to right, each as
/// tall as its tallest letter.
#[derive(Clone, Copy, Debug, Default)]
struct Rows {
    /// The pixels the texture has across, and down.
    side: usize,
    /// Where the next letter goes, and how tall its row is so far.
    x: usize,
    y: usize,
    height: usize,
}

impl Rows {
    /// Whether another letter fits. Half of the texture is for these, the rest for Lodestar's own.
    /// Once one doesn't, no other does.
    fn add(&mut self, width: f32, height: f32) -> bool {
        // A letter is drawn over the pixels it touches, and one is left free after it.
        let [width, height] = [width, height].map(|n| (n.ceil() as usize + 1).min(LARGEST));
        if self.x + width > self.side {
            (self.x, self.y, self.height) = (0, self.y + self.height + 1, 0);
        }
        self.x += width + 1;
        self.height = self.height.max(height);
        self.y + self.height <= self.side / 2
    }
}

/// The orders egui may come to a frame's letters in: as they are asked for, those of a text that
/// is measured first when it is, and as they are painted, in a frame that measures nothing.
const ASKED: usize = 0;
const PAINTED: usize = 1;

/// How often each letter of a font has come up in this frame in each order, up to as often as it
/// is drawn.
#[derive(Debug)]
struct Asked {
    ascii: [[u8; 2]; 128],
    others: HashMap<Drawn, [u8; 2]>,
}

/// None for a text that becomes too many glyphs.
type Glyphs = Option<Rc<[(Drawn, char)]>>;

#[derive(Debug)]
struct Shaped {
    glyphs: Glyphs,
    /// In this frame.
    asked: bool,
}

impl Letters {
    /// Start a frame on a computer that can draw from a picture `side` pixels wide and high.
    pub(super) fn next_frame(&mut self, side: usize) {
        self.left.set(LETTERS);
        self.rows.set([Rows { side: side.min(WIDEST), ..Default::default() }; 2]);
        self.fitted.get_mut().clear();
        self.asked.get_mut().clear();
        self.shaped.get_mut().retain(|_, s| std::mem::take(&mut s.asked));
    }

    /// Whether `text`, which is drawn with `glyphs` when `font` is a theme's own (`shape`), can
    /// be drawn in `font`, whose text is `px` pixels tall, as it is measured or for `painting`.
    /// Once one can't, no letter new to the frame is drawn any more.
    fn fit(&self, text: &str, font: FontId, px: f32, own: Option<(&OwnFont, Glyphs)>, painting: bool) -> bool {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, &font).hash(&mut h);
        let mut fitted = self.fitted.borrow_mut();
        let fitted = fitted.entry(h.finish()).or_default();
        let new = [!fitted[ASKED], painting && !fitted[PAINTED]];
        if new == [false, false] {
            return true;
        }
        let (own, glyphs, letters) = match own {
            Some((own, Some(glyphs))) => (Some(own), glyphs, ""),
            Some((_, None)) => return self.stop(),
            None => (None, Rc::default(), text),
        };
        let letter = |c| (Drawn::Letter(c), c);
        let mut asked = self.asked.borrow_mut();
        let mut rows = self.rows.get();
        let none = || Asked { ascii: [[0; 2]; 128], others: HashMap::new() };
        let asked = asked.entry((font.size.to_bits(), font.family)).or_insert_with(none);
        // A text cut short ends in "…".
        for (drawn, c) in glyphs.iter().copied().chain(letters.chars().chain(['…']).map(letter)) {
            let asked = match drawn {
                Drawn::Letter(c) if c.is_whitespace() => continue,
                Drawn::Letter(c) if c.is_ascii() => &mut asked.ascii[c as usize],
                _ => asked.others.entry(drawn).or_default(),
            };
            let starts = if on_whole_pixels(c) { 1 } else { STARTS };
            for order in [ASKED, PAINTED].into_iter().filter(|o| new[*o]) {
                if asked[order] >= starts {
                    continue;
                }
                let size = own.map_or(LetterSize::ORDINARY, |own| own.size(drawn));
                let (width, height) = (size.width * px, size.height * px);
                let cost = LETTER + (width * height + size.outline * px * OUTLINE + size.time) as usize;
                if order == ASKED && self.left.get() < cost || !rows[order].add(width, height) {
                    self.rows.set(rows);
                    return self.stop();
                }
                asked[order] += 1;
                if order == ASKED {
                    self.left.set(self.left.get() - cost);
                }
            }
        }
        self.rows.set(rows);
        *fitted = [true, painting || fitted[PAINTED]];
        true
    }

    fn stop(&self) -> bool {
        self.left.set(0);
        self.over.set(true);
        false
    }

    /// What `text` is drawn with in `own`, the font that `of` tells from others. A text new to
    /// the frame after one that didn't fit isn't looked at.
    fn shape(&self, text: &str, own: &OwnFont, of: impl Hash, elsewhere: impl FnMut(char) -> bool) -> Glyphs {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, of).hash(&mut h);
        let mut shaped = self.shaped.borrow_mut();
        let entry = shaped.entry(h.finish());
        if self.left.get() == 0 && matches!(entry, Entry::Vacant(_)) {
            return None;
        }
        let new = || Shaped { glyphs: own.drawn(text, elsewhere).map(Rc::from), asked: true };
        let shaped = entry.or_insert_with(new);
        shaped.asked = true;
        shaped.glyphs.clone()
    }
}

impl Frame<'_, '_> {
    /// Whether the letters of `text`, to be painted in `style` at `px` points, still fit in this
    /// frame. Those of a controller view always do.
    pub(super) fn letters_fit(&self, text: &str, style: &TextStyle, px: f32) -> bool {
        self.fit_letters(text, style, px, true)
    }

    /// The same for a text that is only measured now.
    pub(super) fn measured_letters_fit(&self, text: &str, style: &TextStyle, px: f32) -> bool {
        self.fit_letters(text, style, px, false)
    }

    fn fit_letters(&self, text: &str, style: &TextStyle, px: f32, painting: bool) -> bool {
        let Some(letters) = self.base.desk.and_then(|d| d.letters) else { return true };
        let font = text_font(px, self.fonts.family(self.theme, style.font.as_deref()));
        let text = if style.upper() { Cow::Owned(text.to_uppercase()) } else { Cow::Borrowed(text) };
        let own = self.fonts.own_font(self.theme, style.font.as_deref()).map(|own| {
            let elsewhere = |c| self.painter.ctx().fonts_mut(|f| f.has_glyph(&font, c));
            (own, letters.shape(&text, own, (&font.family, self.fonts.generation()), elsewhere))
        });
        let px = font.size * self.ppp;
        letters.fit(&text, font, px, own, painting)
    }
}

/// Whether egui draws `c` at whole pixels only: the scripts with thousands of letters.
fn on_whole_pixels(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{2b740}'..='\u{2b81f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_counts_as_often_as_it_is_drawn() {
        let mut letters = Letters::default();
        // How many letters 10 pixels tall `texts` take in a frame, without the "…" of each.
        let mut taken = |texts: &[&str]| {
            letters.next_frame(2048);
            for text in texts {
                assert!(letters.fit(text, FontId::proportional(10.0), 10.0, None, false));
            }
            (LETTERS - letters.left.get()) / (LETTER + 100) - texts.len().min(4)
        };
        assert_eq!(taken(&["abc", "ab c"]), 6);
        assert_eq!(taken(&["aaaaaa", "aaa", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"]), 8, "four places in a pixel");
        assert_eq!(taken(&["\u{904a}\u{904a}\u{904a}", "\u{904a}"]), 1);
        assert_eq!(taken(&[&"\u{3042}".repeat(5), &"\u{ac00}".repeat(5), &"\u{e123}".repeat(5)]), 9);
        assert_eq!(taken(&[&"a".repeat(1_000)]), 4);
    }

    #[test]
    fn a_window_full_of_text_is_drawn_whole() {
        let mut letters = Letters::default();
        let keyboard = (' '..='~').collect::<String>().repeat(4);
        let names: String = ('\u{4e00}'..).take(3_000).collect();
        // On a screen with two pixels to a point.
        let fits = |letters: &Letters, text: &str, size: f32| {
            letters.fit(text, FontId::proportional(size), size * 2.0, None, true)
        };
        letters.next_frame(8_192);
        assert!((12..24).all(|size| fits(&letters, &keyboard, size as f32)));
        assert!(fits(&letters, &names, 14.0) && fits(&letters, &names, 20.0));
        letters.next_frame(8_192);
        let headings = [11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 34.0, 48.0, 64.0, 96.0];
        assert!(headings.iter().all(|size| fits(&letters, &keyboard, *size)));
    }

    /// Whether a frame fits no more than `n` glyphs 10 pixels tall and like `size`, of a font of
    /// large ones.
    fn most_glyphs(n: usize, size: LetterSize) -> bool {
        let data = crate::theme::fonts::font_of_squares(5_000);
        let own = OwnFont::new(Arc::new(egui::FontData::from_owned(data)), (0..20_000).map(|g| (g, size)).collect());
        let fits = |n: usize| {
            let mut letters = Letters::default();
            letters.next_frame(16_384);
            // Drawn at whole pixels, with the "…" as another.
            let glyphs: Rc<[_]> = (1..n as u32).map(|g| (Drawn::Glyph(g), '\u{4e00}')).collect();
            let own = own.as_ref().map(|own| (own, Some(glyphs)));
            letters.fit("", FontId::proportional(10.0), 10.0, own, true)
        };
        fits(n) && !fits(n + 1)
    }

    #[test]
    fn a_glyph_counts_for_all_it_takes_to_draw() {
        let ordinary = LetterSize::ORDINARY;
        let ellipsis = LETTER + 100;
        let most = |cost: usize| (LETTERS - ellipsis) / cost + 1;
        assert!(most_glyphs(most(LETTER + 100), ordinary));
        assert!(most_glyphs(most(LETTER + 200_000), LetterSize { width: 50.0, height: 40.0, ..ordinary }));
        assert!(most_glyphs(most(LETTER + 200_100), LetterSize { outline: 1_000.0, ..ordinary }));
        assert!(most_glyphs(most(LETTER + 10_000_100), LetterSize { time: 1e7, ..ordinary }));
    }

    #[test]
    fn a_text_is_shaped_once_while_it_shows_and_not_past_the_limit() {
        let data = crate::theme::fonts::font_of_squares(500);
        let own = OwnFont::new(Arc::new(egui::FontData::from_owned(data)), HashMap::new()).unwrap();
        let mut letters = Letters::default();
        letters.next_frame(1024);
        let shape = |letters: &Letters, text: &str| letters.shape(text, &own, "font", |_| true).is_some();
        assert!(shape(&letters, "a") && shape(&letters, "b"));
        letters.next_frame(1024);
        assert!(shape(&letters, "a"));
        letters.next_frame(1024);
        assert_eq!(letters.shaped.borrow().len(), 1, "of the last frame");
        letters.stop();
        assert!(shape(&letters, "a") && !shape(&letters, "c"));
    }

    #[test]
    fn letters_stop_at_what_the_texture_holds_too() {
        let mut letters = Letters::default();
        letters.next_frame(1024);
        let fits = |size: f32| letters.fit("ab", FontId::proportional(size), size, None, false);
        assert!(fits(200.0) && fits(250.0), "two rows of 251 pixels");
        assert!(!fits(300.0) && letters.over.get(), "the second made taller");
        assert!(!fits(12.0), "none new after it");
        assert!(fits(250.0), "but those already drawn");
    }

    #[test]
    fn a_row_of_letters_is_as_tall_as_its_tallest() {
        // Letters 800 pixels tall, and rather more than a row of small ones for each.
        let tall = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"].map(|t| (t.to_string(), 800.0));
        let small = |i: usize, side: usize| {
            let letters: String = ('\u{4e00}'..).skip(i * 200).take(side.min(WIDEST) / 100).collect();
            (letters, 100.0)
        };
        let fit = |letters: &Letters, texts: &[(String, f32)], painting: bool| {
            let fits =
                |(text, size): &&(String, f32)| letters.fit(text, FontId::proportional(*size), *size, None, painting);
            texts.iter().take_while(fits).count()
        };
        for (side, texts) in [(8_192, 9), (16_384, 20), (32_768, 20)] {
            let mut letters = Letters::default();
            letters.next_frame(side);
            let mixed: Vec<_> = (0..12).flat_map(|i| [tall[i].clone(), small(i, side)]).collect();
            assert_eq!(fit(&letters, &mixed, false), texts, "{side}");
            // Measured in an order that packs them well, and painted in another.
            letters.next_frame(side);
            let mut sorted = mixed.clone();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
            assert_eq!(fit(&letters, &sorted, false), 24, "{side}");
            assert!(fit(&letters, &mixed, true) < 24, "{side}");
        }
    }

    #[test]
    fn only_kana_and_ideographs_start_at_whole_pixels() {
        assert!(['\u{3042}', '\u{4e00}', '\u{9fff}'].into_iter().all(on_whole_pixels));
        assert!(
            !['a', '\u{2e80}', '\u{ac00}', '\u{e123}', '\u{f900}', '\u{ff21}', '\u{1f600}']
                .into_iter()
                .any(on_whole_pixels)
        );
    }
}
