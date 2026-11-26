//! Reading files written for an older Lodestar: `upgrade` turns such a document into the
//! current format, on the TOML table, before the model reads it.
//!
//! It is the only code that knows the older forms, it runs inside the loader (so wherever a
//! theme is read), and it is pure: it reads nothing but the table and writes nothing to disk;
//! the creator's next save writes the current form. Every rule rewrites only older keys, so a
//! current file passes through unchanged.
//!
//! Rules (and `[theme] format`, which marks the result as current):
//! * Element ids. Patches used to find elements by `name`; they now go by `id`. Every element
//!   with a name and no id gets one (`ident::element_id`, the same function the creator uses);
//!   an id repeated in its scope is replaced the same way, the first in file order keeping it.
//!   A patch key that names elements and is no element's id becomes one entry per top-level
//!   element that had that name, which are the elements it reached before. A patch key that
//!   matches nothing is kept as it is.

use super::{FORMAT, ident};
use std::collections::{HashMap, HashSet};
use toml::{Table, Value};

const VIEWS: [&str; 4] = ["collections", "games", "details", "home"];
const PATCH_SETS: [&str; 3] = ["overrides", "variants", "aspects"];

/// Whether the loader must upgrade `t`: files of the current format say so in `[theme]`.
pub fn needed(t: &Table) -> bool {
    t.get("theme").and_then(Value::as_table).is_none_or(|th| !th.contains_key("format"))
}

/// Apply every rule to `t`.
pub fn upgrade(t: &mut Table) {
    element_ids(t);
    if let Value::Table(theme) = t.entry("theme").or_insert_with(|| Value::Table(Table::new())) {
        theme_table(theme);
    }
}

/// The rules for `[theme]` alone, which the theme lists read without the rest of the file.
pub fn theme_table(theme: &mut Table) {
    theme.insert("format".into(), Value::Integer(FORMAT.into()));
}

/// What the id rule learnt about one view: its ids, and the ids of its top-level elements by
/// their name.
#[derive(Default)]
struct ViewIds {
    ids: HashSet<String>,
    by_name: HashMap<String, Vec<String>>,
}

fn element_ids(t: &mut Table) {
    let mut views = HashMap::new();
    for view in VIEWS {
        if let Some(Value::Array(els)) =
            t.get_mut(view).and_then(Value::as_table_mut).and_then(|v| v.get_mut("elements"))
        {
            views.insert(view, give_ids(els));
        }
    }
    for set in PATCH_SETS {
        let Some(Value::Table(entries)) = t.get_mut(set) else { continue };
        for (_, entry) in entries.iter_mut() {
            let Some(entry) = entry.as_table_mut() else { continue };
            for (view, ids) in &views {
                if let Some(Value::Table(patches)) = entry.get_mut(*view) {
                    rename_patch_keys(patches, ids);
                }
            }
        }
    }
}

/// Give ids in one scope (and, separately, in every item template inside it).
fn give_ids(els: &mut [Value]) -> ViewIds {
    // Both walks go in file order, so the n-th element of one is the n-th of the other.
    let mut seen = HashSet::new();
    let mut repeated = Vec::new();
    each_in_scope(els, &mut |e| {
        let id = e.get("id").and_then(Value::as_str);
        repeated.push(id.is_some_and(|id| !seen.insert(id.to_string())));
    });
    let mut taken = seen;
    let mut n = 0;
    each_in_scope_mut(els, &mut |e| {
        let has_id = e.get("id").and_then(Value::as_str).is_some();
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if repeated[n] || (!has_id && !name.is_empty()) {
            let kind = e.get("type").and_then(Value::as_str).unwrap_or("element");
            let id = ident::element_id(&name, kind, &taken);
            taken.insert(id.clone());
            e.insert("id".into(), Value::String(id));
        }
        n += 1;
        if let Some(Value::Array(items)) = e.get_mut("item_elements") {
            give_ids(items);
        }
    });
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for e in els.iter().filter_map(Value::as_table) {
        if let (Some(name), Some(id)) = (e.get("name").and_then(Value::as_str), e.get("id").and_then(Value::as_str)) {
            by_name.entry(name.to_string()).or_default().push(id.to_string());
        }
    }
    ViewIds { ids: taken, by_name }
}

/// The element tables of a scope in file order: each element, then its stack children.
fn each_in_scope(els: &[Value], f: &mut dyn FnMut(&Table)) {
    for e in els.iter().filter_map(Value::as_table) {
        f(e);
        if let Some(Value::Array(children)) = e.get("children") {
            each_in_scope(children, f);
        }
    }
}

fn each_in_scope_mut(els: &mut [Value], f: &mut dyn FnMut(&mut Table)) {
    for e in els.iter_mut().filter_map(Value::as_table_mut) {
        f(e);
        if let Some(Value::Array(children)) = e.get_mut("children") {
            each_in_scope_mut(children, f);
        }
    }
}

fn rename_patch_keys(patches: &mut Table, view: &ViewIds) {
    let by_name: Vec<String> =
        patches.keys().filter(|k| !view.ids.contains(*k) && view.by_name.contains_key(*k)).cloned().collect();
    for name in by_name {
        let Some(patch) = patches.remove(&name) else { continue };
        for id in &view.by_name[&name] {
            if !patches.contains_key(id) {
                patches.insert(id.clone(), patch.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests;
