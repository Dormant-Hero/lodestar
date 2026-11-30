//! The "Version" picker for shadPS4's launcher (its Start options, a game's Edit →
//! Installation): which of the versions the launcher keeps games start with. Shown only when
//! there is a choice (two versions or more), or a pick to undo.

use super::super::dialogs::hint_text;
use super::Pal;
use crate::emulation::shadps4::Launcher;
use egui::{RichText, Ui};

/// The picker's width: a long name ("v0.19.0 - 2026-01-01 (not found)") is cut short, not
/// widening the window.
const WIDTH: f32 = 220.0;

/// Is there anything to pick (or a pick to undo)?
pub(crate) fn shown(l: &Launcher, value: &str) -> bool {
    l.usable().count() >= 2 || !value.trim().is_empty()
}

/// The picker. `value`: the picked version's program ("" = `default`, e.g. "Launcher's choice
/// (v0.21.0)"). A pick whose program is gone stays selected, marked, until another is picked.
/// True when `value` changed.
pub(crate) fn combo(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    l: &Launcher,
    default: &str,
    value: &mut String,
) -> bool {
    let picked = value.trim().to_string();
    let gone = !picked.is_empty() && l.find(&picked).is_none_or(|v| !v.present);
    let selected = match () {
        _ if picked.is_empty() => default.to_string(),
        _ if gone => format!("{} (not found)", l.name_of(&picked)),
        _ => l.name_of(&picked),
    };
    let mut new: Option<String> = None;
    ui.scope(|ui| {
        ui.set_max_width(WIDTH);
        let combo = egui::ComboBox::from_id_salt(("ls_emu_version", salt)).width(WIDTH).truncate();
        combo.selected_text(selected).show_ui(ui, |ui| {
            if ui.selectable_label(picked.is_empty(), default).clicked() {
                new = Some(String::new());
            }
            for v in l.usable() {
                let path = v.path.to_string_lossy();
                let r = ui.selectable_label(l.find(&picked).is_some_and(|p| p.path == v.path), &v.name);
                if r.on_hover_text(path.as_ref()).clicked() {
                    new = Some(path.into_owned());
                }
            }
        });
    });
    match new {
        Some(n) if n != picked => {
            *value = n;
            true
        }
        _ => false,
    }
}

/// Why a pick isn't used ("v0.20.0 isn't there any more …"), under the picker.
pub(crate) fn gone_note(ui: &mut Ui, l: &Launcher, value: &str, starts_with: Option<&str>, pal: &Pal) {
    let picked = value.trim();
    if picked.is_empty() || l.find(picked).is_some_and(|v| v.present) {
        return;
    }
    let instead = starts_with.map_or_else(|| "through the launcher".to_string(), |n| format!("with {n}"));
    let text = format!(
        "{} isn't there any more (removed in the launcher?), so games start {instead}. Pick another version.",
        l.name_of(picked)
    );
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(super::tone(super::ChipTone::Warn, pal))).wrap());
}

/// The launcher has no version Lodestar can start.
pub(crate) fn no_version_hint(ui: &mut Ui, name: &str, pal: &Pal) {
    hint_text(
        ui,
        &format!(
            "{} ({name} settings…). Until then games start through the launcher.",
            crate::emulation::shadps4::NO_VERSION_HINT
        ),
        pal,
    );
}
