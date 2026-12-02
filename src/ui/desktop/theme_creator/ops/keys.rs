//! Setting one key by its key path (`item_text_style.font_size`), as the settings panel's
//! rows do: through the table the file holds and back, so every key is set the same way
//! however the model keeps it. A number is held to the range the model holds it to on load,
//! and a key set inside a value written in its short form switches it to the long form first.

use super::super::fields::{self, Applies, Row, Widget};
use super::super::panel::view_mut;
use super::super::validate::view_name;
use super::{ElPath, Layer, edit_in_layer, get, get_mut, scope_list, tables_mut};
use crate::theme::limits::Unit;
use crate::theme::{Element, FORMAT, ThemeFile, ViewKind, ident};
use toml::{Table, Value};

/// Why a key wasn't set, in a sentence for the author.
#[derive(Debug, PartialEq)]
pub struct Refused(pub String);

fn no_such_setting() -> Refused {
    Refused("There is no such setting here.".into())
}

/// Set the key at `key` of the element `p` of view `view` for `layer` to `value`, written as
/// the file writes it, or take it out (`None`). Taking out one side or corner of a four-value
/// key takes the whole key out. Returns what the layer couldn't take away (see
/// `edit_in_layer`).
pub fn set_key(
    file: &mut ThemeFile,
    layer: &Layer,
    view: ViewKind,
    p: &ElPath,
    key: &str,
    value: Option<Value>,
) -> Result<Vec<String>, Refused> {
    let el = file.view(view).and_then(|v| get(&v.elements, p)).ok_or_else(no_such_setting)?;
    let rows = fields::rows_for_kind(el.kind());
    let Some(row) = fields::row_at(&rows, key) else {
        return set_kept(file, layer, view, p, key, value).map(|()| vec![]);
    };
    match row.applies {
        Applies::ReadOnly(why) => return Err(Refused(why.into())),
        Applies::BaseOnly if *layer != Layer::Base => {
            return Err(Refused("Only the theme itself names its elements.".into()));
        }
        _ => {}
    }
    // A layer's change is the difference from the theme's own element, and a value the theme
    // itself couldn't read is written back over any change to it: the change would be lost.
    if *layer != Layer::Base && el.unread_values().any(|(k, _)| overlaps(key, &k.to_string())) {
        return Err(Refused("The theme itself can't read this setting; fix it there first.".into()));
    }
    let value = value.map(|v| held(row, v, Unit::Screen));
    if key == "id" {
        return set_id(file, view, p, value).map(|()| vec![]);
    }
    let key = match &value {
        None => key.split_once('.').filter(|(head, side)| side_of(&rows, head, side)).map_or(key, |(head, _)| head),
        Some(_) => key,
    };
    edit_in_layer(file, layer, view, p, |e| put_in(e, key, value)).map_err(|()| no_such_setting())
}

/// Change or take out `key`, a key of the element `p` that its kind has no setting for (kept
/// in the file as it is). Only the theme itself keeps such keys.
fn set_kept(
    file: &mut ThemeFile,
    layer: &Layer,
    view: ViewKind,
    p: &ElPath,
    key: &str,
    value: Option<Value>,
) -> Result<(), Refused> {
    let el = file.view(view).and_then(|v| get(&v.elements, p)).ok_or_else(no_such_setting)?;
    let held = el.to_table().is_ok_and(|t| t.contains_key(key));
    if key.contains('.') || key == "type" || !held {
        return Err(no_such_setting());
    }
    if *layer != Layer::Base {
        return Err(Refused("Only the theme itself keeps settings Lodestar doesn't use.".into()));
    }
    edit_in_layer(file, layer, view, p, |e| put_in(e, key, value)).map(|_| ()).map_err(|()| no_such_setting())
}

/// Put `value` at the key path `key` of `e` itself, or take the key out: through its table and
/// back, a short form switched to the long form first.
pub fn put_in(e: &mut Element, key: &str, value: Option<Value>) {
    let rows = fields::rows_for_kind(e.kind());
    if let Ok(mut t) = e.to_table() {
        // A value in the way is one the element couldn't read: its row says so.
        let _ = put(&mut t, &rows, key, value);
        *e = Element::from_table(t);
    }
}

/// Take the key at `key` out of what `layer` sets for the element `p`: in the theme itself it
/// goes back to its default, in a layer to what the theme itself has. Returns what the layer
/// couldn't take away.
pub fn reset_key(
    file: &mut ThemeFile,
    layer: &Layer,
    view: ViewKind,
    p: &ElPath,
    key: &str,
) -> Result<Vec<String>, Refused> {
    let own = match layer {
        Layer::Base => None,
        _ => {
            let el = file.view(view).and_then(|v| get(&v.elements, p)).ok_or_else(no_such_setting)?;
            el.to_table().ok().and_then(|t| value_at(&t, key).cloned())
        }
    };
    set_key(file, layer, view, p, key, own)
}

/// Set the key at `key` of the theme's own sections (`desktop.window_radius`,
/// `palette.accent`, `desktop.controls.play.fill`), or take it out. The sections belong to
/// the theme itself, so there is no layer.
pub fn set_section_key(file: &mut ThemeFile, key: &str, value: Option<Value>) -> Result<(), Refused> {
    let rows: Vec<&'static Row> = fields::rows_for_file().iter().collect();
    let row = fields::row_at(&rows, key).ok_or_else(no_such_setting)?;
    if let Applies::ReadOnly(why) = row.applies {
        return Err(Refused(why.into()));
    }
    let unit = if key.starts_with("desktop.") { Unit::Points } else { Unit::Screen };
    let value = value.map(|v| held(row, v, unit));
    let Ok(Value::Table(mut t)) = Value::try_from(&*file) else { return Err(no_such_setting()) };
    // `format` isn't serialised, and a table without it reads as an older file's: the
    // upgrader would rewrite keys the author set.
    if let Some(Value::Table(theme)) = t.get_mut("theme") {
        theme.insert("format".into(), Value::Integer(file.theme.format.max(FORMAT).into()));
    }
    if let Err(at) = put(&mut t, &rows, key, value) {
        // The row the panel draws the key on: a section's own row for it (Window corners)
        // before the one in the tables it lies in.
        let own = rows.iter().find_map(|r| {
            let rest = key.strip_prefix(r.path)?.strip_prefix('.')?;
            r.widget.table()?.iter().find(|s| s.path == rest)
        });
        return Err(in_the_way(own.unwrap_or(row).label, &at, value_at(&t, &at)));
    }
    let (mut read, _) = ThemeFile::read_held(&t).map_err(|e| Refused(format!("That can't be read: {e:#}")))?;
    read.theme.format = file.theme.format;
    *file = read;
    Ok(())
}

/// Why the row labelled `label` can't be set: the value at `at` (`desktop.frame.inset`),
/// `raw`, isn't a table, so nothing can be put in it.
fn in_the_way(label: &str, at: &str, raw: Option<&Value>) -> Refused {
    let (table, key) = at.rsplit_once('.').unwrap_or(("", at));
    let place = if table.is_empty() { String::new() } else { format!(" in [{table}]") };
    let raw = raw.map_or_else(String::new, |v| format!(" holds {v}, which"));
    Refused(format!(
        "{} can't be set: “{key}”{place}{raw} isn't a table, so nothing can go in it. Fix it or take it out on \
         the Theme file page.",
        label
    ))
}

/// How the notes of a theme name the key at `key` of the element `p` of view `view`
/// (`[games] shelf.visible_items`), so the notes opening the theme left on it can be found.
pub fn note_key(file: &ThemeFile, view: ViewKind, p: &ElPath, key: &str) -> String {
    let own = |e: &Element, i: usize| match e.common().id.as_str() {
        "" => format!("#{i}"),
        id => id.to_string(),
    };
    let mut at = Vec::new();
    if let Some(els) = file.view(view).map(|v| v.elements.as_slice()) {
        let mut sub = ElPath::top(p.top);
        if let Some(e) = get(els, &sub) {
            at.push(own(e, p.top));
        }
        for (n, i) in &p.sub {
            sub = sub.child(*n, *i);
            if let Some(e) = get(els, &sub) {
                at.push(own(e, *i));
            }
        }
    }
    let view = match view {
        ViewKind::Collections => "collections",
        ViewKind::Games => "games",
        ViewKind::Details => "details",
        ViewKind::Home => "home",
    };
    format!("[{view}] {}.{key}", at.join("/"))
}

/// One key path lies in the other, or they are the same.
fn overlaps(a: &str, b: &str) -> bool {
    let within = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('.'));
    a == b || within(a, b) || within(b, a)
}

/// `side` names one side or corner of the four-value key `head`.
fn side_of(rows: &[&Row], head: &str, side: &str) -> bool {
    rows.iter().any(|r| r.path == head && r.widget.side(side).is_some())
}

/// `v` brought into the range the model holds the row's key to, in a view sized in `unit`.
fn held(row: &Row, v: Value, unit: Unit) -> Value {
    let Widget::Number { range, .. } = row.widget else { return v };
    let Some(range) = range.held(unit) else { return v };
    match v {
        Value::Integer(n) => Value::Integer(range.hold(n as f32).round() as i64),
        Value::Float(x) => Value::Float(f64::from(range.hold(x as f32))),
        v => v,
    }
}

/// The value at a dotted key path of `t`.
fn value_at<'a>(t: &'a Table, key: &str) -> Option<&'a Value> {
    let mut keys = key.split('.');
    let mut v = t.get(keys.next()?)?;
    for k in keys {
        v = v.as_table()?.get(k)?;
    }
    Some(v)
}

/// Put `value` at the dotted key path `key` of `t`, whose keys `rows` describe. Fails with
/// the path of the value in the way when one on the way to `key` isn't a table (a value the
/// file holds that couldn't be read): nothing is put then.
fn put(t: &mut Table, rows: &[&'static Row], key: &str, value: Option<Value>) -> Result<(), String> {
    let Some((head, rest)) = key.split_once('.') else {
        match value {
            Some(v) => t.insert(key.to_string(), v),
            None => t.remove(key),
        };
        return Ok(());
    };
    let Some(row) = rows.iter().find(|r| r.path == head) else { return Ok(()) };
    if let Some(i) = row.widget.side(rest) {
        let Some(v) = value else { return Ok(()) };
        let mut four = match t.remove(head) {
            Some(Value::Array(a)) if a.len() == 4 => a,
            Some(one) => vec![one; 4],
            None => vec![Value::Float(0.0); 4],
        };
        four[i] = v;
        t.insert(head.to_string(), Value::Array(four));
        return Ok(());
    }
    if !t.contains_key(head) {
        if value.is_none() {
            return Ok(());
        }
        t.insert(head.to_string(), Value::Table(Table::new()));
    }
    let Some(slot) = t.get_mut(head) else { return Ok(()) };
    if !slot.is_table() {
        match row.widget.long_form(slot) {
            Some(long) => *slot = long,
            // Nothing to take out of it, and nothing can be put in it.
            None if value.is_none() => return Ok(()),
            None => return Err(head.to_string()),
        }
    }
    let Some(inner) = slot.as_table_mut() else { return Ok(()) };
    let within = |path: String| format!("{head}.{path}");
    match (row.widget, rest.split_once('.')) {
        (Widget::Map(_), None) => {
            match value {
                Some(v) => inner.insert(rest.to_string(), v),
                None => inner.remove(rest),
            };
            Ok(())
        }
        (Widget::Map(entry), Some((name, rest))) => {
            let Some(sub) = entry.table() else { return Ok(()) };
            let slot = inner.entry(name).or_insert_with(|| Value::Table(Table::new()));
            match slot.as_table_mut() {
                Some(entry) => {
                    put(entry, &sub.iter().collect::<Vec<_>>(), rest, value).map_err(|p| within(format!("{name}.{p}")))
                }
                None if value.is_none() => Ok(()),
                None => Err(within(name.to_string())),
            }
        }
        (w, _) => match w.table() {
            Some(sub) => put(inner, &sub.iter().collect::<Vec<_>>(), rest, value).map_err(within),
            None => Ok(()),
        },
    }
}

/// Give the element `p` the id `value`, and move the changes variants, screen shapes and
/// console looks make to it (they find it by its id) to the new id.
fn set_id(file: &mut ThemeFile, view: ViewKind, p: &ElPath, value: Option<Value>) -> Result<(), Refused> {
    let new = match &value {
        None => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(_) => return Err(Refused("An id is a word.".into())),
    };
    let els = &file.view(view).ok_or_else(no_such_setting)?.elements;
    let old = get(els, p).ok_or_else(no_such_setting)?.common().id.clone();
    if new == old {
        return Ok(());
    }
    if !new.is_empty() && ident::scope_ids(scope_list(els, p)).contains(&new) {
        return Err(Refused(format!(
            "Two elements on the {} screen have the id “{new}”: give one of them another.",
            view_name(view)
        )));
    }
    let top = p.sub.is_empty();
    let patched = top
        && !old.is_empty()
        && file
            .variants
            .values()
            .chain(file.aspects.values())
            .chain(file.overrides.values())
            .any(|o| super::tables(o, view).contains_key(&old));
    if new.is_empty() && patched {
        return Err(Refused(
            "Variants, screen shapes or console looks change this element by its id, so it needs one.".into(),
        ));
    }
    let v = view_mut(file, view).ok_or_else(no_such_setting)?;
    get_mut(&mut v.elements, p).ok_or_else(no_such_setting)?.common_mut().id = new.clone();
    if patched {
        for o in file.variants.values_mut().chain(file.aspects.values_mut()).chain(file.overrides.values_mut()) {
            let tables = tables_mut(o, view);
            if let Some(patch) = tables.remove(&old) {
                tables.insert(new.clone(), patch);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
