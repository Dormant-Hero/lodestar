//! One setting row: a gutter for the layer mark, the label (left-aligned, one line, its help on
//! hover), the control, the unit and a gutter for the reset arrow. A row whose key is unset is
//! drawn dim, showing what is in force. A table folds open under its row as rows of its own.

use super::super::fields::{
    Applies, Form, Ghost, Group, INDENT, INLINE_WIDTH, Kind, LABEL_SIZE, LABEL_WIDTH, Limit, Place, Row, Unit, Verdict,
    WIDE_WIDTH, Widget,
};
use super::super::widgets::{heading, note};
use super::controls::{self, Panel};
use super::search::Found;
use super::units::Scale;
use crate::theme::{Common, Element, Overflow, Palette, Ref, TextStyle};
use egui::{Align, Align2, Layout, RichText, Sense, Ui, vec2};
use std::collections::HashMap;
use toml::{Table, Value};

/// The gutter left of the label, where the layer mark goes.
const MARK: f32 = 8.0;
/// The unit's slot after the control, and the reset arrow's after that.
const UNIT: f32 = 32.0;
const RESET: f32 = 20.0;
/// Between the label and the control.
const GAP: f32 = 6.0;
/// Tables fold open this many levels deep; deeper ones are edited as their TOML.
const DEPTH: usize = 2;

/// Which of an element's settings are drawn.
#[derive(Clone, Copy)]
pub struct Shows<'a> {
    /// Every group open and every setting drawn.
    pub everything: bool,
    /// Every setting drawn, not only those shown before "All settings" is opened.
    pub all: bool,
    /// The groups the author opened or closed; the others are open when the element sets
    /// anything in them.
    pub groups: &'a HashMap<Group, bool>,
    /// What a search found: only these are drawn, in open groups.
    pub found: Option<&'a [Found]>,
}

impl Shows<'_> {
    /// The key at `key` is drawn: nothing is being searched for, or it was found, or it holds
    /// or lies inside something found.
    fn wants(&self, key: &str) -> bool {
        self.found.is_none_or(|found| found.iter().any(|f| f.dim.is_none() && overlaps(&f.path, key)))
    }

    /// Something found lies inside the key at `key`: its table is opened to show it.
    fn opens(&self, key: &str) -> bool {
        self.found
            .is_some_and(|found| found.iter().any(|f| f.path.strip_prefix(key).is_some_and(|r| r.starts_with('.'))))
    }
}

/// One key path lies in the other, or they are the same.
fn overlaps(a: &str, b: &str) -> bool {
    let within = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('.'));
    a == b || within(a, b) || within(b, a)
}

/// A row that does something where the element sits, and the settings it is drawn as.
struct Walked<'r> {
    row: &'r Row,
    verdict: Verdict,
    keys: Vec<Setting<'r>>,
}

/// One setting as the panel counts it: a row, or one moment of an element's motion.
struct Setting<'r> {
    key: String,
    row: &'r Row,
    /// The element sets it.
    set: bool,
}

/// The rows of `kind` that do something at `place`, as the panel walks them: an element's
/// motion counts as its moments.
fn walk<'r>(rows: &[&'r Row], place: Place, shown: &Table, defaults: &Table) -> Vec<Walked<'r>> {
    let set = |value: Option<&Value>, default: Option<&Value>| value.is_some_and(|v| Some(v) != default);
    rows.iter()
        .map(|r| (*r, r.verdict(place, rows, shown, defaults)))
        .filter(|(_, v)| !matches!(v, Verdict::Absent(_)))
        .map(|(row, verdict)| {
            let (value, default) = (shown.get(row.path), defaults.get(row.path));
            let keys = match row.widget {
                Widget::Table(moments) if row.group == Group::Motion => {
                    let (value, default) = (value.and_then(Value::as_table), default.and_then(Value::as_table));
                    moments
                        .iter()
                        .map(|m| {
                            let key = format!("{}.{}", row.path, m.path);
                            let set = set(value.and_then(|t| t.get(m.path)), default.and_then(|t| t.get(m.path)));
                            Setting { key, row: m, set }
                        })
                        .collect()
                }
                _ => vec![Setting { key: row.path.to_string(), row, set: set(value, default) }],
            };
            Walked { row, verdict, keys }
        })
        .collect()
}

/// How many of the settings an element of `kind` at `place` has the element sets, and how
/// many it has.
pub fn count(kind: &Kind, place: Place, shown: &Table, defaults: &Table) -> (usize, usize) {
    let keys: Vec<bool> = walk(&kind.rows(), place, shown, defaults)
        .into_iter()
        .flat_map(|w| w.keys.into_iter().map(|k| k.set))
        .collect();
    (keys.iter().filter(|s| **s).count(), keys.len())
}

/// How many of the settings of an element of `kind` at `place` wait behind "All settings".
pub fn hidden(kind: &Kind, place: Place, shown: &Table, defaults: &Table) -> usize {
    walk(&kind.rows(), place, shown, defaults).iter().filter(|w| !by_default(kind, w)).map(|w| w.keys.len()).sum()
}

/// The row is drawn before "All settings" is opened.
fn by_default(kind: &Kind, w: &Walked) -> bool {
    kind.shows_by_default(w.row, w.keys.iter().any(|k| k.set), &w.verdict)
}

/// Draw the rows of an element of `kind` at `place`, group by group in the panel's order:
/// `shown` is the element's table as the layer being edited shows it, `defaults` its kind's.
pub fn element(ui: &mut Ui, p: &mut Panel, kind: &Kind, place: Place, shown: &Table, defaults: &Table) {
    let rows = kind.rows();
    let walked = walk(&rows, place, shown, defaults);
    let every = p.shows.everything || p.shows.all || p.shows.found.is_some();
    for group in Group::ALL {
        let drawn: Vec<_> = walked
            .iter()
            .filter(|w| w.row.group == group)
            .filter(|w| every || by_default(kind, w))
            .filter(|w| w.keys.iter().any(|k| p.shows.wants(&k.key)))
            .collect();
        let shows = p.shows;
        let elsewhere: Vec<&Found> =
            shows.found.map_or(vec![], |f| f.iter().filter(|f| f.dim.is_some() && f.group == group).collect());
        if drawn.is_empty() && elsewhere.is_empty() {
            continue;
        }
        let keys = drawn.iter().flat_map(|w| &w.keys);
        let (set, all) = (keys.clone().filter(|k| k.set).count(), keys.count());
        if !group_heading(ui, p, group, kind.label, set, all) {
            continue;
        }
        for Walked { row, verdict, keys } in drawn {
            if let Widget::Table(_) = row.widget
                && group == Group::Motion
            {
                let (value, default) = (shown.get(row.path), defaults.get(row.path));
                let (value, default) = (value.and_then(Value::as_table), default.and_then(Value::as_table));
                let shows = p.shows;
                for Setting { key, row: m, .. } in keys.iter().filter(|k| shows.wants(&k.key)) {
                    let (value, default) = (value.and_then(|t| t.get(m.path)), default.and_then(|t| t.get(m.path)));
                    one(ui, p, place, m, key, value, default, 0, verdict);
                }
                continue;
            }
            let (value, default) = (shown.get(row.path), defaults.get(row.path));
            if row.path == "visible_if" {
                let word = |k: &str| shown.get(k).and_then(Value::as_str);
                ui.horizontal(|ui| {
                    ui.add_space(MARK);
                    label(ui, p, "Shows", "When the element is drawn.", true, 0);
                    controls::condition_mode(ui, p, word("visible_if"), word("hidden_if"));
                });
            }
            one(ui, p, place, row, row.path, value, default, 0, verdict);
            extras(ui, p, kind, row.path, value);
        }
        for f in elsewhere {
            not_here(ui, p, f);
        }
    }
}

/// A key the search found that does nothing for this element: its label and key, dim, and
/// why.
fn not_here(ui: &mut Ui, p: &Panel, f: &Found) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK);
        label(ui, p, f.label, "", false, 0);
        ui.add_space(GAP);
        ui.add(egui::Label::new(RichText::new(&f.path).monospace().size(10.5).color(p.pal.dim)).truncate());
    });
    if let Some(why) = &f.dim {
        under(ui, p, why);
    }
}

/// A group's heading: the first two groups are always open; the others fold, saying how much
/// of them is set while closed. Whether the group's rows are drawn.
fn group_heading(ui: &mut Ui, p: &mut Panel, group: Group, own: &'static str, set: usize, all: usize) -> bool {
    let title = group.title(own);
    if matches!(group, Group::Own | Group::Items) {
        heading(ui, title, p.pal);
        return true;
    }
    let open = p.shows.everything || p.shows.found.is_some() || p.shows.groups.get(&group).copied().unwrap_or(set > 0);
    ui.add_space(6.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
    let chevron = if open { "▾" } else { "▸" };
    let painter = ui.painter();
    let font = egui::FontId::proportional(13.0);
    let color = if r.hovered() { p.pal.accent } else { p.pal.text };
    painter.text(rect.left_center(), Align2::LEFT_CENTER, format!("{chevron} {title}"), font, color);
    if !open {
        let words = format!("{set} of {all} set");
        painter.text(rect.right_center(), Align2::RIGHT_CENTER, words, egui::FontId::proportional(11.0), p.pal.dim);
    }
    if r.clicked() {
        p.toggled = Some((group, !open));
    }
    ui.add_space(2.0);
    open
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
    let open = p.unfold
        || p.shows.opens(key)
        || ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(set && (fold.is_some() || four));
    ui.add_enabled_ui(editable, |ui| {
        if !set {
            ui.visuals_mut().override_text_color = Some(p.pal.dim);
        }
        let wide = row.widget.form() == Form::Wide && fold.is_none();
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(MARK);
            label(ui, p, row.label, row.help, set, depth);
            if wide {
                return;
            }
            ui.add_space(GAP);
            ui.allocate_ui_with_layout(vec2(INLINE_WIDTH, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(INLINE_WIDTH);
                ui.spacing_mut().item_spacing.x = gap;
                if fold.is_some() || four {
                    let words = match (fold, shown) {
                        (Some(rows), v) => controls::fold_summary(rows, v),
                        (None, v) => four_summary(row, v),
                    };
                    let chevron = if open { "▾" } else { "▸" };
                    if ui.add(egui::Button::new(format!("{chevron} {words}")).small().truncate()).clicked() {
                        ui.data_mut(|d| d.insert_temp(open_id, !open));
                    }
                } else if value.is_none() && matches!(row.ghost, Ghost::Absent(_)) && !controls::takes_text(&row.widget)
                {
                    switch_on(ui, p, row, key);
                } else {
                    controls::control(ui, p, row, key, shown);
                }
            });
            unit(ui, p, row.unit);
            ui.add_space(RESET);
        });
        if wide {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(MARK + INDENT * depth as f32);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.set_max_width(WIDE_WIDTH - MARK - INDENT * depth as f32);
                    controls::control(ui, p, row, key, shown);
                });
            });
        }
    });
    if p.shows.found.is_some_and(|f| f.iter().any(|f| f.path == key && f.shows_key && f.dim.is_none())) {
        ui.horizontal(|ui| {
            ui.add_space(MARK + INDENT * depth as f32);
            ui.label(RichText::new(key).monospace().size(10.5).color(p.pal.dim));
        });
    }
    if let Verdict::Greyed(why) = verdict {
        under(ui, p, why);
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
            if !p.shows.wants(&key) {
                continue;
            }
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

/// A line under a row, from the control's column to the panel's edge.
fn under(ui: &mut Ui, p: &Panel, words: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK + LABEL_WIDTH + GAP);
        ui.vertical(|ui| {
            ui.set_max_width(WIDE_WIDTH - MARK - LABEL_WIDTH - GAP);
            note(ui, words, p.pal);
        });
    });
}

/// The label column: one line, cut with "…", its help on hover; dim while the key is unset.
fn label(ui: &mut Ui, p: &Panel, text: &str, help: &str, set: bool, depth: usize) {
    let width = LABEL_WIDTH - INDENT * depth as f32;
    ui.add_space(INDENT * depth as f32);
    ui.allocate_ui_with_layout(vec2(width, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(width);
        let color = if set { p.pal.text } else { p.pal.dim };
        let r = ui.add(egui::Label::new(RichText::new(text).size(LABEL_SIZE).color(color)).truncate());
        if !help.is_empty() {
            r.on_hover_text(help);
        }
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
