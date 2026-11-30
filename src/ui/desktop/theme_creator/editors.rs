//! Hand-made editors for keys the generated controls draw poorly (a gradient's stops, a
//! condition), registered here by name. A row asks for one with `Widget::Editor`; a name with
//! no editor registered is drawn with the row's fallback widget, so a row may name an editor
//! before the editor exists.
#![cfg_attr(not(test), expect(dead_code, reason = "no row asks for an editor yet"))]

/// Draws a key's value and says whether it changed it.
pub type Draw = fn(&mut egui::Ui, &mut toml::Value) -> bool;

/// Every registered editor, by name.
const EDITORS: &[(&str, Draw)] = &[];

/// The editor registered as `name`.
pub fn editor(name: &str) -> Option<Draw> {
    EDITORS.iter().find(|(n, _)| *n == name).map(|(_, draw)| *draw)
}
