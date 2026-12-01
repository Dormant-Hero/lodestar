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
    assert!(DRAWN_FROM_ROWS.contains(&kind), "{kind} is drawn from its rows");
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
