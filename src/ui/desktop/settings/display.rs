//! Settings → Display: which screen Lodestar opens on in desktop and controller mode, and games
//! (the Screen game option for every game), and blacking out the other screens (KDE Plasma
//! only; greyed out with one line elsewhere).

use super::rows::{self, Section, section};
use super::*;
use crate::game_options::GameScreen;
use crate::screens::{Screen, ScreenRef};
use crate::ui::desktop::emulation_ui::row_separator;

/// Width of a screen picker.
const PICKER_W: f32 = 280.0;

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    let on = st.screens.available;
    let list = st.screens.list.clone();
    ch |= section(ui, st, d, pal, Section::open("display.screens", "Screens (KDE Plasma)"), |ui, st, _| {
        let mut ch = false;
        if !on {
            rows::warning(ui, pal, st.screens.support.why_not());
        }
        ui.add_enabled_ui(on, |ui| {
            let c = &mut st.config.screens;
            ch |= picker_row(ui, "Desktop mode opens on", "desktop", &mut c.desktop, &list, on, pal);
            row_separator(ui, pal);
            ch |= picker_row(ui, "Controller mode opens on", "controller", &mut c.controller, &list, on, pal);
            row_separator(ui, pal);
            ch |= games_row(ui, &mut st.config.game_options.screen, &list, on, pal);
            row_separator(ui, pal);
            let mut identify = false;
            rows::row(ui, pal, "Identify screens", "Shows each screen's number on it for a few seconds", None, |ui| {
                identify = ui.add_enabled(!list.is_empty(), egui::Button::new("Identify")).clicked();
            });
            if identify {
                st.identify_screens();
            }
        });
        if on {
            rows::note(ui, pal, "Automatic leaves it to KDE Plasma, as without these settings.");
        }
        ch
    });
    let help = "The black screens go away as soon as another program is in front (Alt+Tab, the panel), when the \
                game ends and when you leave controller mode.";
    ch |= section(ui, st, d, pal, Section::open("display.blackout", "Black out other screens"), |ui, st, _| {
        let mut ch = false;
        ui.add_enabled_ui(on, |ui| {
            let c = &mut st.config.screens;
            ch |= rows::switch(
                ui,
                pal,
                "Black out the other screens in controller mode",
                "",
                Some(help),
                &mut c.blackout_controller,
            );
            row_separator(ui, pal);
            ch |= rows::switch(
                ui,
                pal,
                "Black out the other screens while playing",
                "",
                Some(help),
                &mut c.blackout_playing,
            );
            let either = c.blackout_controller || c.blackout_playing;
            row_separator(ui, pal);
            ui.add_enabled_ui(either, |ui| ch |= blackout_screens(ui, c, &list, pal));
        });
        ch
    });
    ch
}

/// "Screens to black out", for both switches: all the other screens, or only the ones ticked
/// (each connected screen, then any ticked one that isn't connected now).
fn blackout_screens(ui: &mut Ui, c: &mut crate::screens::ScreensConfig, list: &[Screen], pal: &Pal) -> bool {
    use crate::screens::{BLACKOUT_ALL, BLACKOUT_CHOSEN, BLACKOUT_CHOSEN_HELP};
    let mut chosen = c.blackout_chosen;
    let choices = [(false, BLACKOUT_ALL.to_string()), (true, BLACKOUT_CHOSEN.to_string())];
    let mut changed = false;
    if rows::choice(ui, pal, "ls_blackout_which", "Screens to black out", "", None, 200.0, &mut chosen, &choices) {
        c.set_blackout_chosen(chosen, list);
        changed = true;
    }
    if !c.blackout_chosen {
        return changed;
    }
    rows::pills(ui, None, |ui| {
        for (i, row) in c.blackout_rows(list).into_iter().enumerate() {
            if rows::pill(ui, pal, &row.label, row.ticked, true).clicked() {
                c.toggle_blackout_row(i, list);
                changed = true;
            }
        }
    });
    rows::note(ui, pal, BLACKOUT_CHOSEN_HELP);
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
    let help = "Libraries and games can choose their own screen in their game options. Some games pick their own \
                screen when they start; with Gamescope they stay where Lodestar puts them.";
    rows::row(ui, pal, "Games open on", "", Some(help), |ui| {
        egui::ComboBox::from_id_salt("ls_screen_games").width(PICKER_W).selected_text(name(v)).show_ui(ui, |ui| {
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
        rows::warning(ui, pal, &r.missing_note());
    }
    changed
}

/// A row with a screen picker; the note under it when the chosen screen isn't connected.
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
    rows::row(ui, pal, label, "", None, |ui| changed = screen_picker(ui, salt, v, list, PICKER_W));
    if on
        && let Some(r) = v
        && r.resolve(list).is_none()
    {
        rows::warning(ui, pal, &r.missing_note());
    }
    changed
}

/// "Automatic", then every connected screen by number. A chosen screen that isn't connected
/// stays chosen (and listed) until another is picked. `width` wide.
fn screen_picker(ui: &mut Ui, salt: &str, v: &mut Option<ScreenRef>, list: &[Screen], width: f32) -> bool {
    let shown = crate::screens::choice_label(v, list);
    let mut changed = false;
    egui::ComboBox::from_id_salt(("ls_screen", salt)).width(width).selected_text(shown).show_ui(ui, |ui| {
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
