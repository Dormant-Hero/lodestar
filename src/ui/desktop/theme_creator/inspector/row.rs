//! One setting row: a gutter for the layer mark, the label (left-aligned, one line, its help on
//! hover), the control, the unit and a gutter for the reset arrow. A row whose key is unset is
//! drawn dim, showing what is in force. A table folds open under its row as rows of its own.

use super::super::fields::{
    Applies, Form, Ghost, Group, INDENT, Kind, LABEL_SIZE, LABEL_WIDTH, Limit, Place, Row, Unit, Verdict, WIDE_WIDTH,
    Widget,
};
use super::super::widgets::{heading, note};
use super::controls::{self, Panel};
use super::units::Scale;
use crate::theme::{Common, Element, Overflow, Palette, Ref, TextStyle};
use egui::{Align, Layout, RichText, Ui, vec2};
use toml::{Table, Value};

/// The gutter left of the label, where the layer mark goes.
const MARK: f32 = 8.0;
/// The unit's slot after the control, and the reset arrow's after that.
const UNIT: f32 = 32.0;
const RESET: f32 = 20.0;
/// Tables fold open this many levels deep; deeper ones are edited as their TOML.
const DEPTH: usize = 2;

/// Draw the rows of an element of `kind` at `place`, group by group in the panel's order:
/// `shown` is the element's table as the layer being edited shows it, `defaults` its kind's.
pub fn element(ui: &mut Ui, p: &mut Panel, kind: &Kind, place: Place, shown: &Table, defaults: &Table) {
    let rows = kind.rows();
    for group in Group::ALL {
        let drawn: Vec<(&Row, Verdict)> = rows
            .iter()
            .filter(|r| r.group == group)
            .map(|r| (*r, r.verdict(place, &rows, shown, defaults)))
            .filter(|(_, v)| !matches!(v, Verdict::Absent(_)))
            .collect();
        if drawn.is_empty() {
            continue;
        }
        heading(ui, group.title(kind.label), p.pal);
        for (row, verdict) in drawn {
            let (value, default) = (shown.get(row.path), defaults.get(row.path));
            match row.widget {
                // An element's motion is the Motion group itself: its moments are its rows.
                Widget::Table(moments) if group == Group::Motion => {
                    let (value, default) = (value.and_then(Value::as_table), default.and_then(Value::as_table));
                    for m in moments {
                        let key = format!("{}.{}", row.path, m.path);
                        one(
                            ui,
                            p,
                            place,
                            m,
                            &key,
                            value.and_then(|t| t.get(m.path)),
                            default.and_then(|t| t.get(m.path)),
                            0,
                            &verdict,
                        );
                    }
                }
                _ => {
                    if row.path == "visible_if" {
                        let word = |k: &str| shown.get(k).and_then(Value::as_str);
                        ui.horizontal(|ui| {
                            ui.add_space(MARK);
                            label(ui, p, "Shows", "When the element is drawn.", true, 0);
                            controls::condition_mode(ui, p, word("visible_if"), word("hidden_if"));
                        });
                    }
                    one(ui, p, place, row, row.path, value, default, 0, &verdict);
                    extras(ui, p, kind, row.path, value);
                }
            }
        }
    }
}

/// One row at `key`, holding `value` (None: unset) with `default` its kind's default, `depth`
/// tables down.
#[allow(clippy::too_many_arguments)]
fn one(
    ui: &mut Ui,
    p: &mut Panel,
    place: Place,
    row: &Row,
    key: &str,
    value: Option<&Value>,
    default: Option<&Value>,
    depth: usize,
    verdict: &Verdict,
) {
    let set = value.is_some_and(|v| Some(v) != default);
    let ghost = controls::ghost(row, default);
    let shown = value.or(ghost.as_ref());
    let editable = match verdict {
        Verdict::Greyed(_) => matches!(row.applies, Applies::While(..)),
        _ => true,
    };
    let fold = (depth < DEPTH).then(|| controls::folds(row, shown)).flatten();
    let four = matches!(row.widget.drawn(), Widget::Sides4 | Widget::Corners4) && shown.is_some_and(Value::is_array);
    let open_id = p.id(key).with("open");
    let open = p.unfold || ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(set && (fold.is_some() || four));
    ui.add_enabled_ui(editable, |ui| {
        if !set {
            ui.visuals_mut().override_text_color = Some(p.pal.dim);
        }
        let wide = row.widget.form() == Form::Wide && fold.is_none();
        ui.horizontal(|ui| {
            ui.add_space(MARK);
            label(ui, p, row.label, row.help, set, depth);
            if wide {
                return;
            }
            ui.add_space(6.0);
            if fold.is_some() || four {
                let words = match (fold, shown) {
                    (Some(rows), v) => controls::fold_summary(rows, v),
                    (None, v) => four_summary(row, v),
                };
                let chevron = if open { "▾" } else { "▸" };
                if ui.small_button(format!("{chevron} {words}")).clicked() {
                    ui.data_mut(|d| d.insert_temp(open_id, !open));
                }
            } else if value.is_none() && matches!(row.ghost, Ghost::Absent(_)) && !controls::takes_text(&row.widget) {
                switch_on(ui, p, row, key);
            } else {
                controls::control(ui, p, row, key, shown);
            }
            unit(ui, p, row.unit);
            ui.add_space(RESET);
        });
        if wide {
            ui.horizontal(|ui| {
                ui.add_space(MARK + INDENT * depth as f32);
                ui.vertical(|ui| {
                    ui.set_max_width(WIDE_WIDTH - MARK - INDENT * depth as f32);
                    controls::control(ui, p, row, key, shown);
                });
            });
        }
    });
    if let Verdict::Greyed(why) = verdict {
        ui.horizontal_top(|ui| {
            ui.add_space(MARK + LABEL_WIDTH);
            ui.vertical(|ui| {
                ui.set_max_width(WIDE_WIDTH - LABEL_WIDTH);
                note(ui, why, p.pal);
            });
        });
    }
    if editable {
        p.drawn.push(key.to_string());
    }
    if !open {
        return;
    }
    if let Some(rows) = fold {
        let (value, default) = (shown.and_then(Value::as_table), default.and_then(Value::as_table));
        let empty = Table::new();
        let refs: Vec<&Row> = rows.iter().collect();
        for sub in rows {
            let verdict = sub.verdict(place, &refs, value.unwrap_or(&empty), default.unwrap_or(&empty));
            if matches!(verdict, Verdict::Absent(_)) {
                continue;
            }
            let key = format!("{key}.{}", sub.path);
            one(
                ui,
                p,
                place,
                sub,
                &key,
                value.and_then(|t| t.get(sub.path)),
                default.and_then(|t| t.get(sub.path)),
                depth + 1,
                &verdict,
            );
        }
    } else if four && let Some(values) = shown.and_then(Value::as_array) {
        for ((side, words), v) in controls::four_labels(&row.widget).into_iter().zip(values) {
            let sub = Row::new(side, words, row.group, Widget::Number { range: Limit::None, step: 0.001 }, row.help)
                .unit(row.unit);
            one(ui, p, place, &sub, &format!("{key}.{side}"), Some(v), None, depth + 1, &Verdict::Applies);
        }
    }
}

/// The label column: one line, cut with "…", its help on hover; dim while the key is unset.
fn label(ui: &mut Ui, p: &Panel, text: &str, help: &str, set: bool, depth: usize) {
    let width = LABEL_WIDTH - INDENT * depth as f32;
    ui.add_space(INDENT * depth as f32);
    ui.allocate_ui_with_layout(vec2(width, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(width);
        let color = if set { p.pal.text } else { p.pal.dim };
        ui.add(egui::Label::new(RichText::new(text).size(LABEL_SIZE).color(color)).truncate()).on_hover_text(help);
    });
}

/// The unit's slot: the word after the number, with why it reads so on hover.
fn unit(ui: &mut Ui, p: &Panel, unit: Unit) {
    let first = match unit {
        Unit::Each([first, ..]) => *first,
        one => one,
    };
    let scale = Scale::of(first, p.base, p.reading);
    ui.allocate_ui_with_layout(vec2(UNIT, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(UNIT);
        let r = ui.label(RichText::new(scale.unit).size(11.0).color(p.pal.dim));
        if let Some(why) = scale.why {
            r.on_hover_text(why);
        }
    });
}

/// A key whose being unset means "none": the word, and ＋ to set it.
fn switch_on(ui: &mut Ui, p: &mut Panel, row: &Row, key: &str) {
    if let Ghost::Absent(word) = row.ghost {
        ui.label(RichText::new(word).size(12.0).color(p.pal.dim));
    }
    let id = p.id(key);
    if ui.small_button("＋").on_hover_text("Set it").clicked() {
        p.emit(ui, id, key, Some(controls::switched_on(row)));
    }
}

/// "4 corners: 1.2, 1.2, 0, 0" for a four-value key in its long form.
fn four_summary(row: &Row, v: Option<&Value>) -> String {
    let what = if matches!(row.widget.drawn(), Widget::Corners4) { "4 corners" } else { "4 sides" };
    let values: Vec<String> = v
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string)).collect())
        .unwrap_or_default();
    format!("{what}: {}", values.join(", "))
}

/// What the parts lists offer to add beside their row: a text in a stack, a title strip or a
/// focus mark over a list's items.
fn extras(ui: &mut Ui, p: &mut Panel, kind: &Kind, key: &str, value: Option<&Value>) {
    let offers: Vec<(&str, Element)> = match key {
        "children" if kind.key == "stack" => vec![("＋ Text part", text_part(p.palette))],
        "item_elements" if p.top => vec![
            ("＋ Title strip", super::item_title(p.palette)),
            ("＋ Focus glow text", super::item_focus_text(p.palette)),
        ],
        _ => return,
    };
    let mut added = None;
    ui.horizontal(|ui| {
        ui.add_space(MARK + LABEL_WIDTH + 6.0);
        for (words, part) in offers {
            if ui.small_button(words).clicked() {
                added = Some(part);
            }
        }
    });
    let Some(part) = added.and_then(|e| e.to_table().ok()) else { return };
    let mut parts = value.and_then(Value::as_array).cloned().unwrap_or_default();
    parts.push(Value::Table(part));
    let id = p.id(key);
    p.emit(ui, id, key, Some(Value::Array(parts)));
}

/// A new text inside a stack: the game's name, in the theme's text colour.
fn text_part(palette: &Palette) -> Element {
    Element::Text {
        common: Common::default(),
        text: "{game.name}".into(),
        style: TextStyle { font_size: Ref::new(0.03), color: Ref::new(palette.text), ..Default::default() },
        background: None,
        overflow: Overflow::Wrap,
        max_lines: None,
    }
}
