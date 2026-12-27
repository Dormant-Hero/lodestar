//! Values and conditions in the settings panel: what their fields show and offer, and where the
//! Check page's Show goes.

use super::*;

/// Shows `key` of the first element of `theme`, as the Check page's Show does, and returns the
/// panel a few frames later.
fn gone_to(theme: &str, key: &str) -> CreatorDlg {
    let mut d = creator(theme, Layer::Base);
    let mut frames = Frames::new();
    d.insp.reveal = Some(key.to_string());
    for _ in 0..4 {
        frames.frame(&mut d, vec![]);
    }
    d
}

#[test]
fn show_for_a_setting_with_no_row_on_this_screen_lets_go_of_it() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\ntooltip = \"{game.nmae}\"\n";
    let d = gone_to(theme, "tooltip");
    assert_eq!(d.insp.reveal, None, "a tooltip is a desktop part's: nothing waits to be shown");
}

/// What the line under the field at `key` says for a game with two genres, `field` being the
/// element's.
fn now_under(field: &str, key: &str) -> Vec<String> {
    let mut d = creator(&format!("[[games.elements]]\n{field}\n"), Layer::Base);
    let mut frames = Frames::new();
    let mut game = crate::model::Game::blank("Celeste");
    game.meta.genres = vec!["Platformer".into(), "Indie".into()];
    game.art.cover = Some("/art/cover.jpg".into());
    frames.st.library.replace(vec![game]);
    d.insp.reveal = Some(key.to_string());
    let texts = (0..4).map(|_| frames.window(&mut d, vec![])).last().expect("a frame");
    texts.into_iter().map(|(t, _)| t).filter(|t| t.starts_with("Now:")).collect()
}

#[test]
fn the_line_under_a_field_reads_values_as_the_renderer_does() {
    let text = |text: &str| now_under(&format!("type = \"text\"\ntext = \"{text}\""), "text");
    assert_eq!(text("{game.genres[0]} game"), ["Now: Platformer game"]);
    assert_eq!(text("{game.genres[1]}, {game.genres[2]}{game.name[0]}"), ["Now: Indie, Celeste"]);
    assert_eq!(text("{ game.name } and {game.name"), ["Now: Celeste and {game.name"], "an unclosed brace is text");
    assert_eq!(text("{game.nmae}"), ["Now: (empty for this game)"]);
    let picture = |path: &str| now_under(&format!("type = \"image\"\npath = \"{path}\""), "path");
    assert_eq!(picture("covers/{game.genres[1]}.png"), ["Now: a picture (Indie.png)"]);
    assert_eq!(picture("{game.backdrop}"), ["Now: a picture (cover.jpg)"], "what the theme's order picks");
}

#[test]
fn undo_from_the_keyboard_works_wherever_no_text_is_typed() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"Old\"\n";
    let mut d = creator(theme, Layer::Base);
    let mut frames = Frames::new();
    let undo = || vec![key_press(egui::Key::Z, egui::Modifiers::COMMAND)];
    d.insp.reveal = Some("text".into());
    let settled = (0..4).map(|_| frames.window(&mut d, vec![])).last().expect("a frame");
    let renamed = |d: &CreatorDlg| d.doc.as_ref().expect("a theme").file.theme.name == "New";
    d.doc.as_mut().expect("a theme").change("Rename", |f| f.theme.name = "New".into());

    for events in click_at(last_painted(&settled, "Old")) {
        frames.window(&mut d, events);
    }
    assert!(frames.ctx.text_edit_focused());
    frames.window(&mut d, undo());
    assert!(renamed(&d), "in a text field it is the field's own");

    frames.window(&mut d, vec![key_press(egui::Key::Escape, egui::Modifiers::NONE)]);
    frames.window(&mut d, vec![key_press(egui::Key::Tab, egui::Modifiers::NONE)]);
    frames.window(&mut d, vec![]);
    assert!(frames.ctx.memory(|m| m.focused()).is_some() && !frames.ctx.text_edit_focused(), "a button has the focus");
    frames.window(&mut d, undo());
    assert!(!renamed(&d), "one step is undone");
}
