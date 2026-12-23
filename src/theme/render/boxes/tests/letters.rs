//! The limit on the letters a window's parts draw in one frame (`letters`).

use super::*;
use crate::theme::fonts::{font_of_squares, font_that_swaps_a_for};

const SIZE: Vec2 = vec2(1600.0, 1000.0);

/// A stack of `n` elements of `kind`, called `t0`, `t1` …, with these keys for each.
fn stack(n: usize, kind: &str, keys: impl Fn(usize) -> String) -> String {
    let kids: String =
        (0..n).map(|i| child(&format!("t{i}"), &keys(i)).replace("\"rect\"", &format!("\"{kind}\""))).collect();
    format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{kids}")
}

fn font_size(i: usize) -> String {
    format!("style = {{ font_size = {} }}", 100.0 + i as f32 / 10.0)
}

/// The sizes of the texts painted.
fn sizes(out: &egui::FullOutput) -> Vec<f32> {
    let size = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.size),
        _ => None,
    };
    out.shapes.iter().filter_map(size).collect()
}

/// How full the texture is that all text is drawn into: emptied past 0.8.
fn fill(h: &Harness) -> f32 {
    h.ctx.fonts(|f| f.font_atlas_fill_ratio())
}

fn cuts(h: &Harness) -> Vec<(DeskPart, Limit, &str)> {
    h.last_output.cuts.iter().map(|c| (c.part, c.limit, c.kind)).collect()
}

#[test]
fn texts_in_many_sizes_stop_at_the_same_one_in_every_frame() {
    let viewboxes: String = (0..400)
        .map(|i| {
            let inner = "[[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"Words in it\"\n";
            child("v", &format!("layout = \"viewbox\"\nwidth = {}\nheight = 200", 300 + i)).replace("rect", "box")
                + inner
        })
        .collect();
    let parts = [
        ("text", stack(900, "text", |i| format!("text = \"Some words\"\n{}", font_size(i)))),
        ("text", stack(900, "text", |i| format!("text = \"One | Two\"\nchips = true\n{}", font_size(i)))),
        ("datetime", stack(900, "datetime", |i| format!("value = \"1999-12-31\"\n{}", font_size(i)))),
        (
            "image",
            stack(900, "image", |i| {
                format!("fallback_text = \"Some words\"\nfallback_style = {{ font_size = 400 }}\nheight = {}", 100 + i)
            }),
        ),
        // Drawn at other sizes than the one they are measured in.
        ("text", format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{viewboxes}")),
    ];
    for (i, (kind, src)) in parts.iter().enumerate() {
        let mut h = Harness::new(src);
        h.settle_fonts();
        let mut painted = vec![];
        for _ in 0..3 {
            painted.push(h.draw(SIZE).shapes.len());
            assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Letters, *kind)], "part {i}");
            assert!(fill(&h) < 0.8, "part {i}: the texture is {} full", fill(&h));
        }
        assert!(painted[0] > 5 && painted.iter().all(|n| *n == painted[0]), "part {i}: {painted:?}");
    }
}

/// `src` for a theme with `font` as its regular font.
fn with_font(src: &str, font: &[u8]) -> Harness {
    let mut h = Harness::new(&format!("[fonts]\nregular = \"own.ttf\"\n{src}"));
    let folder = h.theme.dir().unwrap().to_path_buf();
    std::fs::write(folder.join("own.ttf"), font).unwrap();
    h.theme = Theme::new("own", h.theme.file.clone(), Some(crate::theme::paths::ThemeFolder::open(folder)));
    h
}

#[test]
fn letters_of_a_themes_own_font_count_as_what_they_are_drawn_with() {
    let texts = |text: &str| stack(60, "text", |i| format!("text = \"{text}\"\nstyle = {{ font_size = {} }}", 10 + i));
    let seven: Vec<u16> = (401..408).collect();
    for (what, text, font) in [
        ("letters nearly eight times the size of their text", "bcd", font_of_squares(7_900)),
        ("small letters swapped for them", "a", font_that_swaps_a_for(&seven)),
    ] {
        let mut h = with_font(&texts(text), &font);
        h.settle_fonts();
        let mut painted = vec![];
        for _ in 0..3 {
            painted.push(sizes(&h.draw(SIZE)).len());
            assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Letters, "text")], "{what}");
            assert!(fill(&h) < 0.8, "{what}: the texture is {} full", fill(&h));
        }
        assert!(painted[0] > 5 && painted.iter().all(|n| *n == painted[0]), "{what}: {painted:?}");
    }
    let mut h = with_font(&texts("bcd"), &font_that_swaps_a_for(&seven));
    h.settle_fonts();
    h.draw(SIZE);
    assert_eq!(cuts(&h), [], "its other letters are ordinary ones");
}

#[test]
fn tall_letters_among_small_ones_count_for_the_rows_they_make() {
    // Each tall letter starts another row of the texture that the small ones after it fill.
    let texts = |i: usize| {
        let (text, size) =
            if i.is_multiple_of(30) { ("X", 400.0 + i as f32) } else { ("Words", 63.0 + i as f32 / 10.0) };
        format!("text = \"{text}\"\nstyle = {{ font_size = {size} }}")
    };
    let mut h = Harness::new(&stack(300, "text", texts));
    h.settle_fonts();
    for _ in 0..3 {
        h.draw(SIZE);
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Letters, "text")]);
        assert!(fill(&h) < 0.8, "the texture is {} full", fill(&h));
    }
}

#[test]
fn a_text_a_font_makes_far_longer_isnt_drawn() {
    let text = format!("{PAGE}type = \"text\"\ntext = \"aaaa\"\n");
    for (glyphs, drawn) in [(8, 1), (100, 0)] {
        let mut h = with_font(&text, &font_that_swaps_a_for(&vec![7; glyphs]));
        h.settle_fonts();
        assert_eq!((sizes(&h.draw(SIZE)).len(), cuts(&h).len()), (drawn, 1 - drawn), "{glyphs}");
    }
}

#[test]
fn a_text_that_doesnt_fit_isnt_drawn_at_all() {
    // The texture has room for twenty of these letters at 320 points.
    let letters: String = ('A'..='Z').chain('a'..='z').collect();
    // Measured at 40 points, and drawn eight times as large.
    let scaled = |keys: &str| {
        let text = format!("text = \"{letters}\"\nstyle = {{ font_size = 40 }}\nwidth = 200\nheight = 100\n{keys}");
        format!(
            "{PAGE}type = \"box\"\nlayout = \"viewbox\"\nwidth = 1600\nheight = 800\n{}",
            child("k", &text).replace("\"rect\"", "\"text\"")
        )
    };
    let in_place_of_a_picture = |text: &str, width: usize| {
        let style = "fallback_style = { font_size = 400 }";
        format!("{PAGE}type = \"image\"\nfallback_text = \"{text}\"\n{style}\nwidth = {width}\nheight = 900\n")
    };
    for (what, src) in [
        ("a text", scaled("")),
        ("pills", scaled("chips = true")),
        ("a name too large", in_place_of_a_picture(&letters, 1_600)),
        // Its letters fit once, but not a second time in the size the width leaves them.
        ("a name made smaller", in_place_of_a_picture(&letters[..6], 1_300)),
    ] {
        let mut h = Harness::new(&src);
        h.settle_fonts();
        let out = h.draw(SIZE);
        assert_eq!((h.last_output.cuts.len(), h.last_output.cuts[0].limit), (1, Limit::Letters), "{what}");
        assert_eq!(sizes(&out).len(), 0, "{what}");
        assert!(fill(&h) < 0.5, "{what}: the texture is {} full", fill(&h));
    }
}

#[test]
fn the_parts_of_a_window_share_the_letters_of_a_frame() {
    let page = stack(900, "text", |i| format!("text = \"Some words\"\n{}", font_size(i)));
    let panel =
        "[[desktop.views.panel.elements]]\ntype = \"text\"\nid = \"p\"\ntext = \"Q\"\nstyle = { font_size = 40 }\n";
    let mut h = Harness::new(&format!("{page}{panel}"));
    h.settle_fonts();
    let drawn = |h: &mut Harness, parts: &[DeskPart]| {
        h.draw_parts(SIZE, parts);
        h.last_output.cuts.iter().map(|c| (c.part, c.limit)).collect::<Vec<_>>()
    };
    assert_eq!(drawn(&mut h, &[DeskPart::Panel]), []);
    let both = [(DeskPart::Page, Limit::Letters), (DeskPart::Panel, Limit::Letters)];
    assert_eq!(drawn(&mut h, &[DeskPart::Page, DeskPart::Panel]), both);
    assert_eq!(drawn(&mut h, &[DeskPart::Panel]), [], "each frame has its own");
}

#[test]
fn tiles_that_show_names_in_place_of_pictures_share_a_few_sizes() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"image\"\nfallback_text = \"{game.name}\"\n\
        fallback_style = { font_size = 60 }\n";
    let mut h = Harness::new(src);
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..800)
        .map(|i| Game { id: i + 1, ..Game::blank(&"abcdefghijklmnopqrstuvwxyz"[..3 + i as usize % 20]) })
        .collect();
    let out = h.draw_items(vec2(100.0, 150.0), &games);
    assert_eq!(cuts(&h), []);
    let mut sizes: Vec<u32> = sizes(&out).iter().map(|s| *s as u32).collect();
    assert_eq!(sizes.len(), 800);
    sizes.sort_unstable();
    sizes.dedup();
    assert!(sizes.iter().all(|s| s % 2 == 0) && sizes.len() > 5, "{sizes:?}");
}

#[test]
fn a_name_in_place_of_a_small_picture_keeps_its_size() {
    let mut h = Harness::new(&format!("{PAGE}type = \"image\"\nfallback_text = \"Abc\"\nheight = 40\n"));
    h.settle_fonts();
    assert_eq!(sizes(&h.draw(SIZE)), [14.0]);
}

#[test]
fn another_font_under_the_same_name_is_shaped_anew() {
    let text = format!("{PAGE}type = \"text\"\ntext = \"aaaa\"\n");
    let mut h = with_font(&text, &font_that_swaps_a_for(&[7; 100]));
    h.settle_fonts();
    assert_eq!(sizes(&h.draw(SIZE)).len(), 0);
    let folder = h.theme.dir().unwrap().to_path_buf();
    std::fs::write(folder.join("other.ttf"), font_of_squares(500)).unwrap();
    let mut file = h.theme.file.clone();
    file.fonts.regular = Some("other.ttf".into());
    h.theme = Theme::new("own", file, Some(crate::theme::paths::ThemeFolder::open(folder)));
    // As a theme read anew, though it lies where the last one did.
    h.fonts.ensure(&h.ctx, &[]);
    h.settle_fonts();
    assert_eq!(sizes(&h.draw(SIZE)).len(), 1);
}

/// Whether four texts of these letters, 20 points larger each, fit on a screen with `ppp` pixels
/// to a point.
fn four_fit(ppp: f32) -> bool {
    let texts = |i: usize| format!("text = \"abcd\"\nstyle = {{ font_size = {} }}", 60 + 20 * i);
    let mut h = Harness::new(&stack(4, "text", texts));
    h.ctx.set_zoom_factor(ppp);
    h.settle_fonts();
    h.draw(SIZE);
    assert_eq!(h.ctx.pixels_per_point(), ppp);
    cuts(&h).is_empty()
}

#[test]
fn letters_count_in_the_pixels_of_the_screen() {
    assert!(four_fit(1.0) && !four_fit(4.0));
}

#[test]
fn a_text_in_capitals_counts_as_it_is_drawn() {
    let alphabet = |first: char| (first..).take(26).collect::<String>().repeat(4);
    let fits = |upper: bool| {
        let style = format!("font_size = 120, uppercase = {upper}");
        let keys = format!("type = \"text\"\ntext = \"{}{}\"", alphabet('a'), alphabet('A'));
        let mut h = Harness::new(&format!("{PAGE}{keys}\nstyle = {{ {style} }}\n"));
        h.settle_fonts();
        h.draw(SIZE);
        cuts(&h).is_empty()
    };
    assert_eq!([true, false].map(fits), [true, false], "26 letters, or 52");
}
