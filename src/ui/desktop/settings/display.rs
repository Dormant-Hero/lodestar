//! Settings → Display: which screen Lodestar opens on in desktop and controller mode, and games
//! (the Screen game option for every game), and blacking out the other screens (KDE Plasma
//! only; greyed out with one line elsewhere).

use super::*;
use crate::game_options::GameScreen;
use crate::screens::{Screen, ScreenRef};

const LABEL_W: f32 = 210.0;

pub(super) fn page(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    let on = st.screens.available;
    let list = st.screens.list.clone();
    heading(ui, "Screens (KDE Plasma)", pal);
    if !on {
        hint_text(ui, st.screens.support.why_not(), pal);
        ui.add_space(6.0);
    }
    ui.add_enabled_ui(on, |ui| {
        let c = &mut st.config.screens;
        ch |= picker_row(ui, "Desktop mode opens on", "desktop", &mut c.desktop, &list, on, pal);
        ch |= picker_row(ui, "Controller mode opens on", "controller", &mut c.controller, &list, on, pal);
        ch |= games_row(ui, &mut st.config.game_options.screen, &list, on, pal);
    });
    if on {
        hint_text(ui, "Automatic leaves it to KDE Plasma, as without these settings.", pal);
        hint_text(
            ui,
            "Libraries and games can choose their own screen in their game options. Some games pick their own \
             screen when they start; with Gamescope they stay where Lodestar puts them.",
            pal,
        );
    }
    ui.add_space(8.0);
    ui.add_enabled_ui(on, |ui| {
        let c = &mut st.config.screens;
        ch |= ui.checkbox(&mut c.blackout_controller, "Black out the other screens in controller mode").changed();
        ch |= ui.checkbox(&mut c.blackout_playing, "Black out the other screens while playing").changed();
    });
    if on {
        hint_text(
            ui,
            "The black screens go away as soon as another program is in front (Alt+Tab, the panel), when the \
             game ends and when you leave controller mode.",
            pal,
        );
    }
    ui.add_space(4.0);
    let either = st.config.screens.blackout_controller || st.config.screens.blackout_playing;
    ui.add_enabled_ui(on && either, |ui| ch |= blackout_screens(ui, &mut st.config.screens, &list, pal));
    ui.add_space(6.0);
    let identify = egui::Button::new("Identify screens").min_size(vec2(140.0, 28.0));
    if ui
        .add_enabled(on && !list.is_empty(), identify)
        .on_hover_text("Shows each screen's number on it for a few seconds.")
        .clicked()
    {
        st.identify_screens();
    }
    ch
}

/// "Screens to black out", for both switches: all the other screens, or only the ones ticked
/// (each connected screen, then any ticked one that isn't connected now).
fn blackout_screens(ui: &mut Ui, c: &mut crate::screens::ScreensConfig, list: &[Screen], pal: &Pal) -> bool {
    use crate::screens::{BLACKOUT_ALL, BLACKOUT_CHOSEN, BLACKOUT_CHOSEN_HELP};
    let mut changed = false;
    ui.horizontal(|ui| {
        row_label(ui, "Screens to black out");
        for (chosen, text) in [(false, BLACKOUT_ALL), (true, BLACKOUT_CHOSEN)] {
            if ui.radio(c.blackout_chosen == chosen, text).clicked() && c.blackout_chosen != chosen {
                c.set_blackout_chosen(chosen, list);
                changed = true;
            }
        }
    });
    if !c.blackout_chosen {
        return changed;
    }
    for (i, row) in c.blackout_rows(list).into_iter().enumerate() {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + 8.0);
            let mut ticked = row.ticked;
            if ui.checkbox(&mut ticked, &row.label).changed() {
                c.toggle_blackout_row(i, list);
                changed = true;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.add_space(LABEL_W + 8.0);
        ui.vertical(|ui| hint_text(ui, BLACKOUT_CHOSEN_HELP, pal));
    });
    changed
}

/// "Games open on": the Screen game option for every game (libraries and games can choose their
/// own in their game options).
fn games_row(ui: &mut Ui, v: &mut Option<GameScreen>, list: &[Screen], on: bool, pal: &Pal) -> bool {
    let name = |g: &Option<GameScreen>| match g {
        None | Some(GameScreen::Automatic) => "Automatic".to_string(),
        Some(GameScreen::Lodestar) => "Same screen as Lodestar".to_string(),
        Some(GameScreen::Screen(r)) => {
            r.resolve(list).map_or_else(|| format!("{} (not connected)", r.short_name()), Screen::label)
        }
    };
    let chosen = match v {
        Some(GameScreen::Screen(r)) => r.resolve(list).map(|s| s.output.clone()),
        _ => None,
    };
    let mut items = vec![
        (matches!(v, None | Some(GameScreen::Automatic)), None),
        (*v == Some(GameScreen::Lodestar), Some(GameScreen::Lodestar)),
    ];
    for s in list {
        items.push((chosen.as_deref() == Some(s.output.as_str()), Some(GameScreen::Screen(ScreenRef::of(s)))));
    }
    let mut changed = false;
    ui.horizontal(|ui| {
        row_label(ui, "Games open on");
        egui::ComboBox::from_id_salt("ls_screen_games").width(300.0).selected_text(name(v)).show_ui(ui, |ui| {
            for (sel, new) in items {
                if ui.selectable_label(sel, name(&new)).clicked() && !sel {
                    *v = new;
                    changed = true;
                }
            }
        });
    });
    if on
        && let Some(GameScreen::Screen(r)) = v
        && r.resolve(list).is_none()
    {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + 8.0);
            hint_text(ui, &r.missing_note(), pal);
        });
    }
    changed
}

/// A row's label, left-aligned in a column of its own.
fn row_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(LABEL_W, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(LABEL_W);
        ui.label(text);
    });
}

/// A label and a screen picker; the note under it when the chosen screen isn't connected.
fn picker_row(
    ui: &mut Ui,
    label: &str,
    salt: &str,
    v: &mut Option<ScreenRef>,
    list: &[Screen],
    on: bool,
    pal: &Pal,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        row_label(ui, label);
        changed = screen_picker(ui, salt, v, list);
    });
    if on
        && let Some(r) = v
        && r.resolve(list).is_none()
    {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + 8.0);
            hint_text(ui, &r.missing_note(), pal);
        });
    }
    changed
}

/// "Automatic", then every connected screen by number. A chosen screen that isn't connected
/// stays chosen (and listed) until another is picked.
pub(crate) fn screen_picker(ui: &mut Ui, salt: &str, v: &mut Option<ScreenRef>, list: &[Screen]) -> bool {
    let shown = crate::screens::choice_label(v, list);
    let mut changed = false;
    egui::ComboBox::from_id_salt(("ls_screen", salt)).width(300.0).selected_text(shown).show_ui(ui, |ui| {
        if ui.selectable_label(v.is_none(), "Automatic").clicked() && v.is_some() {
            *v = None;
            changed = true;
        }
        let chosen = v.as_ref().and_then(|r| r.resolve(list)).map(|s| s.output.clone());
        for s in list {
            let sel = chosen.as_deref() == Some(s.output.as_str());
            if ui.selectable_label(sel, s.label()).clicked() && !sel {
                *v = Some(ScreenRef::of(s));
                changed = true;
            }
        }
    });
    changed
}
