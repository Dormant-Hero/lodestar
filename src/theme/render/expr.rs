//! Theme text compiled once: templates (`"{game.name} ({game.year})"`), conditions
//! (`"{game.favorite} && {art.logo}"`) and chips texts are read when they are first met and kept by their text,
//! so drawing only looks them up and evaluates them.

mod chips;
mod cond;
#[cfg(test)]
mod draw_tests;
mod lex;
mod store;
mod template;
#[cfg(test)]
mod tests;

pub(crate) use chips::Chips;
pub(crate) use cond::Cond;
use std::sync::Arc;
pub(crate) use template::Template;

/// The compiled form of a template text.
pub(super) fn template(text: &str) -> Arc<Template> {
    store::STORE.template(text)
}

/// The compiled form of a condition.
pub(super) fn condition(text: &str) -> Arc<Cond> {
    store::STORE.condition(text)
}

/// The compiled form of a `chips` text.
pub(super) fn chips(text: &str) -> Arc<Chips> {
    store::STORE.chips(text)
}
