//! Every text of an element the renderer reads as a template, a chips text or a condition. A key
//! that becomes a template adds one line here (and one to the list test in `draw_tests.rs`).

use crate::theme::Element;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Use {
    Template,
    Chips,
    Condition,
}

/// The texts of `e` itself (not of the elements nested in it) with how each is read.
pub(super) fn each_text(e: &Element, f: &mut dyn FnMut(&str, Use)) {
    let c = e.common();
    for cond in [&c.visible_if, &c.hidden_if].into_iter().flatten() {
        f(cond, Use::Condition);
    }
    for t in [&c.item_subtext, &c.item_caption].into_iter().flatten() {
        f(t, Use::Template);
    }
    let t = Use::Template;
    match e {
        Element::Image { path, fallback_text, .. } => {
            let pictures = path.pictures().iter().map(String::as_str);
            for s in path.video().into_iter().chain(pictures).chain(fallback_text.as_deref()) {
                f(s, t);
            }
        }
        Element::Text { common, text, .. } => f(text, if common.chips { Use::Chips } else { t }),
        Element::Rect { fill: Some(fill), .. } => f(fill, t),
        Element::Carousel { item_image, item_text, .. }
        | Element::Grid { item_image, item_text, .. }
        | Element::Rows { item_image, item_text, .. } => {
            for s in item_image.pictures() {
                f(s, t);
            }
            f(item_text, t);
            match e {
                Element::Rows { title, .. } => f(title, t),
                Element::Grid { tiles: Some(tiles), .. } => {
                    for s in [&tiles.background_image, &tiles.selector_image].into_iter().flatten() {
                        f(s, t);
                    }
                }
                _ => {}
            }
        }
        Element::TextList { item_text, selector_image, .. } => {
            f(item_text, t);
            if let Some(s) = selector_image {
                f(s, t);
            }
        }
        Element::Rating { value, filled_path, unfilled_path, .. } => {
            f(value, t);
            for s in [filled_path, unfilled_path].into_iter().flatten() {
                f(s, t);
            }
        }
        Element::DateTime { value, .. } => f(value, t),
        Element::Rect { fill: None, .. }
        | Element::Rail { .. }
        | Element::Badges { .. }
        | Element::Stack { .. }
        | Element::HelpBar { .. }
        | Element::Box { .. }
        | Element::Scroll { .. }
        | Element::Slot { .. }
        | Element::Unknown { .. } => {}
    }
}
