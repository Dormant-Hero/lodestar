use super::*;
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

/// The page "Variants & shapes" of a theme, drawn frame after frame.
struct Choices {
    _root: tempfile::TempDir,
    st: AppState,
    ctx: egui::Context,
    d: CreatorDlg,
}

impl Choices {
    fn new() -> Choices {
        let root = tempfile::tempdir().expect("a folder");
        let st = AppState::for_test(root.path());
        let mut d = CreatorDlg::new();
        d.doc = Some(Doc::new("t".into(), "/nonexistent/choices".into(), TWO_VARIANTS).expect("a theme"));
        Choices { _root: root, st, ctx: egui::Context::default(), d }
    }

    /// One frame given `events`: each text it painted and where.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let pal = Pal::from_palette(&Palette::default());
        let (st, d) = (&mut self.st, &mut self.d);
        let mut out = self.ctx.run_ui(input, |ui| show(ui, st, d, &pal, Page::Choices));
        out.textures_delta.clear();
        let text = |c: &egui::epaint::ClippedShape| match &c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos)),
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
        let pos = at + vec2(3.0, 5.0);
        let button =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Types `new` in the name field of the variant `old`.
    fn type_name(&mut self, old: &str, new: &str) {
        self.click(old);
        let all =
            Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.frame(vec![all, Event::Text(new.into())]);
    }

    /// Each variant and how see-through it makes the title.
    fn variants(&self) -> Vec<(&str, f64)> {
        let variants = &self.d.doc.as_ref().expect("a theme").file.variants;
        let opacity = |o: &CollectionOverride| o.games.get("title")?.get("opacity")?.as_float();
        variants.iter().map(|(k, o)| (k.as_str(), opacity(o).unwrap_or(1.0))).collect()
    }
}

#[test]
fn a_variant_cant_take_the_name_of_another() {
    let mut page = Choices::new();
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
    let file =
        ThemeFile::deserialize_table(&toml::from_str("[variants]\nVariant = 3").expect("TOML")).expect("a theme");
    assert_eq!(free_name("Variant", |k| has_variant(&file, k)), "Variant2");
}
