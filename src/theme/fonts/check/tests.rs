//! The check, and how the registry loads and checks a theme's font files, as the app drives it:
//! `ensure`, then text drawn in `family` in an egui `Context`.

use super::super::*;
use super::Refused;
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
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        frame(reg, ctx, themes, refs);
        if reg.settled() {
            frame(reg, ctx, themes, refs);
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
    assert!(check(64).is_ok(), "no glyph is over 64 times the size of its text yet");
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

#[test]
fn a_font_with_one_broken_outline_still_loads() {
    let mut font = egui_font();
    let face = skrifa::FontRef::new(&font).unwrap();
    // No other glyph of this font is built from '&'.
    let amp = face.charmap().map('&').unwrap().to_u32() as usize;
    let long_loca = be_u16(&font, table(&font, b"head").0 + 50).unwrap() == 1;
    let (loca, glyf) = (table(&font, b"loca").0, table(&font, b"glyf").0);
    let start = if long_loca {
        be_u32(&font, loca + amp * 4).unwrap() as usize
    } else {
        be_u16(&font, loca + amp * 2).unwrap() as usize * 2
    };
    // One contour whose last point lies far past the glyph's bytes.
    font[glyf + start..glyf + start + 2].copy_from_slice(&1u16.to_be_bytes());
    font[glyf + start + 10..glyf + start + 12].copy_from_slice(&0xFFF0u16.to_be_bytes());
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
