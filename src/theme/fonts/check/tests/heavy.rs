//! Which fonts are too slow for controller views.

use super::super::{heavy, only_font, text_is_heavy};
use super::*;
use egui::{Color32, FontId};
use std::cell::Cell;

fn is_heavy(font: Vec<u8>) -> bool {
    super::super::font(&FontData::from_owned(font)).unwrap().heavy
}

#[test]
fn a_font_with_large_letters_is_heavy() {
    for name in ["titillium-web", "exo-2"] {
        if let Some(data) = bundled::data(name) {
            assert!(!is_heavy(data.to_vec()), "{name}");
        }
    }
    assert!(!is_heavy(font_of_squares(2_000)));
    assert!(is_heavy(font_of_squares(2_500)));
    // The squares of `letters` alone are large.
    let some = |letters: std::ops::RangeInclusive<char>, side| {
        let mut glyphs = vec![square(500); 500];
        letters.for_each(|c| glyphs[usize::from(glyph_of(c))] = square(side));
        is_heavy(truetype(&glyphs))
    };
    assert!(some('\u{c0}'..='\u{ff}', 2_500), "letters of other languages");
    assert!(!some('\u{e9}'..='\u{e9}', 4_600), "as large as an Arabic ligature of a real font");
    assert!(some('\u{e9}'..='\u{e9}', 7_900));
}

/// The glyph of `c` in a font from `truetype`.
fn glyph_of(c: char) -> u16 {
    let titillium = skrifa::FontRef::new(bundled::data("titillium-web").unwrap()).unwrap();
    titillium.charmap().map(c).unwrap().to_u32() as u16
}

fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// A font of 500 small squares that shapes its text by `lookups`, one after the other, the last of
/// them `last` times.
fn shaped_by(lookups: &[Vec<u8>], last: usize) -> Vec<u8> {
    let count = lookups.len() - 1 + last;
    let used: Vec<u16> = (0..count as u16).collect();
    let script = [&words(&[1])[..], b"DFLT", &words(&[8, 4, 0, 0, 0xffff, 1, 0])].concat();
    let feature = [&words(&[1])[..], b"ccmp", &words(&[8, 0, count as u16]), &words(&used)].concat();
    let start = 2 + 2 * count;
    let mut offsets: Vec<u16> = (0..lookups.len())
        .map(|i| (start + lookups[..i].iter().map(Vec::len).sum::<usize>()).try_into().unwrap())
        .collect();
    offsets.resize(count, offsets[lookups.len() - 1]);
    let features = 10 + script.len() as u16;
    let header = words(&[1, 0, 10, features, features + feature.len() as u16]);
    let mut tables = truetype_tables(&vec![square(500); 500]);
    let list = [words(&[count as u16]), words(&offsets), lookups.concat()];
    tables.push((*b"GSUB", [header, script, feature, list.concat()].concat()));
    sfnt(tables)
}

/// A lookup of so many `copies` of one rule.
fn lookup(kind: u16, rule: &[u8], copies: u16) -> Vec<u8> {
    [words(&[kind, 0, copies]), words(&vec![6 + 2 * copies; copies.into()]), rule.to_vec()].concat()
}

/// `glyph` is drawn as `n` glyphs.
fn growing(glyph: u16, n: u16) -> Vec<u8> {
    let rule = [words(&[1, 8, 1, 14, 1, 1, glyph, n]), words(&vec![glyph; n.into()])].concat();
    lookup(2, &rule, 1)
}

/// So many `copies` of a rule for a `glyph` before so many more of it and then one no text has, so
/// that each is looked at to its end and does nothing.
fn looking_ahead(glyph: u16, more: u16, copies: u16) -> Vec<u8> {
    let coverages = 2 + 2 + 2 + 2 + 2 + 2 * (more + 1) + 2;
    let ahead = vec![coverages; more.into()];
    let rule = [
        words(&[3, 0, 1, coverages, more + 1]),
        words(&ahead),
        words(&[coverages + 6, 0]),
        words(&[1, 1, glyph, 1, 1, 0]),
    ];
    lookup(6, &rule.concat(), copies)
}

#[test]
fn a_font_that_turns_a_letter_into_hundreds_is_heavy() {
    let a = glyph_of('a');
    assert!(!is_heavy(shaped_by(&[growing(a, 300)], 1)), "a shorthand font does that");
    assert!(is_heavy(shaped_by(&[growing(a, 500)], 1)));
    // More than egui takes of two letters, and it is so for an `a` and a `b`.
    let both = lookup(1, &words(&[2, 10, 2, 499, 499, 1, 2, a, glyph_of('b')]), 1);
    assert!(is_heavy(shaped_by(&[both, growing(499, 40_000)], 1)));
    // Two letters that are one glyph together, which grows: an `e` with the space after it, and a
    // letter with itself.
    let joined = |c, next| {
        let rule = words(&[1, 8, 1, 14, 1, 1, glyph_of(c), 1, 4, 499, 2, glyph_of(next)]);
        is_heavy(shaped_by(&[lookup(4, &rule, 1), growing(499, 30_000)], 1))
    };
    assert_eq!([joined('e', ' '), joined('\u{e9}', '\u{e9}')], [true; 2]);
}

#[test]
fn a_font_slow_to_shape_is_heavy() {
    assert!(!is_heavy(shaped_by(&[looking_ahead(glyph_of('a'), 60, 1)], 1)));
    assert!(is_heavy(shaped_by(&[looking_ahead(glyph_of('a'), 60, 1_500)], 1)), "only in a long run");
    // A letter that isn't tried in one.
    assert!(is_heavy(shaped_by(&[looking_ahead(glyph_of('\u{e9}'), 60, 30_000)], 4)));
}

#[test]
fn a_heavy_font_draws_in_desktop_parts_only() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.ttf"), font_of_squares(700)).unwrap();
    std::fs::write(dir.path().join("b.ttf"), font_of_squares(2_500)).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("a.ttf".into());
    f.fonts.bold = Some("b.ttf".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold")]);
    let families = |font| (reg.family(&t, font), reg.desk_font(&t, font).0);
    assert_eq!(families(None), (named("T:regular"), named("T:regular")));
    assert_eq!(families(Some("bold")), (FontFamily::Proportional, named("T:bold")));
    assert_eq!(families(Some("title")), families(None), "it has none, and the regular one isn't heavy");
}

/// Whether `text` is heavy at 100 microseconds a glyph, when laying it out takes these
/// microseconds, one time after the other.
fn text_taking(font: Vec<u8>, text: &str, took: &[u64]) -> bool {
    let (reads, now) = (Cell::new(0), Cell::new(0));
    // Each layout reads the clock before and after.
    let clock = || {
        let read = reads.replace(reads.get() + 1);
        if read % 2 == 1 {
            now.set(now.get() + took[read / 2]);
        }
        Duration::from_micros(now.get())
    };
    let mut fonts = only_font(&FontData::from_owned(font));
    text_is_heavy(&mut fonts, text, Duration::from_micros(100), &clock)
}

#[test]
fn a_text_is_slow_only_when_it_is_so_twice() {
    let slow = |took: &[u64]| text_taking(font_of_squares(500), "abcdefgh", took);
    assert!(slow(&[900, 900]));
    assert!(!slow(&[900, 700]), "the computer was busy the first time");
    assert!(!slow(&[700]));
}

#[test]
fn a_letter_that_draws_nothing_has_its_time_too() {
    // A font of symbols with no space, as icon fonts are: egui leaves its zero width joiners out.
    let symbols = || BUILTIN_SYMBOLS_TTF.to_vec();
    let text = "\u{200d}\u{200d}";
    let drawn = only_font(&FontData::from_static(BUILTIN_SYMBOLS_TTF)).with_pixels_per_point(1.0).layout_no_wrap(
        text.into(),
        FontId::proportional(20.0),
        Color32::WHITE,
    );
    assert_eq!(drawn.rows[0].glyphs.len(), 0);
    assert!(!text_taking(symbols(), text, &[150, 150]));
    assert!(text_taking(symbols(), text, &[250, 250]));
}

/// Whether an ordinary font is heavy when each reading of the clock is `step` after the last, and
/// how much time that took.
fn heavy_by_the_clock(letters: usize, slowness: f32, step: Duration) -> (bool, Duration) {
    let reads = Cell::new(0);
    let clock = || {
        reads.set(reads.get() + 1);
        step * reads.get()
    };
    let mut fonts = only_font(&FontData::from_owned(font_of_squares(500)));
    let is_heavy = heavy(&mut fonts, &vec!['a'; letters], slowness, &clock);
    (is_heavy, step * reads.get())
}

#[test]
fn a_slow_computer_has_more_time_and_a_fast_one_no_less() {
    let is_heavy = |slowness, micros| heavy_by_the_clock(1, slowness, Duration::from_micros(micros)).0;
    assert!(is_heavy(1.0, 1_500));
    assert!(!is_heavy(2.0, 1_500));
    assert!(is_heavy(2.0, 2_500));
    assert!(!is_heavy(0.5, 900));
}

#[test]
fn letters_are_tried_for_a_second_at_most() {
    let step = Duration::from_micros(900);
    for (slowness, most) in [(1.0, 1.0), (3.0, 3.0)] {
        let (is_heavy, took) = heavy_by_the_clock(2_000, slowness, step);
        assert!(!is_heavy);
        let took = took.as_secs_f32();
        assert!((most..most + 0.01).contains(&took), "{took} s of {most}");
    }
}
