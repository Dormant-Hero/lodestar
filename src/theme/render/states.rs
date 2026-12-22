//! Element states (`states`, desktop parts): the looks an element takes while a condition holds.
//! A view's states are checked when it is prepared; their conditions are compiled with the
//! view's other texts (`expr::prepare_view`).
//!
//! A state that places its element or changes how big its content is (`sets_layout`) lays the
//! part out again while it holds (boxes.rs). The rest of what it sets is drawn from copies of the
//! element made when a part is laid out or a new mix of states is first seen: for each mix of the
//! data's states, every mix of the pointer's (up to four of them, `AHEAD` in a part) is made at
//! once, so such a look costs the pointer nothing. A state of the pointer's that places its
//! element, or shows one from opacity 0, is laid over it the first time it holds. Laying a state
//! over an element is done once per element and mix (`States::with`): repeated copies, tiles and
//! layouts at another size share it.

#[cfg(test)]
pub(super) mod tests;

use super::actions::{self, Act, Context};
use super::bind::{SelfState, Vars};
use super::boxes::{Look, look};
use super::prepare::lay_over;
use super::*;
use crate::theme::model::states::NOT_OVERRIDABLE;
use std::cell::{OnceCell, RefCell};

/// The keys that place or size an element: a state that sets one lays its part out again. (In
/// a tile, list row or group header, whose items share one arrangement, they change nothing.)
pub(super) const LAYOUT_KEYS: &[&str] = &[
    "pos", "size", "width", "height", "min", "max", "margin", "padding", "dock", "cell", "halign", "valign", "visible",
];

/// The keys that change how big an element's content comes out, beside a text's `style`.
const CONTENT_KEYS: &[&str] = &["text", "max_lines", "overflow", "chips", "value", "format", "clock", "path"];

/// The most copies kept for one element, and for one piece of a layout: the oldest goes first.
pub(super) const STATE_COPIES: usize = 64;

/// How many of an element's pointer states have all their mixes made at once.
const POINTER_STATES: usize = 4;

/// How many mixes of pointer states a part makes copies for ahead (about 15 ms' worth). The
/// elements past them make theirs one at a time, when the pointer first gives them that look.
pub(super) const AHEAD: usize = 1_000;

/// Whether a state's condition reads where the pointer is, which egui says while drawing, rather
/// than the data.
pub(super) fn reads_pointer(when: &str) -> bool {
    when.contains("self.hovered") || when.contains("self.pressed") || when.contains("item.hovered")
}

/// Whether a state sets a key that places or sizes `el`, or changes the size of its content (a
/// text's words and font, a picture's file) where the element takes its size from that.
fn sets_layout(el: &Element, s: &State) -> bool {
    let c = el.common();
    let from_content = !(c.width.is_some() && c.height.is_some());
    s.set.iter().any(|(k, v)| LAYOUT_KEYS.contains(&k.as_str()) || from_content && sizes_content(k, v))
}

/// Whether a key changes how big an element's content comes out.
fn sizes_content(key: &str, value: &toml::Value) -> bool {
    match key {
        "style" => value.as_table().is_none_or(|t| t.keys().any(|k| k != "color" && k != "shadow")),
        _ => CONTENT_KEYS.contains(&key),
    }
}

/// What a part reads of an element once, however many copies of it it draws.
pub(super) struct Once {
    pub states: Option<Rc<States>>,
    /// What its copies are made from (`Element::for_drawing`).
    pub drawn: Element,
    /// What clicking it does, outside and inside a box repeated over the game's links.
    acts: [OnceCell<Option<Rc<[Act]>>>; 2],
}

impl Once {
    /// Its texts without a size are drawn at `body_text`.
    pub(super) fn read(el: &Element, body_text: f32) -> Once {
        #[cfg(test)]
        tests::read();
        Once { states: States::compile(el, body_text).map(Rc::new), drawn: el.for_drawing(), acts: Default::default() }
    }

    /// What clicking `el`, which this was read from, does in a part with `vars`. None when it
    /// does nothing or something the desktop can't.
    pub(super) fn acts(&self, el: &Element, vars: &Vars, in_links: bool) -> Option<Rc<[Act]>> {
        let read = || {
            let acts = actions::parse(el.common().action.as_deref()?, Context { vars, in_links }).ok()?;
            (!acts.is_empty()).then(|| acts.into())
        };
        self.acts[usize::from(in_links)].get_or_init(read).clone()
    }
}

/// The states that place an element and those that paint it, by their bits.
type Mix = (u16, u16);

/// An element's states as the renderer reads them, each by its place in `states` (its bit), and
/// the copies of the element with states laid over it.
pub(super) struct States {
    list: Vec<Read>,
    /// The states whose condition reads the pointer.
    pub pointer: u16,
    /// The states that set what is drawn, and those that lay the part out again.
    paints: u16,
    pub places: u16,
    active_if: Option<String>,
    /// The size of a text that sets none (`DesktopStyle::body_text`).
    body_text: f32,
    /// The element as its copies are drawn (`Element::for_drawing`).
    own: Element,
    /// The oldest first.
    merged: RefCell<Vec<(Mix, Rc<Element>)>>,
}

/// A state: its condition, the keys that lay the part out again and those drawn from a copy (a
/// text's words are both).
struct Read {
    when: String,
    layout: toml::Table,
    paint: toml::Table,
}

impl States {
    /// None for an element without states. Its texts without a size are drawn at `body_text`.
    pub(super) fn compile(el: &Element, body_text: f32) -> Option<States> {
        let c = el.common();
        let states = c.states.as_deref().filter(|s| !s.is_empty())?;
        let (mut pointer, mut paints, mut places) = (0, 0, 0);
        let list = states
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let when = s.when.clone().unwrap_or_default();
                let keys = |pick: &dyn Fn(&str, &toml::Value) -> bool| -> toml::Table {
                    let set = s.set.iter().filter(|(k, v)| !NOT_OVERRIDABLE.contains(&k.as_str()) && pick(k, v));
                    set.map(|(k, v)| (k.clone(), v.clone())).collect()
                };
                let paint = keys(&|k, _| !LAYOUT_KEYS.contains(&k));
                let layout = if sets_layout(el, s) {
                    places |= 1 << i;
                    keys(&|k, v| LAYOUT_KEYS.contains(&k) || sizes_content(k, v))
                } else {
                    toml::Table::new()
                };
                if reads_pointer(&when) {
                    pointer |= 1 << i;
                }
                if !paint.is_empty() {
                    paints |= 1 << i;
                }
                Read { when, layout, paint }
            })
            .collect();
        let (active_if, own) = (c.active_if.as_deref().map(str::to_string), el.for_drawing());
        Some(States { list, pointer, paints, places, active_if, body_text, own, merged: RefCell::default() })
    }

    /// How many copies the pointer's states ask for in each mix of the data's.
    pub(super) fn pointer_mixes(&self) -> usize {
        (1 << (self.pointer & self.paints).count_ones().min(POINTER_STATES as u32)) - 1
    }

    /// The states that hold, read with `b` (the element's own `{self.*}` in it); a state
    /// without a condition never does.
    pub(super) fn holding(&self, b: &Binder) -> u16 {
        self.holding_of(b, u16::MAX)
    }

    fn holding_of(&self, b: &Binder, of: u16) -> u16 {
        let mut mask = 0;
        for (i, s) in self.list.iter().enumerate() {
            if of & (1 << i) != 0 && !s.when.is_empty() && b.condition(&s.when) {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// The states that lay the part out again and hold: the data's read with `b`, the pointer's
    /// as `pointed` (what the last frame drew) says.
    pub(super) fn placing(&self, b: &Binder, pointed: u16) -> u16 {
        let data = self.places & !self.pointer;
        if data == 0 {
            return pointed;
        }
        // `{self.active}` is the element's data too.
        let active = self.active_if.as_deref().is_some_and(|a| b.condition(a));
        self.holding_of(&b.with_this(SelfState { active, ..SelfState::default() }), data) | pointed
    }

    /// The element, without its children, with the states of `placing` placing it and those of
    /// `painting` painting it, later states over earlier ones.
    pub(super) fn with(&self, placing: u16, painting: u16, palette: &Palette) -> Rc<Element> {
        let mut merged = self.merged.borrow_mut();
        if let Some((_, el)) = merged.iter().find(|(m, _)| *m == (placing, painting)) {
            return el.clone();
        }
        let mut set = toml::Table::new();
        for (i, s) in self.list.iter().enumerate() {
            if placing & (1 << i) != 0 {
                merge_table(&mut set, &s.layout);
            }
            if painting & (1 << i) != 0 {
                merge_table(&mut set, &s.paint);
            }
        }
        let el = match lay_over(&self.own, &set, false) {
            Ok((mut el, _)) => {
                // Laid over as a table, it comes back with its palette names and no values.
                crate::theme::fill::fill_desktop_element(&mut el, palette, self.body_text);
                // Nor what a state sets that the element doesn't have.
                el.keep_what_is_drawn();
                el
            }
            Err(_) => self.own.clone(),
        };
        let el = Rc::new(el);
        if merged.len() == STATE_COPIES {
            merged.remove(0);
        }
        merged.push(((placing, painting), el.clone()));
        el
    }
}

/// What a piece draws for each mix of its states.
pub(super) struct Looks {
    pub states: Rc<States>,
    /// The states that placed it in this layout.
    placing: u16,
    /// Its rect's size and the scale it is placed at.
    size: [f32; 2],
    scale: f32,
    /// Whether every mix of the pointer's states is made as soon as one is needed (`AHEAD`).
    ahead: bool,
    copies: Vec<(u16, Drawn)>,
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
    pub(super) fn new(states: Rc<States>, placing: u16, size: [f32; 2], scale: f32, ahead: bool) -> Looks {
        Looks { states, placing, size, scale, ahead, copies: vec![], seen: vec![] }
    }

    /// The copy for the states of `holding`, None when none of them changes what is drawn.
    /// The first time the data's states come to a mix, the copies for every mix of the
    /// pointer's states with it are made, where they are made ahead.
    pub(super) fn pick(&mut self, holding: u16, palette: &Palette) -> Option<&mut Drawn> {
        let mask = holding & self.states.paints;
        let pointer = self.states.pointer & self.states.paints;
        let data = mask & !pointer;
        if self.ahead && !self.seen.contains(&data) {
            self.make_mixes(data, pointer, palette);
            self.seen.push(data);
            let over = self.seen.len().saturating_sub(STATE_COPIES);
            self.seen.drain(..over);
        }
        if mask == 0 {
            return None;
        }
        let i = match self.copies.iter().position(|(m, _)| *m == mask) {
            Some(i) => i,
            // Not made ahead, a fifth pointer state, or a copy let go.
            None => self.keep(mask, palette),
        };
        Some(&mut self.copies[i].1)
    }

    fn make_mixes(&mut self, data: u16, pointer: u16, palette: &Palette) {
        let first: Vec<u16> = (0..16).map(|i| 1 << i).filter(|b| pointer & b != 0).take(POINTER_STATES).collect();
        for n in 0..1u16 << first.len() {
            let m = first.iter().enumerate().filter(|(j, _)| n & (1 << j) != 0).fold(data, |m, (_, b)| m | b);
            if m != 0 && !self.copies.iter().any(|(c, _)| *c == m) {
                self.keep(m, palette);
            }
        }
    }

    /// Make the copy for `mask`, letting the oldest go past `STATE_COPIES`; where it is kept.
    fn keep(&mut self, mask: u16, palette: &Palette) -> usize {
        let el = self.states.with(self.placing, mask, palette);
        let copy = match &*el {
            Element::Box { keys, common, .. } | Element::Scroll { keys, common, .. } => {
                let mut common = Box::new(common.clone());
                points::common_lengths(&mut common, self.scale);
                Drawn::Box(common, Box::new(look(keys, self.scale)))
            }
            el => Drawn::Leaf(Box::new(points::place(el, self.size, self.scale))),
        };
        if self.copies.len() == STATE_COPIES {
            self.copies.remove(0);
        }
        self.copies.push((mask, copy));
        self.copies.len() - 1
    }
}

/// The lines `fixed_key_notes` gives at most, the last one counting the rest.
const FIXED_KEY_NOTES: usize = 20;

/// What a prepared view's states set that a state can't change, a line per state that does:
/// the renderer leaves those keys as the element has them.
pub(super) fn fixed_key_notes(view: &View) -> Vec<String> {
    let mut notes = vec![];
    let mut more = 0;
    for e in &view.elements {
        e.for_each_nested(&mut |e| {
            for s in e.common().states.iter().flatten() {
                if s.fixed_keys().next().is_none() {
                    continue;
                }
                if notes.len() + 1 == FIXED_KEY_NOTES {
                    more += 1;
                    continue;
                }
                let (id, fixed) = (&e.common().id, s.fixed_keys().collect::<Vec<_>>().join(", "));
                notes.push(format!("theme element {id:?}: a state can't change {fixed}, left as it is"));
            }
        });
    }
    if more > 0 {
        notes.push(format!("{more} more states set keys a state can't change"));
    }
    notes
}
