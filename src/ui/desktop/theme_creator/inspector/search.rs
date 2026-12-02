//! Finding a setting: by its label, its key, its help, its group, the words of its choices
//! or the value it holds as the panel shows it (`#69a2ff`, `@accent`, `{art.cover}`). Every
//! word typed must be found, in any order and any case. Keys the element doesn't use are
//! found too, with the reason, so nothing is out of reach.

use super::super::fields::{self, Group, KINDS, Kind, Parent, Place, Row, Verdict, Widget};
use super::super::ops::{self, ElPath, Nest};
use crate::theme::Element;
use std::collections::HashMap;
use toml::{Table, Value};

/// What was typed, as lower-case words.
pub struct Query(Vec<String>);

impl Query {
    /// None for text with no words.
    pub fn new(text: &str) -> Option<Query> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        (!words.is_empty()).then_some(Query(words))
    }

    /// Every word is in one of `sources`.
    fn finds(&self, sources: &[&str]) -> bool {
        let sources: Vec<String> = sources.iter().map(|s| s.to_lowercase()).collect();
        self.0.iter().all(|w| sources.iter().any(|s| s.contains(w.as_str())))
    }

    /// Whether `row`, at `path`, under the group heading `group`, holding `value`, is found,
    /// and what the panel shows under it to say why.
    fn row(&self, row: &Row, path: &str, group: &str, value: Option<&str>) -> Option<Under> {
        let mut sources = vec![row.label, path, row.help, group];
        sources.extend(choices(&row.widget));
        sources.extend(value);
        self.finds(&sources).then(|| match () {
            () if self.finds(&[row.label]) => Under::Nothing,
            () if self.finds(&[row.label, row.help]) => Under::Help,
            () => Under::Key,
        })
    }
}

/// What the panel shows under a row a search found, when its label alone doesn't say why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Under {
    Nothing,
    /// Its help, which has the words.
    Help,
    /// Its key.
    Key,
}

/// The words a choice row shows.
fn choices(w: &Widget) -> Vec<&'static str> {
    match w {
        Widget::Choice(c) => c.iter().map(|(_, l)| *l).collect(),
        Widget::Shorthand(a, b) => [choices(a), choices(b)].concat(),
        Widget::List(e) | Widget::Map(e) => choices(e),
        _ => Vec::new(),
    }
}

/// A value as the panel shows it: text as it is, anything else as the file writes it.
fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// A row search found.
#[derive(Debug, PartialEq)]
pub struct Found {
    /// Its key path in the element (`item_text_style.color`).
    pub path: String,
    pub label: &'static str,
    /// The group its row is drawn in.
    pub group: Group,
    /// Why it does nothing here, when it doesn't: the row is drawn dim, with this.
    pub dim: Option<String>,
    /// What the panel shows under it, when its label doesn't say why it was found.
    pub under: Under,
}

/// The rows of an element of `kind` at `place` that `q` finds, in the panel's order, then the
/// keys of other kinds it doesn't use. `set` is the element's table, `defaults` its kind's.
pub fn in_element(q: &Query, kind: &Kind, place: Place, set: &Table, defaults: &Table) -> Vec<Found> {
    let rows = kind.rows();
    let mut out = own(q, kind, &rows, place, set, defaults);
    let not_used = format!("{} doesn't use this", a_kind(kind));
    let mut others: Vec<&'static Row> = Vec::new();
    for other in KINDS {
        for row in other.rows() {
            if !rows.iter().any(|r| r.path == row.path) && !others.iter().any(|r| r.path == row.path) {
                others.push(row);
            }
        }
    }
    for row in others {
        let group = (row.group, row.group.title(""));
        walk(q, row, row.path.to_string(), group, set.get(row.path), &Some(not_used.clone()), &mut out);
    }
    out
}

/// The rows of `kind` (`rows`) that `q` finds, those that do nothing at `place` dim.
fn own(q: &Query, kind: &Kind, rows: &[&'static Row], place: Place, set: &Table, defaults: &Table) -> Vec<Found> {
    let mut out = Vec::new();
    for row in rows {
        let dim = match row.verdict(place, rows, set, defaults) {
            Verdict::Absent(why) => Some(why),
            Verdict::Applies | Verdict::Greyed(_) => None,
        };
        let group = (row.group, row.group.title(kind.label));
        walk(q, row, row.path.to_string(), group, set.get(row.path), &dim, &mut out);
    }
    out
}

/// The elements of a screen (`els`), parts inside others too, whose settings `q` finds, in
/// the order the list of elements shows them, with how many it finds in each (settings that
/// do nothing where the element sits aside).
pub fn in_elements(q: &Query, els: &[Element]) -> Vec<(ElPath, usize)> {
    let mut defaults = HashMap::new();
    let mut out = Vec::new();
    for (i, e) in els.iter().enumerate() {
        in_parts(q, e, ElPath::top(i), Parent::Screen, &mut defaults, &mut out);
    }
    out
}

/// The element `e` at `p`, held by `parent`, and the parts it holds (`in_elements`). A bare
/// element of each kind is made once, in `defaults`.
fn in_parts(
    q: &Query,
    e: &Element,
    p: ElPath,
    parent: Parent,
    defaults: &mut HashMap<&'static str, Table>,
    out: &mut Vec<(ElPath, usize)>,
) {
    if let (Some(kind), Ok(set)) = (KINDS.iter().find(|k| k.key == e.kind()), e.to_table()) {
        let bare = defaults.entry(kind.key).or_insert_with(|| {
            let t = Table::from_iter([("type".to_string(), Value::String(kind.key.to_string()))]);
            Element::from_table(t).to_table().unwrap_or_default()
        });
        let place = Place { parent, desktop: false, base: true };
        let n = own(q, kind, &kind.rows(), place, &set, bare).iter().filter(|f| f.dim.is_none()).count();
        if n > 0 {
            out.push((p.clone(), n));
        }
    }
    for nest in [Nest::Children, Nest::Items] {
        let parent = match (nest, e) {
            (Nest::Items, _) => Parent::Item,
            (_, Element::Stack { .. }) => Parent::Stack,
            _ => Parent::Box,
        };
        for (i, part) in ops::nested(e, nest).into_iter().flatten().enumerate() {
            in_parts(q, part, p.child(nest, i), parent, defaults, out);
        }
    }
}

/// `row` and the rows of the table it holds.
fn walk(
    q: &Query,
    row: &Row,
    path: String,
    group: (Group, &str),
    value: Option<&Value>,
    dim: &Option<String>,
    out: &mut Vec<Found>,
) {
    let text = value.filter(|v| !v.is_table()).map(shown);
    if let Some(under) = q.row(row, &path, group.1, text.as_deref()) {
        out.push(Found { path: path.clone(), label: row.label, group: group.0, dim: dim.clone(), under });
    }
    if let Some(sub) = table_rows(&row.widget) {
        let inner = value.and_then(Value::as_table);
        for r in sub {
            walk(q, r, format!("{path}.{}", r.path), group, inner.and_then(|t| t.get(r.path)), dim, out);
        }
    }
}

/// The rows of the table a row holds itself (not a list's or a map's entries).
fn table_rows(w: &Widget) -> Option<&'static [Row]> {
    match w {
        Widget::List(_) | Widget::Map(_) => None,
        w => w.table(),
    }
}

/// "a carousel", "an image".
fn a_kind(kind: &Kind) -> String {
    let label = kind.label.to_lowercase();
    let article = if label.starts_with(['a', 'e', 'i', 'o', 'u']) { "An" } else { "A" };
    format!("{article} {label}")
}

/// The rows of one of the theme's own sections (`rows`, holding `t`) that `q` finds.
pub fn in_section(q: &Query, rows: &[Row], t: &Table) -> Vec<Found> {
    let mut out = Vec::new();
    for row in rows {
        let group = (row.group, row.group.title(""));
        walk(q, row, row.path.to_string(), group, super::layers::value_at(t, row.path), &None, &mut out);
    }
    out
}

/// How many settings of the theme's own sections (its details, palette, fonts, the desktop
/// window …) `q` finds; `file` is the theme as its file holds it.
pub fn in_sections(q: &Query, file: &Table) -> usize {
    let mut n = 0;
    count(q, fields::rows_for_file(), "", Some(file), &mut n);
    n
}

/// Counts the rows `q` finds under `rows`, with their values in `t`; a map's rows once per
/// entry it holds (once with no values when it holds none). Elements are not settings of a
/// section and are left out.
fn count(q: &Query, rows: &[Row], at: &str, t: Option<&Table>, n: &mut usize) {
    for row in rows {
        if matches!(row.widget, Widget::Children) {
            continue;
        }
        let path = format!("{at}{}", row.path);
        let value = t.and_then(|t| t.get(row.path));
        let text = value.filter(|v| !v.is_table()).map(shown);
        if q.row(row, &path, row.group.title(""), text.as_deref()).is_some() {
            *n += 1;
        }
        match (&row.widget, table_rows(&row.widget)) {
            (_, Some(sub)) => count(q, sub, &format!("{path}."), value.and_then(Value::as_table), n),
            (Widget::Map(entry), None) => {
                if let Some(sub) = entry.table() {
                    match value.and_then(Value::as_table).filter(|t| !t.is_empty()) {
                        Some(entries) => {
                            for (name, v) in entries {
                                count(q, sub, &format!("{path}.{name}."), v.as_table(), n);
                            }
                        }
                        None => count(q, sub, &format!("{path}.*."), None, n),
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
