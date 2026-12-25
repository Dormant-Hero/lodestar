//! The size of a text that sets none: Lodestar's normal text size, in points.

use super::*;

const SIZE: Vec2 = vec2(400.0, 300.0);

/// The size each text of the frame was drawn at, by its words.
fn drawn_at(out: &egui::FullOutput) -> Vec<(String, f32)> {
    let texts = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) => Some((t.galley.job.text.clone(), size_of(&t.galley))),
        _ => None,
    });
    texts.collect()
}

fn size_of(g: &egui::Galley) -> f32 {
    g.job.sections[0].format.font_id.size
}

/// The size of the page's only text, whose style is `style`, in a theme starting with `head`.
fn one(head: &str, style: &str) -> f32 {
    let mut h = Harness::new(&format!("{head}{PAGE}type = \"text\"\ntext = \"A\"\n{style}\n"));
    let drawn = drawn_at(&h.draw(SIZE));
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    drawn[0].1
}

#[test]
fn every_text_of_a_part_without_a_size_is_measured_and_drawn_at_the_normal_one() {
    let text = |keys: &str| format!("[[desktop.views.page.elements.children]]\n{keys}\n");
    let src = [
        format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n"),
        text("type = \"text\"\nid = \"plain\"\ntext = \"Plain\""),
        text("type = \"text\"\nid = \"set\"\ntext = \"Plain\"\nstyle = { font_size = 14 }"),
        text("type = \"text\"\ntext = \"Red\"\nstyle = { color = \"#ff0000\" }"),
        text("type = \"text\"\ntext = \"Based\"\nstyle = \"strong\""),
        text("type = \"text\"\ntext = \"Nameless\"\nstyle = { font_size = \"@nothing\" }"),
        text("type = \"text\"\ntext = \"One|Two\"\nchips = true"),
        text("type = \"datetime\"\nvalue = \"{game.releasedate}\"\nformat = \"%Y\""),
        text("type = \"image\"\npath = \"none.png\"\nheight = 40\nfallback_text = \"Stand-in\"\nfallback_style = {}"),
        text("type = \"image\"\npath = \"none.png\"\nheight = 200\nfallback_text = \"Bare\""),
        text("type = \"box\"\nrepeat = \"{game.genres}\"\nlayout = \"stack\""),
        "[[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"{each}\"\n".into(),
    ]
    .concat();
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.game.meta.release_date = Some("2018-01-25".into());
    h.game.meta.genres = vec!["Puzzle".into(), "Platformer".into()];
    take_measured();
    let drawn = drawn_at(&h.draw(SIZE));
    let words: Vec<&str> = drawn.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(
        words,
        [
            "Plain",
            "Plain",
            "Red",
            "Based",
            "Nameless",
            "One",
            "Two",
            "2018",
            "Stand-in",
            "Bare",
            "Puzzle",
            "Platformer"
        ]
    );
    assert!(drawn.iter().all(|(_, size)| *size == 14.0), "{drawn:?}");
    let measured: Vec<f32> = take_measured().iter().map(|g| size_of(g)).collect();
    assert!(measured.len() >= 7 && measured.iter().all(|size| *size == 14.0), "{measured:?}");
    assert_eq!(rect_of("plain").size(), rect_of("set").size());
}

#[test]
fn the_themes_font_scale_changes_the_normal_size_and_no_size_a_theme_sets() {
    let bigger = "[desktop.font_scale]\nnormal = 1.5\n";
    assert_eq!(one(bigger, ""), 21.0);
    assert_eq!(one(bigger, "style = { font_size = 14 }"), 14.0);
    let named = "[palette]\nsmall = 9\n[desktop.font_scale]\nnormal = 1.5\n";
    assert_eq!(one(named, "style = { font_size = \"@small\" }"), 9.0);
    // The model's own default, written out: held to a point, and nothing is drawn under four.
    assert_eq!(one("", "style = { font_size = 0.035 }"), 4.0);
}

#[test]
fn a_state_that_sets_no_size_leaves_the_text_at_its_own() {
    let holding = |set: &str| format!("states = [{{ when = \"{{game.name}}\", set = {{ style = {set} }} }}]");
    for set in ["{ color = \"#ff0000\" }", "{ letter_spacing = 0.1 }", "\"strong\""] {
        assert_eq!(one("", &holding(set)), 14.0, "{set}");
    }
    assert_eq!(one("", &holding("{ font_size = 20 }")), 20.0);
    let own = format!("style = {{ font_size = 30 }}\n{}", holding("{ letter_spacing = 0.1 }"));
    assert_eq!(one("", &own), 30.0);
}

#[test]
fn the_normal_size_is_the_drawings_alone() {
    let src = format!("{PAGE}type = \"text\"\ntext = \"A\"\n[[games.elements]]\ntype = \"text\"\ntext = \"B\"\n");
    let h = Harness::new(&src);
    let size = |view: ViewRef| {
        let p = crate::theme::render::prepare_view_for(&h.theme.file, view, None, None, None).unwrap();
        p.view.elements[0].text_styles()[0].1.font_size.get()
    };
    assert_eq!(size(ViewRef::Desktop(DeskPart::Page)), 14.0);
    assert_eq!(size(ViewKind::Games.into()), 0.035, "a controller screen keeps its own");
    let saved = h.theme.file.to_theme_toml(None).unwrap();
    assert!(!saved.contains("font_size"), "{saved}");
}
