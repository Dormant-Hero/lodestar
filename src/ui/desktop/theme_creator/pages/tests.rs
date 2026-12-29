use super::*;
use crate::ui::desktop::theme_creator::edit_element;
use crate::ui::desktop::theme_creator::ops::ElPath;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};

const TWO_VARIANTS: &str = r#"
[variants]
Grid = 3

[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"

[variants.Big.games.title]
opacity = 0.5

[variants.Wheel.games.title]
opacity = 0.25
"#;

/// A page of the creator with `TWO_VARIANTS` open, drawn frame after frame.
struct Frames {
    page: Page,
    _root: tempfile::TempDir,
    st: AppState,
    ctx: egui::Context,
    d: CreatorDlg,
}

impl Frames {
    fn new(page: Page) -> Frames {
        let root = tempfile::tempdir().expect("a folder");
        let st = AppState::for_test(root.path());
        let mut d = CreatorDlg::new();
        d.doc = Some(Doc::new("t".into(), "/nonexistent/pages".into(), TWO_VARIANTS).expect("a theme"));
        d.view = ViewKind::Games;
        Frames { page, _root: root, st, ctx: egui::Context::default(), d }
    }

    /// One frame given `events`: each text it painted and where.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let pal = Pal::from_palette(&Palette::default());
        let (page, st, d) = (self.page, &mut self.st, &mut self.d);
        let mut out = self.ctx.run_ui(input, |ui| show(ui, st, d, &pal, page));
        out.textures_delta.clear();
        let text = |c: &egui::epaint::ClippedShape| match &c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        };
        out.shapes.iter().filter_map(text).collect()
    }

    fn shows(&mut self, text: &str) -> bool {
        self.frame(vec![]).iter().any(|(t, _)| t == text)
    }

    /// Clicks the first `text` on the page.
    fn click(&mut self, text: &str) {
        let texts = self.frame(vec![]);
        let at = texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?} in {texts:?}")).1;
        self.click_at(at.min + vec2(3.0, 5.0));
    }

    /// Clicks the bin in the row of the variant `name`, right of its button.
    fn remove(&mut self, name: &str) {
        let texts = self.frame(vec![]);
        let row = texts.iter().find(|(t, _)| t == name).expect("its field").1.center().y;
        let in_row = |(t, at): &&(String, egui::Rect)| t == "Edit on the Layout page" && at.y_range().contains(row);
        let button = texts.iter().find(in_row).expect("its button").1;
        self.click_at(button.right_center() + vec2(23.0, 0.0));
    }

    fn click_at(&mut self, pos: Pos2) {
        let button =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Types `new` in the field that says `old`.
    fn type_name(&mut self, old: &str, new: &str) {
        self.click(old);
        let all =
            Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.frame(vec![all, Event::Text(new.into())]);
    }

    /// Applies `edit` to the theme file as text.
    fn edit_file(&mut self, edit: impl Fn(&str) -> String) {
        let doc = self.d.doc.as_ref().expect("a theme");
        self.d.file_text = Some((doc.rev, edit(&doc.text().expect("saves")), None));
        self.page = Page::File;
        self.click("Apply");
        assert!(self.d.file_text.as_ref().is_none_or(|(_, _, error)| error.is_none()));
    }

    /// Makes the title see-through where changes go to.
    fn change_title(&mut self, opacity: f32) {
        let doc = self.d.doc.as_mut().expect("a theme");
        let at = ElPath::top(0);
        let ctx = egui::Context::default();
        let changed = edit_element(doc, &ctx, &self.d.layer, ViewKind::Games, &at, &mut self.d.banner, |e| {
            e.common_mut().opacity = opacity.into();
        });
        assert!(changed);
    }

    /// Each variant and how see-through it makes the title.
    fn variants(&self) -> Vec<(&str, f64)> {
        let variants = &self.d.doc.as_ref().expect("a theme").file.variants;
        let opacity = |o: &CollectionOverride| o.games.get("title")?.get("opacity")?.as_float();
        variants.iter().map(|(k, o)| (k.as_str(), opacity(o).unwrap_or(1.0))).collect()
    }
}

fn variant(name: &str) -> Layer {
    Layer::Variant(name.into())
}

#[test]
fn a_variant_cant_take_the_name_of_another() {
    let mut page = Frames::new(Page::Choices);
    page.type_name("Big", " Wheel ");
    assert!(page.shows("Another variant is called “Wheel”."));
    assert!(!page.shows("Rename"));
    assert_eq!(page.variants(), [("Big", 0.5), ("Wheel", 0.25)]);
    page.type_name(" Wheel ", "Grid");
    assert!(page.shows("Another variant is called “Grid”."), "one that can't be read");
    page.type_name("Grid", "Large");
    page.click("Rename");
    assert_eq!(page.variants(), [("Large", 0.5), ("Wheel", 0.25)]);
}

#[test]
fn a_new_variant_leaves_one_that_cant_be_read_alone() {
    let mut page = Frames::new(Page::Choices);
    let text = TWO_VARIANTS.replace("Grid = 3", "Variant = 3");
    page.d.doc = Some(Doc::new("t".into(), "/nonexistent/pages".into(), &text).expect("a theme"));
    page.click("＋ New variant");
    assert_eq!(page.d.layer, variant("Variant2"));
    assert!(page.d.doc.as_ref().expect("a theme").text().expect("saves").contains("Variant = 3"));
}

#[test]
fn changes_go_to_a_renamed_variant_under_its_new_name() {
    let mut page = Frames::new(Page::Choices);
    page.d.layer = variant("Big");
    page.d.pv.variant = Some("Big".into());
    page.type_name("Big", "Large");
    page.click("Rename");
    page.change_title(0.75);
    assert_eq!(page.variants(), [("Large", 0.75), ("Wheel", 0.25)]);
    assert_eq!(page.d.pv.variant.as_deref(), Some("Large"));

    // Back before the renaming, and on again.
    page.d.undo();
    page.d.undo();
    page.change_title(0.75);
    assert_eq!(page.variants(), [("Big", 0.75), ("Wheel", 0.25)]);
    page.d.undo();
    assert_eq!((&page.d.layer, page.d.pv.variant.as_deref()), (&variant("Big"), Some("Big")));

    page.type_name("Big", "Large");
    page.click("Rename");
    page.d.undo();
    page.d.redo();
    page.change_title(0.75);
    assert_eq!(page.variants(), [("Large", 0.75), ("Wheel", 0.25)]);
}

#[test]
fn a_new_variant_is_edited_again_once_it_is_redone_and_not_before() {
    let mut page = Frames::new(Page::Choices);
    page.click("＋ New variant");
    page.change_title(0.75);
    page.d.undo();
    page.d.undo();
    assert_eq!(page.d.layer, Layer::Base);
    page.d.redo();
    page.d.redo();
    page.change_title(0.1);
    assert_eq!(page.variants(), [("Big", 0.5), ("Variant", 0.1), ("Wheel", 0.25)]);

    for _ in 0..3 {
        page.d.undo();
    }
    page.change_title(0.75);
    assert_eq!(page.variants(), [("Big", 0.5), ("Wheel", 0.25)]);

    // Something else chosen meanwhile stays chosen.
    page.d.undo();
    page.click("＋ New variant");
    page.d.undo();
    page.d.layer = variant("Wheel");
    page.d.redo();
    assert_eq!(page.d.layer, variant("Wheel"));
}

#[test]
fn changes_go_to_a_variant_renamed_in_the_theme_file() {
    let mut page = Frames::new(Page::Choices);
    page.d.layer = variant("Big");
    page.edit_file(|text| text.replace("variants.Big", "variants.Large").replace("opacity = 0.5", "opacity = 0.3"));
    assert_eq!(page.variants(), [("Large", 0.3), ("Wheel", 0.25)]);
    assert_eq!(page.d.layer, variant("Large"));

    // Taken out, and back again.
    page.edit_file(|text| text.replace("variants.Large", "aspects.\"4:3\""));
    assert_eq!(page.variants(), [("Wheel", 0.25)]);
    assert_eq!(page.d.layer, Layer::Base);
    page.d.undo();
    assert_eq!(page.d.layer, variant("Large"));
}

#[test]
fn changes_go_to_the_right_one_of_two_renamed_at_once() {
    for names in [["Large", "Round"], ["Wheel", "Round"]] {
        let mut page = Frames::new(Page::Choices);
        page.d.layer = variant("Big");
        page.edit_file(|text| {
            let text = text.replace("variants.Wheel", &format!("variants.{}", names[1]));
            text.replace("variants.Big", &format!("variants.{}", names[0]))
        });
        let mut renamed = [(names[0], 0.5), (names[1], 0.25)];
        renamed.sort_by_key(|(name, _)| *name);
        assert_eq!(page.variants(), renamed);
        assert_eq!(page.d.layer, variant(names[0]));
        page.d.undo();
        assert_eq!(page.d.layer, variant("Big"));
    }
}

#[test]
fn a_variant_that_is_another_one_renamed_is_not_the_changed_one() {
    let mut page = Frames::new(Page::Choices);
    page.d.layer = variant("Big");
    page.edit_file(|text| {
        let text = text.replace("variants.Wheel", "variants.Round").replace("variants.Big", "variants.Wheel");
        text.replace("opacity = 0.5", "opacity = 0.3")
    });
    assert_eq!(page.variants(), [("Round", 0.25), ("Wheel", 0.3)]);
    assert_eq!(page.d.layer, Layer::Base);
}

#[test]
fn undo_and_redo_lead_back_to_where_changes_went() {
    let mut page = Frames::new(Page::Choices);
    page.d.layer = variant("Big");
    page.click("＋ New variant");
    page.click("＋ New variant");
    page.d.pv.variant = Some("Variant2".into());
    page.click("＋ 4:3");
    let places = [variant("Big"), variant("Variant"), variant("Variant2"), Layer::Aspect("4:3".into())];
    assert_eq!(page.d.layer, places[3]);
    for _ in 0..2 {
        for place in places.iter().rev().skip(1) {
            page.d.undo();
            assert_eq!(page.d.layer, *place);
        }
        assert_eq!(page.d.pv.variant, None);
        for place in &places[1..] {
            page.d.redo();
            assert_eq!(page.d.layer, *place);
        }
        assert_eq!(page.d.pv.variant.as_deref(), Some("Variant2"));
    }
}

#[test]
fn a_removed_variant_is_edited_and_shown_again_once_it_is_back() {
    let mut page = Frames::new(Page::Choices);
    page.d.layer = variant("Wheel");
    page.d.pv.variant = Some("Big".into());
    page.remove("Big");
    assert_eq!(page.variants(), [("Wheel", 0.25)]);
    assert_eq!((&page.d.layer, &page.d.pv.variant), (&variant("Wheel"), &None));
    page.remove("Wheel");
    assert_eq!(page.d.layer, Layer::Base);
    page.d.undo();
    page.d.undo();
    assert_eq!((page.d.layer.clone(), page.d.pv.variant.as_deref()), (variant("Wheel"), Some("Big")));
}

#[test]
fn of_two_variants_alike_none_is_guessed() {
    let read = |names: [&str; 2]| {
        let mut file = ThemeFile::default();
        file.variants.extend(names.map(|k| (k.to_string(), CollectionOverride::default())));
        file
    };
    let two = read(["Variant", "Variant2"]);
    assert_eq!(variant("Variant2").follow(&two, &read(["Compact", "Zed"])), None);
    assert_eq!(variant("Variant2").follow(&two, &read(["Variant", "Zed"])), Some(variant("Zed")));
    assert_eq!(variant("Variant").follow(&two, &read(["Variant", "Zed"])), Some(variant("Variant")));
}

#[test]
fn a_new_font_cant_take_the_name_of_another() {
    let mut page = Frames::new(Page::Fonts);
    let fonts = |page: &Frames| page.d.doc.as_ref().expect("a theme").file.fonts.clone();
    page.d.doc.as_mut().expect("a theme").change("Set up", |f| {
        set_font(&mut f.fonts, "title", Some("fonts/title.ttf".into()));
        set_font(&mut f.fonts, "very_light", Some("fonts/light.ttf".into()));
    });
    let odd = ThemeFile::deserialize_table(&toml::from_str("[fonts]\nodd = 3").expect("TOML")).expect("a theme");
    page.d.doc.as_mut().expect("a theme").file.fonts.unread = odd.fonts.unread;
    let before = fonts(&page);
    let mut typed = "another name, like “medium”";
    for (name, taken) in [("Title", "title"), ("BOLD", "bold"), (" Very light ", "very_light"), ("Odd", "odd")] {
        page.type_name(typed, name);
        page.click("＋ Add a font name");
        assert_eq!(fonts(&page), before, "{name}");
        assert!(page.shows(&format!("Another font is called “{taken}”.")), "{name}");
        typed = name;
    }
    page.type_name(typed, "medium");
    page.click("＋ Add a font name");
    assert_eq!(fonts(&page).extra.keys().collect::<Vec<_>>(), ["medium", "very_light"]);
}
