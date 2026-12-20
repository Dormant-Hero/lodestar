//! Element states (`states`, desktop parts): the looks an element takes while a condition holds.
//! A view's states are checked when it is prepared; their conditions are compiled with the
//! view's other texts (`expr::prepare_view`).
//!
//! A state that sets a placement key (`LAYOUT_KEYS`) lays the part out again while it holds
//! (boxes.rs). The rest of what it sets is drawn from copies of the element made when a part
//! is laid out or a new mix of states is first seen: for each mix of the data's states, every
//! mix of the pointer's (up to four of them) is made at once, so hovering in and out merges
//! nothing. A part's tiles share the copies, as they share their arrangement.

#[cfg(test)]
mod tests;

use super::bind::SelfState;
use super::boxes::{Look, look};
use super::prepare::lay_over;
use super::*;
use crate::theme::model::states::NOT_OVERRIDABLE;

/// The keys that place or size an element: a state that sets one lays its part out again. (In
/// a tile, list row or group header, whose items share one arrangement, they change nothing.)
pub(super) const LAYOUT_KEYS: &[&str] = &[
    "pos", "size", "width", "height", "min", "max", "margin", "padding", "dock", "cell", "halign", "valign", "visible",
];

/// The most copies kept for one element: the oldest goes first.
pub(super) const STATE_COPIES: usize = 64;

/// How many of an element's pointer states have all their mixes made at once.
const POINTER_STATES: usize = 4;

/// Whether a state's condition reads where the pointer is, which egui says while drawing, rather
/// than the data.
pub(super) fn reads_pointer(when: &str) -> bool {
    when.contains("self.hovered") || when.contains("self.pressed") || when.contains("item.hovered")
}

/// Whether a state sets a key that places or sizes the element.
pub(super) fn sets_layout(s: &State) -> bool {
    s.set.keys().any(|k| LAYOUT_KEYS.contains(&k.as_str()))
}

/// The states of `c` that place it and hold: the data's read with `b`, the pointer's as
/// `pointed` (what the last frame drew) says.
pub(super) fn placing(b: &Binder, c: &Common, pointed: u16) -> u16 {
    let Some(states) = c.states.as_deref() else {
        return 0;
    };
    // `{self.active}` is the element's data too.
    let mut with_active = None;
    let mut mask = 0;
    for (i, s) in states.iter().enumerate() {
        let Some(when) = s.when.as_deref().filter(|_| sets_layout(s)) else {
            continue;
        };
        let holds = if reads_pointer(when) {
            pointed & (1 << i) != 0
        } else {
            let b = with_active.get_or_insert_with(|| {
                let active = c.active_if.as_deref().is_some_and(|a| b.condition(a));
                b.with_this(SelfState { active, ..SelfState::default() })
            });
            b.condition(when)
        };
        if holds {
            mask |= 1 << i;
        }
    }
    mask
}

/// The keys `el` takes from its states of `mask` that place it (`placing`), later states over
/// earlier ones.
pub(super) fn placed(el: &Element, mask: u16) -> Option<Box<Common>> {
    let mut set = toml::Table::new();
    for (i, s) in el.common().states.iter().flatten().enumerate() {
        if mask & (1 << i) != 0 {
            let keys = s.set.iter().filter(|(k, _)| LAYOUT_KEYS.contains(&k.as_str()));
            merge_table(&mut set, &keys.map(|(k, v)| (k.clone(), v.clone())).collect());
        }
    }
    let (el, _) = lay_over(el, &set, false).ok()?;
    Some(Box::new(el.common().clone()))
}

/// An element's states as drawing reads them: each one's condition and what it sets that
/// doesn't place the element, by its place in `states` (its bit).
pub(super) struct States {
    list: Vec<(String, toml::Table)>,
    /// The states whose condition reads the pointer.
    pub pointer: u16,
    /// The states that set what is drawn, and those that place the element.
    paints: u16,
    pub places: u16,
}

impl States {
    /// None for an element without states.
    pub(super) fn compile(c: &Common) -> Option<States> {
        let states = c.states.as_deref().filter(|s| !s.is_empty())?;
        let (mut pointer, mut paints, mut places) = (0, 0, 0);
        let list = states
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let when = s.when.clone().unwrap_or_default();
                let paint: toml::Table = s
                    .set
                    .iter()
                    .filter(|(k, _)| !LAYOUT_KEYS.contains(&k.as_str()) && !NOT_OVERRIDABLE.contains(&k.as_str()))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if reads_pointer(&when) {
                    pointer |= 1 << i;
                }
                if !paint.is_empty() {
                    paints |= 1 << i;
                }
                if sets_layout(s) {
                    places |= 1 << i;
                }
                (when, paint)
            })
            .collect();
        Some(States { list, pointer, paints, places })
    }

    /// The states that hold, read with `b` (the element's own `{self.*}` in it); a state
    /// without a condition never does.
    pub(super) fn holding(&self, b: &Binder) -> u16 {
        let mut mask = 0;
        for (i, (when, _)) in self.list.iter().enumerate() {
            if !when.is_empty() && b.condition(when) {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// What the states of `mask` set, later states over earlier ones.
    fn paint(&self, mask: u16) -> toml::Table {
        let mut out = toml::Table::new();
        for (i, (_, paint)) in self.list.iter().enumerate() {
            if mask & (1 << i) != 0 {
                merge_table(&mut out, paint);
            }
        }
        out
    }
}

/// What a piece draws for each mix of its states: the element as laid out, and the copies made
/// of it.
pub(super) struct Looks {
    pub states: Arc<States>,
    /// The element before it is placed in its rect (a box: before its lengths are scaled), with
    /// that rect's size and the scale it is placed at.
    source: Box<Element>,
    size: [f32; 2],
    scale: f32,
    copies: Vec<(u16, Option<Drawn>)>,
    /// The mixes of the data's states its copies have been made for.
    seen: Vec<u16>,
}

/// An element as a mix of its states draws it: a leaf placed in its rect, or a box's own keys
/// and look.
pub(super) enum Drawn {
    Leaf(Box<Element>),
    Box(Box<Common>, Box<Look>),
}

impl Looks {
    pub(super) fn new(states: Arc<States>, source: &Element, size: [f32; 2], scale: f32) -> Looks {
        Looks { states, source: Box::new(source.clone()), size, scale, copies: vec![], seen: vec![] }
    }

    /// The copy for the states of `holding`, None when none of them changes what is drawn.
    /// The first time the data's states come to a mix, the copies for every mix of the
    /// pointer's states with it are made.
    pub(super) fn pick(&mut self, holding: u16) -> Option<&mut Drawn> {
        let mask = holding & self.states.paints;
        let pointer = self.states.pointer & self.states.paints;
        let data = mask & !pointer;
        if !self.seen.contains(&data) {
            self.make_mixes(data, pointer);
            self.seen.push(data);
            let over = self.seen.len().saturating_sub(STATE_COPIES);
            self.seen.drain(..over);
        }
        if mask == 0 {
            return None;
        }
        let i = match self.copies.iter().position(|(m, _)| *m == mask) {
            Some(i) => i,
            // A fifth pointer state, or a copy let go.
            None => {
                let copy = self.copy(mask);
                self.keep(mask, copy)
            }
        };
        self.copies[i].1.as_mut()
    }

    fn make_mixes(&mut self, data: u16, pointer: u16) {
        let first: Vec<u16> = (0..16).map(|i| 1 << i).filter(|b| pointer & b != 0).take(POINTER_STATES).collect();
        for n in 0..1u16 << first.len() {
            let m = first.iter().enumerate().filter(|(j, _)| n & (1 << j) != 0).fold(data, |m, (_, b)| m | b);
            if m != 0 && !self.copies.iter().any(|(c, _)| *c == m) {
                let copy = self.copy(m);
                self.keep(m, copy);
            }
        }
    }

    /// Keep `copy` for `mask`, letting the oldest go past `STATE_COPIES`; where it is kept.
    fn keep(&mut self, mask: u16, copy: Option<Drawn>) -> usize {
        if self.copies.len() == STATE_COPIES {
            self.copies.remove(0);
        }
        self.copies.push((mask, copy));
        self.copies.len() - 1
    }

    fn copy(&self, mask: u16) -> Option<Drawn> {
        let (el, _) = lay_over(&self.source, &self.states.paint(mask), false).ok()?;
        Some(match el {
            Element::Box { keys, mut common, .. } | Element::Scroll { keys, mut common, .. } => {
                points::common_lengths(&mut common, self.scale);
                Drawn::Box(Box::new(common), Box::new(look(&keys, self.scale)))
            }
            el => Drawn::Leaf(Box::new(points::place(&el, self.size, self.scale))),
        })
    }
}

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
