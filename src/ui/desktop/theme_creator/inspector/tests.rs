//! The settings panel's shell: which kinds it draws from the descriptor, and that every key the
//! hand-written panel wrote for such a kind has a row it can be changed in.

use super::super::fields::tests::arms::arm_paths;
use super::super::fields::{Parent, Place};
use super::controls::tests::draw;
use super::*;
use toml::Table;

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
        let _ = ctx.run_ui(Default::default(), |ui| {
            let parent = if top { Parent::Screen } else { Parent::Stack };
            let place = Place { parent, desktop: false, base: true };
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                fonts: &fonts,
                values: &values,
                view: ViewKind::Games,
                base: units::Base::new(parent, false, 16.0 / 9.0),
                reading: units::Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                salt: Id::unique("insp"),
                top,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
            };
            row::element(ui, &mut p, kind, place, &shown_table, &shown_table);
        });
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
        let _ = ctx.run_ui(input, |ui| {
            let mut p = Panel {
                pal: &pal,
                palette: &palette,
                fonts: &fonts,
                values: &values,
                view: ViewKind::Games,
                base: units::Base::new(Parent::Screen, false, 16.0 / 9.0),
                reading: units::Reading::Pixels,
                bind: &mut bind,
                pick: &mut pick,
                salt: Id::unique("date"),
                top: true,
                unfold: false,
                edits: vec![],
                files: vec![],
                select: None,
                drawn: vec![],
            };
            let r = ui.horizontal(|ui| controls::control(ui, &mut p, &row, "format", format.as_ref())).response;
            if step == 0 {
                at = r.rect.center();
            }
            edits.extend(p.edits);
        });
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
