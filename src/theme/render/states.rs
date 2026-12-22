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

/// Whether the looks kept, each as `States::kept` gives them, are more than are kept from
/// earlier frames.
pub(super) fn too_many(kept: impl Iterator<Item = [usize; 2]>) -> bool {
    let [looks, size] = kept.fold([0, 0], |a, b| [a[0] + b[0], a[1] + b[1]]);
    looks > LOOKS || size > KEPT_SIZE
}

/// The most different looks from states a part draws in one frame, all its tiles together (tiles
/// share the looks they have in common): every element a part lays out may have one, and the
/// pointer's more. Past them an element is drawn without its states. As many are kept from
/// earlier frames.
pub(super) const LOOKS: usize = 6_000;

/// How many of an element's pointer states have all their mixes made at once.
const POINTER_STATES: usize = 4;

/// How many mixes of pointer states a part makes copies for ahead (about 15 ms' worth). The
/// elements past them make theirs one at a time, when the pointer first gives them that look.
pub const AHEAD: usize = 1_000;

/// How large those copies may be together (`size_of`): a thousand looks as themes have them take
/// a third of it, while a state can set a text or a list as long as the theme's file.
const AHEAD_SIZE: usize = 2_000_000;

/// How large the looks kept from earlier frames may be together.
const KEPT_SIZE: usize = 32_000_000;

/// About how many bytes a value takes in an element that holds it.
fn size_of(value: &toml::Value) -> usize {
    match value {
        toml::Value::String(s) => 16 + s.len(),
        toml::Value::Array(a) => 16 + a.iter().map(size_of).sum::<usize>(),
        toml::Value::Table(t) => size_of_table(t),
        _ => 8,
    }
}

fn size_of_table(t: &toml::Table) -> usize {
    16 + t.values().map(size_of).sum::<usize>()
}

/// The size of an element as themes have them, which `reading::ELEMENT` stands for.
const ORDINARY: usize = 1_000;

fn size_of_element(el: &Element) -> usize {
    el.to_table().map_or(0, |t| size_of_table(&t))
}

/// Whether a state's condition reads where the pointer is, which egui says while drawing, rather
/// than the data.
pub(super) fn reads_pointer(when: &str) -> bool {
    when.contains("self.hovered") || when.contains("self.pressed") || when.contains("item.hovered")
}

/// Whether a state sets a key that is drawn from a copy of its element.
fn sets_paint(s: &State) -> bool {
    s.set.keys().any(|k| !LAYOUT_KEYS.contains(&k.as_str()) && !NOT_OVERRIDABLE.contains(&k.as_str()))
}

/// How many copies of `el` its states for the pointer ask to have made ahead (`AHEAD`), in each
/// mix of the data's states.
pub fn looks_ahead(el: &Element) -> usize {
    let states = el.common().states.iter().flatten();
    let pointer = states.filter(|s| sets_paint(s) && s.when.as_deref().is_some_and(reads_pointer)).count();
    (1 << pointer.min(POINTER_STATES)) - 1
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
    /// What each copy takes from what a part may read, before any of its values.
    pub cost: usize,
    /// What clicking it does, outside and inside a box repeated over the game's links.
    acts: [OnceCell<Option<Rc<[Act]>>>; 2],
}

impl Once {
    /// Its texts without a size are drawn at `body_text`.
    pub(super) fn read(el: &Element, body_text: f32) -> Once {
        #[cfg(test)]
        tests::read();
        let drawn = el.for_drawing();
        let cost = expr::text_cost(el) + size_of_element(&drawn).saturating_sub(ORDINARY);
        Once { states: States::compile(el, body_text).map(Rc::new), drawn, cost, acts: Default::default() }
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

/// What a part has used of its limits in frame `frame`, all its tiles together.
#[derive(Clone, Copy, Default)]
pub(super) struct Tally {
    pub frame: u64,
    /// Looks drawn (`LOOKS`), and made for mixes of the pointer's states (`AHEAD`).
    looks: usize,
    ahead: Ahead,
    /// Read by a repeated part's tiles (`reading::TILES`).
    pub read: usize,
    /// An element was drawn without its states, as `LOOKS` were.
    pub over: bool,
    /// What a repeated part's tiles are laid out as (`Renderer::arrangement_key`).
    pub tile: Option<boxes::TileKey>,
}

/// The mixes of pointer states copies are made for ahead, and how large those are together.
#[derive(Clone, Copy, Default)]
pub(super) struct Ahead {
    looks: usize,
    size: usize,
}

impl Ahead {
    /// Take every mix of the pointer's states of an element with `s`: whether they are within
    /// what a part may make ahead (`AHEAD`, `AHEAD_SIZE`). Nothing is taken when they aren't.
    pub(super) fn take(&mut self, s: &States) -> bool {
        let looks = self.looks + s.looks_ahead;
        let size = self.size + s.looks_ahead * s.size;
        let fits = looks <= AHEAD && size <= AHEAD_SIZE;
        if fits {
            *self = Ahead { looks, size };
        }
        fits
    }
}

impl Tally {
    pub(super) fn new(frame: u64) -> Tally {
        Tally { frame, ..Tally::default() }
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
    pub looks_ahead: usize,
    /// How large a copy of the element with its states laid over it can be (`size_of`).
    pub size: usize,
    active_if: Option<String>,
    /// The size of a text that sets none (`DesktopStyle::body_text`).
    body_text: f32,
    /// The element as its copies are drawn (`Element::for_drawing`).
    own: Element,
    /// By their mix, each with the frame it was last asked for in.
    merged: RefCell<Vec<(Mix, u64, Rc<Element>)>>,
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
                if sets_paint(s) {
                    paints |= 1 << i;
                }
                Read { when, layout, paint }
            })
            .collect();
        let (active_if, own) = (c.active_if.as_deref().map(str::to_string), el.for_drawing());
        let looks_ahead = looks_ahead(el);
        let set = states.iter().map(|s| size_of_table(&s.set)).sum::<usize>();
        let size = size_of_element(&own) + set;
        let merged = RefCell::default();
        Some(States { list, pointer, paints, places, looks_ahead, size, active_if, body_text, own, merged })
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
    /// `painting` painting it, later states over earlier ones; asked for in frame `frame`.
    pub(super) fn with(&self, placing: u16, painting: u16, palette: &Palette, frame: u64) -> Rc<Element> {
        let mut merged = self.merged.borrow_mut();
        let at = match merged.binary_search_by_key(&(placing, painting), |(mix, ..)| *mix) {
            Ok(i) => {
                merged[i].1 = frame;
                return merged[i].2.clone();
            }
            Err(at) => at,
        };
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
        merged.insert(at, ((placing, painting), frame, el.clone()));
        el
    }

    /// The copies kept: how many, and how large they are together.
    pub(super) fn kept(&self) -> [usize; 2] {
        let copies = self.merged.borrow().len();
        [copies, copies * self.size]
    }

    /// Let go of what no frame since `last` asked for.
    pub(super) fn let_go(&self, last: u64) {
        self.merged.borrow_mut().retain(|(_, used, _)| *used >= last);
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
    pub ahead: bool,
    /// By their mix.
    copies: Vec<Made>,
    /// The mixes of the data's states whose copies have been made ahead.
    seen: HashSet<u16>,
}

struct Made {
    mix: u16,
    /// The frame it was last drawn in.
    used: u64,
    drawn: Drawn,
}

/// An element as a mix of its states draws it: a leaf placed in its rect, or a box's own keys
/// and look.
pub(super) enum Drawn {
    Leaf(Box<Element>),
    Box(Box<Common>, Box<Look>),
}

impl Looks {
    pub(super) fn new(states: Rc<States>, placing: u16, size: [f32; 2], scale: f32, ahead: bool) -> Looks {
        Looks { states, placing, size, scale, ahead, copies: vec![], seen: HashSet::new() }
    }

    /// The copy for the states of `holding`, None when none of them changes what is drawn or the
    /// part has drawn all the looks it may (`tally`). The first time the data's states come to a
    /// mix, the copies for every mix of the pointer's states with it are made, where they are
    /// made ahead.
    pub(super) fn pick(&mut self, holding: u16, palette: &Palette, tally: &mut Tally) -> Option<&mut Drawn> {
        let mix = holding & self.states.paints;
        let pointer = self.states.pointer & self.states.paints;
        let data = mix & !pointer;
        let more = tally.looks < LOOKS && tally.ahead.looks < AHEAD && tally.ahead.size < AHEAD_SIZE;
        if pointer != 0 && self.ahead && more && self.seen.insert(data) {
            self.make_mixes(data, pointer, palette, tally);
        }
        if mix == 0 {
            return None;
        }
        let kept = self.find(mix);
        if kept.is_err() || kept.is_ok_and(|i| self.copies[i].used != tally.frame) {
            if tally.looks == LOOKS {
                tally.over = true;
                return None;
            }
            tally.looks += 1;
        }
        // Not made ahead, a fifth pointer state, or a copy let go.
        let i = kept.unwrap_or_else(|i| self.make(i, mix, palette, tally.frame));
        self.copies[i].used = tally.frame;
        Some(&mut self.copies[i].drawn)
    }

    /// Where the copy for `mix` is, or where it belongs.
    fn find(&self, mix: u16) -> Result<usize, usize> {
        self.copies.binary_search_by_key(&mix, |c| c.mix)
    }

    fn make_mixes(&mut self, data: u16, pointer: u16, palette: &Palette, tally: &mut Tally) {
        let first: Vec<u16> = (0..16).map(|i| 1 << i).filter(|b| pointer & b != 0).take(POINTER_STATES).collect();
        for n in 0..1u16 << first.len() {
            let mix = first.iter().enumerate().filter(|(j, _)| n & (1 << j) != 0).fold(data, |m, (_, b)| m | b);
            if let (true, Err(i)) = (mix != 0, self.find(mix)) {
                self.make(i, mix, palette, tally.frame);
                tally.ahead.looks += 1;
                tally.ahead.size += self.states.size;
            }
        }
    }

    /// Make the copy for `mix` and put it at `i`, where it is kept.
    fn make(&mut self, i: usize, mix: u16, palette: &Palette, frame: u64) -> usize {
        let el = self.states.with(self.placing, mix, palette, frame);
        let drawn = match &*el {
            Element::Box { keys, common, .. } | Element::Scroll { keys, common, .. } => {
                let mut common = Box::new(common.clone());
                points::common_lengths(&mut common, self.scale);
                Drawn::Box(common, Box::new(look(keys, self.scale)))
            }
            el => Drawn::Leaf(Box::new(points::place(el, self.size, self.scale))),
        };
        // Counted when it is drawn, so not marked as drawn in this frame yet.
        self.copies.insert(i, Made { mix, used: frame.saturating_sub(1), drawn });
        i
    }

    /// As `States::kept`.
    pub(super) fn kept(&self) -> [usize; 2] {
        [self.copies.len(), self.copies.len() * self.states.size]
    }

    /// Let go of the copies no frame since `last` drew.
    pub(super) fn let_go(&mut self, last: u64) {
        self.copies.retain(|c| c.used >= last);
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
