//! The settings panel's shell: which kinds it draws from the descriptor, and that every key the
//! hand-written panel wrote for such a kind has a row it can be changed in.

use super::super::fields::tests::arms::arm_paths;
use super::super::fields::{self, Parent, Place};
use super::controls::tests::draw;
use super::row::Shows;
use super::*;
use toml::Table;

mod values;

fn element(text: &str) -> Element {
    Element::from_table(toml::from_str::<Table>(text).expect("a table"))
}

/// The keys drawn for `e` with every table open, on the screen and inside a stack (where the
/// stack places it).
fn reached(e: &Element) -> Vec<String> {
    let palette = Palette::default();
    let at = |parent| Place { parent, desktop: false, base: true };
    let mut keys = draw(e, &palette, at(Parent::Screen), true, true, vec![]).keys;
    keys.extend(draw(e, &palette, at(Parent::Stack), false, true, vec![]).keys);
    keys
}

/// Every key the hand-written panel wrote for `kind` has a drawn row that can change it.
fn reaches_what_the_hand_written_panel_did(kind: &str, e: &Element) {
    let keys = reached(e);
    let missed: Vec<String> = arm_paths(kind).into_iter().filter(|k| !keys.contains(k)).collect();
    assert_eq!(missed, Vec::<String>::new(), "{kind}");
}

#[test]
fn a_text_is_drawn_from_its_rows_and_reaches_every_key_it_had() {
    let text = element("type = 'text'\ntext = '{game.name}'\nstyle = { font_size = 0.03, shadow = '#000000' }");
    reaches_what_the_hand_written_panel_did("text", &text);
}

#[test]
fn only_a_text_on_the_screen_keeps_the_values_pickers_field() {
    let field = egui::Id::unique("ls_creator_text_field");
    let shown = |top: bool| {
        let ctx = egui::Context::default();
        let text = element("type = 'text'\ntext = '{game.name}'");
        let palette = Palette::default();
        let pal = Pal::from_palette(&palette);
        let (fonts, values) = (vec!["regular".to_string()], HashMap::new());
        let kind = KINDS.iter().find(|k| k.key == "text").expect("a text");
        let shown_table = text.to_table().expect("a table");
        let (mut bind, mut pick) = (None, None);
        ctx.run_ui(Default::default(), |ui| {
            let parent = if top { Parent::Screen } else { Parent::Stack };
            let place = Place { parent, desktop: false, base: true };
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                body_text: 14.0,
                fonts: &fonts,
                values: &values,
                condition: None,
                view: ViewKind::Games,
                base: units::Base::new(parent, false, 16.0 / 9.0),
                reading: units::Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                picked: None,
                salt: Id::unique("insp"),
                top,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
                shows: Shows { everything: true, all: true, groups: &HashMap::new(), found: None },
                toggled: None,
                held: vec![],
                marks: None,
                problems: &[],
                flash: None,
                reveal: None,
                revealed: false,
                reset: None,
                jump: None,
                drill: None,
                gutter_unlinks: false,
            };
            row::element(ui, &mut p, kind, place, &shown_table, &shown_table);
        })
        .textures_delta
        .clear();
        ctx.read_response(field).is_some()
    };
    assert!(shown(true), "the bindings test hook finds the text's field");
    assert!(!shown(false), "a text inside another has a field of its own");
}

#[test]
fn dates_rails_and_help_bars_are_drawn_from_their_rows_and_reach_every_key_they_had() {
    let date =
        element("type = 'datetime'\nvalue = '{game.lastplayed}'\nformat = 'relative'\nstyle = { font_size = 0.02 }");
    reaches_what_the_hand_written_panel_did("datetime", &date);
    let rail = element("type = 'rail'\nentries = [{ key = 'home' }]\nstyle = { font_size = 0.02 }");
    reaches_what_the_hand_written_panel_did("rail", &rail);
    let help = element("type = 'helpbar'\nbuttons = ['a', 'b']\nstyle = { font_size = 0.02 }");
    reaches_what_the_hand_written_panel_did("helpbar", &help);
}

#[test]
fn a_date_format_of_the_themes_own_survives_the_dropdown_being_opened_and_closed() {
    let date = element("type = 'datetime'\nvalue = '{game.lastplayed}'\nformat = '%A, %d %B'");
    let row =
        KINDS.iter().find(|k| k.key == "datetime").and_then(|k| k.rows().into_iter().find(|r| r.path == "format"));
    let row = *row.expect("the format row");
    let ctx = egui::Context::default();
    let palette = Palette::default();
    let pal = Pal::from_palette(&palette);
    let (fonts, values) = (vec!["regular".to_string()], HashMap::new());
    let format = date.to_table().expect("a table").get("format").cloned();
    let (mut edits, mut at, mut words) = (vec![], egui::Pos2::ZERO, String::new());
    let button = |at: egui::Pos2, pressed| {
        let press = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![egui::Event::PointerMoved(at), press]
    };
    let away = egui::pos2(390.0, 590.0);
    // Shown, opened with a click, closed with a click away, shown again.
    for step in 0..7 {
        let events = match step {
            1 => button(at, true),
            2 => button(at, false),
            4 => button(away, true),
            5 => button(away, false),
            _ => vec![],
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 600.0))),
            events,
            ..Default::default()
        };
        let (mut bind, mut pick) = (None, None);
        ctx.run_ui(input, |ui| {
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                body_text: 14.0,
                fonts: &fonts,
                values: &values,
                condition: None,
                view: ViewKind::Games,
                base: units::Base::new(Parent::Screen, false, 16.0 / 9.0),
                reading: units::Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                picked: None,
                salt: Id::unique("date"),
                top: true,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
                shows: Shows { everything: true, all: true, groups: &HashMap::new(), found: None },
                toggled: None,
                held: vec![],
                marks: None,
                problems: &[],
                flash: None,
                reveal: None,
                revealed: false,
                reset: None,
                jump: None,
                drill: None,
                gutter_unlinks: false,
            };
            let r = ui.horizontal(|ui| controls::control(ui, &mut p, &row, "format", format.as_ref())).response;
            if step == 0 {
                at = r.rect.center();
            }
            edits.extend(p.edits);
        })
        .textures_delta
        .clear();
        if step == 3 {
            words = format!("{:?}", ctx.any_popup_open());
        }
    }
    assert_eq!(words, "true", "the dropdown opened");
    assert_eq!(edits, vec![], "nothing was picked: the theme's own format stays");
}

#[test]
fn the_lists_are_drawn_from_their_rows_and_reach_every_key_they_had() {
    let style = "item_text_style = { font_size = 0.02 }";
    let wheel = element(&format!("type = 'carousel'\norientation = 'wheel'\n{style}"));
    reaches_what_the_hand_written_panel_did("carousel", &wheel);
    reaches_what_the_hand_written_panel_did("grid", &element(&format!("type = 'grid'\n{style}")));
    reaches_what_the_hand_written_panel_did("textlist", &element("type = 'textlist'\nstyle = { font_size = 0.02 }"));
    let rows = element("type = 'rows'\nrows = ['recent']\ntitle_style = { font_size = 0.02 }");
    reaches_what_the_hand_written_panel_did("rows", &rows);
}

#[test]
fn every_other_kind_is_drawn_from_its_rows_and_reaches_every_key_it_had() {
    let image = element("type = 'image'\npath = '{art.cover}'\nmask = [0, 0, 0, 0.2]");
    reaches_what_the_hand_written_panel_did("image", &image);
    reaches_what_the_hand_written_panel_did("rect", &element("type = 'rect'\ncolor = '#202020'\nfill = '{game.x}'"));
    reaches_what_the_hand_written_panel_did("rating", &element("type = 'rating'"));
    reaches_what_the_hand_written_panel_did("badges", &element("type = 'badges'\nslots = ['favorite']"));
    reaches_what_the_hand_written_panel_did("stack", &element("type = 'stack'\npadding = [0.01, 0.02, 0.01, 0.02]"));
}

#[test]
fn a_box_a_scroll_box_and_a_slot_have_rows_of_their_own() {
    let palette = Palette::default();
    let place = Place { parent: Parent::Box, desktop: true, base: true };
    for (kind, own) in [("box", "layout"), ("scroll", "layout"), ("slot", "slot")] {
        let keys = draw(&element(&format!("type = '{kind}'")), &palette, place, false, true, vec![]).keys;
        assert!(keys.iter().any(|k| k == own), "{kind}: {keys:?}");
        assert!(keys.iter().any(|k| k == "dock"), "{kind}: placed by the box it sits in");
    }
}

#[test]
fn an_unset_text_size_shows_the_size_the_text_is_drawn_at() {
    let palette = Palette::default();
    let size = |style: &str, desktop: bool| {
        let place = Place { parent: Parent::Screen, desktop, base: true };
        let shows = Shows { everything: true, all: true, groups: &HashMap::new(), found: None };
        let e = element(&format!("type = 'text'\ntext = 'A'\n{style}"));
        let (_, texts) = super::controls::tests::frames(&e, &palette, place, true, true, vec![vec![]], shows, &[]);
        let after = texts.iter().map(|(t, _)| t.as_str()).skip_while(|t| *t != "Text size").skip(1);
        after.take(2).map(String::from).collect::<Vec<_>>()
    };
    assert_eq!(size("", true), ["14.000", "pt"]);
    assert_eq!(size("style = { font_size = 20 }", true), ["20.000", "pt"]);
    assert_eq!(size("", false), size("style = { font_size = 0.035 }", false));
}

const LAYERED: &str = r##"
[[games.elements]]
type = "text"
id = "title"
name = "Title"
text = "{game.name}"
pos = [0.1, 0.1]
style = { font_size = 0.05 }

[[games.elements]]
type = "stack"
id = "info"
pos = [0.5, 0.5]

[[games.elements.children]]
type = "text"
text = "{game.year}"

[aspects."4:3".games.title]
pos = [0.2, 0.1]
"##;

/// The creator with `text` open on the Games screen and its first element selected.
fn creator(text: &str, layer: Layer) -> CreatorDlg {
    let mut d = CreatorDlg::new();
    d.doc = Some(Doc::new("t".into(), "/nonexistent/shell".into(), text).expect("a theme"));
    d.view = ViewKind::Games;
    d.sel = Some(ElPath::top(0));
    d.layer = layer;
    d
}

/// The whole panel drawn frame after frame, as the creator draws it.
struct Frames {
    _root: tempfile::TempDir,
    st: AppState,
    ctx: egui::Context,
    pal: Pal,
}

impl Frames {
    fn new() -> Frames {
        let root = tempfile::tempdir().expect("a folder");
        let st = AppState::for_test(root.path());
        Frames { _root: root, st, ctx: egui::Context::default(), pal: Pal::from_palette(&Palette::default()) }
    }

    /// One frame of the panel, 300 points high, given `events`: each text it painted and where.
    fn frame(&mut self, d: &mut CreatorDlg, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        self.clipped(d, events).into_iter().map(|(text, at, _)| (text, at)).collect()
    }

    /// The same, with the part of the panel each text may show in.
    fn clipped(&mut self, d: &mut CreatorDlg, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let (st, pal) = (&mut self.st, &self.pal);
        let mut out = self.ctx.run_ui(input, |ui| show(ui, st, d, pal, 300.0));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos, c.clip_rect)),
                _ => None,
            })
            .collect()
    }

    /// The texts of a frame that are inside the part of the panel they show in.
    fn seen(&mut self, d: &mut CreatorDlg, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let texts = self.clipped(d, events);
        texts
            .into_iter()
            .filter(|(_, at, clip)| clip.contains(*at + egui::vec2(2.0, 6.0)))
            .map(|(t, at, _)| (t, at))
            .collect()
    }

    /// One frame of the whole creator window, the values list over it when it is open, given
    /// `events`: each text it painted and where.
    fn window(&mut self, d: &mut CreatorDlg, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1480.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let (st, pal) = (&mut self.st, &self.pal);
        // The theme has no folder to save into: as while a save is under way, none is started.
        d.saving = true;
        let mut out = self.ctx.run_ui(input, |ui| {
            super::super::show(&ui.ctx().clone(), st, d, pal, &egui::FontFamily::Proportional);
        });
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.pos)),
                _ => None,
            })
            .collect()
    }
}

fn wheel_turn(at: egui::Pos2, dy: f32) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(at),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn run(d: &mut CreatorDlg, command: Command) {
    let ctx = egui::Context::default();
    header_asked(&ctx, d, header::Asked { command: Some(command), ..Default::default() });
}

fn first(d: &CreatorDlg) -> Element {
    d.doc.as_ref().and_then(|doc| doc.file.games.elements.first().cloned()).expect("an element")
}

#[test]
fn the_count_says_how_many_of_the_drawn_settings_the_element_sets() {
    for (_, doc) in super::controls::tests::built_ins() {
        for (e, place, top) in super::controls::tests::elements(&doc.file) {
            let Some(kind) = KINDS.iter().find(|k| k.key == e.kind()) else { continue };
            let shown = e.to_table().expect("a table");
            let bare = Table::from_iter([("type".to_string(), toml::Value::String(e.kind().to_string()))]);
            let defaults = Element::from_table(bare).to_table().expect("a table");
            let walked: Vec<String> = draw(&e, &doc.file.palette, place, top, false, vec![])
                .keys
                .into_iter()
                .filter(|k| !k.contains('.') || (k.starts_with("transitions.") && k.matches('.').count() == 1))
                .collect();
            let set = walked
                .iter()
                .filter(|k| {
                    let at = |t: &Table| layers::value_at(t, k).cloned();
                    at(&shown).is_some_and(|v| Some(v) != at(&defaults))
                })
                .count();
            assert_eq!(row::count(kind, place, &shown, &defaults), (set, walked.len()), "{}", e.kind());
        }
    }
}

#[test]
fn no_drawn_setting_is_wider_than_the_panel() {
    for (name, doc) in super::controls::tests::built_ins() {
        for (e, place, top) in super::controls::tests::elements(&doc.file) {
            let width = draw(&e, &doc.file.palette, place, top, true, vec![]).width;
            assert!(width <= WIDE_WIDTH + 0.5, "{name}: a {} drew {width} pt wide", e.kind());
        }
    }
}

#[test]
fn every_element_of_the_built_ins_copied_as_toml_pastes_back_the_same() {
    for (name, doc) in super::controls::tests::built_ins() {
        for (e, _, _) in super::controls::tests::elements(&doc.file) {
            let text = element_toml(&e);
            let back = parse_element(&text).map(|b| b.to_table().expect("a table"));
            assert_eq!(back, Ok(e.to_table().expect("a table")), "{name}: {}\n{text}", e.kind());
        }
    }
    let lines = parse_element("type = \"text\"\ntext = \"\"\"\nOne\n[theme]\nTwo\"\"\"").expect("a text");
    assert_eq!(parse_element(&element_toml(&lines)), Ok(lines));
}

#[test]
fn the_element_ends_at_the_first_header_outside_a_string() {
    let after = "[palette]\naccent = \"#000000\"\n";
    for own in [
        r#"type = "text"
text = """
[theme]
\"""
[x]""""
"#,
        r#"type = "text"
text = '''
[theme]
'''
"#,
        r#"type = "text"
text = '"""'
note = "\"'''" # """
"#,
        r#"type = "text"
text = "€"

[[games.elements.children]]
type = "rect"
"#,
    ] {
        assert_eq!(own_part(&format!("{own}{after}")), own);
    }
}

#[test]
fn a_line_of_a_string_that_starts_like_a_header_is_copied_and_pasted_as_it_is() {
    let e = parse_element(
        "type = \"stack\"\nnote = \"Hello\\n[[A]] to start\\n[[games.elements.B]]\"\n\n\
         [[children]]\ntype = \"text\"\ntext = \"x\\n[[C]]\"\n",
    )
    .expect("a stack");
    let text = element_toml(&e);
    for line in ["[[A]] to start", "[[games.elements.B]]", "[[C]]", "[[children]]"] {
        assert!(text.lines().any(|l| l.starts_with(line)), "{line} in\n{text}");
    }
    assert_eq!(parse_element(&text).map(|b| b.to_table().ok()), Ok(e.to_table().ok()));
    let typed = "type = \"text\"\ntext = '''\n[[A]]\n'''\n";
    assert_eq!(
        parse_element(typed).map(|e| e.to_table().ok().and_then(|t| t.get("text").cloned())),
        Ok(Some(toml::Value::String("[[A]]\n".into())))
    );
}

#[test]
fn an_element_of_many_header_lines_in_its_strings_is_copied_at_once() {
    let lines: String = (0..20_000).map(|i| format!("[x{i}]\n")).collect();
    let notes: String = (0..4).map(|n| format!("note{n} = \"\"\"\n{lines}\"\"\"\n")).collect();
    let e = parse_element(&format!("type = \"text\"\ntext = \"y\"\n{notes}")).expect("a text");
    let start = std::time::Instant::now();
    let text = element_toml(&e);
    assert!(text.len() > 250_000, "{} bytes", text.len());
    assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
    assert_eq!(parse_element(&text), Ok(e));
}

#[test]
fn the_advanced_pane_makes_its_toml_again_only_when_the_theme_or_selection_changed() {
    let (one, two) = (element("type = \"text\"\ntext = \"one\""), element("type = \"text\"\ntext = \"two\""));
    let at = |rev| (1, rev, ViewKind::Games, ElPath::top(0), Layer::Base);
    let mut pane = RawPane::default();
    assert_eq!(pane.toml(at(1), &one), element_toml(&one));
    assert_eq!(pane.toml(at(1), &two), element_toml(&one), "the same state: what was made for it");
    assert_eq!(pane.toml(at(2), &two), element_toml(&two));
}

#[test]
fn the_toml_copied_is_the_element_as_the_layer_shows_it() {
    let d = creator(LAYERED, Layer::Aspect("4:3".into()));
    let doc = d.doc.as_ref().expect("a theme");
    let copied = shown_toml(&doc.file, &d.layer, d.view, &ElPath::top(0)).expect("the element");
    let shown = ops::shown_in_layer(&doc.file, &d.layer, d.view, &doc.file.games.elements[0]);
    assert_eq!(copied, element_toml(&shown));
    assert!(copied.contains("pos = [0.2, 0.1]"), "{copied}");
}

#[test]
fn pasting_over_an_element_is_one_undo_step() {
    let mut d = creator(LAYERED, Layer::Base);
    let before = first(&d);
    let doc = d.doc.as_mut().expect("a theme");
    paste_over(
        doc,
        &Layer::Base,
        ViewKind::Games,
        &ElPath::top(0),
        "type = \"rect\"\nid = \"title\"\ncolor = \"#ff0000\"",
    )
    .expect("pasted");
    assert_eq!(first(&d).kind(), "rect");
    let doc = d.doc.as_mut().expect("a theme");
    assert_eq!(doc.undo_label(), Some("Paste over an element"));
    assert!(doc.undo());
    assert_eq!(first(&d), before);
    let doc = d.doc.as_mut().expect("a theme");
    assert!(paste_over(doc, &Layer::Base, ViewKind::Games, &ElPath::top(0), "not = [toml").is_err());
    assert_eq!(doc.undo_label(), None, "nothing to undo after text that isn't an element");
}

#[test]
fn back_to_the_kinds_defaults_keeps_the_name_id_and_parts_in_one_step() {
    let mut d = creator(LAYERED, Layer::Base);
    let before = d.doc.as_ref().expect("a theme").file.clone();
    run(&mut d, Command::BackToDefaults);
    let back = first(&d);
    assert_eq!((back.common().name.as_str(), back.common().id.as_str()), ("Title", "title"));
    assert_eq!(back.common().pos, Element::from_table(Table::from_iter([("type".into(), "text".into())])).common().pos);
    d.sel = Some(ElPath::top(1));
    run(&mut d, Command::BackToDefaults);
    let stack = d.doc.as_ref().expect("a theme").file.games.elements[1].clone();
    assert_eq!(stack.children().len(), 1, "a stack keeps its parts");
    let doc = d.doc.as_mut().expect("a theme");
    assert!(doc.undo() && doc.undo());
    assert_eq!(doc.file, before, "two commands, two undo steps");
}

#[test]
fn undo_everything_a_layer_sets_is_one_step_and_leaves_the_theme_itself() {
    let mut d = creator(LAYERED, Layer::Aspect("4:3".into()));
    let before = d.doc.as_ref().expect("a theme").file.clone();
    run(&mut d, Command::UndoLayer);
    let doc = d.doc.as_mut().expect("a theme");
    assert!(doc.file.aspects.get("4:3").is_none_or(|o| !o.games.contains_key("title")));
    assert_eq!(doc.file.games, before.games, "the theme's own element is as it was");
    assert!(doc.undo());
    assert_eq!(doc.file, before);
}

#[test]
fn opening_and_closing_every_group_is_remembered_for_every_element() {
    let mut d = creator(LAYERED, Layer::Base);
    run(&mut d, Command::CloseGroups);
    assert!(Group::ALL.iter().all(|g| d.insp.groups.get(g) == Some(&false)));
    run(&mut d, Command::OpenGroups);
    assert!(Group::ALL.iter().all(|g| d.insp.groups.get(g) == Some(&true)));
}

#[test]
fn a_search_draws_only_what_it_found_and_the_foot_counts_it() {
    let (_, doc) =
        super::controls::tests::built_ins().into_iter().find(|(n, _)| n == "lodestar.toml").expect("Lodestar");
    let shelf = doc.file.games.elements.iter().find(|e| e.common().name == "shelf").expect("the shelf").clone();
    let kind = KINDS.iter().find(|k| k.key == "carousel").expect("a carousel");
    let place = Place { parent: Parent::Screen, desktop: false, base: true };
    let shown = shelf.to_table().expect("a table");
    let defaults =
        Element::from_table(Table::from_iter([("type".into(), "carousel".into())])).to_table().expect("a table");
    let found = search::in_element(&search::Query::new("corner").expect("words"), kind, place, &shown, &defaults);
    let here: Vec<&str> = found.iter().filter(|f| f.dim.is_none()).map(|f| f.path.as_str()).collect();
    assert!(here.contains(&"corner_radius") && found.iter().any(|f| f.dim.is_some()), "{found:?}");
    let drawn =
        super::controls::tests::draw_found(&shelf, &doc.file.palette, place, true, false, vec![], Some(&found)).keys;
    let within = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}.")) || b.starts_with(&format!("{a}."));
    for key in &drawn {
        assert!(here.iter().any(|f| within(f, key)), "{key} was drawn but not found");
    }
    for f in here.iter().filter(|f| !f.contains('.')) {
        assert!(drawn.iter().any(|k| k == f), "{f} was found but not drawn");
    }
    let unused = found.len() - here.len();
    assert_eq!(
        showing(here.len(), 47, unused),
        format!("Showing {} of 47 settings, and {unused} it doesn't use", here.len())
    );
    assert_eq!(showing(1, 1, 0), "Showing 1 of 1 setting");
}

#[test]
fn the_theme_own_settings_the_search_finds_are_counted_once_per_state_and_text() {
    let doc = Doc::new("t".into(), "/nonexistent/shell".into(), "[desktop]\nwindow_radius = 12\n").expect("a theme");
    let mut memory = Memory::default();
    let n = memory.found_in_sections(&doc, "radius");
    let Ok(toml::Value::Table(file)) = toml::Value::try_from(&doc.file) else { panic!("a table") };
    assert_eq!(n, search::in_sections(&search::Query::new("radius").expect("words"), &file));
    assert!(n > 0);
    assert_eq!(memory.found_in_sections(&doc, "no such words anywhere"), 0);
}

/// The top-level settings drawn for `e` (an element's moments of motion counted one by one)
/// before "All settings" is opened, every group open.
fn by_default(e: &Element) -> Vec<String> {
    let groups: HashMap<Group, bool> = Group::ALL.into_iter().map(|g| (g, true)).collect();
    let shows = Shows { everything: false, all: false, groups: &groups, found: None };
    let place = Place { parent: Parent::Screen, desktop: false, base: true };
    super::controls::tests::draw_shows(e, &Palette::default(), place, true, false, vec![], shows)
        .keys
        .into_iter()
        .filter(|k| !k.contains('.') || (k.starts_with("transitions.") && k.matches('.').count() == 1))
        .collect()
}

#[test]
fn the_shelf_and_the_title_show_what_they_set_and_their_main_settings_and_the_rest_waits() {
    let (_, doc) =
        super::controls::tests::built_ins().into_iter().find(|(n, _)| n == "lodestar.toml").expect("Lodestar");
    let named =
        |name: &str| doc.file.games.elements.iter().find(|e| e.common().name == name).expect("an element").clone();
    let place = Place { parent: Parent::Screen, desktop: false, base: true };
    for (name, rows) in [("shelf", 25), ("title", 12)] {
        let e = named(name);
        let shown = by_default(&e);
        assert_eq!(shown.len(), rows, "{name}: {shown:?}");
        assert!(!shown.contains(&"id".to_string()), "an id waits behind All settings");
        let kind = KINDS.iter().find(|k| k.key == e.kind()).expect("a kind");
        let t = e.to_table().expect("a table");
        let d = Element::from_table(Table::from_iter([("type".into(), e.kind().into())])).to_table().expect("a table");
        let all = row::count(kind, place, &t, &d).1;
        assert_eq!(row::hidden(kind, place, &t, &d, &[]), all - rows, "{name}: the line counts what waits");
    }
}

#[test]
fn going_to_the_layer_that_wins_edits_there_and_scrolls_back_to_the_row() {
    let mut d = creator(LAYERED, Layer::Base);
    jump(&mut d, layers::Source::Aspect("4:3".into()), "pos".into());
    assert_eq!(d.layer, Layer::Aspect("4:3".into()));
    assert_eq!(d.pv.shape, super::super::preview::Shape::from_key("4:3"), "the preview shows that shape");
    assert_eq!(d.insp.reveal.as_deref(), Some("pos"));
    assert!(d.insp.flash.as_ref().is_some_and(|f| f.lights("pos")));
    jump(&mut d, layers::Source::Console("platform:snes".into()), "pos".into());
    assert_eq!(d.layer, Layer::Console("platform:snes".into()));
    jump(&mut d, layers::Source::Scheme("night".into()), "style.color".into());
    assert_eq!(d.page, super::super::Page::Colours, "a colour scheme is changed on the Colours page");
}

#[test]
fn taking_a_setting_back_in_a_layer_leaves_the_theme_and_is_one_step() {
    let mut d = creator(LAYERED, Layer::Aspect("4:3".into()));
    let before = d.doc.as_ref().expect("a theme").file.clone();
    let mut banner = None;
    let doc = d.doc.as_mut().expect("a theme");
    take_back(doc, &Layer::Aspect("4:3".into()), ViewKind::Games, &ElPath::top(0), "pos", &mut banner);
    assert!(banner.is_none());
    assert!(doc.file.aspects.get("4:3").is_none_or(|o| o.games.get("title").is_none_or(|t| !t.contains_key("pos"))));
    assert_eq!(doc.file.games, before.games);
    assert!(doc.undo());
    assert_eq!(doc.file, before);
}

#[test]
fn a_number_typed_past_its_range_says_what_is_used_instead() {
    let mut d = creator("[[games.elements]]\ntype = \"carousel\"\nid = \"shelf\"\n", Layer::Base);
    let doc = d.doc.as_mut().expect("a theme");
    let edit = |n| vec![Edit { key: "visible_items".into(), value: Some(toml::Value::Integer(n)), gesture: 1 }];
    let mut banner = None;
    let flash = apply(doc, &Layer::Base, ViewKind::Games, &ElPath::top(0), edit(999), &mut banner).expect("a flash");
    assert_eq!((flash.key.as_str(), flash.words.as_deref()), ("visible_items", Some("The most is 50, so 50 is used.")));
    assert!(apply(doc, &Layer::Base, ViewKind::Games, &ElPath::top(0), edit(12), &mut banner).is_none());
}

#[test]
fn a_wheel_turn_over_the_settings_scrolls_them_all_at_once() {
    let ctx = egui::Context::default();
    let panel = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(360.0, 700.0));
    let turn = |at: egui::Pos2| {
        let events = wheel_turn(at, -200.0);
        let mut out = (None, egui::Vec2::ONE);
        ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            out = (wheel(ui.ctx(), panel), ui.input(|i| i.smooth_scroll_delta));
        })
        .textures_delta
        .clear();
        out
    };
    assert_eq!(turn(egui::pos2(200.0, 300.0)), (Some(-200.0), egui::Vec2::ZERO), "all of it, in this frame");
    assert_eq!(turn(egui::pos2(20.0, 300.0)).0, None, "a turn over the preview is the preview's");
}

#[test]
fn a_wheel_turn_past_the_end_stops_there_and_the_settings_stay_still() {
    let mut d = creator(LAYERED, Layer::Base);
    let mut frames = Frames::new();
    frames.frame(&mut d, vec![]);
    let turned = frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 250.0), -4000.0));
    let after: Vec<_> = (0..8).map(|_| frames.frame(&mut d, vec![])).collect();
    assert!(after.iter().all(|f| *f == turned), "the rows stay where the turn left them");
    let still = frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 250.0), -200.0));
    assert_eq!(still, turned, "a further turn at the end moves nothing");
}

const UNREADABLE: &str = r##"
[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"
opacity = "half"
style = { font_size = 0.05, color = "#ff0000" }
"##;

/// A press and a release of the main button at `at`, a frame each.
fn click_at(at: egui::Pos2) -> [Vec<egui::Event>; 2] {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    [vec![egui::Event::PointerMoved(at), button(true)], vec![button(false)]]
}

/// Where `text` was painted, a little inside it; with `beside`, the one on the same line as
/// that label.
fn painted(texts: &[(String, egui::Pos2)], text: &str, beside: Option<&str>) -> egui::Pos2 {
    let line = beside.map(|label| texts.iter().find(|(t, _)| t == label).expect("the label").1.y);
    let at = texts.iter().find(|(t, at)| t == text && line.is_none_or(|y| (at.y - y).abs() < 8.0));
    at.expect("the text").1 + egui::vec2(4.0, 4.0)
}

/// The panel jumps to the unreadable opacity by `jump`; the frame after, the opacity field is
/// clicked where it is drawn once the panel has settled, and 50 typed: the opacity the theme
/// ends up with.
fn typed_straight_after(jump: impl Fn(&mut CreatorDlg, &mut Frames, &[(String, egui::Pos2)])) -> toml::Value {
    let jumped = |frames: &mut Frames| {
        let mut d = creator(UNREADABLE, Layer::Base);
        let first_frame = frames.frame(&mut d, vec![]);
        jump(&mut d, frames, &first_frame);
        frames.frame(&mut d, vec![]);
        d
    };
    let mut settled = Frames::new();
    let mut d = jumped(&mut settled);
    let texts = (0..4).map(|_| settled.frame(&mut d, vec![])).last().expect("a frame");
    let field = painted(&texts, "100", Some("Opacity"));
    let mut frames = Frames::new();
    let mut d = jumped(&mut frames);
    for events in click_at(field) {
        frames.frame(&mut d, events);
    }
    frames.frame(&mut d, vec![egui::Event::Text("50".into())]);
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frames.frame(&mut d, vec![enter]);
    first(&d).to_table().expect("a table").get("opacity").cloned().unwrap_or(toml::Value::Boolean(false))
}

#[test]
fn a_click_straight_after_show_lands_on_the_row_it_scrolled_to() {
    let from_check_page = typed_straight_after(|d, _, _| {
        d.sel = Some(ElPath::top(0));
        d.insp.reveal = Some("opacity".into());
    });
    assert_eq!(from_check_page, toml::Value::Float(0.5), "the Check page's Show");
    let from_foot = typed_straight_after(|d, frames, texts| {
        for events in click_at(painted(texts, "Show", None)) {
            frames.frame(d, events);
        }
    });
    assert_eq!(from_foot, toml::Value::Float(0.5), "the panel foot's Show");
}

#[test]
fn the_settings_hold_still_under_a_press_and_jump_to_a_row_after_it() {
    let mut frames = Frames::new();
    let mut d = creator(UNREADABLE, Layer::Base);
    let before = frames.frame(&mut d, vec![]);
    let style = painted(&before, "▾ 7 of 10 set", None);
    d.insp.reveal = Some("opacity".into());
    let [press, release] = click_at(style);
    let held = frames.frame(&mut d, press);
    assert_eq!(painted(&held, "▾ 7 of 10 set", None), style, "nothing moves under the press");
    frames.frame(&mut d, release);
    let after = (0..2).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    let opacity = painted(&after, "Opacity", None);
    assert!(opacity.y < 280.0, "then it shows the row, at {opacity:?}");
    frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 200.0), 4000.0));
    let top = frames.frame(&mut d, vec![]);
    assert!(top.iter().any(|(t, _)| t == "▸ 7 of 10 set"), "the click closed the group drawn under it");
}

/// A theme with a control of the desktop window and a colour scheme, so their pages open too.
const OWN: &str = r##"
[[games.elements]]
type = "text"
id = "title"
text = "{game.name}"

[desktop.controls.button]
height = 30.0

[color_schemes.night]
label = "Night"
"##;

/// The tables at `rows` (and one level into them) that fold open: their keys under `at`, their
/// labels and the label of the first row each shows.
fn tables(
    rows: &[&'static fields::Row],
    at: &str,
    place: Place,
    depth: usize,
) -> Vec<(String, &'static str, &'static str)> {
    let mut out = vec![];
    let empty = Table::new();
    for row in rows {
        let fields::Widget::Table(sub) = row.widget else { continue };
        // An element's motion is drawn as its moments, not as a table.
        if row.group == fields::Group::Motion
            || matches!(row.verdict(place, rows, &empty, &empty), fields::Verdict::Absent(_))
        {
            continue;
        }
        let refs: Vec<&'static fields::Row> = sub.iter().collect();
        let first =
            refs.iter().find(|r| !matches!(r.verdict(place, &refs, &empty, &empty), fields::Verdict::Absent(_)));
        let key = if at.is_empty() { row.path.to_string() } else { format!("{at}.{}", row.path) };
        out.push((key.clone(), row.label, first.map_or("", |r| r.label)));
        if depth == 0 {
            out.extend(tables(&refs, &key, place, 1));
        }
    }
    out
}

/// Where the "▸" of the row labelled `label` is, among `texts`: of those on screen, the one
/// `pick` prefers.
fn fold_button(texts: &[(String, egui::Pos2)], label: &str, pick: impl Fn(f32) -> f32) -> Option<egui::Pos2> {
    let lines = texts.iter().filter(|(t, _)| t == label).filter_map(|(_, at)| {
        texts.iter().find(|(t, b)| t.starts_with("▸ ") && (b.y - at.y).abs() < 4.0 && b.x > at.x).map(|(_, b)| *b)
    });
    lines.min_by(|a, b| pick(a.y).total_cmp(&pick(b.y)))
}

/// With the creator showing the row labelled `label` at `key` at the foot of the settings, a
/// click on its "▸" opens it, and the row and the first of its own (`first`) show.
fn opens_at_the_foot(mut d: CreatorDlg, key: &str, label: &str, first: &str) {
    let mut frames = Frames::new();
    d.insp.reveal = Some(key.to_string());
    for _ in 0..3 {
        frames.frame(&mut d, vec![]);
    }
    let texts = frames.seen(&mut d, vec![]);
    let at = fold_button(&texts, label, |y| (y - 190.0).abs()).unwrap_or_else(|| panic!("{key}: its row\n{texts:?}"));
    frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 190.0), 300.0 - 20.0 - at.y));
    let texts = frames.seen(&mut d, vec![]);
    let at = fold_button(&texts, label, |y| -y).unwrap_or_else(|| panic!("{key}: its row at the foot\n{texts:?}"));
    for events in click_at(at + egui::vec2(6.0, 6.0)) {
        frames.frame(&mut d, events);
    }
    let texts = frames.seen(&mut d, vec![]);
    let row = texts.iter().filter(|(t, _)| t == label).map(|(_, at)| at.y);
    let opened = |y: f32| {
        texts.iter().any(|(t, at)| t.starts_with("▾ ") && (at.y - y).abs() < 4.0)
            && texts.iter().any(|(t, at)| t == first && at.y > y + 10.0 && at.y < y + 90.0)
    };
    assert!(row.clone().any(opened), "{key}: “{first}” shows under “{label}” once opened\n{texts:?}");
}

#[test]
fn every_table_opened_at_the_foot_of_the_settings_shows_its_rows() {
    let file: Vec<&'static fields::Row> = fields::rows_for_file().iter().collect();
    let sections = ["theme", "palette", "fonts", "desktop", "desktop.controls.button", "color_schemes.night"];
    let mut n = 0;
    for section in sections {
        let row = fields::row_at(&file, section).expect("a section");
        let rows = match row.widget {
            fields::Widget::Table(rows) => rows,
            fields::Widget::Map(entry) => entry.table().expect("entries are tables"),
            _ => continue,
        };
        let refs: Vec<&'static fields::Row> = rows.iter().collect();
        let place = Place { parent: Parent::Screen, desktop: section.starts_with("desktop"), base: true };
        for (key, label, first) in tables(&refs, "", place, 0) {
            let mut d = creator(OWN, Layer::Base);
            d.sel = None;
            opens_at_the_foot(d, &format!("{section}.{key}"), label, first);
            n += 1;
        }
    }
    let mut kinds = 0;
    for kind in KINDS.iter() {
        let text = format!("[[games.elements]]\ntype = \"{}\"\nid = \"x\"\n", kind.key);
        let place = Place { parent: Parent::Screen, desktop: false, base: true };
        for (key, label, first) in tables(&kind.rows(), "", place, 0) {
            let mut d = creator(&text, Layer::Base);
            d.insp.everything = true;
            opens_at_the_foot(d, &key, label, first);
            n += 1;
            kinds += 1;
        }
    }
    assert!(n >= 25 && kinds >= 4, "{n} tables, {kinds} of elements");
}

#[test]
fn every_group_opened_at_the_foot_of_the_settings_shows_its_rows() {
    let mut n = 0;
    for kind in KINDS.iter() {
        let text = format!("[[games.elements]]\ntype = \"{}\"\nid = \"x\"\n", kind.key);
        let fresh = || {
            let mut d = creator(&text, Layer::Base);
            d.insp.all.insert(kind.key);
            d
        };
        let mut frames = Frames::new();
        let mut d = fresh();
        let closed: Vec<String> =
            frames.frame(&mut d, vec![]).into_iter().map(|(t, _)| t).filter(|t| t.starts_with("▸ ")).collect();
        for heading in closed.iter().filter(|t| !t.starts_with("▸ All settings")) {
            let (mut frames, mut d) = (Frames::new(), fresh());
            let at = painted(&frames.frame(&mut d, vec![]), heading, None);
            frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 190.0), 300.0 - 20.0 - at.y));
            let at = painted(&frames.frame(&mut d, vec![]), heading, None);
            for events in click_at(at) {
                frames.frame(&mut d, events);
            }
            let open = heading.replacen('▸', "▾", 1);
            let texts = frames.seen(&mut d, vec![]);
            let top = texts
                .iter()
                .find(|(t, _)| *t == open)
                .unwrap_or_else(|| panic!("{} {heading}: open\n{texts:?}", kind.key))
                .1
                .y;
            assert!(texts.iter().any(|(_, at)| at.y > top + 10.0), "{} {heading}: its rows show\n{texts:?}", kind.key);
            n += 1;
        }
    }
    assert!(n >= KINDS.len() * 2, "{n} groups");
}

/// A theme that sets a row of each of its own sections.
const SETS_ITS_OWN: &str = r##"
[theme]
name = "Probe"
author = "Tester"

[palette]
accent = "#4c8dff"

[fonts]
regular = "fonts/probe.ttf"

[desktop.frame.inset]
corner_radius = 16.0

[desktop.controls.button]
height = 30.0

[sounds]
scroll = "probe.wav"

[color_schemes.night]
label = "Nightly"

[collection_art.snes]
card = "art/probe.png"
"##;

/// The theme's own section `section` open at its row `key` (labelled `label`), and the label
/// clicked: the creator, its frames and what its menu shows.
fn own_row_menu(section: &str, key: &str, label: &str) -> (CreatorDlg, Frames, Vec<(String, egui::Pos2)>) {
    let mut frames = Frames::new();
    let mut d = creator(SETS_ITS_OWN, Layer::Base);
    d.sel = None;
    d.insp.section = Some(section.to_string());
    d.insp.reveal = Some(format!("{section}.{key}"));
    let texts = (0..3).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    // The last: a section's heading may be its one row's label too.
    let at = texts.iter().rfind(|(t, _)| t == label).unwrap_or_else(|| panic!("{section}: {label}\n{texts:?}")).1;
    for events in click_at(at + egui::vec2(4.0, 4.0)) {
        frames.frame(&mut d, events);
    }
    let menu = frames.frame(&mut d, vec![]);
    (d, frames, menu)
}

#[test]
fn a_setting_the_theme_sets_in_its_own_sections_says_so_and_goes_back_to_the_default() {
    let set = [
        ("theme", "author", "Author", "Tester"),
        ("palette", "accent", "Accent", "#4c8dff"),
        ("fonts", "regular", "Regular", "fonts/probe.ttf"),
        ("desktop", "frame.inset.corner_radius", "Window corners", "corner_radius"),
        ("desktop.controls.button", "height", "Height", "height"),
        ("sounds", "sounds", "Sounds", "probe.wav"),
        ("color_schemes.night", "label", "Name", "Nightly"),
        ("collection_art.snes", "card", "Card", "art/probe.png"),
    ];
    for (section, key, label, written) in set {
        let (mut d, mut frames, menu) = own_row_menu(section, key, label);
        let says = |text: &str| menu.iter().any(|(t, _)| t == text);
        assert!(says("Set by the theme itself."), "{section} {label}: who sets it\n{menu:?}");
        let saved = || d.doc.as_ref().and_then(|doc| doc.file.to_theme_toml(None).ok()).expect("saves");
        assert!(saved().contains(written), "{section} {label}");
        for events in click_at(painted(&menu, "Back to the default", None)) {
            frames.frame(&mut d, events);
        }
        let saved = d.doc.as_ref().and_then(|doc| doc.file.to_theme_toml(None).ok()).expect("saves");
        assert!(!saved.contains(written), "{section} {label}: taken back\n{saved}");
    }
    let unset = [
        ("theme", "version", "Version"),
        ("palette", "danger", "Danger"),
        ("fonts", "bold", "Bold"),
        ("desktop", "background_image_below_bar", "Art below bar"),
        ("desktop.controls.button", "marker", "Marker"),
        ("music", "music", "Music"),
        ("collection_art.snes", "device", "Device"),
    ];
    for (section, key, label) in unset {
        let (_, _, menu) = own_row_menu(section, key, label);
        let says = |text: &str| menu.iter().any(|(t, _)| t == text);
        assert!(says("Nothing sets it: the default shows."), "{section} {label}\n{menu:?}");
        assert!(!says("Back to the default"), "{section} {label}: nothing to take back");
    }
}

#[test]
fn a_found_key_line_shows_only_under_the_row_it_was_found_on() {
    let mut frames = Frames::new();
    let mut d = creator(SETS_ITS_OWN, Layer::Base);
    d.sel = None;
    d.insp.section = Some("desktop".into());
    d.insp.search = "window corners".into();
    let nested = "The content's corners: Desktop window ▸ Window corners.";
    let below = |texts: &[(String, egui::Pos2)], label: &str, what: &str| {
        let y = texts.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("{label}\n{texts:?}")).1.y;
        texts.iter().any(|(t, at)| t == what && at.y > y && at.y < y + 30.0)
    };
    let top = (0..3).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    for what in ["frame.inset.corner_radius", nested] {
        assert!(!below(&top, "Window corners", what), "its label says why it was found\n{top:?}");
    }
    frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 200.0), -400.0));
    let foot = frames.frame(&mut d, vec![]);
    assert!(below(&foot, "Corners", nested), "Frame ▸ Inset ▸ Corners says why\n{foot:?}");
}

#[test]
fn a_row_found_by_the_words_of_its_help_shows_its_help() {
    let mut frames = Frames::new();
    let mut d = creator("[[games.elements]]\ntype = \"carousel\"\nid = \"shelf\"\n", Layer::Base);
    d.insp.search = "names under the covers".into();
    let texts = (0..3).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    let help = fields::rows_for_kind("carousel").into_iter().find(|r| r.path == "item_text").expect("a row").help;
    let label = texts.iter().find(|(t, _)| t == "Item text").unwrap_or_else(|| panic!("{texts:?}")).1.y;
    let said = texts.iter().find(|(t, _)| t == help).unwrap_or_else(|| panic!("its help\n{texts:?}")).1.y;
    let next = texts.iter().find(|(t, _)| t == "Caption").expect("the next row").1.y;
    assert!(said > label && said < next, "under the row\n{texts:?}");
    assert!(help.contains("on this controller screen"), "{help}");
}

#[test]
fn a_search_of_the_whole_theme_lists_the_elements_it_finds_settings_of() {
    let mut frames = Frames::new();
    let text = "[[games.elements]]\ntype = \"carousel\"\nid = \"shelf\"\nname = \"Shelf\"\n\n[[games.elements]]\n\
                type = \"stack\"\nid = \"panel\"\n\n[[games.elements.children]]\ntype = \"grid\"\nid = \"tiles\"\n\
                name = \"Tiles\"\n";
    let mut d = creator(text, Layer::Base);
    d.sel = None;
    d.insp.search = "names under the covers".into();
    (0..3).for_each(|_| _ = frames.frame(&mut d, vec![]));
    frames.frame(&mut d, wheel_turn(egui::pos2(200.0, 200.0), -150.0));
    let texts = frames.seen(&mut d, vec![]);
    let heading = texts.iter().find(|(t, _)| t == "Elements on this screen").unwrap_or_else(|| panic!("{texts:?}"));
    let shelf = painted(&texts, "▸ Shelf", None);
    let tiles = painted(&texts, "▸ Tiles", None);
    assert!(heading.1.y < shelf.y && shelf.y < tiles.y, "in the list's order\n{texts:?}");
    assert!(!texts.iter().any(|(t, _)| t.contains("Stack ·")), "a stack has no such setting\n{texts:?}");
    for events in click_at(tiles) {
        frames.frame(&mut d, events);
    }
    assert_eq!(d.sel, Some(ElPath::top(1).child(Nest::Children, 0)), "the grid inside the stack");
    assert_eq!(d.insp.search, "names under the covers", "the search is kept");
    let texts = (0..2).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    assert!(texts.iter().any(|(t, _)| t.starts_with("Showing 2 of ")), "what it found there\n{texts:?}");
}

#[test]
fn a_condition_says_under_its_field_whether_it_holds_now() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\n\
                 visible_if = \"({game.installed} && {game.favorite})\"\nhidden_if = \"!{game.favorite}\"\n";
    let mut d = creator(theme, Layer::Base);
    let mut frames = Frames::new();
    d.insp.reveal = Some("hidden_if".into());
    let texts: Vec<String> = (0..4).flat_map(|_| frames.frame(&mut d, vec![])).map(|(t, _)| t).collect();
    let said = |line: &str| texts.iter().any(|t| t == line);
    assert!(said("Now: false · {game.installed} is empty · {game.favorite} is empty"), "{texts:?}");
    assert!(said("Now: true · {game.favorite} is empty"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t.starts_with("Now: (")),
        "the values aren't put in the condition's place: {texts:?}"
    );
}

/// A text shown by `condition`, its "Shows when" row scrolled to: the creator, its frames and
/// what the settled panel shows.
fn shown_when(condition: &str) -> (CreatorDlg, Frames, Vec<(String, egui::Pos2)>) {
    let theme = format!("[[games.elements]]\ntype = \"text\"\ntext = \"x\"\nvisible_if = \"{condition}\"\n");
    let mut d = creator(&theme, Layer::Base);
    let mut frames = Frames::new();
    d.insp.reveal = Some("visible_if".into());
    let settled = (0..4).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
    (d, frames, settled)
}

fn key_press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// The text of a condition field `condition`, after a click in it and then `events`, one
/// frame each.
fn typed_in_condition(condition: &str, events: Vec<Vec<egui::Event>>) -> (CreatorDlg, Frames) {
    let (mut d, mut frames, settled) = shown_when(condition);
    for events in click_at(painted(&settled, condition, None)) {
        frames.frame(&mut d, events);
    }
    for events in events {
        frames.frame(&mut d, events);
    }
    (d, frames)
}

#[test]
fn a_cut_in_a_field_takes_the_text_out() {
    let select_all = key_press(egui::Key::A, egui::Modifiers::COMMAND);
    let (d, _) = typed_in_condition("{game.favorite} && x", vec![vec![select_all], vec![egui::Event::Cut]]);
    assert_eq!(first(&d).common().visible_if, None, "the cut text is gone from the theme");
}

#[test]
fn text_from_an_input_method_goes_into_a_field_as_one_step_to_undo() {
    let end = key_press(egui::Key::End, egui::Modifiers::NONE);
    let preedit = |text: &str| {
        let n = text.chars().count();
        vec![egui::Event::Ime(egui::ImeEvent::Preedit { text: text.into(), active_range_chars: Some(n..n) })]
    };
    let commit = vec![egui::Event::Ime(egui::ImeEvent::Commit("你".into()))];
    let (mut d, mut frames) =
        typed_in_condition("{game.favorite}", vec![vec![end], preedit("n"), preedit("ni"), commit]);
    assert_eq!(first(&d).common().visible_if.as_deref(), Some("{game.favorite}你"));
    // Composed and committed text stays after the frames that follow.
    (0..2).for_each(|_| _ = frames.frame(&mut d, vec![]));
    assert_eq!(first(&d).common().visible_if.as_deref(), Some("{game.favorite}你"));
    frames.window(&mut d, vec![key_press(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert_eq!(first(&d).common().visible_if.as_deref(), Some("{game.favorite}"));
}

#[test]
fn the_line_under_a_condition_follows_the_condition_in_the_frame_it_changes_in() {
    let now = |texts: &[(String, egui::Pos2)]| -> Vec<String> {
        texts.iter().filter(|(t, _)| t.starts_with("Now:")).map(|(t, _)| t.clone()).collect()
    };
    let next_row = |texts: &[(String, egui::Pos2)]| texts.iter().find(|(t, _)| t == "Hidden when").expect("it").1.y;
    let (mut d, mut frames, settled) = shown_when("{game.favorite}");
    assert_eq!(now(&settled), ["Now: false · {game.favorite} is empty"]);
    for events in click_at(painted(&settled, "{game.favorite}", None)) {
        frames.frame(&mut d, events);
    }
    let end = key_press(egui::Key::End, egui::Modifiers::NONE);
    let typed = frames.frame(&mut d, vec![end, egui::Event::Text(" && {game.name}".into())]);
    assert_eq!(first(&d).common().visible_if.as_deref(), Some("{game.favorite} && {game.name}"));
    assert_eq!(now(&typed), ["Now: false · {game.favorite} is empty · {game.name} is empty"], "as typed");
    assert_eq!(next_row(&typed), next_row(&settled), "the rows under it stay where they are");

    // A value put in from the values list.
    let (mut d, mut frames, settled) = shown_when("{game.favorite}");
    for events in click_at(painted(&settled, "＋ Value", Some("{game.favorite}"))) {
        frames.frame(&mut d, events);
    }
    let field = d.bind.take().expect("the list was asked for").id;
    d.bind_pick = Some((field, "{game.played}".into()));
    let picked = frames.frame(&mut d, vec![]);
    assert_eq!(first(&d).common().visible_if.as_deref(), Some("{game.favorite}{game.played}"));
    assert_eq!(now(&picked), ["Now: false · {game.favorite} is empty · {game.played} is empty"], "as put in");
    assert_eq!(next_row(&picked), next_row(&settled));
}

/// The last place `text` was painted: the panel is drawn after the preview, and the values list
/// after the panel.
fn last_painted(texts: &[(String, egui::Pos2)], text: &str) -> egui::Pos2 {
    texts.iter().rfind(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}\n{texts:?}")).1
}

/// In the whole window: "＋ Value" beside the field holding `field` is clicked.
fn open_values(d: &mut CreatorDlg, frames: &mut Frames, field: &str) {
    let settled = (0..4).map(|_| frames.window(d, vec![])).last().expect("a frame");
    let line = last_painted(&settled, field).y;
    let button = settled.iter().find(|(t, at)| t == "＋ Value" && (at.y - line).abs() < 8.0).expect("its button").1;
    for events in click_at(button + egui::vec2(4.0, 4.0)) {
        frames.window(d, events);
    }
}

/// In the whole window, the values list open: `value` is clicked in it, and one more frame is
/// drawn with no input at all, which is what a mouse leaves it. What that frame painted.
fn click_value(d: &mut CreatorDlg, frames: &mut Frames, value: &str) -> Vec<(String, egui::Pos2)> {
    let list = frames.window(d, vec![]);
    for events in click_at(last_painted(&list, value) + egui::vec2(4.0, 4.0)) {
        frames.window(d, events);
    }
    frames.window(d, vec![])
}

fn saved(d: &CreatorDlg) -> String {
    d.doc.as_ref().and_then(|doc| doc.file.to_theme_toml(None).ok()).expect("saves")
}

#[test]
fn a_value_clicked_in_the_values_list_goes_into_its_field_as_one_step_to_undo() {
    let element = |rest: &str| format!("[[games.elements]]\n{rest}\n");
    // The theme, the field's key and what it holds, the value clicked and what the theme then
    // holds.
    let fields = [
        (
            element("type = \"text\"\ntext = \"x\"\nvisible_if = \"{game.favorite}\""),
            "visible_if",
            "{game.favorite}",
            "Ever played",
            "visible_if = \"{game.favorite}{game.played}\"",
        ),
        (
            element("type = \"text\"\ntext = \"Made by \""),
            "text",
            "Made by ",
            "Developer",
            "text = \"Made by {game.developer}\"",
        ),
        (
            element("type = \"image\"\npath = \"shelf.png\""),
            "path",
            "shelf.png",
            "Banner",
            "path = \"shelf.png{art.banner}\"",
        ),
        (
            element("type = \"rating\"\nvalue = \"{game.rating}\"\nfilled_path = \"star.png\""),
            "filled_path",
            "star.png",
            "Icon",
            "filled_path = \"star.png{art.icon}\"",
        ),
    ];
    let undo = || vec![key_press(egui::Key::Z, egui::Modifiers::COMMAND)];
    for (theme, key, held, value, written) in fields {
        let mut d = creator(&theme, Layer::Base);
        let mut frames = Frames::new();
        d.insp.reveal = Some(key.to_string());
        let before = saved(&d);
        open_values(&mut d, &mut frames, held);
        let texts = click_value(&mut d, &mut frames, value);
        assert!(saved(&d).contains(written), "{key}: the theme holds it\n{}", saved(&d));
        let shown = written.split('"').nth(1).expect("the value");
        assert!(texts.iter().any(|(t, _)| t == shown), "{key}: the field shows it\n{texts:?}");
        frames.window(&mut d, undo());
        assert_eq!(saved(&d), before, "{key}: one undo takes it out");
        assert_eq!(d.doc.as_ref().and_then(Doc::undo_label), None, "{key}: and is all there is to undo");
    }

    // After typing in the same field, the click is a step of its own.
    let (mut d, mut frames, settled) = shown_when("{game.favorite}");
    for events in click_at(painted(&settled, "{game.favorite}", None)) {
        frames.frame(&mut d, events);
    }
    frames.frame(&mut d, vec![key_press(egui::Key::End, egui::Modifiers::NONE), egui::Event::Text(" && ".into())]);
    open_values(&mut d, &mut frames, "{game.favorite} && ");
    click_value(&mut d, &mut frames, "Ever played");
    let condition = |d: &CreatorDlg| first(d).common().visible_if.clone().unwrap_or_default();
    assert_eq!(condition(&d), "{game.favorite} && {game.played}");
    frames.window(&mut d, undo());
    assert_eq!(condition(&d), "{game.favorite} && ", "the value is taken out, what was typed stays");
    frames.window(&mut d, undo());
    assert_eq!(condition(&d), "{game.favorite}");
}

#[test]
fn a_value_clicked_for_a_field_that_is_gone_goes_into_no_field() {
    let mut d = creator("[[games.elements]]\ntype = \"text\"\ntext = \"a\"\n", Layer::Base);
    let mut frames = Frames::new();
    let added = element("type = 'text'\ntext = 'b'\nvisible_if = '{game.favorite}'");
    d.doc.as_mut().expect("a theme").change("Add an element", |f| f.games.elements.push(added));
    d.sel = Some(ElPath::top(1));
    d.insp.reveal = Some("visible_if".into());
    open_values(&mut d, &mut frames, "{game.favorite}");
    // Undone while the list is open: the element is gone, and its field with it.
    frames.window(&mut d, vec![key_press(egui::Key::Z, egui::Modifiers::COMMAND)]);
    assert_eq!(d.sel, None);
    click_value(&mut d, &mut frames, "Ever played");
    // Back again and selected, it is as it was added.
    frames.window(&mut d, vec![key_press(egui::Key::Y, egui::Modifiers::COMMAND)]);
    d.sel = Some(ElPath::top(1));
    (0..2).for_each(|_| _ = frames.window(&mut d, vec![]));
    let back = d.doc.as_ref().and_then(|doc| doc.file.games.elements.get(1).cloned()).expect("the element");
    assert_eq!(back.common().visible_if.as_deref(), Some("{game.favorite}"));
}

/// The pictures only a file of the theme can be (the window's picture, a console's pictures)
/// offer a file or none: no game or console pictures, no "＋ Value", no "Now:" line. An
/// element's picture still offers the game's.
#[test]
fn a_picture_only_a_theme_file_can_be_offers_a_file_or_none() {
    let theme = "[theme]\nname = \"Probe\"\n\n[[games.elements]]\ntype = \"image\"\npath = \"shelf.png\"\n\n\
                 [desktop.background_picture]\npath = \"{art.cover}\"\n\n[collection_art.snes]\ncard = \"art/snes.png\"\n";
    let fields = [
        (Some("desktop.background_picture.path"), "Custom", false),
        (Some("collection_art.snes.card"), "A file", false),
        (None, "A file", true),
    ];
    for (key, now, game_pictures) in fields {
        let mut d = creator(theme, Layer::Base);
        let mut frames = Frames::new();
        match key {
            Some(key) => {
                d.sel = None;
                d.insp.section = sections::section_of(key).map(|(section, _)| section);
                d.insp.reveal = Some(key.to_string());
            }
            None => d.insp.reveal = Some("path".into()),
        }
        let settled = (0..4).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
        let has = |texts: &[(String, egui::Pos2)], text: &str| texts.iter().any(|(t, _)| t == text);
        assert_eq!(has(&settled, "＋ Value"), game_pictures, "{key:?}\n{settled:?}");
        assert!(!settled.iter().any(|(t, _)| t.starts_with("Now:")), "{key:?}\n{settled:?}");
        for events in click_at(painted(&settled, now, None)) {
            frames.frame(&mut d, events);
        }
        let list = frames.frame(&mut d, vec![]);
        // The element's list is longer than its popup: "None" is scrolled out of sight there.
        let opened = if game_pictures { "Cover" } else { "None" };
        assert!(has(&list, opened), "{key:?}: the list is open\n{list:?}");
        for picture in ["Cover", "Logo", "Console card"] {
            assert_eq!(has(&list, picture), game_pictures, "{key:?} {picture}\n{list:?}");
        }
        if !game_pictures {
            // The list's "A file", besides the one the closed list shows for a file.
            let files = list.iter().filter(|(t, _)| t == "A file").count();
            assert_eq!(files, 1 + usize::from(now == "A file"), "{key:?}\n{list:?}");
        }
    }
}

/// The heading of "When it shows" and what is painted after it: how much of it is set while
/// it is closed, its first row while it is open.
fn when_it_shows(texts: &[(String, egui::Pos2)]) -> [&str; 2] {
    let at = texts.iter().position(|(t, _)| t.ends_with("When it shows")).expect("the group");
    [&texts[at].0, &texts[at + 1].0]
}

const OPEN: [&str; 2] = ["▾ When it shows", "Shown"];
const CLOSED: [&str; 2] = ["▸ When it shows", "0 of 3 set"];

/// The one condition of a text is taken out by `take_out`: "When it shows" stays open in every
/// frame after, and not as a heading someone clicked.
fn stays_open_when(way: &str, take_out: impl Fn(&mut CreatorDlg, &mut Frames, &[(String, egui::Pos2)])) {
    let (mut d, mut frames, settled) = shown_when("{game.favorite}");
    take_out(&mut d, &mut frames, &settled);
    assert_eq!(first(&d).common().visible_if, None, "{way}: the condition is taken out");
    for _ in 0..3 {
        assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), OPEN, "{way}");
    }
    assert!(d.insp.groups.is_empty(), "{way}: nobody clicked a heading");
}

#[test]
fn taking_out_the_last_setting_of_a_group_leaves_the_group_open_for_that_element() {
    stays_open_when("the field emptied", |d, frames, settled| {
        for events in click_at(painted(settled, "{game.favorite}", None)) {
            frames.frame(d, events);
        }
        let select_all = key_press(egui::Key::A, egui::Modifiers::COMMAND);
        frames.frame(d, vec![select_all, key_press(egui::Key::Backspace, egui::Modifiers::NONE)]);
    });
    stays_open_when("Always chosen", |d, frames, settled| {
        for events in click_at(painted(settled, "When a value is there", None)) {
            frames.frame(d, events);
        }
        let list = frames.frame(d, vec![]);
        for events in click_at(painted(&list, "Always", None)) {
            frames.frame(d, events);
        }
    });
    stays_open_when("taken back from the row's menu", |d, frames, settled| {
        for events in click_at(painted(settled, "Shows when", None)) {
            frames.frame(d, events);
        }
        let menu = frames.frame(d, vec![]);
        for events in click_at(painted(&menu, "Back to the default", None)) {
            frames.frame(d, events);
        }
    });
}

#[test]
fn a_change_in_a_group_of_one_element_opens_the_group_of_no_other() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\nvisible_if = \"{game.favorite}\"\n\n\
                 [[games.elements]]\ntype = \"text\"\ntext = \"y\"\n\n\
                 [[collections.elements]]\ntype = \"text\"\ntext = \"z\"\n";
    let end = key_press(egui::Key::End, egui::Modifiers::NONE);
    let select_all = key_press(egui::Key::A, egui::Modifiers::COMMAND);
    let backspace = key_press(egui::Key::Backspace, egui::Modifiers::NONE);
    // One that leaves the condition set, and one that takes it out.
    let changes = [vec![end, egui::Event::Text(" && y".into())], vec![select_all, backspace]];
    // The next element of the screen, and the one at the same place on another screen.
    let others = [(ViewKind::Games, ElPath::top(1)), (ViewKind::Collections, ElPath::top(0))];
    for (change, (view, other)) in changes.iter().flat_map(|c| others.iter().map(move |o| (c, o))) {
        let mut d = creator(theme, Layer::Base);
        let mut frames = Frames::new();
        d.insp.reveal = Some("visible_if".into());
        let settled = (0..4).map(|_| frames.frame(&mut d, vec![])).last().expect("a frame");
        for events in click_at(painted(&settled, "{game.favorite}", None)) {
            frames.frame(&mut d, events);
        }
        frames.frame(&mut d, change.clone());
        assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), OPEN, "the one changed");
        let set = first(&d).common().visible_if.is_some();
        (d.view, d.sel) = (*view, Some(other.clone()));
        assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), CLOSED, "the other, in its first frame");
        (d.view, d.sel) = (ViewKind::Games, Some(ElPath::top(0)));
        let again = if set { OPEN } else { CLOSED };
        assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), again, "selected again, it is as any other");
        assert!(d.insp.groups.is_empty(), "nobody clicked a heading");
    }
}

#[test]
fn a_group_is_held_open_only_by_the_change_that_takes_out_its_last_setting() {
    let (mut d, mut frames, settled) = shown_when("{game.favorite}");
    for events in click_at(painted(&settled, "{game.favorite}", None)) {
        frames.frame(&mut d, events);
    }
    let end = key_press(egui::Key::End, egui::Modifiers::NONE);
    frames.frame(&mut d, vec![end, egui::Event::Text(" && y".into())]);
    assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), OPEN);
    // Taken out elsewhere (the element's TOML, an undo): the group is as it was never touched.
    d.doc.as_mut().expect("a theme").change("Take the condition out", |f| {
        f.games.elements[0].common_mut().visible_if = None;
    });
    assert_eq!(when_it_shows(&frames.frame(&mut d, vec![])), CLOSED);
}

#[test]
fn show_opens_the_closed_group_its_setting_is_in() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\nvisible_if = \"({game.favorite}\"\n";
    let mut d = creator(theme, Layer::Base);
    d.insp.groups.insert(Group::WhenItShows, false);
    let mut frames = Frames::new();
    d.insp.reveal = Some("visible_if".into());
    let texts = (0..4).map(|_| frames.seen(&mut d, vec![])).last().expect("a frame");
    assert!(texts.iter().any(|(t, _)| t == "Shows when"), "{texts:?}");
    assert_eq!(d.insp.reveal, None, "the row was scrolled to");
    assert_eq!(d.insp.groups.get(&Group::WhenItShows), Some(&true), "and its group stays open");
}

#[test]
fn a_condition_that_cant_be_read_is_said_under_it_and_at_the_foot() {
    let theme =
        "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\nvisible_if = \"({game.installed} && {game.favorite}\"\n";
    let mut d = creator(theme, Layer::Base);
    let mut frames = Frames::new();
    let texts = frames.frame(&mut d, vec![]);
    let show = painted(&texts, "Show", None);
    assert!(texts.iter().any(|(t, _)| t.starts_with("⚠ 1 problem ")), "{texts:?}");
    for events in click_at(show) {
        frames.frame(&mut d, events);
    }
    let texts = (0..3).map(|_| frames.seen(&mut d, vec![])).last().expect("a frame");
    let under = "Lodestar can't read this condition, so it never shows: a bracket isn't closed.";
    assert!(texts.iter().any(|(t, _)| t == "Shows when") && texts.iter().any(|(t, _)| t == under), "{texts:?}");
}
