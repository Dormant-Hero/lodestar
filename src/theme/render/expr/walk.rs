//! Every text of an element the renderer reads as a template, a chips text or a condition. A key
//! that becomes a template adds one line here (and one to the list test in `draw_tests.rs`).

use crate::theme::{Element, Length, LimitedTrack, Size, Track};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Use {
    Template,
    Chips,
    Condition,
}

/// The texts of `e` itself (not of the elements nested in it) with how each is read.
pub(super) fn each_text(e: &Element, f: &mut dyn FnMut(&str, Use)) {
    let c = e.common();
    let states = c.states.iter().flatten().filter_map(|s| s.when.as_deref());
    let own = [c.visible_if.as_deref(), c.hidden_if.as_deref(), c.active_if.as_deref()];
    for cond in own.into_iter().flatten().chain(states) {
        f(cond, Use::Condition);
    }
    if let Some(crate::theme::Tooltip::Text(tip)) = c.tooltip.as_deref() {
        f(tip, Use::Template);
    }
    for t in [&c.item_subtext, &c.item_caption].into_iter().flatten() {
        f(t, Use::Template);
    }
    for s in [&c.width, &c.height].into_iter().flatten().filter_map(setting) {
        f(s, Use::Template);
    }
    let t = Use::Template;
    match e {
        Element::Image { path, fallback_text, .. } => {
            let pictures = path.pictures().iter().map(String::as_str);
            for s in path.videos().chain(pictures).chain(fallback_text.as_deref()) {
                f(s, t);
            }
            if path.0.iter().any(|e| e == crate::theme::BACKDROP) {
                super::super::backdrop::texts().for_each(|s| f(s, t));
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
        Element::Box { keys, .. } | Element::Scroll { keys, .. } => {
            for track in keys.row_sizes.iter().chain(&keys.column_sizes) {
                let (Track::Size(l) | Track::Limited(LimitedTrack { size: l, .. })) = track;
                if let Some(s) = setting(l) {
                    f(s, t);
                }
            }
            for s in [&keys.repeat, &keys.order].into_iter().flatten() {
                f(s, t);
            }
        }
        Element::Rect { fill: None, .. }
        | Element::Rail { .. }
        | Element::Badges { .. }
        | Element::Stack { .. }
        | Element::HelpBar { .. }
        | Element::Slot { .. }
        | Element::Unknown { .. } => {}
    }
}

/// The `{ui.…}` word of a size, the one text a box's layout resolves in it (`Sizes::read` in
/// `boxes.rs`); a word that isn't one is laid out as `auto` and never resolved.
fn setting(l: &Length) -> Option<&str> {
    match l.size() {
        Some(Size::Setting(word)) => Some(word),
        _ => None,
    }
}
