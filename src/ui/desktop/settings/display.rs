//! Settings → Display: which screen Lodestar opens on in desktop and controller mode (KDE
//! Plasma only; greyed out with one line elsewhere).

use super::*;
use crate::screens::{Screen, ScreenRef};

const LABEL_W: f32 = 210.0;

pub(super) fn page(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    let on = st.screens.available;
    let list = st.screens.list.clone();
    heading(ui, "Screens (KDE Plasma)", pal);
    if !on {
        hint_text(ui, crate::screens::NOT_KDE, pal);
        ui.add_space(6.0);
    }
    let c = &mut st.config.screens;
    ui.add_enabled_ui(on, |ui| {
        ch |= picker_row(ui, "Desktop mode opens on", "desktop", &mut c.desktop, &list, on, pal);
        ch |= picker_row(ui, "Controller mode opens on", "controller", &mut c.controller, &list, on, pal);
    });
    if on {
        hint_text(ui, "Automatic leaves it to KDE Plasma, as without these settings.", pal);
    }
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
        ui.add_sized(vec2(LABEL_W, 24.0), egui::Label::new(label));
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
    let shown = match v {
        None => "Automatic".to_string(),
        Some(r) => r.resolve(list).map_or_else(|| format!("{} (not connected)", r.short_name()), Screen::label),
    };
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
