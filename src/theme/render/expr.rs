//! Theme text compiled once: templates (`"{game.name} ({game.year})"`) are read into parts when
//! they are first met and kept by their text, so drawing only looks them up and writes them.

mod lex;
mod store;
mod template;
#[cfg(test)]
mod tests;

use std::sync::Arc;
pub(crate) use template::Template;

/// The compiled form of a template text.
pub(super) fn template(text: &str) -> Arc<Template> {
    store::STORE.template(text)
}
