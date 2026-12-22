//! How many different letters the desktop parts of a window may draw in one frame. Each letter is
//! drawn once for every font and size it shows in, into a texture all the window's text shares,
//! and stays there. When one frame's letters don't fit, the texture is emptied and all of them
//! are drawn again in every frame. So what the parts ask for is counted before it is laid out,
//! and a part stops at the first text with a letter past the limit.

use super::draw::text_font;
use super::*;
use egui::{FontFamily, FontId};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};

/// What new letters may take in a frame: each `LETTER` and the square of its size in pixels, of
/// which one takes about a nanosecond to draw. A letter itself takes nearer 10,000: it counts for
/// less so that a window full of text is drawn whole, in twelve sizes and with Japanese names.
pub(super) const LETTERS: usize = 64_000_000;
const LETTER: usize = 4_000;

/// How often egui draws a letter of one size: once for each quarter of a pixel it may start at.
/// The scripts with thousands of letters (from here on) always start at a whole one.
const STARTS: u8 = 4;
const WHOLE_PIXELS: char = '\u{2e80}';

#[derive(Debug, Default)]
pub struct Letters {
    left: Cell<usize>,
    /// The square pixels the texture has left for them.
    room: Cell<usize>,
    /// The texts that fit so far, as hashes of their words, font and size: each is asked for
    /// as it is measured and again as it is painted.
    fitted: RefCell<HashSet<u64>>,
    /// By the size, as its bits, and the family of their font.
    drawn: RefCell<HashMap<(u32, FontFamily), Drawn>>,
    /// A text of the pass being made (`Frame::read_up_to`) didn't fit.
    pub(super) over: Cell<bool>,
}

/// How often each letter of a font has been asked for in this frame, up to as often as it is
/// drawn.
#[derive(Debug)]
struct Drawn {
    ascii: [u8; 128],
    others: HashMap<char, u8>,
}

impl Letters {
    /// Start a frame whose texture can be `side` pixels wide and high. Half of it is for these
    /// letters, the rest for Lodestar's own and for what is lost between them.
    pub(super) fn next_frame(&mut self, side: usize) {
        self.left.set(LETTERS);
        self.room.set(side * side / 2);
        self.fitted.get_mut().clear();
        self.drawn.get_mut().clear();
    }

    /// Whether `text` can be drawn in `font`, whose letters are `px` pixels tall. Once one can't,
    /// no letter new to the frame is drawn any more.
    fn fit(&self, text: &str, font: FontId, px: f32) -> bool {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, &font).hash(&mut h);
        let text_key = h.finish();
        if self.fitted.borrow().contains(&text_key) {
            return true;
        }
        let area = (px * px) as usize;
        let mut drawn = self.drawn.borrow_mut();
        let font = (font.size.to_bits(), font.family);
        let drawn = drawn.entry(font).or_insert_with(|| Drawn { ascii: [0; 128], others: HashMap::new() });
        // A text cut short ends in "…".
        for c in text.chars().chain(['…']).filter(|c| !c.is_whitespace()) {
            let asked = match drawn.ascii.get_mut(c as usize) {
                Some(n) => n,
                None => drawn.others.entry(c).or_default(),
            };
            if *asked == if c < WHOLE_PIXELS { STARTS } else { 1 } {
                continue;
            }
            if self.left.get() < LETTER + area || self.room.get() < area {
                self.left.set(0);
                self.over.set(true);
                return false;
            }
            *asked += 1;
            self.left.set(self.left.get() - LETTER - area);
            self.room.set(self.room.get() - area);
        }
        self.fitted.borrow_mut().insert(text_key);
        true
    }
}

impl Frame<'_, '_> {
    /// Whether the letters of `text`, laid out in `style` at `px` points, still fit in this frame.
    /// Those of a controller view always do.
    pub(super) fn letters_fit(&self, text: &str, style: &TextStyle, px: f32) -> bool {
        let Some(letters) = self.base.desk.and_then(|d| d.letters) else { return true };
        let font = text_font(px, self.fonts.family(self.theme, style.font.as_deref()));
        let text = if style.upper() { Cow::Owned(text.to_uppercase()) } else { Cow::Borrowed(text) };
        let px = font.size * self.ppp;
        letters.fit(&text, font, px)
    }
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
                assert!(letters.fit(text, FontId::proportional(10.0), 10.0));
            }
            (LETTERS - letters.left.get()) / (LETTER + 100) - texts.len().min(4)
        };
        assert_eq!(taken(&["abc", "ab c"]), 6);
        assert_eq!(taken(&["aaaaaa", "aaa", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"]), 8, "four places in a pixel");
        assert_eq!(taken(&["\u{904a}\u{904a}\u{904a}", "\u{904a}"]), 1);
        assert_eq!(taken(&[&"a".repeat(1_000)]), 4);
    }

    #[test]
    fn a_window_full_of_text_is_drawn_whole() {
        let mut letters = Letters::default();
        letters.next_frame(16_384);
        let keyboard = (' '..='~').collect::<String>().repeat(4);
        let names: String = ('\u{4e00}'..).take(3_000).collect();
        // On a screen with two pixels to a point.
        let fits = |text: &str, size: f32| letters.fit(text, FontId::proportional(size), size * 2.0);
        assert!((12..24).all(|size| fits(&keyboard, size as f32)));
        assert!(fits(&names, 14.0) && fits(&names, 20.0));
    }

    #[test]
    fn letters_stop_at_what_the_texture_holds_too() {
        let mut letters = Letters::default();
        letters.next_frame(1024);
        let fits = |size: f32| letters.fit("ab", FontId::proportional(size), size);
        assert!(fits(300.0), "270,000 of 524,288 square pixels");
        assert!(!fits(301.0) && letters.over.get());
        assert!(!fits(12.0), "none new after it");
        assert!(fits(300.0), "but those already drawn");
    }
}
