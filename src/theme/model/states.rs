//! An element's states (`states`, desktop parts): looks it takes while a condition holds, and the
//! `active_if` condition that `{self.active}` reads. The renderer compiles them when a view is
//! prepared (`render::states`).

use serde::{Deserialize, Serialize};

/// The keys a state can't change: the ones that make an element what it is or what it holds,
/// what it does, and when it shows. Any other key may change (how it looks and where it is).
pub const NOT_OVERRIDABLE: &[&str] = &[
    "type",
    "id",
    "children",
    "item_elements",
    "repeat",
    "rows",
    "action",
    "visible_if",
    "hidden_if",
    "transitions",
    "states",
    "active_if",
];

/// The keys a state doesn't change yet: a box's own arrangement, the paint order and the tip.
/// The element keeps its own.
pub const NOT_CHANGED_YET: &[&str] =
    &["layout", "direction", "gap", "row_sizes", "column_sizes", "order", "clip", "modal", "z", "tooltip"];

/// One state: while `when` holds, the keys of `set` are laid over the element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// A condition, as `visible_if` reads one. A state without one never applies.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "super::read_condition")]
    pub when: Option<String>,
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub set: toml::Table,
    /// Keys this version doesn't read (a newer Lodestar's), kept for saving.
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl State {
    /// The keys of `set` a state can't change: the renderer leaves them as the element has
    /// them, and the Check page names them.
    pub fn fixed_keys(&self) -> impl Iterator<Item = &str> {
        self.set.keys().map(String::as_str).filter(|k| NOT_OVERRIDABLE.contains(k))
    }
}

/// A view variable's value, written in its short form: `true` / `false`, a number or a text. Any
/// other value (a later version's long form) is kept as it is and not used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VarValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
    Other(toml::Value),
}

#[cfg(test)]
mod tests;
