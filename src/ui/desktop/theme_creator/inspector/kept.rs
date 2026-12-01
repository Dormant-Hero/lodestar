//! What the theme file holds that Lodestar didn't take as it is: values it couldn't read (each
//! shown on its own row, with the reason), keys it has no setting for (the group "Kept from the
//! file", each as its TOML), and what opening or filling the theme said about a key. All of it
//! is saved back as it is until it is changed here.

use super::super::doc::Doc;
use super::super::ops::ElPath;
use super::super::validate::{Level, note_finding, note_place};
use super::controls::Panel;
use crate::theme::model::notes::NoteKind;
use crate::theme::{Element, ViewKind};
use egui::{RichText, Ui, vec2};
use toml::{Table, Value};

/// Kept keys drawn as rows; the rest are named by count, and edited as the element's TOML.
pub const SHOWN: usize = 200;

/// Something to say about one key of the element.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// The key in the element (`style.color`).
    pub key: String,
    pub level: Level,
    /// For a value that couldn't be read: the value as the file writes it.
    pub raw: Option<String>,
    /// Why it couldn't be read, shortly; or the Check page's line about it.
    pub words: String,
}

impl Problem {
    /// It is worth a mark on its row, not only a line.
    pub fn marked(&self) -> bool {
        self.level != Level::Note
    }
}

/// What there is to say about the keys of the element `e`, at `p` of view `view` in `doc`: its
/// values that couldn't be read, then what opening and filling the theme noted about its keys.
pub fn problems(doc: &Doc, view: ViewKind, p: &ElPath, e: &Element) -> Vec<Problem> {
    let mut out: Vec<Problem> = e
        .unread_values()
        .map(|(k, u)| Problem {
            key: k.to_string(),
            level: Level::Warning,
            raw: Some(u.raw.to_string()),
            words: short(&u.reason),
        })
        .collect();
    let notes = doc.file.read_notes();
    for note in doc.opened.iter().chain(&doc.filled).chain(&notes) {
        if matches!(note.kind, NoteKind::Unread { .. } | NoteKind::More { .. }) {
            continue;
        }
        let (at, key) = note_place(&doc.file, &note.key);
        let (Some((v, at)), Some(key)) = (at, key) else { continue };
        if v == view && at == *p {
            let f = note_finding(note);
            out.push(Problem { key, level: f.level, raw: None, words: f.text });
        }
    }
    out
}

/// The loader's reason, in the panel's words: "unknown field `zzkey`, expected one of …" is
/// "Lodestar has no key “zzkey” here".
fn short(reason: &str) -> String {
    let unknown = reason.strip_prefix("unknown field `").and_then(|r| r.split_once('`')).map(|(k, _)| k);
    match unknown {
        Some(k) => format!("Lodestar has no key “{k}” here"),
        None => reason.to_string(),
    }
}

/// The keys of the element's table `shown` that no row of its kind has (`rows`): kept and
/// saved as they are, in name order.
pub fn kept<'t>(shown: &'t Table, rows: &[&str]) -> Vec<(&'t String, &'t Value)> {
    shown.iter().filter(|(k, _)| *k != "type" && !rows.contains(&k.as_str())).collect()
}

/// The group "Kept from the file": each key as the TOML of its value, which can be changed or
/// taken out.
pub fn group(ui: &mut Ui, p: &mut Panel, kept: &[(&String, &Value)]) {
    if kept.is_empty() {
        return;
    }
    super::super::widgets::heading(ui, "Kept from the file", p.pal);
    super::super::widgets::note(ui, "Lodestar doesn't use these. They are saved back exactly as they are.", p.pal);
    for (key, value) in kept.iter().take(SHOWN) {
        one(ui, p, key, value);
    }
    if kept.len() > SHOWN {
        let more = kept.len() - SHOWN;
        super::super::widgets::note(ui, &format!("and {more} more: Advanced: this element as TOML"), p.pal);
    }
}

/// One kept key: its name, its value as TOML (written back when it reads), and ✕ to take it
/// out.
fn one(ui: &mut Ui, p: &mut Panel, key: &str, value: &Value) {
    let id = p.id(key).with("kept");
    let now = value.to_string();
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.clone());
    let mut error = None;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(100.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_width(100.0);
            ui.add(egui::Label::new(RichText::new(key).monospace().size(11.0).color(p.pal.text)).truncate());
        });
        ui.add_space(6.0);
        let r = ui.add(egui::TextEdit::singleline(&mut text).font(egui::TextStyle::Monospace).desired_width(180.0));
        if r.changed() {
            match toml::from_str::<Table>(&format!("v = {text}")).map(|mut t| t.remove("v")) {
                Ok(Some(v)) => {
                    p.emit(ui, id, key, Some(v));
                    ui.data_mut(|d| d.remove::<String>(id));
                }
                _ => {
                    ui.data_mut(|d| d.insert_temp(id, text.clone()));
                }
            }
        }
        if !r.has_focus() && text != now && toml::from_str::<Table>(&format!("v = {text}")).is_err() {
            error = Some("Not quite right: this isn't a TOML value. The file keeps what it had.");
        }
        if ui.small_button("✕").on_hover_text("Remove this key").clicked() {
            p.emit(ui, id, key, None);
        }
    });
    if let Some(e) = error {
        ui.label(RichText::new(e).size(11.5).color(p.pal.danger));
    }
}

#[cfg(test)]
mod tests;
