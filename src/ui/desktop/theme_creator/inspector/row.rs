//! One setting row: a gutter for the layer mark, the label (left-aligned, one line, its help on
//! hover), the control, the unit and a gutter for the reset arrow. A row whose key is unset is
//! drawn dim, showing what is in force. A table folds open under its row as rows of its own.

use super::super::fields::{
    Applies, Form, Ghost, Group, INDENT, INLINE_WIDTH, Kind, LABEL_SIZE, LABEL_WIDTH, Limit, Parent, Place, Row,
    Switch, Unit, Verdict, WIDE_WIDTH, Widget,
};
use super::super::geom;
use super::super::widgets::{heading, note};
use super::controls::{self, Panel};
use super::kept::{self, Problem};
use super::layers::{self, Mark, Reset, Source};
use super::search::{Found, Under};
use super::units::Scale;
use crate::theme::{Common, Element, Overflow, Palette, Ref, TextStyle};
use crate::ui::widgets::{Icon, icon_button};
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
    /// anything in them, or while the panel holds them open.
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
pub fn hidden(kind: &Kind, place: Place, shown: &Table, defaults: &Table, problems: &[Problem]) -> usize {
    let walked = walk(&kind.rows(), place, shown, defaults);
    walked.iter().filter(|w| !by_default(kind, w) && !troubled(w, problems)).map(|w| w.keys.len()).sum()
}

/// Something is to be said about one of the row's keys, or inside one.
fn troubled(w: &Walked, problems: &[Problem]) -> bool {
    problems.iter().any(|pr| w.keys.iter().any(|k| overlaps(&pr.key, &k.key)))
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
            .filter(|w| every || by_default(kind, w) || troubled(w, p.problems))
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
        let top = ui.cursor().top();
        let revealing = p.reveal.is_some_and(|r| drawn.iter().any(|w| w.keys.iter().any(|k| overlaps(r, &k.key))));
        if !group_heading(ui, p, group, kind.label, set, all, revealing) {
            continue;
        }
        let opened = p.toggled == Some((group, true));
        let (edits, reset) = (p.edits.len(), p.reset.is_some());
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
                    label(ui, p, "Shows", "When the element is drawn.", true, 0, Sense::hover());
                    controls::condition_mode(ui, p, word("visible_if"), word("hidden_if"));
                });
            }
            one(ui, p, place, row, row.path, value, default, 0, verdict);
            extras(ui, p, kind, row.path, value);
        }
        // A change that takes out the last setting of a group doesn't fold the group away
        // under the pointer: it is held open until something in it is set again.
        if p.edits.len() > edits || p.reset.is_some() != reset {
            if !p.held.contains(&group) {
                p.held.push(group);
            }
        } else if set > 0 {
            p.held.retain(|held| *held != group);
        }
        for f in elsewhere {
            not_here(ui, p, f);
        }
        if opened {
            bring_into_view(ui, top);
        }
    }
    // A setting that does nothing here (a tooltip on a controller screen) has no row to go to.
    if p.reveal.is_some_and(|r| !walked.iter().any(|w| w.keys.iter().any(|k| overlaps(r, &k.key)))) {
        p.revealed = true;
    }
    if p.shows.found.is_none() {
        let paths: Vec<&str> = rows.iter().map(|r| r.path).collect();
        kept::group(ui, p, &kept::kept(shown, &paths));
    }
}

/// A key the search found that does nothing for this element: its label and key, dim, and
/// why.
fn not_here(ui: &mut Ui, p: &Panel, f: &Found) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK);
        label(ui, p, f.label, "", false, 0, Sense::hover());
        ui.add_space(GAP);
        ui.add(egui::Label::new(RichText::new(&f.path).monospace().size(10.5).color(p.pal.dim)).truncate());
    });
    if let Some(why) = &f.dim {
        under(ui, p, why);
    }
}

/// A group's heading: the first two groups are always open; the others fold, saying how much
/// of them is set while closed. Whether the group's rows are drawn: a click opens or closes
/// it at once, and a closed group holding the row to scroll to (`revealing`) opens.
fn group_heading(
    ui: &mut Ui,
    p: &mut Panel,
    group: Group,
    own: &'static str,
    set: usize,
    all: usize,
    revealing: bool,
) -> bool {
    let title = group.title(own);
    if matches!(group, Group::Own | Group::Items) {
        heading(ui, title, p.pal);
        return true;
    }
    let mut open = p.shows.everything
        || p.shows.found.is_some()
        || p.shows.groups.get(&group).copied().unwrap_or_else(|| set > 0 || p.held.contains(&group));
    if revealing && !open && p.toggled.is_none() {
        p.toggled = Some((group, true));
        open = true;
    }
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
    ui.add_space(2.0);
    if r.clicked() {
        p.toggled = Some((group, !open));
        return !open;
    }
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
    let ghost = controls::ghost(row, default, place.desktop.then_some(p.body_text));
    // An element's table holds an unset text size as the default for a screen.
    let value = value.filter(|_| set || !matches!(row.ghost, Ghost::TextSize));
    let problem = p.problems.iter().find(|pr| pr.key == key).cloned();
    let unread = problem.as_ref().is_some_and(|pr| pr.raw.is_some());
    let shown = if unread { ghost.as_ref() } else { value.or(ghost.as_ref()) };
    let editable = match verdict {
        Verdict::Greyed(_) => matches!(row.applies, Applies::While(..) | Applies::NotDrawn(_)),
        _ => true,
    };
    let fold = (depth < DEPTH).then(|| controls::folds(row, shown)).flatten();
    let four = matches!(row.widget, Widget::Sides4 | Widget::Corners4) && shown.is_some_and(Value::is_array);
    let open_id = p.id(key).with("open");
    let within = |inner: &str| inner.strip_prefix(key).is_some_and(|r| r.starts_with('.'));
    if p.reveal.is_some_and(within) {
        // On the way to a row inside: it stays open once the row is shown.
        ui.data_mut(|d| d.insert_temp(open_id, true));
    }
    let mut open = p.unfold
        || p.shows.opens(key)
        || p.problems.iter().any(|pr| within(&pr.key))
        || ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(set && (fold.is_some() || four));
    let mut opened = false;
    let sources = p.marks.as_ref().map(|m| m.sources(key)).unwrap_or_default();
    let editing = p.marks.as_ref().map_or(Source::Base, |m| m.editing.clone());
    let mark = layers::mark(&sources, &editing);
    let reset = match &problem {
        Some(Problem { raw: Some(_), .. }) if editing == Source::Base => Reset::UseDefault,
        _ => layers::reset(&sources, &editing, default),
    };
    let top = ui.cursor().top();
    p.gutter_unlinks = matches!(reset, Reset::Unlink { .. });
    ui.add_enabled_ui(editable, |ui| {
        if !set || matches!(mark, Mark::Above(_)) {
            ui.visuals_mut().override_text_color = Some(p.pal.dim);
        }
        let wide = row.widget.form() == Form::Wide && fold.is_none();
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 0.0;
            gutter(ui, p, &mark, problem.as_ref().is_some_and(Problem::marked));
            let r = label(ui, p, row.label, "Click for help, the layer and more", set, depth, Sense::click());
            row_menu(p, &r, row, key, shown, &sources, &reset);
            if wide {
                ui.add_space(GAP + INLINE_WIDTH + UNIT);
                reset_glyph(ui, p, row, key, &sources, &reset);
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
                        open = !open;
                        opened = open;
                        ui.data_mut(|d| d.insert_temp(open_id, open));
                    }
                } else if value.is_none() && matches!(row.ghost, Ghost::Absent(_)) && !controls::takes_text(&row.widget)
                {
                    switch_on(ui, p, row, key);
                } else {
                    controls::control(ui, p, row, key, shown);
                }
            });
            match problem.as_ref().filter(|pr| pr.marked()) {
                Some(_) => warning_unit(ui, p),
                None => unit(ui, p, row.unit),
            }
            reset_glyph(ui, p, row, key, &sources, &reset);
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
    // The found row itself: Window corners and Frame ▸ Inset ▸ Corners are one key on two rows.
    let found = |f: &&Found| f.path == key && f.label == row.label && f.dim.is_none();
    let why = p.shows.found.and_then(|f| f.iter().find(found)).map(|f| f.under);
    if let Some(why @ (Under::Key | Under::Help)) = why {
        ui.horizontal_top(|ui| {
            ui.add_space(MARK + INDENT * depth as f32);
            ui.vertical(|ui| {
                ui.set_max_width(WIDE_WIDTH - MARK - INDENT * depth as f32);
                let text = match why {
                    Under::Help => RichText::new(row.help).size(11.0),
                    _ => RichText::new(key).monospace().size(10.5),
                };
                ui.label(text.color(p.pal.dim));
            });
        });
    }
    if let Verdict::Greyed(why) = verdict {
        under(ui, p, why);
    }
    if let Some(pr) = &problem {
        said(ui, p, row, key, pr, ghost.as_ref());
    }
    match &mark {
        Mark::Here => under(ui, p, &format!("set by {}", p.words(&editing))),
        Mark::Above(winner) => under(ui, p, &format!("{} wins here", p.words(winner))),
        Mark::Plain => {}
    }
    if let Some(flash) = p.flash.filter(|f| f.lights(key)) {
        if let Some(words) = &flash.words {
            under(ui, p, words);
        }
        let lit = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        ui.painter().rect_filled(lit, 3.0, crate::ui::widgets::with_alpha(p.pal.accent, 28));
    }
    if p.reveal == Some(key) && !p.revealed {
        let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        ui.scroll_to_rect(rect, Some(Align::Center));
        ui.ctx().request_discard("lay the settings out where they were scrolled to before a click");
        p.revealed = true;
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
    if opened {
        bring_into_view(ui, top);
    }
}

/// Scroll what was just opened, from `top` to where the settings have got to, into view: all
/// of it when it fits, else from its top. A table opened at the foot of the settings would
/// otherwise open out of sight, as if nothing happened. The frame is laid out again there, so
/// a click straight after lands on what is drawn.
fn bring_into_view(ui: &Ui, top: f32) {
    let (clip, bottom) = (ui.clip_rect(), ui.cursor().top());
    if top >= clip.top() && bottom <= clip.bottom() {
        return;
    }
    ui.scroll_to_rect(egui::Rect::from_x_y_ranges(clip.x_range(), top..=bottom), None);
    ui.ctx().request_discard("lay the settings out where opening a table scrolled them");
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

/// The label column: one line, cut with "…", `help` on hover; dim while the key is unset.
fn label(ui: &mut Ui, p: &Panel, text: &str, help: &str, set: bool, depth: usize, sense: Sense) -> egui::Response {
    let width = LABEL_WIDTH - INDENT * depth as f32;
    ui.add_space(INDENT * depth as f32);
    ui.allocate_ui_with_layout(vec2(width, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(width);
        let color = if set { p.pal.text } else { p.pal.dim };
        let r = ui.add(egui::Label::new(RichText::new(text).size(LABEL_SIZE).color(color)).truncate().sense(sense));
        if help.is_empty() { r } else { r.on_hover_text(help) }
    })
    .inner
}

/// The gutter left of the label: a filled dot where the layer being edited sets the value, a
/// hollow one where a layer laid over it wins.
fn gutter(ui: &mut Ui, p: &Panel, mark: &Mark, problem: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(MARK, 20.0), Sense::hover());
    let at = rect.center();
    if problem {
        let (top, left, right) = (at + vec2(0.0, -4.0), at + vec2(-4.0, 3.0), at + vec2(4.0, 3.0));
        let stroke = egui::Stroke::new(1.3, p.pal.danger);
        ui.painter().add(egui::Shape::closed_line(vec![top, right, left], stroke));
        return;
    }
    match mark {
        Mark::Here => {
            ui.painter().circle_filled(at, 3.0, p.pal.accent);
        }
        Mark::Above(_) => {
            ui.painter().circle_stroke(at, 3.0, egui::Stroke::new(1.5, p.pal.danger));
        }
        Mark::Plain => {}
    }
}

/// What the reset glyph and its menu line say: what it does, and what shows afterwards.
fn reset_words(p: &Panel, row: &Row, editing: &Source, reset: &Reset) -> Option<(String, String)> {
    let value = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    Some(match reset {
        Reset::Nothing => return None,
        Reset::TakeOut { gone, then } => (
            format!("Take out what {} sets", p.words(editing)),
            match then {
                Some(v) => format!("Removes {}; {} shows", value(gone), value(v)),
                None => format!("Removes {}; the default shows", value(gone)),
            },
        ),
        Reset::Default { to } => (
            "Back to the default".to_string(),
            match to.as_ref().filter(|v| v.as_str() != Some("")) {
                Some(v) => format!("Sets {} back to {}", row.label, value(v)),
                None => format!("Takes {} out", row.label),
            },
        ),
        Reset::EditIn(winner) => {
            (format!("Edit it in {}", p.words(winner)), "That is what shows here; a change here wouldn't".to_string())
        }
        Reset::Unlink { name } => {
            ("Unlink".to_string(), format!("Keeps the colour it shows and stops following “{name}”"))
        }
        Reset::UseDefault => ("Use the default".to_string(), "The file stops keeping the value".to_string()),
    })
}

/// Do what a row's reset says.
fn take_back(ui: &Ui, p: &mut Panel, key: &str, sources: &[(Source, Value)], reset: &Reset) {
    match reset {
        Reset::Nothing => {}
        Reset::TakeOut { .. } | Reset::Default { .. } | Reset::UseDefault => p.reset = Some(key.to_string()),
        Reset::EditIn(winner) => p.jump = Some((winner.clone(), key.to_string())),
        Reset::Unlink { .. } => {
            if let Some(v) = sources.last().and_then(|(_, v)| controls::unlinked(v, p.palette)) {
                let id = p.id(key);
                p.emit(ui, id, key, Some(v));
            }
        }
    }
}

/// The reset glyph in the row's right gutter, drawn only when there is something to take
/// back.
fn reset_glyph(ui: &mut Ui, p: &mut Panel, row: &Row, key: &str, sources: &[(Source, Value)], reset: &Reset) {
    let editing = p.marks.as_ref().map_or(Source::Base, |m| m.editing.clone());
    let Some((what, then)) = reset_words(p, row, &editing, reset) else {
        ui.add_space(RESET);
        return;
    };
    let icon = match reset {
        Reset::EditIn(_) => Icon::ChevronRight,
        Reset::Unlink { .. } => Icon::Link,
        _ => Icon::Reset,
    };
    ui.add_space(1.0);
    if icon_button(ui, icon, false, RESET - 2.0, &format!("{what}\n{then}")).clicked() {
        take_back(ui, p, key, sources, reset);
    }
    ui.add_space(1.0);
}

/// The label's menu (a click or a right-click): the key, its help, where its value comes
/// from, and taking it back.
fn row_menu(
    p: &mut Panel,
    r: &egui::Response,
    row: &Row,
    key: &str,
    shown: Option<&Value>,
    sources: &[(Source, Value)],
    reset: &Reset,
) {
    let clicked = r.clicked() || r.secondary_clicked();
    egui::Popup::menu(r)
        .open_memory(clicked.then_some(egui::SetOpenCommand::Toggle))
        .show(|ui| menu_body(ui, p, row, key, shown, sources, reset));
}

fn menu_body(
    ui: &mut Ui,
    p: &mut Panel,
    row: &Row,
    key: &str,
    shown: Option<&Value>,
    sources: &[(Source, Value)],
    reset: &Reset,
) {
    ui.set_max_width(260.0);
    let path = RichText::new(key).monospace().size(11.0).color(p.pal.dim);
    if ui.add(egui::Label::new(path).sense(Sense::click())).on_hover_text("Click to copy").clicked() {
        ui.ctx().copy_text(key.to_string());
        ui.close();
    }
    ui.label(RichText::new(row.help).size(12.0).color(p.pal.text));
    if let Some(range) = range_words(row) {
        note(ui, &range, p.pal);
    }
    ui.separator();
    let editing = p.marks.as_ref().map_or(Source::Base, |m| m.editing.clone());
    let said = match (layers::mark(sources, &editing), sources.last()) {
        (Mark::Above(winner), _) => format!("{} wins here.", p.words(&winner)),
        (_, Some((winner, _))) => format!("Set by {}.", p.words(winner)),
        (_, None) => "Nothing sets it: the default shows.".to_string(),
    };
    note(ui, &capital(&said), p.pal);
    ui.menu_button("Where this comes from…", |ui| where_from(ui, p, sources));
    if let Some((what, _)) = reset_words(p, row, &editing, reset)
        && ui.button(what).clicked()
    {
        take_back(ui, p, key, sources, reset);
        ui.close();
    }
    if let Some(switch) = shown.and_then(|v| row.widget.switch(v)) {
        ui.separator();
        switch_form(ui, p, key, switch);
        if matches!(row.widget, Widget::Sides4 | Widget::Corners4) {
            note(ui, "Saved as one number when all four are the same.", p.pal);
        }
    }
    if ui.button("Copy the key path").clicked() {
        ui.ctx().copy_text(key.to_string());
        ui.close();
    }
}

/// The menu line that switches a key to its other form; one that would lose something asks
/// first.
fn switch_form(ui: &mut Ui, p: &mut Panel, key: &str, switch: Switch) {
    let id = p.id(key);
    let Some(question) = &switch.asks else {
        if ui.button(switch.words).clicked() {
            p.emit(ui, id, key, Some(switch.to));
            ui.close();
        }
        return;
    };
    ui.menu_button(switch.words, |ui| {
        ui.set_max_width(240.0);
        ui.label(RichText::new(question).size(12.0).color(p.pal.text));
        if ui.button("Switch anyway").clicked() {
            p.emit(ui, id, key, Some(switch.to.clone()));
            ui.close();
        }
    });
}

/// Every layer that sets the key, in the order they are laid: the one that shows marked, the
/// ones it beats struck through.
fn where_from(ui: &mut Ui, p: &Panel, sources: &[(Source, Value)]) {
    ui.set_min_width(220.0);
    if sources.is_empty() {
        note(ui, "Nothing sets it: the default shows.", p.pal);
        return;
    }
    let last = sources.len() - 1;
    for (i, (source, v)) in sources.iter().enumerate() {
        let value = v.as_str().map_or_else(|| v.to_string(), str::to_string);
        let words = capital(&p.words(source));
        let text = if i == last {
            RichText::new(format!("● {words}   {value}")).size(12.0).color(p.pal.text).strong()
        } else {
            RichText::new(format!("   {words}   {value}")).size(12.0).color(p.pal.dim).strikethrough()
        };
        ui.label(text);
    }
}

/// "Range 1 to 50." for a number the model or the control holds to a range.
fn range_words(row: &Row) -> Option<String> {
    let Widget::Number { range: Limit::Model(r) | Limit::Widget(r), .. } = row.widget else { return None };
    let end = |x: f32| if x >= f32::MAX / 2.0 { None } else { Some(geom::tidy(x)) };
    Some(match end(r.max) {
        Some(max) => format!("Range {} to {max}.", geom::tidy(r.min)),
        None => format!("At least {}.", geom::tidy(r.min)),
    })
}

/// `s` with its first letter a capital.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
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

/// The unit's slot of a row with a problem: ⚠, more urgent than the unit.
fn warning_unit(ui: &mut Ui, p: &Panel) {
    ui.allocate_ui_with_layout(vec2(UNIT, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(UNIT);
        ui.label(RichText::new("⚠").size(12.0).color(p.pal.danger));
    });
}

/// What there is to say about a row's key, under it: for a value that couldn't be read, what
/// the file says, why, and what is drawn instead (`ghost`); else the Check page's line.
fn said(ui: &mut Ui, p: &Panel, row: &Row, key: &str, pr: &Problem, ghost: Option<&Value>) {
    let words = match &pr.raw {
        Some(raw) => {
            let used = ghost.map_or("Its default".to_string(), |v| as_shown(p, row, v));
            format!(
                "The file says {key} = {raw}: {}. {used} is used until it is changed here; the file keeps it as it is.",
                pr.words
            )
        }
        None => pr.words.clone(),
    };
    let color = if pr.marked() { p.pal.danger } else { p.pal.dim };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK + LABEL_WIDTH + GAP);
        ui.vertical(|ui| {
            ui.set_max_width(WIDE_WIDTH - MARK - LABEL_WIDTH - GAP);
            ui.label(RichText::new(words).size(11.5).color(color));
        });
    });
}

/// A value as the row's control shows it: a number in the row's unit ("100 %", "54 px").
fn as_shown(p: &Panel, row: &Row, v: &Value) -> String {
    let number = match v {
        Value::Float(x) => *x as f32,
        Value::Integer(n) => *n as f32,
        other => return other.as_str().map_or_else(|| other.to_string(), str::to_string),
    };
    let scale = Scale::of(row.unit, p.base, p.reading);
    let shown = scale.shown(number);
    if scale.unit.is_empty() { shown.to_string() } else { format!("{shown} {}", scale.unit) }
}

/// A key whose being unset means "none": the word, and ＋ to set it.
fn switch_on(ui: &mut Ui, p: &mut Panel, row: &Row, key: &str) {
    if let Ghost::Absent(word) = row.ghost {
        let word = match (row.widget, word.parse::<f32>()) {
            (Widget::Number { .. }, Ok(n)) => Scale::of(row.unit, p.base, p.reading).shown(n).to_string(),
            _ => word.to_string(),
        };
        ui.label(RichText::new(word).size(12.0).color(p.pal.dim));
    }
    let id = p.id(key);
    if ui.small_button("＋").on_hover_text("Set it").clicked() {
        p.emit(ui, id, key, Some(controls::switched_on(row)));
    }
}

/// "4 corners: 1.2, 1.2, 0, 0" for a four-value key in its long form.
fn four_summary(row: &Row, v: Option<&Value>) -> String {
    let what = if matches!(row.widget, Widget::Corners4) { "4 corners" } else { "4 sides" };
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

/// The rows of one of the theme's own sections, holding `shown` (`defaults` when the theme
/// sets nothing), group by group; the first group is headed `title`. A list of tables (the
/// controls' looks) is a line per entry that opens it; a desktop part is its TOML; names of the
/// theme's own (palette entries, fonts) are a row each, and a new one can be added.
pub fn section(ui: &mut Ui, p: &mut Panel, title: &str, rows: &[Row], shown: &Table, defaults: &Table) {
    let desktop = p.base == super::units::Base::Points;
    let place = Place { parent: Parent::Screen, desktop, base: true };
    let refs: Vec<&Row> = rows.iter().collect();
    for group in Group::ALL {
        let drawn: Vec<&Row> = rows.iter().filter(|r| r.group == group).filter(|r| p.shows.wants(r.path)).collect();
        let own_names = drawn.iter().any(|r| r.path == "*");
        if drawn.is_empty() && !own_names {
            continue;
        }
        heading(ui, if group == Group::Own { title } else { group.title("") }, p.pal);
        for row in drawn {
            let verdict = row.verdict(place, &refs, shown, defaults);
            match (row.path, row.widget) {
                ("*", _) => names(ui, p, row, rows, shown),
                ("views", Widget::Map(_)) => parts(ui, p, row, shown.get(row.path)),
                (_, Widget::Map(entry)) if entry.table().is_some() => entries(ui, p, row, shown.get(row.path)),
                _ => {
                    let (value, default) = (layers::value_at(shown, row.path), layers::value_at(defaults, row.path));
                    one(ui, p, place, row, row.path, value, default, 0, &verdict);
                }
            }
        }
    }
}

/// A list of tables of the theme's own (`controls`): a line per entry, which opens it.
fn entries(ui: &mut Ui, p: &mut Panel, row: &Row, v: Option<&Value>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK);
        label(ui, p, row.label, row.help, v.is_some(), 0, Sense::hover());
    });
    let Some(t) = v.and_then(Value::as_table).filter(|t| !t.is_empty()) else {
        under(ui, p, "None yet: the TOML of the theme file adds them.");
        return;
    };
    more_than_shown(ui, p, t.len());
    for name in t.keys().take(kept::SHOWN) {
        ui.horizontal(|ui| {
            ui.add_space(MARK + INDENT);
            if ui.add(egui::Button::new(format!("▸ {name}")).small()).clicked() {
                p.drill = Some(format!("{}.{name}", row.path));
            }
        });
    }
}

/// The desktop window's parts, each as the TOML of its table.
fn parts(ui: &mut Ui, p: &mut Panel, row: &Row, v: Option<&Value>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(MARK);
        label(ui, p, row.label, row.help, v.is_some(), 0, Sense::hover());
    });
    let Some(t) = v.and_then(Value::as_table).filter(|t| !t.is_empty()) else {
        under(ui, p, "None: Lodestar draws every part itself.");
        return;
    };
    let text = Row::new("", "", row.group, Widget::Table(&[]), "");
    more_than_shown(ui, p, t.len());
    for (name, part) in t.iter().take(kept::SHOWN) {
        let key = format!("{}.{name}", row.path);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(MARK + INDENT);
            ui.label(RichText::new(name).monospace().size(11.0).color(p.pal.text));
        });
        ui.horizontal(|ui| {
            ui.add_space(MARK + INDENT);
            controls::control(ui, p, &text, &key, Some(part));
        });
        p.drawn.push(key);
    }
}

/// A list of the theme's own longer than the panel draws: how many it leaves to the theme file.
fn more_than_shown(ui: &mut Ui, p: &Panel, n: usize) {
    if n > kept::SHOWN {
        under(ui, p, &format!("The first {} of {n}; the rest are on the Theme file page.", kept::SHOWN));
    }
}

/// Names of the theme's own (`[palette]` entries, fonts): a row each, under its own name, and a
/// line to add one.
fn names(ui: &mut Ui, p: &mut Panel, row: &Row, rows: &[Row], shown: &Table) {
    let own: Vec<(&String, &Value)> =
        shown.iter().filter(|(k, _)| !rows.iter().any(|r| r.path == k.as_str())).collect();
    more_than_shown(ui, p, own.len());
    for (name, v) in own.into_iter().take(kept::SHOWN) {
        let named = Row { label: "", ..*row };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(MARK);
            ui.allocate_ui_with_layout(vec2(LABEL_WIDTH, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(LABEL_WIDTH);
                ui.add(egui::Label::new(RichText::new(name).monospace().size(11.5).color(p.pal.text)).truncate());
            });
            ui.add_space(GAP);
            ui.allocate_ui_with_layout(vec2(INLINE_WIDTH, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(INLINE_WIDTH);
                controls::control(ui, p, &named, name, Some(v));
            });
            let id = p.id(name).with("remove");
            if ui.add(egui::Button::new("✕").small()).on_hover_text("Take this name out").clicked() {
                p.emit(ui, id, name, None);
            }
        });
        p.drawn.push(name.clone());
    }
    let id = p.id(row.path).with("new");
    let mut typed = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add_space(MARK);
        let field = egui::TextEdit::singleline(&mut typed).hint_text("a new name").desired_width(LABEL_WIDTH + 40.0);
        if ui.add(field).changed() {
            ui.data_mut(|d| d.insert_temp(id, typed.clone()));
        }
        let name = typed.trim().to_string();
        let free = !name.is_empty() && !shown.contains_key(&name) && !name.contains(['.', ' ']);
        if ui.add_enabled(free, egui::Button::new("＋ Add")).on_hover_text(row.help).clicked() {
            let colour = matches!(row.widget, Widget::Shorthand(..));
            let new = Value::String(if colour { "#808080" } else { "" }.to_string());
            p.emit(ui, id, &name, Some(new));
            ui.data_mut(|d| d.remove::<String>(id));
        }
    });
}
