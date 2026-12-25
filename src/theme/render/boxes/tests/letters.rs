//! The limit on the letters a window's parts draw in one frame (`letters`).

use super::*;
use crate::theme::fonts::font_of_squares;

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
fn letters_of_a_themes_own_font_count_as_large_as_they_are() {
    // Nearly eight times the size of their text.
    let texts = stack(60, "text", |i| format!("text = \"bcd\"\nstyle = {{ font_size = {} }}", 10 + i));
    let mut h = with_font(&texts, &font_of_squares(7_900));
    h.settle_fonts();
    let mut painted = vec![];
    for _ in 0..3 {
        painted.push(sizes(&h.draw(SIZE)).len());
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Letters, "text")]);
        assert!(fill(&h) < 0.8, "the texture is {} full", fill(&h));
    }
    assert!(painted[0] > 5 && painted.iter().all(|n| *n == painted[0]), "{painted:?}");
}

#[test]
fn a_part_goes_on_in_lodestars_font_when_the_themes_is_too_slow() {
    let texts = "text = \"a name\"\nstyle = { font = \"own.ttf\" }";
    let slot = |i: usize| if i == 1 { "text = \"plain\"".into() } else { texts.replace("name", &format!("name {i}")) };
    for (ms, own) in [(1, true), (2_000, false)] {
        let mut h = with_font(&stack(3, "text", slot), &font_of_squares(700));
        h.fonts = FontRegistry::slowed(ms);
        h.settle_fonts();
        for frame in 0..3 {
            let drawn = h.draw(SIZE);
            let family = |s: &egui::epaint::ClippedShape| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.family.clone()),
                _ => None,
            };
            let families: Vec<_> = drawn.shapes.iter().filter_map(family).collect();
            assert_eq!(families.len(), 3);
            let lodestars = families.iter().all(|f| *f == egui::FontFamily::Proportional);
            assert_eq!(lodestars, !own, "{ms} ms a text, frame {frame}");
        }
    }
}

#[test]
fn a_text_is_measured_in_lodestars_font_when_the_themes_is_too_slow() {
    let texts = stack(3, "text", |i| format!("text = \"name {i}\"\nstyle = {{ font = \"own.ttf\" }}"));
    for (ms, own) in [(1, true), (2_000, false)] {
        let mut h = with_font(&texts, &font_of_squares(700));
        h.fonts = FontRegistry::slowed(ms);
        h.settle_fonts();
        take_measured();
        h.draw(SIZE);
        let family = |g: &Arc<egui::Galley>| g.job.sections[0].format.font_id.family.clone();
        let lodestars: Vec<_> = take_measured().iter().map(|g| family(g) == egui::FontFamily::Proportional).collect();
        assert!(lodestars.len() >= 3 && lodestars.iter().all(|l| *l != own), "{ms} ms a text: {lodestars:?}");
    }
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
