use super::*;
use crate::ui::desktop::settings::Tab;
use egui::{Event, PointerButton, RawInput, pos2};

fn pal() -> Pal {
    Pal::from_palette(&crate::theme::Palette::default())
}

fn key(k: Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Texts drawn in one pass of `draw` with `events`.
fn pass(ctx: &egui::Context, events: Vec<Event>, draw: impl FnMut(&mut Ui)) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 800.0))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, draw);
    out.textures_delta.clear();
    out.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

fn click_at(p: egui::Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(p),
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ]
}

/// The page's two sections: one that starts open, one closed with what it holds.
fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg) -> bool {
    let pal = pal();
    let mut ch = section(ui, st, d, &pal, Section::open("test.first", "First"), |ui, st, _| {
        switch(ui, &pal, "Fullscreen", "", None, &mut st.config.controller.fullscreen)
    });
    ch |= section(ui, st, d, &pal, Section::closed("test.second", "Second").summary("2 of 5 on"), |ui, st, _| {
        switch(ui, &pal, "Show the clock", "", None, &mut st.config.controller.show_clock)
    });
    ch
}

/// A closed section shows its title and what it holds, not its rows; a click on its heading
/// opens it and the choice is saved; a click again goes back to how it starts, leaving nothing.
#[test]
fn a_section_folds_and_remembers() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut d = SettingsDlg::new(Tab::Controller);
    let ctx = egui::Context::default();
    let texts = pass(&ctx, vec![], |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(texts.iter().any(|t| t == "Fullscreen"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "2 of 5 on"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Show the clock"), "{texts:?}");
    let y = heading_y(&ctx, &mut st, &mut d, "Second");
    let mut changed = false;
    pass(&ctx, click_at(pos2(40.0, y)), |ui| changed = page(ui, &mut st, &mut d));
    assert!(changed, "folding marks the settings changed, so it is saved");
    assert!(st.config.desktop.section_open("test.second", false));
    let texts = pass(&ctx, vec![], |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(texts.iter().any(|t| t == "Show the clock"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "2 of 5 on"), "an open section doesn't repeat it");
    let y = heading_y(&ctx, &mut st, &mut d, "Second");
    pass(&ctx, click_at(pos2(40.0, y)), |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(st.config.desktop.settings_open.is_empty(), "{:?}", st.config.desktop.settings_open);
}

/// The middle of the heading named `title`, as drawn now.
fn heading_y(ctx: &egui::Context, st: &mut AppState, d: &mut SettingsDlg, title: &str) -> f32 {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 800.0))),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        page(ui, st, d);
    });
    out.textures_delta.clear();
    out.shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.job.text == title => Some(t.pos.y + t.galley.size().y / 2.0),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no heading {title}"))
}

/// A link to a section (and the screenshot hook) opens it without changing how it starts;
/// "every section open" opens them all.
#[test]
fn a_revealed_section_opens_for_the_dialog_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let ctx = egui::Context::default();
    let mut d = SettingsDlg::new(Tab::Controller);
    d.reveal = Some("test.second".into());
    let texts = pass(&ctx, vec![], |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(texts.iter().any(|t| t == "Show the clock"), "{texts:?}");
    assert!(d.reveal.is_none(), "once");
    assert!(st.config.desktop.settings_open.is_empty());
    let texts = pass(&ctx, vec![], |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(texts.iter().any(|t| t == "Show the clock"), "stays open while the dialog is");
    let mut d = SettingsDlg::new(Tab::Controller);
    d.all_open = true;
    let texts = pass(&ctx, vec![], |ui| {
        page(ui, &mut st, &mut d);
    });
    assert!(texts.iter().any(|t| t == "Show the clock") && texts.iter().any(|t| t == "Fullscreen"));
}

const HELP: &str = "What this switch does, at length.";

fn help_rows(ui: &mut Ui, on: &mut bool) {
    let pal = pal();
    switch(ui, &pal, "First", "", Some(HELP), on);
    switch(ui, &pal, "Second", "", None, on);
}

/// The explanation behind "?" opens with F1 (the pad's Y) while its row has the focus, and
/// hides again with F1; F1 elsewhere opens nothing.
#[test]
fn f1_on_a_focused_row_shows_its_explanation() {
    let ctx = egui::Context::default();
    let mut on = false;
    let texts = pass(&ctx, vec![key(Key::F1)], |ui| help_rows(ui, &mut on));
    assert!(!texts.iter().any(|t| t == HELP), "nothing focused");
    pass(&ctx, vec![key(Key::Tab)], |ui| help_rows(ui, &mut on));
    pass(&ctx, vec![], |ui| help_rows(ui, &mut on));
    let texts = pass(&ctx, vec![key(Key::F1)], |ui| help_rows(ui, &mut on));
    assert!(texts.iter().any(|t| t == HELP), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("hide this")), "{texts:?}");
    let texts = pass(&ctx, vec![], |ui| help_rows(ui, &mut on));
    assert!(texts.iter().any(|t| t == HELP), "stays open");
    let texts = pass(&ctx, vec![key(Key::F1)], |ui| help_rows(ui, &mut on));
    assert!(!texts.iter().any(|t| t == HELP), "{texts:?}");
    assert!(!on, "F1 never switches the setting");
    // The second row has no explanation: F1 there opens nothing.
    pass(&ctx, vec![key(Key::Tab)], |ui| help_rows(ui, &mut on));
    let texts = pass(&ctx, vec![key(Key::F1)], |ui| help_rows(ui, &mut on));
    assert!(!texts.iter().any(|t| t == HELP), "{texts:?}");
}

/// A pill says whether it's on to a screen reader as a tick box does, by its name.
#[test]
fn a_pill_is_a_tick_box_to_a_screen_reader() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let pal = pal();
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 800.0))),
        ..Default::default()
    };
    let out = ctx.run_ui(input, |ui| {
        pill(ui, &pal, "Steam", true, true);
        pill(ui, &pal, "Favourites", false, true);
    });
    let update = out.platform_output.accesskit_update.expect("accesskit is on");
    let find = |name: &str| {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .map(|(_, n)| (n.role(), n.toggled()))
            .unwrap_or_else(|| panic!("no node {name}"))
    };
    use egui::accesskit::{Role as R, Toggled};
    assert_eq!(find("Steam"), (R::CheckBox, Some(Toggled::True)));
    assert_eq!(find("Favourites"), (R::CheckBox, Some(Toggled::False)));
}
