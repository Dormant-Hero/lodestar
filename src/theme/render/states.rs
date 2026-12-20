//! Element states (`states`, desktop parts): the looks an element takes while a condition holds.
//! A view's states are checked when it is prepared; their conditions are compiled with the
//! view's other texts (`expr::prepare_view`).

#[cfg(test)]
mod tests;

use super::*;

/// What a prepared view's states set that a state can't change, a line per state that does:
/// the renderer leaves those keys as the element has them.
pub(super) fn fixed_key_notes(view: &View) -> Vec<String> {
    let mut notes = vec![];
    for e in &view.elements {
        e.for_each_nested(&mut |e| {
            for s in e.common().states.iter().flatten() {
                let fixed: Vec<&str> = s.fixed_keys().collect();
                if !fixed.is_empty() {
                    let id = &e.common().id;
                    notes.push(format!(
                        "theme element {id:?}: a state can't change {}, left as it is",
                        fixed.join(", ")
                    ));
                }
            }
        });
    }
    notes
}
