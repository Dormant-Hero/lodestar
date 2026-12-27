//! Theme text compiled once: templates (`"{game.name} ({game.year})"`), conditions
//! (`"{game.favorite} && {art.logo}"`) and chips texts are read when they are first met and kept by their text,
//! so drawing only looks them up and evaluates them. A view's texts are compiled when it is
//! prepared (`prepare_view`); a text met first while drawing is compiled then, and kept.

mod chips;
mod cond;
#[cfg(test)]
mod draw_tests;
mod lex;
mod store;
mod template;
#[cfg(test)]
mod tests;
mod walk;

use crate::theme::{Element, View};
pub(crate) use chips::Chips;
pub(crate) use cond::{Check as ConditionCheck, Cond};
use std::sync::Arc;
pub(crate) use template::{Template, indexed};
use walk::Use;
pub(crate) use walk::each_written;

/// The compiled form of a template text.
pub(super) fn template(text: &str) -> Arc<Template> {
    // An image with no picture entry asks for "" (`Chain::split`); it isn't worth a lookup.
    static EMPTY: std::sync::LazyLock<Arc<Template>> = std::sync::LazyLock::new(|| Arc::new(Template::compile("")));
    if text.is_empty() {
        return EMPTY.clone();
    }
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

/// What is between the braces of each binding in `text`, in order (`game.name`, `game.genres[0]`).
pub(crate) fn bindings_in(text: &str) -> impl Iterator<Item = &str> {
    lex::pieces(text).filter_map(|piece| match piece {
        lex::Piece::Bind(inside) => Some(inside),
        lex::Piece::Text(_) => None,
    })
}

/// A binding (what is between its braces) without its filters: `game.genres[0]`.
pub(crate) fn without_filters(binding: &str) -> &str {
    lex::key_and_filters(binding).0
}

/// `text` with `value` of each binding in it (what is between its braces) in its place.
pub(crate) fn filled(text: &str, value: impl Fn(&str) -> String) -> String {
    let piece = |piece| match piece {
        lex::Piece::Bind(inside) => value(inside),
        lex::Piece::Text(text) => text.to_string(),
    };
    lex::pieces(text).map(piece).collect()
}

/// `text` is written in a way Lodestar reads only since 0.18.11: it names one item of a list
/// (`{game.genres[0]}`), or is a condition with what conditions gained then (`cond::newer_form`).
pub(crate) fn newer_form(text: &str, how: Use) -> bool {
    bindings_in(text).any(|b| indexed(without_filters(b)).1.is_some())
        || how == Use::Condition && cond::newer_form(text)
}

/// What reading `e` costs before any of its values: as much as its own texts are long.
pub(super) fn text_cost(e: &Element) -> usize {
    let mut cost = super::reading::ELEMENT + e.common().id.len();
    walk::each_text(e, &mut |_, text, _| cost += text.len() + super::reading::VALUE);
    if let Element::Badges { icons, .. } = e {
        cost += icons.iter().map(|(k, v)| k.len() + v.len() + super::reading::VALUE).sum::<usize>();
    }
    cost
}

/// Compile every text of a view's elements, nested ones included, ahead of drawing.
pub(super) fn prepare_view(view: &View) {
    for e in &view.elements {
        prepare_element(e);
    }
}

/// Compile every text of an element and the elements nested in it. Code that makes element
/// copies after a view is prepared calls this for each copy.
pub(super) fn prepare_element(e: &Element) {
    e.for_each_nested(&mut |e| walk::each_text(e, &mut |_, text, how| store::STORE.prepare_text(text, how)));
}

/// Texts this thread's drawing had to compile because no prepare had (tests only).
#[cfg(test)]
pub(crate) fn draw_time_compiles() -> u64 {
    store::draw_time_compiles()
}

/// How many times the store has been cleared (tests only).
#[cfg(test)]
pub(crate) fn store_clears() -> u64 {
    store::STORE.clears()
}

/// What may be wrong with a condition, for the creator's Check page: read without keeping it.
pub(crate) fn condition_problems(text: &str) -> Vec<ConditionCheck> {
    cond::check(text)
}
