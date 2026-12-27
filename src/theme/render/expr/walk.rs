//! Every text of an element the renderer reads as a template, a chips text or a condition, for
//! drawing and for the theme creator's checks. A key that becomes a template adds one line here
//! (and one to the list test in `draw_tests.rs`).

use crate::theme::{Element, Length, LimitedTrack, Size, Track};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Use {
    Template,
    Chips,
    Condition,
}

/// The texts of `e` itself (not of the elements nested in it) with how each is read, and those
/// `{game.backdrop}` stands for in its picture.
pub(super) fn each_text(e: &Element, f: &mut dyn FnMut(&'static str, &str, Use)) {
    each_written(e, f);
    if let Element::Image { path, .. } = e
        && path.0.iter().any(|entry| entry == crate::theme::BACKDROP)
    {
        super::super::backdrop::texts().for_each(|s| f("path", s, Use::Template));
    }
}

/// The texts of `e` itself as the theme writes them: the key each is at (`text`,
/// `tiles.selector_image`; `states` for a state's `when`), the text, and how it is read.
pub(crate) fn each_written<'e>(e: &'e Element, f: &mut dyn FnMut(&'static str, &'e str, Use)) {
    let c = e.common();
    let own = [
        ("visible_if", c.visible_if.as_deref()),
        ("hidden_if", c.hidden_if.as_deref()),
        ("active_if", c.active_if.as_deref()),
    ];
    let states = c.states.iter().flatten().map(|s| ("states", s.when.as_deref()));
    for (key, cond) in own.into_iter().chain(states) {
        if let Some(cond) = cond {
            f(key, cond, Use::Condition);
        }
    }
    if let Some(crate::theme::Tooltip::Text(tip)) = c.tooltip.as_deref() {
        f("tooltip", tip, Use::Template);
    }
    for (key, t) in [("item_subtext", &c.item_subtext), ("item_caption", &c.item_caption)] {
        if let Some(t) = t {
            f(key, t, Use::Template);
        }
    }
    for (key, l) in [("width", &c.width), ("height", &c.height)] {
        if let Some(s) = l.as_ref().and_then(setting) {
            f(key, s, Use::Template);
        }
    }
    let t = Use::Template;
    match e {
        Element::Image { path, fallback_text, .. } => {
            for s in path.videos().chain(path.pictures().iter().map(String::as_str)) {
                f("path", s, t);
            }
            if let Some(s) = fallback_text {
                f("fallback_text", s, t);
            }
        }
        Element::Text { common, text, .. } => f("text", text, if common.chips { Use::Chips } else { t }),
        Element::Rect { fill: Some(fill), .. } => f("fill", fill, t),
        Element::Carousel { item_image, item_text, .. }
        | Element::Grid { item_image, item_text, .. }
        | Element::Rows { item_image, item_text, .. } => {
            for s in item_image.pictures() {
                f("item_image", s, t);
            }
            f("item_text", item_text, t);
            match e {
                Element::Rows { title, .. } => f("title", title, t),
                Element::Grid { tiles: Some(tiles), .. } => {
                    if let Some(s) = &tiles.background_image {
                        f("tiles.background_image", s, t);
                    }
                    if let Some(s) = &tiles.selector_image {
                        f("tiles.selector_image", s, t);
                    }
                }
                _ => {}
            }
        }
        Element::TextList { item_text, selector_image, .. } => {
            f("item_text", item_text, t);
            if let Some(s) = selector_image {
                f("selector_image", s, t);
            }
        }
        Element::Rating { value, filled_path, unfilled_path, .. } => {
            f("value", value, t);
            for (key, s) in [("filled_path", filled_path), ("unfilled_path", unfilled_path)] {
                if let Some(s) = s {
                    f(key, s, t);
                }
            }
        }
        Element::DateTime { value, .. } => f("value", value, t),
        Element::Box { keys, .. } | Element::Scroll { keys, .. } => {
            for (key, tracks) in [("row_sizes", &keys.row_sizes), ("column_sizes", &keys.column_sizes)] {
                for track in tracks {
                    let (Track::Size(l) | Track::Limited(LimitedTrack { size: l, .. })) = track;
                    if let Some(s) = setting(l) {
                        f(key, s, t);
                    }
                }
            }
            for (key, s) in [("repeat", &keys.repeat), ("order", &keys.order)] {
                if let Some(s) = s {
                    f(key, s, t);
                }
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
