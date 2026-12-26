//! The check, and how the registry loads and checks a theme's font files, as the app drives it:
//! `ensure`, then text drawn in `family` in an egui `Context`.

use super::super::*;
use super::{Fit, Refused, caps};
use crate::theme::ThemeFile;
use crate::theme::paths::ThemeFolder;
use skrifa::MetadataProvider;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn theme(key: &str, file: ThemeFile, dir: &Path) -> Theme {
    Theme::new(key, file, Some(ThemeFolder::open(dir.to_path_buf())))
}

/// egui's own (valid, TrueType) font.
fn egui_font() -> Vec<u8> {
    FontDefinitions::default().font_data["Ubuntu-Light"].bytes().to_vec()
}

/// (offset, length) of a table of a TrueType file.
fn table(font: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    let n = be_u16(font, 4).unwrap() as usize;
    (0..n)
        .map(|i| 12 + i * 16)
        .find(|rec| &font[*rec..rec + 4] == tag)
        .map(|rec| (be_u32(font, rec + 8).unwrap() as usize, be_u32(font, rec + 12).unwrap() as usize))
        .unwrap()
}

fn num_glyphs(font: &[u8]) -> u32 {
    be_u16(font, table(font, b"maxp").0 + 4).unwrap().into()
}

/// A collection whose header claims 16,777,215 fonts, holding `font` as its first one: the quick
/// structural check reads only the first offset and passes it, but the font reader refuses it.
fn huge_count_collection(font: &[u8]) -> Vec<u8> {
    let mut face = font.to_vec();
    for i in 0..be_u16(font, 4).unwrap() as usize {
        let at = 12 + i * 16 + 8;
        let moved = be_u32(&face, at).unwrap() + 16;
        face[at..at + 4].copy_from_slice(&moved.to_be_bytes());
    }
    let mut out = b"ttcf".to_vec();
    for word in [0x0001_0000u32, 0x00FF_FFFF, 16] {
        out.extend(word.to_be_bytes());
    }
    out.extend(face);
    out
}

/// A checker that counts its calls and then checks as the app does.
fn counting() -> (Checker, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let check: Checker = Arc::new(move |d: &FontData| {
        seen.fetch_add(1, Ordering::SeqCst);
        super::font(d)
    });
    (check, calls)
}

/// One frame as the app runs it: `ensure`, then a label in each of `refs` of each theme.
fn frame(reg: &mut FontRegistry, ctx: &egui::Context, themes: &[&Theme], refs: &[Option<&str>]) {
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        reg.ensure(ui.ctx(), themes);
        for t in themes {
            for r in refs {
                ui.label(egui::RichText::new("Hello 123").family(reg.family(t, *r)));
            }
        }
    });
    out.textures_delta.clear();
}

/// Run frames until every font asked for has arrived and is active (60 s backstop).
fn settle(reg: &mut FontRegistry, ctx: &egui::Context, themes: &[&Theme], refs: &[Option<&str>]) {
    settle_watching(reg, ctx, themes, refs, |_| {});
}

/// `settle`, calling `each` after every frame.
fn settle_watching(
    reg: &mut FontRegistry,
    ctx: &egui::Context,
    themes: &[&Theme],
    refs: &[Option<&str>],
    each: impl Fn(&FontRegistry),
) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        frame(reg, ctx, themes, refs);
        each(reg);
        if reg.settled() {
            return;
        }
        assert!(Instant::now() < end, "the fonts never arrived");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_collection_egui_cannot_open_is_refused() {
    let ttc = huge_count_collection(&egui_font());
    assert!(sfnt_looks_valid(&ttc), "only the check stands between this file and egui");
    assert!(matches!(super::font(&FontData::from_owned(ttc.clone())), Err(Refused::Unreadable(_))));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttc"), &ttc).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttc".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None]);
    for _ in 0..50 {
        frame(&mut reg, &ctx, &[&t], &[None]);
    }
    assert_eq!(reg.family(&t, None), FontFamily::Proportional);
}

#[test]
fn truncated_and_garbage_theme_fonts_draw_in_the_default_font() {
    let font = egui_font();
    let mut seed = 1u64;
    let garbage: Vec<u8> = (0..64 * 1024)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cut.ttf"), &font[..font.len() * 6 / 10]).unwrap();
    std::fs::write(dir.path().join("noise.ttf"), &garbage).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("cut.ttf".into());
    f.fonts.bold = Some("noise.ttf".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold")]);
    assert_eq!(reg.family(&t, None), FontFamily::Proportional);
    assert_eq!(reg.family(&t, Some("bold")), FontFamily::Proportional);
}

#[test]
fn a_panicking_check_refuses_that_font_only() {
    let data = FontData::from_owned(egui_font());
    assert!(matches!(super::guarded(&data, |_| panic!("a font the reader chokes on")), Err(Refused::Panicked)));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.ttf"), egui_font()).unwrap();
    std::fs::write(dir.path().join("b.ttf"), egui_font()).unwrap();
    let mut fa = ThemeFile::default();
    fa.fonts.regular = Some("a.ttf".into());
    let mut fb = ThemeFile::default();
    fb.fonts.regular = Some("b.ttf".into());
    let (a, b) = (theme("A", fa, dir.path()), theme("B", fb, dir.path()));
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    reg.check = Arc::new(move |d: &FontData| {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("a font the reader chokes on");
        }
        super::font(d)
    });
    settle(&mut reg, &ctx, &[&a], &[None]);
    assert_eq!(reg.family(&a, None), FontFamily::Proportional, "the font whose check crashed is left out");
    settle(&mut reg, &ctx, &[&a, &b], &[None]);
    assert_eq!(reg.family(&b, None), FontFamily::Name("B:regular".into()), "the next font still loads");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// Titillium Web with four bytes of its `loca` table changed (found by changing the bundled
/// fonts' bytes at random): the font reader panics on the outline of its '€', as egui's does the
/// first time it draws one.
fn titillium_with_a_euro_that_panics() -> Vec<u8> {
    let mut font = bundled::data("titillium-web").expect("this build bundles Titillium Web").to_vec();
    for (at, v) in [(3852, 5), (3897, 34), (4051, 17), (4145, 240)] {
        font[at] = v;
    }
    font
}

#[test]
fn a_font_whose_outline_panics_the_reader_is_refused() {
    let font = titillium_with_a_euro_that_panics();
    assert!(sfnt_looks_valid(&font));
    assert!(matches!(super::guarded(&FontData::from_owned(font.clone()), super::font), Err(Refused::Panicked)));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("euro.ttf"), &font).unwrap();
    std::fs::write(dir.path().join("b.ttf"), egui_font()).unwrap();
    let mut fa = ThemeFile::default();
    fa.fonts.regular = Some("euro.ttf".into());
    let mut fb = ThemeFile::default();
    fb.fonts.regular = Some("b.ttf".into());
    let (a, b) = (theme("A", fa, dir.path()), theme("B", fb, dir.path()));
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&a], &[None]);
    assert_eq!(reg.family(&a, None), FontFamily::Proportional);
    settle(&mut reg, &ctx, &[&a, &b], &[None]);
    assert_eq!(reg.family(&b, None), FontFamily::Name("B:regular".into()), "the worker goes on");
}

/// egui's font with its em made `upem` units instead of 1,000, so its glyphs are drawn
/// 1,000 / `upem` times bigger.
fn egui_font_with_em(upem: u16) -> Vec<u8> {
    let mut font = egui_font();
    let head = table(&font, b"head").0;
    font[head + 18..head + 20].copy_from_slice(&upem.to_be_bytes());
    font
}

#[test]
fn a_font_with_giant_glyphs_is_refused() {
    let check = |upem| super::font(&FontData::from_owned(egui_font_with_em(upem)));
    assert!(check(1000).is_ok());
    assert!(check(500).is_ok());
    assert!(matches!(check(64), Err(Refused::TooBig(n)) if n < 64.0), "too big to draw at the tallest text");
    assert!(matches!(check(8), Err(Refused::TooBig(n)) if n > 64.0));
    assert!(check(0).is_err());

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttf"), egui_font_with_em(8)).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttf".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None]);
    assert_eq!(reg.family(&t, None), FontFamily::Proportional);
}

/// A square glyph `side` units across, at the origin.
fn square(side: i16) -> Vec<u8> {
    let mut glyph = vec![];
    for word in [1, 0, 0, side, side, 3, 0] {
        glyph.extend(word.to_be_bytes());
    }
    // On the curve, x and y as 16-bit steps from the point before.
    glyph.extend([1; 4]);
    for step in [0, side, 0, -side, 0, 0, side, 0] {
        glyph.extend(step.to_be_bytes());
    }
    glyph
}

/// A font whose every letter is a square, `side` thousandths of the text's size across.
pub(crate) fn font_of_squares(side: i16) -> Vec<u8> {
    truetype(&vec![square(side); 500])
}

fn is_heavy(font: Vec<u8>) -> bool {
    super::font(&FontData::from_owned(font)).unwrap().heavy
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

#[test]
fn the_check_tells_what_glyphs_out_of_the_ordinary_take() {
    let large = |font: Vec<u8>| super::font(&FontData::from_owned(font)).unwrap().large;
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web").to_vec();
    assert!(large(titillium).values().all(|s| s.width * s.height < 1.2 && (s.outline, s.time) == (0.0, 0.0)));
    let sizes = large(truetype(&[square(500), square(2_000), vec![], square(5_000), square(900)]));
    let mut boxes: Vec<(u32, f32, f32)> = sizes.iter().map(|(g, s)| (*g, s.width.round(), s.height.round())).collect();
    boxes.sort_unstable_by_key(|b| b.0);
    assert_eq!(boxes, [(1, 2.0, 2.0), (3, 5.0, 5.0)]);
    let zigzags = large(truetype(&[zigzag(4, 500), zigzag(1_000, 500)]));
    assert!(zigzags.len() == 1 && zigzags[&1].outline > 400.0, "{zigzags:?}");
    let slow = large(truetype(&[square(500), hinted_triangle(0), hinted_triangle(1)]));
    assert!(slow.len() == 1 && slow.values().all(|s| s.time > 1e6), "{slow:?}");
}

#[test]
fn a_letter_is_found_as_fast_in_a_file_of_many_tables() {
    let mut tables = truetype_tables(&vec![square(5_000); 500]);
    // 30,000 tables more, and as many entries in the table of letters that all name one subtable.
    let n = 30_000u16;
    let letters = &mut tables[0].1;
    let subtable = u32::from_be_bytes(letters[8..12].try_into().unwrap()) as usize;
    let entry = [&letters[4..8], &(4 + 8 * u32::from(n)).to_be_bytes()].concat();
    *letters = [&[0, 0], &n.to_be_bytes()[..], &entry.repeat(n.into()), &letters[subtable..]].concat();
    tables.extend((0..n).map(|i| ([b'~', b'~', (i >> 8) as u8, i as u8], vec![])));
    let data = FontData::from_owned(sfnt(tables));
    let own = OwnFont::new(Path::new("own.ttf"), &data, &super::font(&data).unwrap().large);
    let started = super::thread_time();
    assert!((0..2_000).all(|i| own.size(char::from(b'a' + (i % 26) as u8)).width > 4.0));
    let took = super::thread_time() - started;
    assert!(took < Duration::from_millis(50), "{took:?}");
    assert_eq!(own.size('\u{4e00}'), super::LetterSize::ORDINARY, "the font has none");
}

#[test]
fn times_are_counted_as_on_the_computer_they_were_measured_on() {
    let took = |ms: f32| super::LetterSize { time: ms * 1e6, ..super::LetterSize::ORDINARY };
    let large = |slowness| super::large(&[took(0.5), took(6.0), took(3.0)], slowness);
    assert_eq!(large(1.0), HashMap::from([(1, took(6.0)), (2, took(3.0))]));
    assert_eq!(large(4.0), HashMap::from([(1, took(1.5))]));
}

#[test]
fn a_glyph_too_big_to_draw_at_the_tallest_text_is_refused() {
    // Titillium's em is 1,000 units: at the tallest text, a square 8 ems across covers the
    // most pixels a glyph may.
    let check = |side| super::font(&FontData::from_owned(truetype(&[square(side)])));
    assert!(check(1_000).is_ok());
    assert!(check(7_900).is_ok());
    assert!(matches!(check(8_100), Err(Refused::TooBig(n)) if n < 9.0));
}

/// A glyph of one contour of `points` points going round the corners of a square `side` units
/// across, corner to opposite corner, so its outline is about `points` times `side` long.
fn zigzag(points: u16, side: i16) -> Vec<u8> {
    let mut glyph = vec![];
    for word in [1, 0, 0, side, side, points as i16 - 1, 0] {
        glyph.extend(word.to_be_bytes());
    }
    let mut left = points;
    while left > 0 {
        let run = left.min(256);
        // On the curve, x and y as 16-bit steps from the point before, repeated.
        glyph.extend(if run == 1 { vec![0x01] } else { vec![0x09, (run - 1) as u8] });
        left -= run;
    }
    let corners = [(0, 0), (side, side), (0, side), (side, 0)];
    let steps = |coordinate: fn((i16, i16)) -> i16| -> Vec<u8> {
        let mut at = 0;
        (0..usize::from(points))
            .flat_map(|i| {
                let to = coordinate(corners[i % 4]);
                let step = to - at;
                at = to;
                step.to_be_bytes()
            })
            .collect()
    };
    glyph.extend(steps(|(x, _)| x));
    glyph.extend(steps(|(_, y)| y));
    glyph
}

#[test]
fn a_glyph_with_an_outline_too_long_to_fill_is_refused() {
    // The glyph of a character the check's line of text doesn't reach, a zigzag inside one em.
    let titillium = skrifa::FontRef::new(bundled::data("titillium-web").unwrap()).unwrap();
    let mut mapped = titillium.charmap().mappings().filter_map(|(c, _)| char::from_u32(c)).filter(|c| !c.is_control());
    assert!(!mapped.by_ref().take(256).any(|c| c == 'Ň'));
    let glyph = titillium.charmap().map('Ň').unwrap().to_u32() as usize;
    let check = |points| {
        let mut glyphs = vec![vec![]; glyph + 1];
        glyphs[glyph] = zigzag(points, 1_000);
        super::font(&FontData::from_owned(truetype(&glyphs)))
    };
    assert!(check(1_000).is_ok());
    assert!(matches!(check(4_000), Err(Refused::TooComplex)));
}

#[test]
fn the_check_lays_a_line_out_in_egui() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let face = skrifa::FontRef::new(titillium).unwrap();
    let mapped = face.charmap().mappings().filter(|(c, _)| char::from_u32(*c).is_some_and(|c| !c.is_control()));
    let sample = 95 + mapped.take(256).count();
    assert_eq!(super::font(&FontData::from_static(titillium)).unwrap().laid_out, sample);
}

#[test]
fn the_check_reads_every_glyph() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    for font in [BUILTIN_SYMBOLS_TTF, titillium] {
        let checked = super::font(&FontData::from_static(font)).unwrap();
        assert!(checked.glyphs > 100);
        assert_eq!((checked.glyphs, checked.outline_errors), (num_glyphs(font), 0));
    }
}

/// Where the outline of egui's font's '&' starts. No other glyph of the font is built from it.
fn ampersand(font: &[u8]) -> usize {
    let face = skrifa::FontRef::new(font).unwrap();
    let amp = face.charmap().map('&').unwrap().to_u32() as usize;
    let long_loca = be_u16(font, table(font, b"head").0 + 50).unwrap() == 1;
    let (loca, glyf) = (table(font, b"loca").0, table(font, b"glyf").0);
    glyf + if long_loca {
        be_u32(font, loca + amp * 4).unwrap() as usize
    } else {
        be_u16(font, loca + amp * 2).unwrap() as usize * 2
    }
}

/// egui's font with the hinting program of its '&' replaced by one that moves the glyph's first
/// point to `px` pixels above the baseline at any size: drawn unhinted, the glyph is as it was.
fn egui_font_with_a_hinted_point_at(px: u16) -> Vec<u8> {
    let mut font = egui_font();
    let at = ampersand(&font);
    let contours = be_u16(&font, at).unwrap() as usize;
    let len_at = at + 10 + 2 * contours;
    let len = be_u16(&font, len_at).unwrap() as usize;
    let [hi, lo] = px.to_be_bytes();
    // SVTCA[y]; PUSHW 0, px, 64.0; MUL (px pixels in 26.6 units); SCFS (point 0 to that height).
    let program = [0x00, 0xBA, 0, 0, hi, lo, 0x10, 0x00, 0x63, 0x48];
    let code = &mut font[len_at + 2..len_at + 2 + len];
    // The rest of the old program becomes SVTCA[y], which moves nothing.
    code.fill(0x00);
    code[..program.len()].copy_from_slice(&program);
    font
}

#[test]
fn a_glyph_is_measured_as_egui_draws_it_hinted() {
    let check = |px| super::font(&FontData::from_owned(egui_font_with_a_hinted_point_at(px)));
    assert!(check(1000).is_ok(), "62.5 times the size of its text");
    assert!(matches!(check(1100), Err(Refused::TooBig(n)) if (68.0..69.0).contains(&n)));
}

/// LodestarSymbols with its em made 0 units: egui panics laying text out in it.
fn symbols_with_no_em() -> Vec<u8> {
    let mut font = BUILTIN_SYMBOLS_TTF.to_vec();
    let head = table(&font, b"head").0;
    font[head + 18..head + 20].copy_from_slice(&[0, 0]);
    font
}

#[test]
fn egui_lays_out_only_a_font_whose_outlines_passed() {
    let data = FontData::from_owned(symbols_with_no_em());
    let egui_alone = |d: &FontData| {
        let budget = super::Budget { start: super::thread_time(), time: super::CHECK_TIME, per_glyph: Duration::ZERO };
        let (laid_out, _) = super::lay_out_sample(d, &skrifa::FontRef::new(d.bytes()).unwrap(), &budget, 0)?;
        Ok(super::Checked { large: Default::default(), heavy: false, laid_out, glyphs: 0, outline_errors: 0 })
    };
    assert!(matches!(super::guarded(&data, egui_alone), Err(Refused::Panicked)));
    assert!(matches!(super::font(&data), Err(Refused::TooBig(_))), "refused before egui gets it");
}

/// A TrueType font made of `tables`.
fn sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort();
    let mut out = vec![0, 1, 0, 0];
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0; 6]);
    let mut data = vec![];
    for (tag, table) in &tables {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((12 + 16 * tables.len() + data.len()) as u32).to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    out.extend(data);
    out
}

/// A TrueType font of `glyphs`, with Titillium Web's metrics and character map and with
/// `hinting_functions`.
fn truetype(glyphs: &[Vec<u8>]) -> Vec<u8> {
    sfnt(truetype_tables(glyphs))
}

/// The tables of `truetype`.
fn truetype_tables(glyphs: &[Vec<u8>]) -> Vec<([u8; 4], Vec<u8>)> {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let copy = |tag: &[u8; 4]| {
        let (at, len) = table(titillium, tag);
        titillium[at..at + len].to_vec()
    };
    let n = glyphs.len() as u16;
    let mut head = copy(b"head");
    head[50..52].copy_from_slice(&1u16.to_be_bytes());
    let mut hhea = copy(b"hhea");
    hhea[34..36].copy_from_slice(&n.to_be_bytes());
    let mut maxp = vec![];
    for word in [1, 0, n, 3, 1, 0, 0, 2, 16, 64, 64, 0, 512, CALL_TO_HINT[0].len() as u16, 0, 0] {
        maxp.extend(word.to_be_bytes());
    }
    let mut glyf = vec![];
    let mut loca = vec![];
    for glyph in glyphs {
        loca.extend((glyf.len() as u32).to_be_bytes());
        glyf.extend(glyph);
        glyf.resize(glyf.len().next_multiple_of(4), 0);
    }
    loca.extend((glyf.len() as u32).to_be_bytes());
    vec![
        (*b"cmap", copy(b"cmap")),
        (*b"fpgm", hinting_functions()),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", [600u16.to_be_bytes(), [0, 0]].concat().repeat(n.into())),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ]
}

/// The hinting program of a glyph that calls function 0 or 1 of `hinting_functions`.
const CALL_TO_HINT: [[u8; 3]; 2] = [[0xB0, 0, 0x2B], [0xB0, 1, 0x2B]];

/// Function 0: a run of SVTCA[y] (moves nothing) and a jump back to its start, until the hinting
/// interpreter's limit stops it, about a million instructions. Function 1: a run of SVTCA[y]
/// alone, `QUICK_RUN` instructions.
fn hinting_functions() -> Vec<u8> {
    const RUN: i16 = 9000;
    let mut fpgm = vec![0xB0, 0, 0x2C];
    fpgm.extend([0; RUN as usize]);
    fpgm.push(0xB8);
    fpgm.extend((-(RUN + 3)).to_be_bytes());
    fpgm.extend([0x1C, 0x2D, 0xB0, 1, 0x2C]);
    fpgm.extend([0; QUICK_RUN]);
    fpgm.push(0x2D);
    fpgm
}

const QUICK_RUN: usize = 4000;

/// A triangle whose hinting program calls `function` of `hinting_functions`. No glyph fails.
fn hinted_triangle(function: usize) -> Vec<u8> {
    let program = CALL_TO_HINT[function];
    let mut glyph = vec![];
    for word in [1, 0, 0, 500, 700, 2, program.len() as i16] {
        glyph.extend(word.to_be_bytes());
    }
    glyph.extend(program);
    glyph.extend([1, 1, 1]);
    for delta in [0i16, 500, -250, 0, 0, 700] {
        glyph.extend(delta.to_be_bytes());
    }
    glyph
}

/// `n` triangles that each take about 10 ms to hint.
fn slow_to_hint(n: u16) -> Vec<u8> {
    truetype(&vec![hinted_triangle(0); n.into()])
}

/// A glyph of one contour of `points` points, all at the origin.
fn dot(points: u16) -> Vec<u8> {
    let mut glyph = vec![];
    for word in [1, 0, 0, 0, 0, points - 1, 0] {
        glyph.extend(word.to_be_bytes());
    }
    let mut left = points;
    while left > 0 {
        let run = left.min(256);
        // On the curve, x and y the same as the point before, repeated.
        glyph.extend(if run == 1 { vec![0x31] } else { vec![0x39, (run - 1) as u8] });
        left -= run;
    }
    glyph
}

/// A glyph made of the glyphs `parts`.
fn made_of(parts: &[u16]) -> Vec<u8> {
    let mut glyph = vec![];
    for word in [-1i16, 0, 0, 0, 0] {
        glyph.extend(word.to_be_bytes());
    }
    for (i, part) in parts.iter().enumerate() {
        let more_follow = if i + 1 < parts.len() { 0x20 } else { 0 };
        glyph.extend((0x02u16 | more_follow).to_be_bytes());
        glyph.extend(part.to_be_bytes());
        glyph.extend([0, 0]);
    }
    glyph
}

/// `leaf` followed by `levels` glyphs, each made of the glyph before it used `times` times.
fn nested(leaf: Vec<u8>, times: u16, levels: u16) -> Vec<u8> {
    let glyphs: Vec<_> =
        std::iter::once(leaf).chain((0..levels).map(|level| made_of(&vec![level; times.into()]))).collect();
    truetype(&glyphs)
}

#[test]
fn a_font_slow_to_draw_is_refused() {
    let limit = Duration::from_millis(200);
    let slow = FontData::from_owned(slow_to_hint(500));
    assert!(sfnt_looks_valid(slow.bytes()));
    assert!(matches!(super::within(&slow, limit, Duration::ZERO), Err(Refused::TooSlow)));
    assert!(super::within(&FontData::from_owned(egui_font()), limit, Duration::ZERO).is_ok());

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("slow.ttf"), slow.bytes()).unwrap();
    std::fs::write(dir.path().join("b.ttf"), egui_font()).unwrap();
    let a = theme_naming("A", dir.path(), &[("regular", "slow.ttf".into())]);
    let b = theme_naming("B", dir.path(), &[("regular", "b.ttf".into())]);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    reg.check = Arc::new(move |d: &FontData| super::within(d, limit, Duration::ZERO));
    settle(&mut reg, &ctx, &[&a, &b], &[None]);
    assert_eq!(reg.family(&a, None), FontFamily::Proportional);
    assert_eq!(reg.family(&b, None), named("B:regular"));
}

#[test]
fn a_font_slow_for_its_number_of_glyphs_is_refused() {
    // 200 glyphs that take 4-10 ms each to hint, about two seconds in all: nearly four times the
    // 0.52 s they are allowed, so a computer up to four times faster still refuses them. egui
    // would take up to two seconds to draw one line in it.
    assert!(matches!(super::font(&FontData::from_owned(slow_to_hint(200))), Err(Refused::TooSlow)));
}

#[test]
fn a_check_has_time_for_each_glyph_it_outlines() {
    // 40 glyphs of about 10 ms each: far over 100 ms, far under 100 ms a glyph.
    let ms = Duration::from_millis(1);
    assert!(super::within(&FontData::from_owned(slow_to_hint(40)), 100 * ms, 100 * ms).is_ok());
}

#[test]
fn a_font_of_many_glyphs_quick_to_draw_passes() {
    // 60,000 glyphs of about 16 us each in the release profile: about a second in all, twice the
    // time a check may take besides its glyphs, and a sixth of the time it may take for each
    // glyph. Built without link-time optimisation they take about 50 us each, half that time.
    let font = FontData::from_owned(truetype(&vec![hinted_triangle(1); 60_000]));
    assert!(super::font(&font).is_ok());
}

/// The processor time this thread had when it started `time` of work.
fn busy_for(time: Duration) -> Duration {
    let start = super::thread_time();
    while super::thread_time() - start < time {}
    start
}

#[test]
fn the_time_a_check_may_take_grows_with_its_glyphs() {
    assert_eq!((super::CHECK_TIME, super::GLYPH_TIME), (Duration::from_millis(500), Duration::from_micros(100)));
    let ms = Duration::from_millis(1);
    let budget = super::Budget { start: busy_for(2 * ms), time: ms, per_glyph: ms };
    assert!(matches!(budget.check(0), Err(Refused::TooSlow)));
    assert!(budget.check(100).is_ok(), "101 ms for 100 glyphs");
}

#[test]
fn each_step_of_the_check_keeps_to_the_time_limit() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let font = skrifa::FontRef::new(titillium).unwrap();
    let start = busy_for(Duration::from_millis(1));
    let spent = super::Budget { start, time: Duration::ZERO, per_glyph: Duration::ZERO };
    let count = super::glyph_count(&font).unwrap();
    assert!(matches!(super::outline_every_glyph(&font, count, &spent), Err(Refused::TooSlow)));
    let laid_out = super::lay_out_sample(&FontData::from_static(titillium), &font, &spent, 0);
    assert!(matches!(laid_out, Err(Refused::TooSlow)));
}

#[test]
fn one_glyph_slow_to_draw_refuses_its_font() {
    // After 20,000 empty glyphs, a glyph of 40 parts that take 4-10 ms each to hint: 0.2-0.4 s,
    // well within the time the check may take, but egui would take as long again each time it
    // draws that glyph at a new size.
    let mut glyphs = vec![vec![]; 20_000];
    glyphs.extend([hinted_triangle(0), made_of(&[20_000; 40])]);
    assert!(matches!(super::font(&FontData::from_owned(truetype(&glyphs))), Err(Refused::TooSlow)));
}

/// The most glyphs drawing any one glyph of `font` reads.
fn most_parts(font: &[u8]) -> u32 {
    let font = skrifa::FontRef::new(font).unwrap();
    super::most_parts(&font, super::glyph_count(&font).unwrap())
}

#[test]
fn a_glyph_drawn_from_too_many_glyphs_is_refused() {
    let parts = |times, levels| most_parts(&nested(dot(1), times, levels));
    assert_eq!(parts(2, 3), 15);
    assert_eq!(parts(255, 1), super::MAX_GLYPH_PARTS);
    let check = |times, levels| super::font(&FontData::from_owned(nested(dot(1), times, levels)));
    assert!(check(255, 1).is_ok());
    assert!(matches!(check(256, 1), Err(Refused::TooComplex)));
    // The reader would read the last glyph's parts a trillion times; the count reads each once.
    assert!(matches!(check(1024, 4), Err(Refused::TooComplex)));
}

#[test]
fn a_glyph_made_of_itself_is_left_out_alone() {
    // The reader gives up on such a glyph once its parts nest 32 deep, having read the parts
    // before it again at each level: 32 times 200 glyphs for the second one here.
    let around_itself = [vec![0; 200], vec![1]].concat();
    for (glyph, parts) in [(made_of(&[1]), 1), (made_of(&around_itself), 201)] {
        let font = truetype(&[dot(1), glyph]);
        assert_eq!(most_parts(&font), parts);
        let checked = super::font(&FontData::from_owned(font)).expect("only that glyph is left out");
        assert_eq!(checked.outline_errors, 1);
    }
}

#[test]
fn a_glyph_too_big_to_draw_is_refused_before_it_is_drawn() {
    // A glyph of 65,535 points used once, then 64 times: about 4 million points, which the
    // reader refuses only after it has set aside about 40 MB for them.
    let check = |times| super::font(&FontData::from_owned(nested(dot(u16::MAX), times, 1)));
    assert!(check(1).is_ok());
    assert!(matches!(check(64), Err(Refused::TooComplex)));
}

#[test]
fn a_font_of_variable_composites_is_refused() {
    let mut tables = truetype_tables(&[dot(1)]);
    assert!(super::font(&FontData::from_owned(sfnt(tables.clone()))).is_ok());
    // A VARC table of no glyphs: its coverage, right after the header, is empty.
    let varc = [[0, 1, 0, 0], 24u32.to_be_bytes(), [0; 4], [0; 4], [0; 4], [0; 4], [0, 1, 0, 0]].concat();
    tables.push((*b"VARC", varc));
    let font = sfnt(tables);
    let format = skrifa::FontRef::new(&font).unwrap().outline_glyphs().format();
    assert_eq!(format, Some(skrifa::outline::OutlineGlyphFormat::Varc), "the reader draws it from VARC");
    assert!(matches!(super::font(&FontData::from_owned(font)), Err(Refused::TooComplex)));
}

/// A CFF INDEX of `items`.
fn cff_index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut index = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return index;
    }
    index.push(4);
    let mut end = 1u32;
    index.extend(end.to_be_bytes());
    for item in items {
        end += item.len() as u32;
        index.extend(end.to_be_bytes());
    }
    index.extend(items.concat());
    index
}

/// A CFF2 INDEX of `items`: a CFF INDEX with a 32-bit count.
fn cff2_index(items: &[Vec<u8>]) -> Vec<u8> {
    [(items.len() as u32).to_be_bytes().to_vec(), cff_index(items)[2..].to_vec()].concat()
}

/// A CFF DICT entry: `operands`, each as a 32-bit number, then `operator`.
fn cff_entry(operands: &[usize], operator: &[u8]) -> Vec<u8> {
    let mut entry: Vec<u8> = operands.iter().flat_map(|&n| [&[29][..], &(n as i32).to_be_bytes()].concat()).collect();
    entry.extend(operator);
    entry
}

/// An OpenType font of `n` glyphs drawn by the CFF or CFF2 tables `cff` (tag and table), with
/// Titillium Web's metrics and character map.
fn cff_opentype(cff: Vec<([u8; 4], Vec<u8>)>, n: u16) -> Vec<u8> {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let copy = |tag: &[u8; 4]| {
        let (at, len) = table(titillium, tag);
        titillium[at..at + len].to_vec()
    };
    let mut hhea = copy(b"hhea");
    hhea[34..36].copy_from_slice(&n.to_be_bytes());
    let maxp = [0x0000_5000u32.to_be_bytes().to_vec(), n.to_be_bytes().to_vec()].concat();
    let mut tables = vec![
        (*b"cmap", copy(b"cmap")),
        (*b"head", copy(b"head")),
        (*b"hhea", hhea),
        (*b"hmtx", [600u16.to_be_bytes(), [0, 0]].concat().repeat(n.into())),
        (*b"maxp", maxp),
    ];
    tables.extend(cff);
    sfnt(tables)
}

/// An OpenType font whose glyphs are drawn by the CFF `programs`, which may call the local
/// subroutines `subrs` and the global ones `global_subrs`.
fn cff_font(programs: &[Vec<u8>], subrs: &[Vec<u8>], global_subrs: &[Vec<u8>]) -> Vec<u8> {
    cff_opentype(vec![(*b"CFF ", cff_table(&[], programs, subrs, global_subrs))], programs.len() as u16)
}

/// The CFF table of `cff_font`, with the DICT entries `top_first` first in its Top DICT.
fn cff_table(top_first: &[u8], programs: &[Vec<u8>], subrs: &[Vec<u8>], global_subrs: &[Vec<u8>]) -> Vec<u8> {
    // The local subroutines start right after the Private DICT, which is one entry long.
    let private = cff_entry(&[cff_entry(&[0], &[19]).len()], &[19]);
    let before = [vec![1, 0, 4, 4], cff_index(&[b"T".to_vec()])].concat();
    let after_top = [cff_index(&[]), cff_index(global_subrs)].concat();
    let top_len = cff_index(&[[top_first, &cff_entry(&[0], &[17]), &cff_entry(&[0, 0], &[18])].concat()]).len();
    let programs_at = before.len() + top_len + after_top.len();
    let private_at = programs_at + cff_index(programs).len();
    let top = [top_first, &cff_entry(&[programs_at], &[17]), &cff_entry(&[private.len(), private_at], &[18])].concat();
    [before, cff_index(&[top]), after_top, cff_index(programs), private, cff_index(subrs)].concat()
}

/// An OpenType font whose glyphs are drawn by the CFF2 `programs`, which may call the global
/// subroutines `global_subrs`. Its one Font DICT has an empty Private DICT.
fn cff2_font(programs: &[Vec<u8>], global_subrs: &[Vec<u8>]) -> Vec<u8> {
    cff_opentype(vec![(*b"CFF2", cff2_table(&[], programs, global_subrs, None))], programs.len() as u16)
}

/// The CFF2 table of `cff2_font`, with the DICT entries `top_first` first in its Top DICT and the
/// variation store `var_store`, if any, at its end.
fn cff2_table(top_first: &[u8], programs: &[Vec<u8>], global_subrs: &[Vec<u8>], var_store: Option<&[u8]>) -> Vec<u8> {
    const FONT_DICTS: [u8; 2] = [12, 36];
    const VAR_STORE: u8 = 24;
    let var_store_entry = |at| var_store.map_or(vec![], |_| cff_entry(&[at], &[VAR_STORE]));
    let top_len =
        [top_first, &cff_entry(&[0], &[17]), &cff_entry(&[0], &FONT_DICTS), &var_store_entry(0)].concat().len();
    let programs_at = 5 + top_len + cff2_index(global_subrs).len();
    let font_dicts_at = programs_at + cff2_index(programs).len();
    // The empty Private DICT and the variation store both start at the end of the Font DICTs.
    let private_at = font_dicts_at + cff2_index(&[cff_entry(&[0, 0], &[18])]).len();
    let top = [
        top_first,
        &cff_entry(&[programs_at], &[17]),
        &cff_entry(&[font_dicts_at], &FONT_DICTS),
        &var_store_entry(private_at),
    ]
    .concat();
    let header = [vec![2, 0, 5], (top.len() as u16).to_be_bytes().to_vec()].concat();
    let font_dicts = cff2_index(&[cff_entry(&[0, private_at], &[18])]);
    // The variation store's length comes first.
    let var_store = var_store.map_or(vec![], |store| [&(store.len() as u16).to_be_bytes(), store].concat());
    [header, top, cff2_index(global_subrs), cff2_index(programs), font_dicts, var_store].concat()
}

const CALLSUBR: u8 = 10;
const CALLGSUBR: u8 = 29;

/// A CFF font of one glyph that calls subroutine `levels` with `call`, which calls subroutine
/// `levels` - 1 `times` times, and so on down to subroutine 0, which returns at once.
fn cff_calling(call: u8, times: usize, levels: u8) -> Vec<u8> {
    let (program, subrs) = calling(call, times, levels);
    if call == CALLSUBR { cff_font(&[program], &subrs, &[]) } else { cff_font(&[program], &[], &subrs) }
}

/// The program and subroutines of `cff_calling`.
fn calling(call: u8, times: usize, levels: u8) -> (Vec<u8>, Vec<Vec<u8>>) {
    // Subroutine k is written k + 32: k less the bias of a short list of subroutines (107), then
    // with 139 added. 11 is return, 14 endchar.
    let subrs = (0..=levels).map(|k| [[k + 31, call].repeat(if k == 0 { 0 } else { times }), vec![11]].concat());
    (vec![levels + 32, call, 14], subrs.collect())
}

#[test]
fn a_cff_glyph_that_runs_too_much_program_is_refused() {
    for call in [CALLSUBR, CALLGSUBR] {
        let check = |times, levels| super::font(&FontData::from_owned(cff_calling(call, times, levels)));
        assert!(check(1000, 1).is_ok());
        // Subroutine 2 runs subroutine 1, 2 KB, a thousand times: refused once a megabyte has
        // run. Four levels would run for days.
        assert!(matches!(check(1000, 2), Err(Refused::TooComplex)));
        assert!(matches!(check(1000, 4), Err(Refused::TooComplex)));
    }
}

/// `cff_calling` for a CFF2 font, with global subroutines: CFF2 programs end where their bytes
/// do, with no return or endchar.
fn cff2_calling(times: usize, levels: u8) -> Vec<u8> {
    let subrs: Vec<_> = (0..=levels).map(|k| [k + 31, CALLGSUBR].repeat(if k == 0 { 0 } else { times })).collect();
    cff2_font(&[vec![levels + 32, CALLGSUBR]], &subrs)
}

#[test]
fn a_cff2_glyph_that_runs_too_much_program_is_refused() {
    let check = |times, levels| super::font(&FontData::from_owned(cff2_calling(times, levels)));
    assert!(check(1000, 1).is_ok());
    assert!(matches!(check(1000, 2), Err(Refused::TooComplex)));
    assert!(matches!(check(1000, 4), Err(Refused::TooComplex)));
}

#[test]
fn a_cff_font_whose_programs_cannot_be_measured_is_refused() {
    let check = |cff| super::font(&FontData::from_owned(cff_opentype(vec![(*b"CFF ", cff)], 1)));
    let endchar = [vec![14]];
    assert!(check(cff_table(&[], &endchar, &[], &[])).is_ok());
    // A Top DICT that names a character collection (ROS) but no Font DICTs: the reader draws
    // the glyphs with the Top DICT's Private DICT, but the meter can't open the font.
    let ros = cff_entry(&[391, 392, 0], &[12, 30]);
    assert!(matches!(check(cff_table(&ros, &endchar, &[], &[])), Err(Refused::TooComplex)));
}

#[test]
fn a_cff_glyph_whose_program_cannot_be_measured_refuses_its_font() {
    let check = |cff| super::font(&FontData::from_owned(cff_opentype(vec![cff], 1)));
    let (program, subrs) = calling(CALLSUBR, 1000, 2);
    // An FDArray of no Font DICTs: to the meter a CID font with no Font DICT for the glyph, to
    // the reader a font drawn with the Top DICT's Private DICT, whose subroutines run 2 MB of
    // program here. The String INDEX and the global subroutines, both empty, come right before
    // the programs.
    let programs = [program];
    let with_fd_array = |at| cff_table(&cff_entry(&[at], &[12, 36]), &programs, &subrs, &[]);
    let index = cff_index(&programs);
    let programs_at = with_fd_array(0).windows(index.len()).position(|w| w == index).unwrap();
    let no_font_dicts = (*b"CFF ", with_fd_array(programs_at - 2));
    assert!(drawn(&cff_opentype(vec![no_font_dicts.clone()], 1), 0));
    assert!(matches!(check(no_font_dicts), Err(Refused::TooComplex)));
    // Local subroutines whose INDEX, the table's last part, is cut short: a count of one, and
    // nothing after it.
    let mut cut = cff_table(&[], &[vec![14]], &[], &[]);
    *cut.last_mut().unwrap() = 1;
    assert!(matches!(check((*b"CFF ", cut)), Err(Refused::TooComplex)));
    // A variation store with no variation data, so no blend for the glyph's program: format 1,
    // its region list at 8, no data, then the region list of no axes and no regions.
    let store = [vec![0, 1], 8u32.to_be_bytes().to_vec(), vec![0; 6]].concat();
    let cff2 = cff2_table(&[], &[vec![]], &[], Some(&store));
    assert!(matches!(check((*b"CFF2", cff2)), Err(Refused::TooComplex)));
}

#[test]
fn the_cff_program_meter_reads_the_table_the_reader_draws() {
    // A CFF2 table whose Top DICT starts with a blend, which has nothing to blend there: the
    // reader gives up on that table and draws the CFF one, whose glyph runs 2 MB of program.
    // The meter's reader skips the blend and could open either table.
    const BLEND: u8 = 23;
    let (program, subrs) = calling(CALLSUBR, 1000, 2);
    let cff = cff_table(&[], &[program], &subrs, &[]);
    let font = cff_opentype(vec![(*b"CFF ", cff), (*b"CFF2", cff2_table(&[BLEND], &[vec![]], &[], None))], 1);
    let format = skrifa::FontRef::new(&font).unwrap().outline_glyphs().format();
    assert_eq!(format, Some(skrifa::outline::OutlineGlyphFormat::Cff));
    assert!(matches!(super::font(&FontData::from_owned(font)), Err(Refused::TooComplex)));
}

#[test]
fn a_cff_glyph_with_no_program_is_left_out_alone() {
    // The font counts two glyphs but has a program for the first only.
    let font = counting_glyphs(cff_font(&[vec![14]], &[], &[]), 2);
    assert!(!drawn(&font, 1));
    assert_eq!(super::font(&FontData::from_owned(font)).expect("only that glyph is left out").outline_errors, 1);
}

#[test]
fn a_cff_glyph_whose_program_cannot_be_read_is_left_out_alone() {
    // Three programs whose middle two offsets are swapped, so the second program ends before
    // it starts.
    let programs = vec![vec![14]; 3];
    let mut font = cff_font(&programs, &[], &[]);
    let index = cff_index(&programs);
    let at = font.windows(index.len()).position(|w| w == index).unwrap();
    font[at + 7..at + 15].copy_from_slice(&[0, 0, 0, 3, 0, 0, 0, 2]);
    assert!(drawn(&font, 0) && drawn(&font, 2));
    assert!(!drawn(&font, 1));
    assert_eq!(super::font(&FontData::from_owned(font)).expect("only that glyph is left out").outline_errors, 1);
}

#[test]
fn a_cff_glyph_with_an_accent_runs_the_programs_of_both() {
    // Glyphs 34 and 35 ('A' and 'B' in the standard character set) draw `lines` lines, 3 bytes
    // each; glyph 36 draws 'A' with 'B' as its accent.
    let accented = |lines| {
        let mut glyphs = vec![vec![14]; 34];
        // rmoveto 0 0, then rlineto 0 0 `lines` times, then endchar.
        let letter = [vec![139, 139, 21], [139, 139, 5].repeat(lines), vec![14]].concat();
        // endchar 0 0 'A' 'B'.
        glyphs.extend([letter.clone(), letter, vec![139, 139, 65 + 139, 66 + 139, 14]]);
        super::font(&FontData::from_owned(cff_font(&glyphs, &[], &[])))
    };
    assert!(accented(100_000).is_ok());
    assert!(matches!(accented(200_000), Err(Refused::TooComplex)), "1.2 MB for glyph 36");
}

/// `font` with its `maxp` table counting `count` glyphs.
fn counting_glyphs(mut font: Vec<u8>, count: u16) -> Vec<u8> {
    let at = table(&font, b"maxp").0 + 4;
    font[at..at + 2].copy_from_slice(&count.to_be_bytes());
    font
}

/// Whether the reader draws `glyph` of `font`.
fn drawn(font: &[u8], glyph: u32) -> bool {
    use skrifa::instance::{LocationRef, Size};
    let font = skrifa::FontRef::new(font).unwrap();
    let settings = skrifa::outline::DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    let mut pen = skrifa::outline::pen::ControlBoundsPen::default();
    font.outline_glyphs().get(skrifa::GlyphId::new(glyph)).is_some_and(|o| o.draw(settings, &mut pen).is_ok())
}

#[test]
fn a_font_with_glyphs_past_its_count_is_refused() {
    // Two glyphs, of which the font counts one: the reader draws the other all the same, and
    // egui asks for it when the character map names it, so the check has to measure it.
    let endchar = vec![14];
    let fonts = [
        truetype(&[dot(1), dot(1)]),
        cff_font(&[endchar.clone(), endchar], &[], &[]),
        cff2_font(&[vec![], vec![]], &[]),
    ];
    for font in fonts {
        assert!(super::font(&FontData::from_owned(font.clone())).is_ok());
        let past = counting_glyphs(font, 1);
        assert!(drawn(&past, 1));
        assert!(matches!(super::font(&FontData::from_owned(past)), Err(Refused::TooComplex)));
    }
}

#[test]
fn a_loca_table_padded_past_the_glyph_count_is_let_through() {
    // Titillium's short `loca` table, its length in the table directory padded by one entry: an
    // entry past the count that gives no glyph data, so the reader draws nothing more.
    let mut font = bundled::data("titillium-web").expect("this build bundles Titillium Web").to_vec();
    let (_, len) = table(&font, b"loca");
    assert_eq!(len, 2 * (num_glyphs(&font) as usize + 1), "one entry for each glyph, and its end");
    let record = (0..be_u16(&font, 4).unwrap() as usize).map(|i| 12 + 16 * i).find(|r| &font[*r..r + 4] == b"loca");
    let record = record.unwrap();
    font[record + 12..record + 16].copy_from_slice(&(len as u32 + 2).to_be_bytes());
    assert!(!drawn(&font, num_glyphs(&font)));
    assert!(super::font(&FontData::from_owned(font)).is_ok());
}

#[test]
fn a_font_with_one_broken_outline_still_loads() {
    let mut font = egui_font();
    let at = ampersand(&font);
    // One contour whose last point lies far past the glyph's bytes.
    font[at..at + 2].copy_from_slice(&1u16.to_be_bytes());
    font[at + 10..at + 12].copy_from_slice(&0xFFF0u16.to_be_bytes());
    let checked = super::font(&FontData::from_owned(font.clone())).unwrap();
    assert_eq!((checked.glyphs, checked.outline_errors), (num_glyphs(&font), 1));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttf"), &font).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttf".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None]);
    assert_eq!(reg.family(&t, None), FontFamily::Name("T:regular".into()));
}

#[test]
fn only_theme_folder_fonts_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("T.ttf"), egui_font()).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("builtin:titillium-web".into());
    f.fonts.bold = Some("system:sans".into());
    f.fonts.title = Some("T.ttf".into());
    let t = theme("T", f, dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    let (check, calls) = counting();
    reg.check = check;
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold"), Some("title")]);
    assert_eq!(reg.family(&t, None), FontFamily::Name("T:regular".into()));
    assert_eq!(reg.family(&t, Some("title")), FontFamily::Name("T:title".into()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_shared_font_file_is_checked_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttf"), egui_font()).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttf".into());
    let (a, b) = (theme("A", f.clone(), dir.path()), theme("B", f, dir.path()));
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    let (check, calls) = counting();
    reg.check = check;
    settle(&mut reg, &ctx, &[&a, &b], &[None]);
    assert_eq!(reg.family(&a, None), FontFamily::Name("A:regular".into()));
    assert_eq!(reg.family(&b, None), FontFamily::Name("B:regular".into()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_theme_with_the_same_fonts_is_not_loaded_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttf"), egui_font()).unwrap();
    std::fs::write(dir.path().join("B.ttf"), egui_font()).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttf".into());
    let t = theme("T", f.clone(), dir.path());
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    let (check, calls) = counting();
    reg.check = check;
    settle(&mut reg, &ctx, &[&t], &[None]);
    // The creator hands over a new theme value with every edit.
    let edited = theme("T", f.clone(), dir.path());
    frame(&mut reg, &ctx, &[&edited], &[None]);
    assert!(reg.outstanding.is_empty(), "the same fonts make no job");
    f.fonts.bold = Some("B.ttf".into());
    let bold = theme("T", f, dir.path());
    frame(&mut reg, &ctx, &[&bold], &[None]);
    assert_eq!(reg.outstanding.len(), 1, "a new font makes one");
    settle(&mut reg, &ctx, &[&bold], &[None, Some("bold")]);
    assert_eq!(reg.family(&bold, Some("bold")), FontFamily::Name("T:bold".into()));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_font_file_named_again_later_is_checked_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("R.ttf"), egui_font()).unwrap();
    let mut f = ThemeFile::default();
    f.fonts.regular = Some("R.ttf".into());
    let (a, b) = (theme("A", f.clone(), dir.path()), theme("B", f, dir.path()));
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    let (check, calls) = counting();
    reg.check = check;
    settle(&mut reg, &ctx, &[&a], &[None]);
    settle(&mut reg, &ctx, &[&a, &b], &[None]);
    assert_eq!(reg.family(&b, None), FontFamily::Name("B:regular".into()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

const MB_40: u64 = 41_943_040;

#[test]
fn font_limits_are_40_mb_60_files_100_mb() {
    assert_eq!(MAX_FONT_BYTES, 41_943_040);
    assert_eq!(MAX_THEME_FONT_FILES, 60);
    assert_eq!(MAX_THEME_FONT_BYTES, 104_857_600);
}

#[test]
fn caps_keep_sixty_files() {
    let files: Vec<u32> = (0..61).collect();
    let mut asked = 0;
    let fits = caps(&files, |_| {
        asked += 1;
        Some(1024)
    });
    assert_eq!(fits[..60], [Fit::Kept; 60]);
    assert_eq!(fits[60], Fit::Past);
    assert_eq!(asked, 60, "no file is looked at once sixty are kept");
}

#[test]
fn caps_keep_100_mb() {
    assert_eq!(caps(&[1, 2, 3], |_| Some(MB_40)), [Fit::Kept, Fit::Kept, Fit::Past]);
    // A smaller file after one past the total still fits.
    assert_eq!(
        caps(&[1, 2, 3, 4], |f| Some(if *f == 4 { 1024 } else { MB_40 })),
        [Fit::Kept, Fit::Kept, Fit::Past, Fit::Kept]
    );
}

#[test]
fn caps_refuse_one_file_over_40_mb() {
    let sizes = [Some(MB_40), Some(MB_40 + 1), None, Some(1024)];
    assert_eq!(caps(&[0, 1, 2, 3], |f| sizes[*f]), [Fit::Kept, Fit::Refused, Fit::Refused, Fit::Kept]);
    // Refused files don't count: sixty more are kept after one.
    let files: Vec<u64> = (0..61).collect();
    let fits = caps(&files, |f| Some(if *f == 0 { MB_40 + 1 } else { 1024 }));
    assert_eq!(fits[0], Fit::Refused);
    assert_eq!(fits[1..], [Fit::Kept; 60]);
}

#[test]
fn caps_count_a_file_once() {
    let mut asked = 0;
    let fits = caps(&["a", "a", "b", "c"], |f| {
        asked += 1;
        Some(if *f == "c" { 10 * 1024 * 1024 } else { MB_40 })
    });
    assert_eq!(fits, [Fit::Kept; 4]);
    assert_eq!(asked, 3);
    let files: Vec<String> = (0..60).map(|i| format!("f{i}")).chain(["f0".into(), "f60".into()]).collect();
    let fits = caps(&files, |_| Some(1024));
    assert_eq!(fits[60], Fit::Kept, "named again");
    assert_eq!(fits[61], Fit::Past);
}

/// A theme with its folder at `dir`, its `[fonts]` naming `fonts` (name, file).
fn theme_naming(key: &str, dir: &Path, fonts: &[(&str, String)]) -> Theme {
    let mut f = ThemeFile::default();
    for (name, file) in fonts {
        match *name {
            "regular" => f.fonts.regular = Some(file.clone()),
            "bold" => f.fonts.bold = Some(file.clone()),
            "title" => f.fonts.title = Some(file.clone()),
            _ => {
                f.fonts.extra.insert(name.to_string(), file.clone());
            }
        }
    }
    theme(key, f, dir)
}

fn named(fam: &str) -> FontFamily {
    FontFamily::Name(fam.into())
}

#[test]
fn sixty_one_font_files_load_sixty() {
    let dir = tempfile::tempdir().unwrap();
    let mut fonts = vec![("regular".to_string(), "f00.ttf".to_string())];
    for i in 0..61 {
        std::fs::write(dir.path().join(format!("f{i:02}.ttf")), egui_font()).unwrap();
        if i > 0 {
            fonts.push((format!("x{i:02}"), format!("f{i:02}.ttf")));
        }
    }
    let fonts: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let t = theme_naming("T", dir.path(), &fonts);
    let refs: Vec<Option<&str>> = fonts.iter().map(|(n, _)| Some(*n)).collect();
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &refs);
    assert_eq!(reg.family(&t, None), named("T:regular"));
    for i in 1..60 {
        assert_eq!(reg.family(&t, Some(&format!("x{i:02}"))), named(&format!("T:x{i:02}")));
    }
    assert_eq!(reg.family(&t, Some("x60")), named("T:regular"), "the 61st file falls back");
    assert_eq!(reg.active["T"].len(), 60);
}

/// egui's font padded with zeros to `len` bytes (sparse: takes no room on disk).
fn padded_font(path: &Path, len: u64) {
    let mut file = std::fs::File::create(path).unwrap();
    std::io::Write::write_all(&mut file, &egui_font()).unwrap();
    file.set_len(len).unwrap();
}

#[test]
fn a_font_file_over_40_mb_draws_in_the_regular_font() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("r.ttf"), egui_font()).unwrap();
    padded_font(&dir.path().join("b.ttf"), MB_40 + 1);
    let t = theme_naming("T", dir.path(), &[("regular", "r.ttf".into()), ("bold", "b.ttf".into())]);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold")]);
    assert_eq!(reg.family(&t, Some("bold")), named("T:regular"));
    assert!(matches!(reg.ready.get(&FontSource::File(dir.path().join("b.ttf")).key()), Some(None)));
}

#[test]
fn a_theme_font_file_over_40_mb_is_not_read_whatever_size_was_counted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.ttf");
    padded_font(&path, MB_40 + 1);
    let check: Checker = Arc::new(super::font);
    assert!(load(&FontSource::File(path), Some(MB_40 + 1), &check).is_none());
}

#[test]
fn the_limits_send_the_sizes_of_the_files_they_keep_only() {
    let dir = tempfile::tempdir().unwrap();
    padded_font(&dir.path().join("o.ttf"), MB_40 + 1);
    for name in ["a.ttf", "b.ttf", "c.ttf"] {
        padded_font(&dir.path().join(name), MB_40);
    }
    let file = |name: &str| {
        let src = FontSource::File(dir.path().join(name));
        (src.key(), src)
    };
    let sources = ["o.ttf", "a.ttf", "b.ttf", "c.ttf"].map(file);
    let job = Job { theme: "T".into(), folder: None, serial: 1, sources: sources.clone().into() };
    let (tx, rx) = unbounded();
    let (job, sizes) = answer(job, &mut HashSet::new(), &tx).unwrap();
    let kept = HashMap::from([(sources[1].0.clone(), MB_40), (sources[2].0.clone(), MB_40)]);
    assert_eq!(sizes, kept, "o.ttf is over 40 MB, c.ttf past 100 MB");
    assert!(matches!(rx.try_recv(), Ok(Msg::Kept { sizes, .. }) if sizes == kept));
    assert_eq!(job.sources.len(), 3, "c.ttf is left out");
}

#[test]
fn three_40_mb_fonts_load_two() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["r.ttf", "b.ttf", "t.ttf"] {
        padded_font(&dir.path().join(name), MB_40);
    }
    let t = theme_naming(
        "T",
        dir.path(),
        &[("regular", "r.ttf".into()), ("bold", "b.ttf".into()), ("title", "t.ttf".into())],
    );
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold"), Some("title")]);
    assert_eq!(reg.family(&t, None), named("T:regular"));
    assert_eq!(reg.family(&t, Some("bold")), named("T:bold"));
    assert_eq!(reg.family(&t, Some("title")), named("T:regular"), "past 100 MB: the theme's regular face");
    assert!(!reg.ready.contains_key(&FontSource::File(dir.path().join("t.ttf")).key()), "never read");
}

#[test]
fn regular_bold_title_count_first() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("r.ttf"), egui_font()).unwrap();
    let mut fonts = vec![("regular".to_string(), "r.ttf".to_string())];
    for i in 0..60 {
        std::fs::write(dir.path().join(format!("a{i:02}.ttf")), egui_font()).unwrap();
        fonts.push((format!("a{i:02}"), format!("a{i:02}.ttf")));
    }
    let fonts: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let t = theme_naming("T", dir.path(), &fonts);
    let refs: Vec<Option<&str>> = fonts.iter().map(|(n, _)| Some(*n)).collect();
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &refs);
    assert_eq!(reg.family(&t, None), named("T:regular"));
    assert_eq!(reg.family(&t, Some("a58")), named("T:a58"));
    assert_eq!(reg.family(&t, Some("a59")), named("T:regular"), "the last name is the one past the limit");
}

#[test]
fn a_theme_under_the_caps_loads_every_font() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["r.ttf", "b.ttf", "t.ttf", "x.ttf", "e.ttf"] {
        std::fs::write(dir.path().join(name), egui_font()).unwrap();
    }
    let file = ThemeFile::parse(
        r#"
[fonts]
regular = "r.ttf"
bold = "b.ttf"
title = "t.ttf"
x = "x.ttf"
[[games.elements]]
type = "text"
text = "y"
style = { font = "e.ttf" }
"#,
    )
    .unwrap();
    let t = theme("T", file, dir.path());
    let refs = [None, Some("bold"), Some("title"), Some("x"), Some("e.ttf")];
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &refs);
    for (r, fam) in refs.iter().zip(["T:regular", "T:bold", "T:title", "T:x", "T:e.ttf"]) {
        assert_eq!(reg.family(&t, *r), named(fam));
    }
}

#[test]
fn a_font_past_one_themes_cap_stays_off_there() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("F.ttf"), egui_font()).unwrap();
    let mut fonts = vec![("regular".to_string(), "f00.ttf".to_string())];
    for i in 0..60 {
        std::fs::write(dir.path().join(format!("f{i:02}.ttf")), egui_font()).unwrap();
        if i > 0 {
            fonts.push((format!("x{i:02}"), format!("f{i:02}.ttf")));
        }
    }
    fonts.push(("z".into(), "F.ttf".into()));
    let fonts: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let a = theme_naming("A", dir.path(), &[("regular", "F.ttf".into())]);
    let b = theme_naming("B", dir.path(), &fonts);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&a], &[None]);
    assert_eq!(reg.family(&a, None), named("A:regular"));
    settle_watching(&mut reg, &ctx, &[&a, &b], &[None, Some("z")], |reg| {
        assert_ne!(reg.family(&b, Some("z")), named("B:z"), "past B's limit in every frame");
    });
    assert_eq!(reg.family(&a, None), named("A:regular"));
    assert_eq!(reg.family(&b, Some("z")), named("B:regular"));
    assert_eq!(reg.family(&b, Some("x59")), named("B:x59"));
}

#[test]
fn themes_take_turns_loading_their_fonts() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.ttf"), egui_font()).unwrap();
    std::fs::write(dir.path().join("s.ttf"), BUILTIN_SYMBOLS_TTF).unwrap();
    std::fs::write(dir.path().join("t.ttf"), titillium).unwrap();
    let a = theme_naming("A", dir.path(), &[("regular", "a.ttf".into()), ("bold", "s.ttf".into())]);
    let b = theme_naming("B", dir.path(), &[("regular", "t.ttf".into())]);
    let (go, wait) = crossbeam_channel::bounded(1);
    let order = Arc::new(std::sync::Mutex::new(vec![]));
    let seen = order.clone();
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    reg.check = Arc::new(move |d: &FontData| {
        // The first check waits until both themes have asked for their fonts.
        if seen.lock().unwrap().is_empty() {
            wait.recv().unwrap();
        }
        seen.lock().unwrap().push(d.bytes().len());
        super::font(d)
    });
    frame(&mut reg, &ctx, &[&a, &b], &[None]);
    go.send(()).unwrap();
    settle(&mut reg, &ctx, &[&a, &b], &[None, Some("bold")]);
    assert_eq!(reg.family(&a, Some("bold")), named("A:bold"));
    let (a1, b1, a2) = (egui_font().len(), titillium.len(), BUILTIN_SYMBOLS_TTF.len());
    assert_eq!(*order.lock().unwrap(), [a1, b1, a2], "B's font is loaded before A's second one");
}

#[test]
fn a_font_file_is_read_only_as_far_as_it_was_counted() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["r.ttf", "b.ttf", "t.ttf"] {
        std::fs::write(dir.path().join(name), egui_font()).unwrap();
    }
    let t = theme_naming(
        "T",
        dir.path(),
        &[("regular", "r.ttf".into()), ("bold", "b.ttf".into()), ("title", "t.ttf".into())],
    );
    // Gone after the theme's folder was read.
    std::fs::remove_file(dir.path().join("t.ttf")).unwrap();
    let (entered, checking) = crossbeam_channel::bounded(1);
    let (go, wait) = crossbeam_channel::bounded(1);
    let first = std::sync::atomic::AtomicBool::new(true);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    reg.check = Arc::new(move |d: &FontData| {
        if first.swap(false, Ordering::SeqCst) {
            entered.send(()).unwrap();
            wait.recv().unwrap();
        }
        super::font(d)
    });
    frame(&mut reg, &ctx, &[&t], &[None]);
    checking.recv().unwrap();
    // The files were counted; now one grows and a missing one appears before they are read.
    let mut grown = egui_font();
    grown.resize(grown.len() + 1024, 0);
    std::fs::write(dir.path().join("b.ttf"), grown).unwrap();
    std::fs::write(dir.path().join("t.ttf"), egui_font()).unwrap();
    go.send(()).unwrap();
    settle(&mut reg, &ctx, &[&t], &[None, Some("bold"), Some("title")]);
    assert_eq!(reg.family(&t, None), named("T:regular"));
    assert_eq!(reg.family(&t, Some("bold")), named("T:regular"), "grown since it was counted");
    assert_eq!(reg.family(&t, Some("title")), named("T:regular"), "missing when counted");
    for name in ["b.ttf", "t.ttf"] {
        let key = FontSource::File(dir.path().join(name)).key();
        assert!(matches!(reg.ready.get(&key), Some(None)), "{name} isn't read");
    }
}

#[test]
fn a_font_file_replaced_by_a_folder_is_not_counted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("d.ttf"), egui_font()).unwrap();
    let mut fonts = vec![("regular".to_string(), "d.ttf".to_string())];
    for i in 0..60 {
        std::fs::write(dir.path().join(format!("f{i:02}.ttf")), egui_font()).unwrap();
        fonts.push((format!("x{i:02}"), format!("f{i:02}.ttf")));
    }
    let fonts: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let t = theme_naming("T", dir.path(), &fonts);
    // The theme's folder was read with a file there.
    std::fs::remove_file(dir.path().join("d.ttf")).unwrap();
    std::fs::create_dir(dir.path().join("d.ttf")).unwrap();
    let refs: Vec<Option<&str>> = fonts.iter().map(|(n, _)| Some(*n)).collect();
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    settle(&mut reg, &ctx, &[&t], &refs);
    assert_eq!(reg.family(&t, None), FontFamily::Proportional);
    assert_eq!(reg.family(&t, Some("x59")), named("T:x59"), "sixty font files besides the folder");
}

#[test]
fn a_theme_waits_for_the_fonts_of_its_newest_list() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("r.ttf"), egui_font()).unwrap();
    std::fs::write(dir.path().join("b.ttf"), titillium).unwrap();
    let first = theme_naming("T", dir.path(), &[("regular", "r.ttf".into())]);
    let second = theme_naming("T", dir.path(), &[("regular", "r.ttf".into()), ("bold", "b.ttf".into())]);
    let (entered, checking) = crossbeam_channel::bounded(1);
    let (go, wait) = crossbeam_channel::bounded(1);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    reg.check = Arc::new(move |d: &FontData| {
        if d.bytes().len() == titillium.len() {
            entered.send(()).unwrap();
            wait.recv().unwrap();
        }
        super::font(d)
    });
    frame(&mut reg, &ctx, &[&first], &[None]);
    frame(&mut reg, &ctx, &[&second], &[None]);
    // The first list's fonts are all sent; the second's bold is being checked.
    checking.recv().unwrap();
    frame(&mut reg, &ctx, &[&second], &[None]);
    assert!(reg.outstanding.contains_key("T"), "the first list is done, the second isn't");
    go.send(()).unwrap();
    settle(&mut reg, &ctx, &[&second], &[None, Some("bold")]);
    assert_eq!(reg.family(&second, Some("bold")), named("T:bold"));
}

#[test]
fn a_file_past_the_limits_is_named_once_per_theme() {
    let folder = Path::new("/themes/t");
    let (key, file) = ("file:/themes/t/fonts/f60.ttf".to_string(), folder.join("fonts/f60.ttf"));
    let past = [(&key, file.as_path())];
    let mut told = HashSet::new();
    assert_eq!(
        past_lines(&mut told, "T", Some(folder), &past),
        ["theme T: font fonts/f60.ttf not loaded (a theme loads at most 60 font files and 100 MB of fonts); its \
             text uses a fallback font"]
    );
    // The creator sends a new list of fonts with every font edit.
    assert!(past_lines(&mut told, "T", Some(folder), &past).is_empty());
    assert_eq!(past_lines(&mut told, "U", Some(folder), &past).len(), 1);
}

#[test]
fn files_a_new_list_cannot_push_past_the_limits_stay() {
    let keys: Vec<String> = (0..62).map(|i| format!("f{i:02}")).collect();
    let all: Vec<&String> = keys.iter().collect();
    let kept: HashMap<String, u64> = keys[..60].iter().map(|k| (k.clone(), 1024)).collect();
    // A new file named before the last one kept may take its place.
    let new_first: Vec<&String> = [&keys[61]].into_iter().chain(all[..60].iter().copied()).collect();
    let still = super::still_kept(&new_first, &kept);
    assert_eq!(still.len(), 59);
    assert!(!still.contains(&keys[59]));
    // One named after them can't, and a file named twice counts once.
    let twice_then_new: Vec<&String> = [all[0]].iter().chain(&all[..60]).chain([&all[61]]).copied().collect();
    assert_eq!(super::still_kept(&twice_then_new, &kept).len(), 60);
    // A new file counts as the biggest a file may be.
    let big: HashMap<String, u64> = keys[..2].iter().map(|k| (k.clone(), MB_40)).collect();
    let between = [&keys[0], &keys[61], &keys[1]];
    assert_eq!(super::still_kept(&between, &big), HashSet::from([keys[0].clone()]));
}

#[test]
fn an_edit_that_may_push_a_font_past_the_limits_holds_only_that_font_back() {
    let titillium = bundled::data("titillium-web").expect("this build bundles Titillium Web");
    let dir = tempfile::tempdir().unwrap();
    let mut fonts = vec![("regular".to_string(), "f00.ttf".to_string())];
    for i in 0..60 {
        std::fs::write(dir.path().join(format!("f{i:02}.ttf")), egui_font()).unwrap();
        if i > 0 {
            fonts.push((format!("x{i:02}"), format!("f{i:02}.ttf")));
        }
    }
    std::fs::write(dir.path().join("a.ttf"), egui_font()).unwrap();
    std::fs::write(dir.path().join("u.ttf"), titillium).unwrap();
    let list: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let t = theme_naming("T", dir.path(), &list);
    fonts.push(("a".into(), "a.ttf".into()));
    let list: Vec<(&str, String)> = fonts.iter().map(|(n, f)| (n.as_str(), f.clone())).collect();
    let edited = theme_naming("T", dir.path(), &list);
    let u = theme_naming("U", dir.path(), &[("regular", "u.ttf".into())]);
    let (entered, checking) = crossbeam_channel::bounded(1);
    let (go, wait) = crossbeam_channel::bounded(1);
    let ctx = egui::Context::default();
    let mut reg = FontRegistry::new();
    reg.check = Arc::new(move |d: &FontData| {
        if d.bytes().len() == titillium.len() {
            entered.send(()).unwrap();
            wait.recv().unwrap();
        }
        super::font(d)
    });
    let refs = [None, Some("x59"), Some("a")];
    settle(&mut reg, &ctx, &[&t], &refs);
    assert_eq!(reg.family(&t, Some("x59")), named("T:x59"));
    // The worker is busy with another theme's font while the edit's list waits for an answer.
    frame(&mut reg, &ctx, &[&u, &t], &refs);
    checking.recv().unwrap();
    let held = |reg: &FontRegistry| {
        assert_eq!(reg.family(&edited, None), named("T:regular"), "the other fonts stay");
        assert_eq!(reg.family(&edited, Some("x59")), named("T:regular"), "the new font may take its place");
    };
    // egui draws with the fonts set in a frame from the next one on.
    frame(&mut reg, &ctx, &[&u, &edited], &refs);
    for _ in 0..5 {
        frame(&mut reg, &ctx, &[&u, &edited], &refs);
        held(&reg);
    }
    go.send(()).unwrap();
    settle_watching(&mut reg, &ctx, &[&u, &edited], &refs, held);
    assert_eq!(reg.family(&edited, Some("a")), named("T:a"));
}
