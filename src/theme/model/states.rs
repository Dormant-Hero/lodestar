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

#[cfg(test)]
mod tests;
