//! Desktop parts (`[desktop.views.<part>]`): their elements are laid out in boxes by the layout
//! engine (`theme::layout`), and each leaf is drawn in the rect it was given. Lengths are
//! points.
//!
//! A part's own elements sit in an overlay box that fills the part: each stretches to the part
//! unless it sets a `width`, a `height` or an alignment (`pos` and `size` count only in a canvas
//! box).

use super::actions::Act;
use super::bind::{EachItem, SelfState, Vars};
use super::reading::READING;
use super::states::{self, Ahead, Looks, Once, States, Tally};
use super::*;
use crate::theme::layout::{self as engine, Al, Content, Def, Len, Measurer, Node, Panel, Scale, TextSpec, Vis};

/// Something a part paints, in paint order.
pub(super) struct Piece {
    /// Where it is in the part (points).
    pub rect: engine::Rect,
    /// What a box above it cuts it to, when one clips (part coordinates).
    pub clip: Option<engine::Rect>,
    /// The layer it is drawn and clicked in, counted from the window's own (`layers`).
    pub level: usize,
    /// What it looks like this frame (`Hits::settle`, `Renderer::plan`): the opacity of the
    /// boxes it is in (a box's own too), its own (None when it isn't drawn), where the pointer
    /// is on it and which of its states hold.
    pub alpha: f32,
    pub opacity: Option<f32>,
    pub this: SelfState,
    pub holding: u16,
    /// The item of the innermost repeated box it is in (`{each}`).
    pub each: Option<Arc<EachItem>>,
    /// What clicking it does: its `action`, read when the part is laid out. None when it has
    /// none or one the desktop can't run.
    pub acts: Option<Rc<[Act]>>,
    /// Its state key.
    pub key: usize,
    /// For an element with states, what it draws while they hold.
    pub looks: Option<Box<Looks>>,
    pub what: What,
}

impl Piece {
    /// A piece for `el`, whose node is `n`.
    fn new(
        el: &Element,
        n: &BoxNode,
        walk: &mut Walk,
        clip: Option<engine::Rect>,
        each: Option<&Arc<EachItem>>,
        what: What,
    ) -> Piece {
        let once = walk.once(el);
        // An item with an address is one of the game's links.
        let in_links = each.is_some_and(|e| e.fields.iter().any(|(k, _)| *k == "url"));
        let acts = once.acts(el, walk.vars, in_links);
        let placing = n.data.placed.as_ref().map_or(0, |(mask, _)| *mask);
        let looks = once.states.clone().map(|s| {
            let ahead = walk.ahead.take(&s);
            Box::new(Looks::new(s, placing, [n.rect.w, n.rect.h], n.scale, ahead))
        });
        Piece {
            rect: n.rect,
            clip,
            level: 0,
            alpha: 1.0,
            opacity: None,
            this: SelfState::default(),
            holding: 0,
            each: each.cloned(),
            acts,
            key: n.data.key,
            looks,
            what,
        }
    }

    pub(super) fn common(&self) -> &Common {
        match &self.what {
            What::Leaf { el } => el.common(),
            What::Box { common, .. } => common,
        }
    }

    /// Whether it does something when clicked or shows a tip.
    pub(super) fn takes_pointer(&self) -> bool {
        self.acts.is_some() || self.common().tooltip.is_some()
    }

    /// Its element's kind, as a theme's file names it.
    pub(super) fn kind(&self) -> &'static str {
        match &self.what {
            What::Leaf { el } => el.kind(),
            What::Box { room: Some(_), .. } => "scroll",
            What::Box { .. } => "box",
        }
    }

    pub(super) fn is_slot(&self) -> bool {
        matches!(&self.what, What::Leaf { el } if matches!(**el, Element::Slot { .. }))
    }

    /// The first piece after this one, at `i`, and what is in it.
    pub(super) fn end(&self, i: usize) -> usize {
        match self.what {
            What::Box { end, .. } => end,
            What::Leaf { .. } => i + 1,
        }
    }
}

pub(super) enum What {
    /// A leaf's placed copy (`points::place`).
    Leaf { el: Box<Element> },
    /// A box's own look. The pieces after it, up to `end`, are inside it. A scroll box has
    /// `room`: how far its content can scroll each way.
    Box { common: Box<Common>, look: Box<Look>, end: usize, room: Option<[f32; 2]> },
}

/// What a box draws behind its children.
pub(super) struct Look {
    background: Option<Brush>,
    border: Option<(Color32, [f32; 4])>,
    shadow: Option<Shadow>,
}

/// What a node of a part's layout tree stands for: its element (None for the part itself and
/// a scroll box's content), the state key its fade and text scroll are kept under, its place
/// among its box's children in the file (which paints first among equals, whatever order the
/// layout takes them in), and the box keys its children are laid out by.
struct Info<'v> {
    el: Option<&'v Element>,
    key: usize,
    index: usize,
    lays_out: Option<&'v BoxKeys>,
    /// For a picture kept only for what shows in place of its file: the room that needs
    /// (`stand_in_room`).
    stand_in: Option<f32>,
    /// A repeated box's copy: the item it is laid out for, set on the copy's own nodes and
    /// read by everything under them.
    each: Option<Arc<EachItem>>,
    /// The states that place the element, and the element with them laid over it (without its
    /// children), while some do.
    placed: Option<(u16, Rc<Element>)>,
}

impl Info<'_> {
    /// The element as it is laid out: with the states that place it.
    fn laid_out(&self) -> Option<&Element> {
        self.placed.as_ref().map(|(_, el)| &**el).or(self.el)
    }

    /// The keys that place the element in its box.
    fn common(&self) -> Option<&Common> {
        self.laid_out().map(Element::common)
    }
}

type BoxNode<'v> = Node<Info<'v>>;

/// Arrangements a renderer keeps as a frame starts, past the ones the last frame drew
/// (`trim_arrangements`): a size each for a few parts (a slider dragging the tile size makes a
/// new one each step).
const KEPT: usize = 32;
/// The pieces those arrangements hold at most, likewise: each is a copy of an element, a few
/// KB, so resizing a big part doesn't keep 32 copies of it.
const PIECES: usize = 10_000;

/// A repeated box lays out at most this many copies of its children.
const COPIES: usize = 500;
/// A part lays out at most this many elements, repeated copies counted.
const NODES: usize = 5_000;
/// How often a part takes out the pictures left without room and is laid out again
/// (`close_up_stand_ins_without_room`): more than a theme needs unless it chains them on
/// purpose, and few enough that such a chain stays cheap.
const CLOSE_UPS: usize = 8;
/// How many frames in a row the pointer's states that place a part's elements may change while
/// nothing else does (`Renderer::note_pointed`): more than one state making room for another's
/// element needs.
const SETTLES: u8 = 8;
/// The longest length or largest share a part lays out (points): far past any screen, and
/// small enough that adding up thousands of them stays finite.
const LONGEST: f32 = 1e6;

/// What building a part's layout tree goes by.
struct Build {
    part: DeskPart,
    /// The pointer's states place elements too (`states::placing`); not when finding where they
    /// take the pointer.
    pointer: bool,
    /// Elements it may still lay out (`NODES`).
    left: usize,
}

/// What an arrangement is kept under, and how many of the part's elements it lays out: all but
/// those past what a part may hold (`NODES`) or read (`reading`).
#[derive(Clone, Copy)]
pub(super) struct Key {
    hash: u64,
    elements: usize,
}

/// The arrangement the tiles of a frame share (a repeated part's layout reads no item data):
/// what it was worked out for besides the view, and its key.
#[derive(Clone, Copy)]
pub(super) struct TileKey {
    of: u64,
    ui: DeskUi,
    key: Key,
}

/// The sizes Lodestar's controls in one part's `"auto"` slots came out at (`Renderer::slot_size`).
/// A control's size can depend on the room it is given (text that wraps), so a size that has
/// changed `RESIZES` times is held at the largest it was, and only grows, at most `GROWS` times
/// in all, until the part's size, game or variables change (`thaw`).
#[derive(Default)]
pub(super) struct SlotSizes {
    /// What the part was drawn for when its sizes were last let change.
    drawn_for: u64,
    slots: Vec<(String, SlotSize)>,
}

struct SlotSize {
    size: Vec2,
    /// Changes since the first size or the last thaw, and the largest size among them.
    changes: u8,
    largest: Vec2,
}

/// The changes to a slot's size a part is laid out again for before the size is held, and before
/// it no longer grows either.
#[cfg(test)]
const RESIZES: u8 = 2;
#[cfg(test)]
const GROWS: u8 = 8;

impl SlotSizes {
    /// Note the size a slot's control came out at; whether the part is to be laid out again.
    #[cfg(test)]
    pub(super) fn report(&mut self, slot: &str, size: Vec2) -> bool {
        let size = vec2(to_64ths(size.x), to_64ths(size.y));
        let Some((_, s)) = self.slots.iter_mut().find(|(name, _)| name == slot) else {
            self.slots.push((slot.to_string(), SlotSize { size, changes: 0, largest: size }));
            return true;
        };
        let largest = s.largest.max(size);
        let now = if s.changes + 1 >= RESIZES { largest } else { size };
        if now == s.size || s.changes >= GROWS {
            return false;
        }
        *s = SlotSize { size: now, changes: s.changes + 1, largest };
        true
    }

    /// Let the sizes change again when the part is drawn for something else (`drawn_for`).
    fn thaw(&mut self, drawn_for: u64) {
        if self.drawn_for != drawn_for {
            self.drawn_for = drawn_for;
            for (_, s) in &mut self.slots {
                (s.changes, s.largest) = (0, s.size);
            }
        }
    }

    fn get(&self, slot: &str) -> Option<Vec2> {
        self.slots.iter().find(|(name, _)| name == slot).map(|(_, s)| s.size)
    }
}

/// Whether `el` is a slot with a side sized by Lodestar's control (`"auto"`).
fn sized_by_control(el: &Element) -> bool {
    matches!(el, Element::Slot { common, .. } if is_auto(&common.width) || is_auto(&common.height))
}

fn is_auto(l: &Option<Length>) -> bool {
    l.as_ref().and_then(Length::size) == Some(Size::Auto)
}

/// What a part is drawn for, as far as its slots' sizes go: its size, the game and its variables.
fn drawn_for(size: Vec2, game: Option<i64>, vars: Option<&Vars>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (size.x.to_bits(), size.y.to_bits(), game).hash(&mut h);
    for (name, value) in vars.into_iter().flatten() {
        name.hash(&mut h);
        match value {
            VarValue::Bool(b) => b.hash(&mut h),
            VarValue::Integer(i) => i.hash(&mut h),
            VarValue::Float(x) => x.to_bits().hash(&mut h),
            VarValue::Text(t) => t.hash(&mut h),
            VarValue::Other(_) => {}
        }
    }
    h.finish()
}

/// The least room, in points each way, in which a picture with no file shows something else in
/// its place, as its drawing does: a placeholder for a game, or a fallback text that comes out
/// with something in it. None when nothing would show.
fn stand_in_room(b: &Binder, common: &Common, fallback_text: Option<&str>) -> Option<f32> {
    let placeholder = (common.placeholder && b.game.is_some()).then_some(elements::PLACEHOLDER_ROOM);
    let text = fallback_text.filter(|t| !b.resolve(t, false).trim().is_empty()).map(|_| elements::FALLBACK_ROOM);
    placeholder.into_iter().chain(text).reduce(f32::min)
}

/// `v` to the nearest 1/64 point (exact: every such number below 2^17 fits in an f32, and
/// every f32 above it is one already).
fn to_64ths(v: f32) -> f32 {
    ((f64::from(v) * 64.0).round() / 64.0) as f32
}

/// The state key of a part's root. Hashed from the part with the top bit set (`child_key`), so
/// no key under it meets a controller view's element index or another part's key.
fn part_key(part: DeskPart) -> usize {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    part.hash(&mut h);
    child_key(h.finish() as usize, 0)
}

/// Give each piece its layer: one up for the first after a control (or after a few in a row),
/// so the control is drawn, and takes clicks, between what is before it and what is after it.
fn layers(pieces: &mut [Piece]) {
    let (mut level, mut after_control) = (0, false);
    for p in pieces {
        let slot = p.is_slot();
        // A part shows each control once, so no more layers are needed.
        if after_control && !slot && level < SLOTS.len() {
            level += 1;
        }
        after_control = slot;
        p.level = level;
    }
}

impl Renderer {
    /// Lay out desktop part `part` in `rect` and draw it.
    pub(super) fn draw_part(&mut self, f: &mut Frame, ui: &mut egui::Ui, view: &View, desk: DeskScene, rect: Rect) {
        // The part's variables, as its actions left them since its theme was shown; taken out
        // while it draws, so its bindings can read them.
        let mut vars = self.vars.remove(&desk.part).unwrap_or_else(|| view.vars.clone());
        let from = f.out.acted.len();
        let base = f.base.with_vars(&vars);
        f.with_base(base, |f| self.draw_part_with(f, ui, view, desk, rect));
        // The actions that set the part's variables run here, the next frame showing what they
        // changed; the host runs the rest.
        let mut set = false;
        for acted in &mut f.out.acted[from..] {
            acted.acts.retain(|act| {
                let sets = act.set_vars(&mut vars);
                set |= sets;
                !sets
            });
        }
        if set {
            f.out.acted.retain(|a| !a.acts.is_empty());
            ui.ctx().request_repaint();
        }
        self.vars.insert(desk.part, vars);
    }

    fn draw_part_with(&mut self, f: &mut Frame, ui: &mut egui::Ui, view: &View, desk: DeskScene, rect: Rect) {
        let part = desk.part;
        #[cfg(test)]
        tests::drawn_with(self.opts);
        // Not `rect.size()` as it is: a rect keeps two corners, and the side between them comes
        // out a rounding step apart for equal tiles at different places.
        let size = vec2(to_64ths(rect.width()), to_64ths(rect.height()));
        if let Some(sizes) = self.slot_sizes.get_mut(&part) {
            // Tiles and rows share their slots' sizes, whatever game each shows.
            let game = f.base.game.filter(|_| !repeats(part)).map(|g| g.id);
            sizes.thaw(drawn_for(size, game, f.base.desk.and_then(|d| d.vars)));
        }
        let tally = self.tallies.get(&part).filter(|t| t.frame == self.frame_nr);
        let mut tally = tally.copied().unwrap_or(Tally::new(self.frame_nr));
        let tiles_left = reading::TILES.saturating_sub(tally.read);
        if repeats(part) && tiles_left == 0 {
            f.out.cut(part, Limit::Tiles, "box", "");
            return;
        }
        let key = self.arrangement_key(f, view, part, size, true, &mut tally.tile);
        tally.read += f.read_of(READING);
        let mut pieces = self.arrangement(f, view, part, size, key, true);
        // Tiles share what they may read; a part drawn once has it for each pass over it.
        let allowance = if repeats(part) { READING.min(tiles_left) } else { READING };
        // While the pointer's states place elements, the pointer finds each where it is without
        // them, so a state that moves an element can't move it from under the pointer and back.
        let placing = self.pointed.values().any(|(p, _)| *p == part);
        let at = rect.min.to_vec2();
        let mut hits = plan::Hits::new(ui, part, f.scene.interactive, desk.item);
        hits.tally = tally;
        if allowance < READING {
            hits.reads_up_to = Limit::Tiles;
        }
        // A repeated part's scroll boxes stay at their start.
        let game = f.base.game.map(|g| g.id);
        let offset = |hits: &plan::Hits, key| if repeats(part) { Vec2::ZERO } else { hits.offset(key, game) };
        let mut placed = scroll::place(&pieces, |key| offset(&hits, key));
        if let Some(moved) = &placed
            && !repeats(part)
            && hits.scroll(&pieces, moved, at, game)
        {
            placed = scroll::place(&pieces, |key| offset(&hits, key));
        }
        if placing {
            let key = self.arrangement_key(f, view, part, size, false, &mut None);
            let mut free = self.arrangement(f, view, part, size, key, false);
            // Each is clicked in the layer it is painted in.
            let levels: HashMap<usize, usize> = pieces.iter().map(|p| (p.key, p.level)).collect();
            for p in &mut free {
                p.level = levels.get(&p.key).copied().unwrap_or(p.level);
            }
            let moved = scroll::place(&free, |key| offset(&hits, key));
            hits.free = Some(HashMap::new());
            // These looks only say where the pointer finds what is drawn below.
            let drawn = std::mem::replace(&mut hits.tally, Tally::new(self.frame_nr));
            f.read_up_to(READING);
            self.register(f, &mut hits, &mut free, moved.as_deref(), at);
            hits.note_hidden(f, &mut free, &pieces);
            hits.tally = drawn;
            self.arranged.push((key.hash, self.frame_nr, free));
        } else {
            f.read_up_to(allowance);
            self.register(f, &mut hits, &mut pieces, placed.as_deref(), at);
            hits.tally.read += f.read_of(allowance);
        }
        let mut steps = std::mem::take(&mut self.steps);
        f.read_up_to(allowance);
        self.plan(f, &mut hits, &mut pieces, placed.as_deref(), at, &mut steps);
        hits.tally.read += f.read_of(allowance);
        f.read_up_to(allowance);
        for step in &steps {
            // What comes after the element the part is cut off at isn't there, slots too.
            if f.base.read_out() {
                break;
            }
            match step {
                Step::Paint(range) => {
                    let placed = placed.as_deref().map(|p| &p[range.clone()]);
                    f.painter.set_layer_id(hits.layer(pieces[range.start].level));
                    self.paint_range(f, &mut hits, &mut pieces[range.clone()], placed, at, desk.item);
                }
                Step::Slot { piece, rect, clip } => {
                    // Each control once, in its first slot in view, however often a box repeats it.
                    if let What::Leaf { el, .. } = &pieces[*piece].what
                        && let Element::Slot { slot, .. } = &**el
                        && self.slot_in_view(part, el, slot, *rect, *clip)
                    {
                        if !f.out.slots.iter().any(|s| s.slot == *slot) {
                            let layer = hits.layer(pieces[*piece].level);
                            f.out.slots.push(SlotSpot { slot: slot.clone(), rect: *rect, clip: *clip, layer });
                        } else if let Some(name) = crate::theme::SLOTS.iter().find(|s| *s == slot) {
                            f.out.cut(part, Limit::Control(name), "slot", &el.common().id);
                        }
                    }
                }
            }
        }
        hits.tally.read += f.read_of(allowance);
        if let Some((key, drawn)) = hits.cut_at {
            let undrawn = pieces.iter().skip_while(|p| p.key != key).skip(usize::from(drawn));
            let undrawn = undrawn.filter(|p| p.takes_pointer()).map(|p| p.key).collect();
            self.undrawn.insert((part, desk.item), (self.frame_nr, undrawn));
        }
        f.painter.set_layer_id(hits.layer(0));
        self.steps = steps;
        if !repeats(part) {
            let at = (drawn_for(size, game, f.base.desk.and_then(|d| d.vars)), hits.pointer);
            if self.note_pointed(part, &mut hits.pointed, at) {
                hits.ctx().request_repaint();
            }
        }
        hits.outline_focused(f.painter.clip_rect());
        self.tallies.insert(part, hits.tally);
        f.out.action_rects.append(&mut hits.rects);
        f.out.acted.append(&mut hits.acted);
        // Most recently used last.
        self.arranged.push((key.hash, self.frame_nr, pieces));
    }

    /// Whether any of a slot is in view: scrolled away or outside its part, it leaves the control
    /// to the next slot for it. One with an `"auto"` side of no length shows while its control's
    /// size isn't known, and then where it is.
    fn slot_in_view(&self, part: DeskPart, el: &Element, slot: &str, rect: Rect, clip: Rect) -> bool {
        let c = el.common();
        let empty = is_auto(&c.width) && rect.width() == 0.0 || is_auto(&c.height) && rect.height() == 0.0;
        let known = || self.slot_sizes.get(&part).is_some_and(|sizes| sizes.get(slot).is_some());
        rect.intersect(clip).is_positive() || empty && (!known() || clip.intersects(rect))
    }

    /// Keep the pointer's states that place the elements of `part` as this frame drew them
    /// (`Hits::pointed`), for its next layout. Whether they changed. States that place elements
    /// can move each other's out of the part and back; once they have changed in `SETTLES`
    /// frames in a row while the part was drawn for the same thing with the pointer in the same
    /// place (`at`), they stay as they are.
    fn note_pointed(&mut self, part: DeskPart, now: &mut [(usize, u16)], at: (u64, Option<Pos2>)) -> bool {
        now.sort_unstable();
        let was = self.pointed.iter().filter(|(_, (p, _))| *p == part).map(|(key, (_, bits))| (*key, *bits));
        if was.eq(now.iter().copied()) {
            self.unsettled.remove(&part);
            return false;
        }
        let (last, changes) = self.unsettled.entry(part).or_insert((at, 0));
        if *last != at {
            (*last, *changes) = (at, 0);
        }
        if *changes == SETTLES {
            return false;
        }
        *changes += 1;
        self.pointed.retain(|_, (p, _)| *p != part);
        self.pointed.extend(now.iter().map(|(key, bits)| (*key, (part, *bits))));
        true
    }

    /// The pieces of `part` laid out at `size`, kept from an earlier frame under `key` or laid
    /// out now (`pointer`: as `arrangement_key`). The caller keeps them again.
    fn arrangement(
        &mut self,
        f: &mut Frame,
        view: &View,
        part: DeskPart,
        size: Vec2,
        key: Key,
        pointer: bool,
    ) -> Vec<Piece> {
        match self.arranged.iter().position(|(k, ..)| *k == key.hash) {
            Some(i) => self.arranged.remove(i).2,
            None => {
                let build = Build { part, pointer, left: key.elements };
                // It reads what the key was worked out from, once more.
                f.read_up_to(usize::MAX);
                self.arrange_part(f, view, size, build)
            }
        }
    }

    /// As a frame starts, let go of the oldest arrangements while there are more than `KEPT` or
    /// they hold more than `PIECES`, but none that the last frame (`last`) drew: a window that
    /// draws many parts each frame, or big ones, finds them all again in the next.
    pub(super) fn trim_arrangements(&mut self, last: Option<u64>) {
        let held = |kept: &[(u64, u64, Vec<Piece>)]| kept.iter().map(|(.., p)| p.len()).sum::<usize>();
        while self.arranged.first().is_some_and(|(_, drawn, _)| Some(*drawn) != last)
            && (self.arranged.len() > KEPT || held(&self.arranged) > PIECES)
        {
            self.arranged.remove(0);
        }
    }

    /// As a frame starts, let go of the looks from states the last frame (`last`) didn't draw,
    /// while too many are kept.
    pub(super) fn trim_looks(&mut self, last: Option<u64>) {
        let last = last.unwrap_or_default();
        let mut placed: Vec<&mut Box<Looks>> =
            self.arranged.iter_mut().flat_map(|(.., pieces)| pieces).filter_map(|p| p.looks.as_mut()).collect();
        if states::too_many(placed.iter().map(|l| l.kept())) {
            placed.iter_mut().for_each(|l| l.let_go(last));
        }
        let compiled = || self.once.values().filter_map(|o| o.states.as_deref());
        if states::too_many(compiled().map(States::kept)) {
            compiled().for_each(|s| s.let_go(last));
        }
    }

    /// What an arrangement of `part` depends on: the view, the size, the UI scale, the fonts, and
    /// for a part drawn once, the data its layout reads (`hash_layout_data`). There is no signal
    /// for "the data changed", so this is worked out every frame: resolves and hashing, never a
    /// layout. With `pointer`, the pointer's states that place elements count too (else it is the
    /// key of the part without them). A repeated part's is worked out for the first of a frame's
    /// tiles and kept in `tile` for the others.
    fn arrangement_key(
        &mut self,
        f: &mut Frame,
        view: &View,
        part: DeskPart,
        size: Vec2,
        pointer: bool,
        tile: &mut Option<TileKey>,
    ) -> Key {
        f.read_up_to(READING);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let view_at = view as *const View as usize;
        (view_at, part, size.x.to_bits(), size.y.to_bits(), f.ppp.to_bits(), f.fonts.generation()).hash(&mut h);
        if let Some(sizes) = self.slot_sizes.get(&part) {
            for (slot, s) in &sizes.slots {
                (slot, s.size.x.to_bits(), s.size.y.to_bits()).hash(&mut h);
            }
        }
        if pointer {
            for (key, (_, bits)) in self.pointed.iter().filter(|(_, (p, _))| *p == part) {
                (key, bits).hash(&mut h);
            }
        }
        let (of, ui) = (h.finish(), f.base.desk.map(|d| d.ui).unwrap_or_default());
        if let Some(t) = tile.filter(|t| (t.of, t.ui) == (of, ui)) {
            return t.key;
        }
        let mut at = Build { part, pointer, left: NODES };
        let all: Vec<(usize, &Element)> = view.elements.iter().enumerate().collect();
        self.hash_layout_data(f, &mut at, &all, part_key(part), &mut h);
        let elements = NODES - at.left;
        elements.hash(&mut h);
        let key = Key { hash: h.finish(), elements };
        if repeats(part) {
            *tile = Some(TileKey { of, ui, key });
        }
        key
    }

    /// Hash what laying out `els` reads beyond the view: settings in sizes, and in a part drawn
    /// once, the conditions, texts, list values and picture sizes of the data shown. (A
    /// repeated part's layout reads no item data.) It goes through the elements as `nodes` does,
    /// in the same order and as many of them, so what isn't laid out isn't read either: it stops
    /// at the element on which what the part may read runs out, which `at` doesn't count.
    /// The state keys of `els`, each with its place in the file, are under `key`.
    fn hash_layout_data(
        &mut self,
        f: &mut Frame,
        at: &mut Build,
        els: &[(usize, &Element)],
        key: usize,
        h: &mut impl Hasher,
    ) {
        let b = f.base;
        let repeated = repeats(at.part);
        let setting = |l: &Length, h: &mut dyn Hasher| {
            if let Some(Size::Setting(tpl)) = l.size() {
                h.write(b.resolve(tpl, true).as_bytes());
            }
        };
        let ran_out = |f: &mut Frame, at: &mut Build, el: &Element| {
            let stopped = b.stopped_by(Limit::Reading);
            if let Some(limit) = stopped {
                at.left += 1;
                f.out.cut(at.part, limit, el.kind(), &el.common().id);
            }
            stopped.is_some()
        };
        // Whether a text that is measured fits is asked first, at the size it is measured in: the
        // pass stops at one that doesn't (`ran_out`).
        let fits = |f: &Frame, text: &str, style: &TextStyle| {
            f.measured_letters_fit(text.trim_end(), style, style.font_size.get().max(4.0));
        };
        for &(i, el) in els {
            if b.read_out() {
                break;
            }
            if at.left == 0 {
                f.out.cut(at.part, Limit::Elements, el.kind(), &el.common().id);
                break;
            }
            at.left -= 1;
            b.charge(once(&mut self.once, el, f.theme.file.desktop.body_text()).cost);
            let key = child_key(key, i);
            let placed = self.placed(f, at, el, key);
            placed.as_ref().map(|(mask, _)| mask).hash(h);
            let (children, el) = (el.children(), placed.as_ref().map_or(el, |(_, el)| el));
            let c = el.common();
            let shows = shows(&b, c, repeated);
            shows.hash(h);
            if ran_out(f, at, el) {
                break;
            }
            if !shows {
                continue;
            }
            for l in [&c.width, &c.height].into_iter().flatten() {
                setting(l, h);
            }
            match el {
                Element::Box { keys, .. } | Element::Scroll { keys, .. } => {
                    for t in keys.row_sizes.iter().chain(&keys.column_sizes) {
                        let (Track::Size(l) | Track::Limited(LimitedTrack { size: l, .. })) = t;
                        setting(l, h);
                    }
                    let kids = in_order(&b, keys, children, repeated);
                    if keys.order.is_some() {
                        kids.iter().for_each(|(i, _)| i.hash(h));
                    }
                    let copies = keys.repeat.as_ref().map(|r| copies(&b, r, children, repeated));
                    if ran_out(f, at, el) {
                        break;
                    }
                    let Some(Copies { items, more }) = copies else {
                        self.hash_layout_data(f, at, &kids, key, h);
                        continue;
                    };
                    if more {
                        f.out.cut(at.part, Limit::Copies, el.kind(), &c.id);
                    }
                    // What each copy lays out reads its own item.
                    for item in items {
                        item.hash(h);
                        let (base, key) = (b.with_each(&item), child_key(key, item.index));
                        f.with_base(base, |f| self.hash_layout_data(f, at, &kids, key, h));
                    }
                    continue;
                }
                // Words that no item changes are measured.
                Element::Text { text, style, .. } if repeated && !text.contains('{') => {
                    b.charge(text.len() * reading::SHOWN);
                    fits(f, text, style);
                }
                Element::DateTime { value, clock, format, style, .. }
                    if !repeated || *clock || !value.contains('{') =>
                {
                    let text = datetime_text(&b, value, *clock, format, crate::model::now_unix());
                    fits(f, &text, style);
                    text.hash(h);
                }
                _ if repeated => {}
                // What a pill holds and whether it has an icon or a bar change its size.
                Element::Text { text, style, .. } if c.chips => {
                    for (part, icon) in stack::chip_parts(&b, text) {
                        fits(f, &part, style);
                        (part, icon.map(|i| std::mem::discriminant(&i))).hash(h);
                    }
                }
                Element::Text { text, style, .. } => {
                    let text = b.resolve(text, false);
                    fits(f, &text, style);
                    text.hash(h);
                }
                Element::Image { fallback_text, .. } => {
                    let sizes = Sizes { binder: &b, palette: &f.theme.file.palette };
                    let fixed = |l: &Option<Length>| l.as_ref().and_then(|l| sizes.points(l)).is_some();
                    if !(fixed(&c.width) && fixed(&c.height)) {
                        self.natural_size(f, el).map(|s| s.map(|s| s.map(f32::to_bits))).hash(h);
                        stand_in_room(&b, c, fallback_text.as_deref()).map(f32::to_bits).hash(h);
                    }
                }
                _ => {}
            }
            ran_out(f, at, el);
        }
    }

    fn arrange_part(&mut self, f: &mut Frame, view: &View, size: Vec2, mut b: Build) -> Vec<Piece> {
        #[cfg(test)]
        tests::laid_out();
        let key = part_key(b.part);
        let mut root =
            Node::new(Info { el: None, key, index: 0, lays_out: None, stand_in: None, each: None, placed: None });
        let all: Vec<(usize, &Element)> = view.elements.iter().enumerate().collect();
        root.children = self.nodes(f, &mut b, &all, |i| child_key(key, i), 0);
        let mut m = TextMeasurer { painter: &f.painter, fonts: f.fonts, theme: f.theme };
        lay_out_lined_up(&mut root, [size.x, size.y], &mut m);
        // Taking one picture out can leave another short of room (a row as tall as the first
        // was), so this goes on until a round takes none out.
        for _ in 0..CLOSE_UPS {
            if !close_up_stand_ins_without_room(&mut root) {
                break;
            }
            lay_out_lined_up(&mut root, [size.x, size.y], &mut m);
        }
        #[cfg(test)]
        tests::record(&root);
        let mut out = vec![];
        let body_text = f.theme.file.desktop.body_text();
        let mut walk =
            Walk { vars: &view.vars, least: 0.5 / f.ppp, ahead: Ahead::default(), once: &mut self.once, body_text };
        pieces(&root, None, None, &mut walk, &mut out);
        layers(&mut out);
        out
    }

    /// The nodes of `els` (each with its place in the file), keyed by `key_of` that place, their
    /// paint order after `first`; as many as the part may still lay out.
    fn nodes<'v>(
        &mut self,
        f: &mut Frame,
        b: &mut Build,
        els: &[(usize, &'v Element)],
        key_of: impl Fn(usize) -> usize,
        first: usize,
    ) -> Vec<BoxNode<'v>> {
        let mut out = Vec::with_capacity(els.len().min(b.left));
        for &(i, e) in els {
            if b.left == 0 {
                break;
            }
            b.left -= 1;
            out.push(self.node(f, b, e, key_of(i), first + i));
        }
        out
    }

    fn node<'v>(&mut self, f: &mut Frame, b: &mut Build, el: &'v Element, key: usize, index: usize) -> BoxNode<'v> {
        let part = b.part;
        let mut n =
            Node::new(Info { el: Some(el), key, index, lays_out: None, stand_in: None, each: None, placed: None });
        let placed = self.placed(f, b, el, key);
        let laid_out = placed.as_ref().map_or(el, |(_, el)| el);
        let c = laid_out.common();
        if !shows(&f.base, c, repeats(part)) || !allow::allowed(ViewRef::Desktop(part), el.kind()) {
            n.vis = Vis::Collapsed;
            return n;
        }
        let (binder, theme) = (f.base, f.theme);
        let sizes = Sizes { binder: &binder, palette: &theme.file.palette };
        place_keys(&mut n, c, &sizes);
        match el {
            Element::Box { keys, children, .. } => {
                n.padding = sides(c.padding.as_deref());
                n.border = sides(keys.border_width.as_ref());
                n.data.lays_out = Some(keys);
                n.children = self.box_children(f, b, keys, children, key);
                lay_out_as(&mut n, keys, &sizes);
            }
            Element::Scroll { keys, children, .. } => {
                n.padding = sides(c.padding.as_deref());
                n.border = sides(keys.border_width.as_ref());
                // Its content is laid out as a box's children are, measured at its full length
                // along `direction`, and moved by how far it is scrolled when drawn (scroll.rs).
                let mut content = Node::new(Info {
                    el: None,
                    key,
                    index: 0,
                    lays_out: Some(keys),
                    stand_in: None,
                    each: None,
                    placed: None,
                });
                content.children = self.box_children(f, b, keys, children, key);
                lay_out_as(&mut content, keys, &sizes);
                let horizontal = keys.direction == Some(Direction::Horizontal);
                n.panel = Panel::Scroll { horizontal, vertical: !horizontal };
                n.children = vec![content];
            }
            _ => self.leaf(f, &mut n, laid_out, part),
        }
        n.data.placed = placed;
        n
    }

    /// A box's children: `order`'s ids first, the rest in file order; laid out once per item of
    /// `repeat`'s value, each copy's state keys under the box's key and the copy's number.
    fn box_children<'v>(
        &mut self,
        f: &mut Frame,
        b: &mut Build,
        keys: &BoxKeys,
        children: &'v [Element],
        key: usize,
    ) -> Vec<BoxNode<'v>> {
        let repeated = repeats(b.part);
        let kids = in_order(&f.base, keys, children, repeated);
        let Some(repeat) = &keys.repeat else {
            return self.nodes(f, b, &kids, |i| child_key(key, i), 0);
        };
        let mut out = vec![];
        for item in copies(&f.base, repeat, children, repeated).items {
            if b.left == 0 {
                break;
            }
            let copy = item.index;
            let root = child_key(key, copy);
            let item = Arc::new(item);
            let base = f.base.with_each(&item);
            let mut nodes =
                f.with_base(base, |f| self.nodes(f, b, &kids, |i| child_key(root, i), copy * children.len()));
            for n in &mut nodes {
                n.data.each = Some(item.clone());
            }
            out.append(&mut nodes);
        }
        out
    }

    /// The states of `el` (state key `key`) that place it, and the element with them, while some
    /// do. None in a repeated part, whose items share one layout.
    fn placed(&mut self, f: &Frame, at: &Build, el: &Element, key: usize) -> Option<(u16, Rc<Element>)> {
        if el.common().states.is_none() || repeats(at.part) {
            return None;
        }
        let states = once(&mut self.once, el, f.theme.file.desktop.body_text()).states.clone()?;
        let pointed = self.pointed.get(&key).filter(|_| at.pointer).map_or(0, |(_, bits)| *bits);
        let mask = states.placing(&f.base, pointed);
        (mask != 0).then(|| {
            // It is laid out and drawn as a copy with those states, words and all.
            f.base.charge(states.size);
            (mask, states.with(mask, 0, &f.theme.file.palette, self.frame_nr))
        })
    }

    /// What a leaf measures as. In a single-instance part a text that resolves empty or a picture
    /// without a file takes no space, unless its box is reserved (a fixed `width` and
    /// `height`). In a repeated part they keep their space, a text with a binding is as tall as
    /// its lines whatever it says, and a picture takes the room it is given.
    fn leaf(&mut self, f: &mut Frame, n: &mut BoxNode, el: &Element, part: DeskPart) {
        let repeated = repeats(part);
        let reserved = n.width.is_some() && n.height.is_some();
        let collapse_when = |empty: bool, n: &mut BoxNode| {
            if empty && !repeated && !reserved {
                n.vis = Vis::Collapsed;
            }
        };
        match el {
            Element::Text { common, text, style, background, .. }
                if common.chips && !(repeated && text.contains('{')) =>
            {
                // Pills side by side, as `draw_chips` paints them, each with the padding inside.
                let parts = stack::chip_parts(&f.base, text);
                collapse_when(parts.is_empty(), n);
                let [left, top, ..] = sides(common.padding.as_deref());
                let family = f.fonts.family(f.theme, style.font.as_deref());
                let px = style.font_size.get().max(4.0);
                let size = chips_size(&f.painter, &parts, family, px, style, background.is_some(), vec2(left, top));
                n.content = Content::Fixed([size.x, size.y]);
            }
            Element::Text { common, text, style, overflow, max_lines, .. } => {
                n.padding = text_padding(common);
                let spec = text_spec("", style, overflow.wraps(), *max_lines);
                if repeated && text.contains('{') {
                    n.content = Content::Fixed([0.0, lines_height(&spec)]);
                    return;
                }
                let t = f.base.resolve(text, false);
                collapse_when(t.trim().is_empty(), n);
                n.content = Content::Text(TextSpec { text: t.trim_end().to_string(), ..spec });
            }
            Element::DateTime { common, value, style, clock, format, .. } => {
                n.padding = text_padding(common);
                let spec = text_spec("", style, false, Some(1));
                if repeated && !*clock && value.contains('{') {
                    n.content = Content::Fixed([0.0, lines_height(&spec)]);
                    return;
                }
                let t = datetime_text(&f.base, value, *clock, format, crate::model::now_unix());
                collapse_when(t.is_empty(), n);
                n.content = Content::Text(TextSpec { text: t, ..spec });
            }
            Element::Image { common, fit, fallback_text, .. } => {
                let natural = if reserved || repeated {
                    None
                } else {
                    let picture = self.natural_size(f, el);
                    if picture.is_none() {
                        n.data.stand_in = stand_in_room(&f.base, common, fallback_text.as_deref());
                        collapse_when(n.data.stand_in.is_none(), n);
                    }
                    picture.flatten()
                };
                n.content = Content::Image { natural, stretch: scale(*fit) };
            }
            Element::Rating { .. } => {
                let h = n.height.or(n.width.map(|w| w / 5.0)).unwrap_or(0.0);
                n.content = Content::Fixed([h * 5.0, h]);
            }
            Element::Slot { common, slot } => {
                // An `"auto"` side is as long as Lodestar's control came out (`slot_size`).
                let came_out = self.slot_sizes.get(&part).and_then(|s| s.get(slot));
                let side = |set: Option<f32>, auto: bool, came_out: Option<f32>| {
                    if auto { came_out.unwrap_or(0.0) } else { set.unwrap_or(0.0) }
                };
                let w = side(n.width, is_auto(&common.width), came_out.map(|s| s.x));
                let h = side(n.height, is_auto(&common.height), came_out.map(|s| s.y));
                n.content = Content::Fixed([w, h]);
            }
            _ => n.content = Content::Fixed([n.width.unwrap_or(0.0), n.height.unwrap_or(0.0)]),
        }
    }

    /// A picture's own size: its texture at the medium size class (what a self-sizing picture
    /// is laid out at, whatever size class its drawn copy asks for), in points; `Some(None)`
    /// while that texture loads, None when the picture has no file.
    fn natural_size(&mut self, f: &mut Frame, el: &Element) -> Option<Option<[f32; 2]>> {
        let Element::Image { common, path, .. } = el else {
            return None;
        };
        if self.hides(common) {
            return None;
        }
        let path = &*self.backdrop(f.theme, f.base.game, path, common.blur.get() > 0.0);
        let (first, rest) = path.split();
        let adjust = picture_adjust(common);
        let b = f.base;
        let file = self.pick_image_adjusted(f.theme, f.images, &b, first, rest, ImgSize::Medium, adjust)?;
        let size = f.images.get_adjusted(&file, ImgSize::Medium, adjust).map(|t| t.size_vec2() / f.ppp);
        Some(size.map(|s| [s.x, s.y]))
    }

    /// A box's shadow, background (with its corners) and border, in that order.
    /// How many vertices its gradient took.
    pub(super) fn paint_box(&mut self, painter: &Painter, rect: Rect, common: &Common, look: &Look) -> usize {
        let radii = common.corner_radius.as_ref().map_or([0.0; 4], |c| {
            [&c.top_left, &c.top_right, &c.bottom_right, &c.bottom_left].map(|r| finite(r.get()).max(0.0))
        });
        let [nw, ne, se, sw] = radii.map(|r| r.round().clamp(0.0, 255.0) as u8);
        let corners = egui::CornerRadius { nw, ne, sw, se };
        if let Some(s) = &look.shadow {
            let px = |r: &Option<Ref<f32>>| r.as_ref().map_or(0.0, |r| finite(r.get()));
            let offset = s.offset.as_ref().map_or([0.0; 2], |o| [o[0].get(), o[1].get()].map(finite));
            let shadow = egui::epaint::Shadow {
                offset: offset.map(|v| v.round().clamp(-128.0, 127.0) as i8),
                blur: px(&s.blur).round().clamp(0.0, 255.0) as u8,
                spread: px(&s.spread).round().clamp(0.0, 255.0) as u8,
                color: s.color.as_ref().map_or(Shadow::TEXT_COLOR, Ref::get).to_egui(),
            };
            painter.add(shadow.as_shape(rect, corners));
        }
        let vertices = match &look.background {
            Some(Brush::Solid(c)) => {
                painter.rect_filled(rect, corners, c.get().to_egui());
                0
            }
            Some(Brush::Gradient(g)) => self.gradients.paint(painter, rect, radii, g, 1.0),
            None => 0,
        };
        if let Some((color, [l, t, r, b])) = look.border {
            if l == t && t == r && r == b {
                painter.rect_stroke(rect, corners, Stroke::new(l, color), StrokeKind::Inside);
            } else {
                // Sides of their own widths: an edge strip each (square corners).
                let (x0, y0, x1, y1) = (rect.left(), rect.top(), rect.right(), rect.bottom());
                for strip in [
                    Rect::from_min_max(pos2(x0, y0), pos2(x0 + l, y1)),
                    Rect::from_min_max(pos2(x0, y0), pos2(x1, y0 + t)),
                    Rect::from_min_max(pos2(x1 - r, y0), pos2(x1, y1)),
                    Rect::from_min_max(pos2(x0, y1 - b), pos2(x1, y1)),
                ] {
                    if strip.width() > 0.0 && strip.height() > 0.0 {
                        painter.rect_filled(strip, 0.0, color);
                    }
                }
            }
        }
        vertices
    }
}

impl<'a, 'b> Frame<'a, 'b> {
    /// Run `f` with this frame drawing for `base` (a repeated box's copy): what it draws and
    /// reports goes on in this frame.
    pub(super) fn with_base<'c, T>(&mut self, base: Binder<'c>, f: impl FnOnce(&mut Frame<'_, 'c>) -> T) -> T
    where
        'b: 'c,
    {
        let mut sub = Frame {
            painter: self.painter.clone(),
            screen: self.screen,
            bounds: self.bounds,
            letterbox: self.letterbox,
            theme: self.theme,
            fonts: self.fonts,
            images: &mut *self.images,
            scene: self.scene,
            base,
            now: self.now,
            dt: self.dt,
            ppp: self.ppp,
            out: std::mem::take(&mut self.out),
            hits: std::mem::take(&mut self.hits),
            row_hits: std::mem::take(&mut self.row_hits),
            rail_hits: std::mem::take(&mut self.rail_hits),
            view_bg: self.view_bg,
            ts: self.ts,
            frame: self.frame,
            bar_buttons: self.bar_buttons.take(),
            bar_drawn: self.bar_drawn,
        };
        let result = f(&mut sub);
        self.painter = sub.painter;
        self.screen = sub.screen;
        self.out = sub.out;
        self.hits = sub.hits;
        self.row_hits = sub.row_hits;
        self.rail_hits = sub.rail_hits;
        self.bar_buttons = sub.bar_buttons;
        self.bar_drawn = sub.bar_drawn;
        result
    }

    /// Start a pass that may read `most` (`reading`).
    pub(super) fn read_up_to(&self, most: usize) {
        if let Some(reading) = self.base.desk.and_then(|d| d.reading) {
            reading.refill(most);
        }
        if let Some(letters) = self.base.desk.and_then(|d| d.letters) {
            letters.over.set(false);
        }
    }

    /// What the pass started with `most` has read.
    fn read_of(&self, most: usize) -> usize {
        self.base.desk.and_then(|d| d.reading).map_or(0, |r| most - r.left())
    }

    /// The binder a piece is drawn with: the frame's, for the item of its repeated box.
    pub(super) fn binder_with<'c>(&self, each: Option<&'c EachItem>) -> Binder<'c>
    where
        'b: 'c,
    {
        match each {
            Some(item) => self.base.with_each(item),
            None => self.base,
        }
    }
}

/// A part rect, in the frame where the part's corner is at `at`.
pub(super) fn in_frame(r: engine::Rect, at: Vec2) -> Rect {
    Rect::from_min_size(pos2(r.x, r.y) + at, vec2(r.w, r.h))
}

/// What a laid-out tree paints, in order: a box, then what is in it; within a box by `z`, file
/// order among equals (as a view's own elements, `Prepared::order`). `clip` is what the boxes
/// above cut to. A leaf under `least` points either way (half a pixel) is
/// left out: there is nothing to see.
fn pieces(
    n: &BoxNode,
    clip: Option<engine::Rect>,
    each: Option<&Arc<EachItem>>,
    walk: &mut Walk,
    out: &mut Vec<Piece>,
) {
    if n.vis == Vis::Collapsed {
        return;
    }
    let each = n.data.each.as_ref().or(each);
    let children = |clip, walk: &mut Walk, out: &mut Vec<Piece>| {
        let z = |k: &&BoxNode| k.data.el.map_or(0.0, |e| e.common().z);
        let mut kids: Vec<&BoxNode> = n.children.iter().collect();
        kids.sort_by_key(|k| k.data.index);
        kids.sort_by(|a, b| z(a).partial_cmp(&z(b)).unwrap_or(std::cmp::Ordering::Equal));
        for k in kids {
            pieces(k, clip, each, walk, out);
        }
    };
    let Some(el) = n.data.el else {
        return children(clip, walk, out);
    };
    let once = walk.once(el);
    let source = n.data.placed.as_ref().map_or(&once.drawn, |(_, placed)| &**placed);
    match source {
        Element::Box { keys, common, .. } | Element::Scroll { keys, common, .. } => {
            let at = out.len();
            // Its rect comes scaled from the layout; its corners, border and shadow are scaled
            // here, by the same viewboxes.
            let mut common = common.clone();
            points::common_lengths(&mut common, n.scale);
            // How far the content, laid out at its full length, reaches past the box's inside.
            let room = n.children.first().filter(|_| matches!(source, Element::Scroll { .. })).map(|content| {
                let inside = |axis: usize| {
                    let size = if axis == 0 { n.rect.w } else { n.rect.h };
                    size - n.padding[axis] - n.padding[axis + 2] - n.border[axis] - n.border[axis + 2]
                };
                [(content.rect.w - inside(0)).max(0.0), (content.rect.h - inside(1)).max(0.0)]
            });
            let what = What::Box { common: Box::new(common), look: Box::new(look(keys, n.scale)), end: 0, room };
            out.push(Piece::new(el, n, walk, clip, each, what));
            // A scroll box always cuts its content to its rect, where it is drawn (scroll.rs):
            // what its content's pieces keep is only what boxes in the content cut them to.
            let inner = match room {
                Some(_) => None,
                None if keys.clip => Some(clip.map_or(n.rect, |c| c.intersect(&n.rect))),
                None => clip,
            };
            children(inner, walk, out);
            let end = out.len();
            if let What::Box { end: e, .. } = &mut out[at].what {
                *e = end;
            }
        }
        leaf => {
            let r = n.rect;
            // A slot sized by its control is reported however small, so its control can say
            // how big it comes out.
            if r.w >= walk.least && r.h >= walk.least || sized_by_control(leaf) {
                let what = What::Leaf { el: Box::new(points::place(leaf, [r.w, r.h], n.scale)) };
                out.push(Piece::new(el, n, walk, clip, each, what));
            }
        }
    }
}

/// What turning a part's layout into pieces reads besides the tree.
struct Walk<'a> {
    /// The part's variables as the view gives them (what `toggle:` may flip).
    vars: &'a Vars,
    /// Leaves under this many points either way are left out.
    least: f32,
    /// The looks for the pointer to be made ahead so far.
    ahead: Ahead,
    /// What is read once of each element (`Renderer::once`), and the size of a text that sets
    /// none.
    once: &'a mut HashMap<*const Element, Rc<Once>>,
    body_text: f32,
}

impl Walk<'_> {
    fn once(&mut self, el: &Element) -> Rc<Once> {
        once(self.once, el, self.body_text)
    }
}

/// What is read once of `el`, kept in `kept`.
fn once(kept: &mut HashMap<*const Element, Rc<Once>>, el: &Element, body_text: f32) -> Rc<Once> {
    kept.entry(el).or_insert_with(|| Rc::new(Once::read(el, body_text))).clone()
}

/// What a box with `keys` draws behind its children, its lengths times `k`. The pattern names
/// every key, so a key added to boxes doesn't build until it is drawn here or left out on
/// purpose.
pub(super) fn look(keys: &BoxKeys, k: f32) -> Look {
    let BoxKeys {
        background,
        border_color,
        border_width,
        shadow,
        // Laid out, and scaled by the layout.
        layout: _,
        row_sizes: _,
        column_sizes: _,
        direction: _,
        gap: _,
        // Not lengths.
        clip: _,
        repeat: _,
        order: _,
        modal: _,
    } = keys;
    let mut shadow = shadow.as_deref().cloned();
    points::shadow_lengths(shadow.as_mut(), k);
    // A gradient's stops, angle and centre are fractions of the box.
    let background = background.clone();
    let border = border_color.as_ref().map(|c| (c.get().to_egui(), sides(border_width.as_ref()).map(|w| w * k)));
    Look { background, border, shadow }
}

/// The grid tracks of `n` that name a share: the share (its axis, 0 for columns, and its name),
/// the track, and the track's own `min`.
fn shared_tracks<'v>(n: &BoxNode<'v>) -> Vec<((usize, &'v str), usize, f32)> {
    let Some(keys) = n.data.lays_out else {
        return vec![];
    };
    if keys.layout != BoxLayout::Grid {
        return vec![];
    }
    let named = |axis: usize, tracks: &'v [Track]| {
        tracks.iter().enumerate().filter_map(move |(i, t)| match t {
            Track::Limited(LimitedTrack { share: Some(name), min, .. }) => {
                Some(((axis, name.as_str()), i, track_min(*min)))
            }
            _ => None,
        })
    };
    named(0, &keys.column_sizes).chain(named(1, &keys.row_sizes)).collect()
}

/// Lays `root` out with its shares lined up: the tracks of the part's grids that name the same
/// share take the widest of them as arranged at their own sizes, which one more layout lines
/// up. A part that names none is laid out once. Each call starts from the tracks' own sizes, so
/// what has been taken out of the part since the last one no longer widens a share.
fn lay_out_lined_up(root: &mut BoxNode, size: [f32; 2], m: &mut dyn Measurer) {
    hold_shares(root, &HashMap::new());
    engine::layout(root, size, m);
    let mut widest: HashMap<(usize, &str), f32> = HashMap::new();
    engine::walk(root, &mut |n, _| {
        for (share, i, _) in shared_tracks(n) {
            let arranged = if share.0 == 0 { n.tracks().0 } else { n.tracks().1 };
            if let Some(&w) = arranged.get(i) {
                let at = widest.entry(share).or_insert(0.0);
                *at = at.max(w);
            }
        }
    });
    if widest.is_empty() {
        return;
    }
    hold_shares(root, &widest);
    engine::layout(root, size, m);
}

/// Holds every shared track under `n` to at least the width `widest` has for its share, and
/// to its own `min` alone where it has none.
fn hold_shares(n: &mut BoxNode, widest: &HashMap<(usize, &str), f32>) {
    let shared = shared_tracks(n);
    if let Panel::Grid { rows, cols } = &mut n.panel {
        for (share, i, own) in shared {
            let track = if share.0 == 0 { cols.get_mut(i) } else { rows.get_mut(i) };
            if let Some(t) = track {
                t.min = widest.get(&share).map_or(own, |w| own.max(*w));
            }
        }
    }
    for ch in &mut n.children {
        hold_shares(ch, widest);
    }
}

/// Takes out each picture kept for its stand-in that was laid out with too little room to draw
/// it (one with no size of its own in a stack, say), so it shows nothing and takes no space.
/// Whether it took any out: the part then has to be laid out again, and checked again.
fn close_up_stand_ins_without_room(n: &mut BoxNode) -> bool {
    if n.vis == Vis::Collapsed {
        return false;
    }
    if n.data.stand_in.is_some_and(|room| n.rect.w < room || n.rect.h < room) {
        n.vis = Vis::Collapsed;
        return true;
    }
    let mut any = false;
    for ch in &mut n.children {
        any |= close_up_stand_ins_without_room(ch);
    }
    any
}

/// The engine panel for a box's `layout`, with its `gap`. A dock box lays its last `fill` child
/// out last, and when no child says `fill` the last child takes the rest; a child that names no
/// edge (or an earlier `fill`) is pinned left.
fn lay_out_as(n: &mut BoxNode, keys: &BoxKeys, sizes: &Sizes) {
    let g = keys.gap.as_ref().map_or(0.0, |g| finite(g.get()).max(0.0));
    n.gap = [g, g];
    let horizontal = keys.direction == Some(Direction::Horizontal);
    n.panel = match keys.layout {
        BoxLayout::Stack => Panel::Stack { horizontal },
        BoxLayout::Wrap => Panel::Wrap { horizontal },
        BoxLayout::Overlay => Panel::Single,
        BoxLayout::Viewbox => Panel::Viewbox { stretch: Scale::Uniform },
        BoxLayout::Canvas => {
            // Children sit at their `pos`, `size` giving the room they take where no `width` /
            // `height` does, in points from the box's content edge.
            for ch in &mut n.children {
                let Some(c) = ch.data.common() else { continue };
                ch.canvas = [Some(finite(c.pos[0])), Some(finite(c.pos[1])), None, None];
                for (axis, v) in c.size.into_iter().enumerate() {
                    let side = if axis == 0 { &mut ch.width } else { &mut ch.height };
                    if side.is_none() && v.is_finite() && v > 0.0 {
                        *side = Some(v.min(LONGEST));
                    }
                }
            }
            Panel::Canvas
        }
        BoxLayout::Grid => {
            for ch in &mut n.children {
                let cell = ch.data.common().and_then(|c| c.cell.as_deref()).unwrap_or_default();
                let at = |i: usize, unset: u32| cell.get(i).copied().unwrap_or(unset) as usize;
                (ch.row, ch.col, ch.row_span, ch.col_span) = (at(0, 0), at(1, 0), at(2, 1), at(3, 1));
            }
            let defs = |tracks: &[Track]| tracks.iter().map(|t| sizes.track(t)).collect();
            Panel::Grid { rows: defs(&keys.row_sizes), cols: defs(&keys.column_sizes) }
        }
        BoxLayout::Dock => {
            for ch in &mut n.children {
                ch.dock = match ch.data.common().and_then(|c| c.dock) {
                    Some(Dock::Top) => engine::Dock::Top,
                    Some(Dock::Right) => engine::Dock::Right,
                    Some(Dock::Bottom) => engine::Dock::Bottom,
                    Some(Dock::Left | Dock::Fill) | None => engine::Dock::Left,
                };
            }
            let fills = |ch: &BoxNode| ch.data.common().is_some_and(|c| c.dock == Some(Dock::Fill));
            if let Some(i) = n.children.iter().rposition(fills) {
                let fill = n.children.remove(i);
                n.children.push(fill);
            }
            Panel::Dock { fill_last: true }
        }
    };
}

/// `children`, each with its place in the file, in the order a box with `keys` lays them out:
/// the ids `order` names first. In a repeated part that is file order, as `order` may follow
/// item data.
fn in_order<'v>(b: &Binder, keys: &BoxKeys, children: &'v [Element], repeated: bool) -> Vec<(usize, &'v Element)> {
    let mut kids: Vec<(usize, &Element)> = children.iter().enumerate().collect();
    if let Some(order) = keys.order.as_deref().filter(|_| !repeated) {
        let mut places: HashMap<&str, usize> = children.iter().map(|e| (e.common().id.as_str(), usize::MAX)).collect();
        let mut named = 0;
        b.each_listed(order, &mut |id, _| {
            if let Some(place) = places.get_mut(id) {
                *place = named.min(*place);
            }
            named += 1;
        });
        // A stable sort: the ids named first in their order, the rest as the file has them.
        kids.sort_by_key(|(_, e)| places.get(e.common().id.as_str()));
    }
    kids
}

/// The items a repeated box lays its children out for, at most `COPIES`, and whether its list
/// has more.
#[derive(Default)]
struct Copies {
    items: Vec<EachItem>,
    more: bool,
}

/// The copies of a box repeated for `repeat`. None in a repeated part, where the box keeps its
/// own rect, as the list may follow item data.
fn copies(b: &Binder, repeat: &str, children: &[Element], repeated: bool) -> Copies {
    if repeated || children.is_empty() {
        return Copies::default();
    }
    #[cfg(test)]
    if let Some(n) = tests::forced_copies() {
        let items = (0..n.min(COPIES)).map(|index| EachItem { index, ..EachItem::default() }).collect();
        return Copies { items, more: n > COPIES };
    }
    let mut items = b.list_items(repeat, COPIES + 1);
    let more = items.len() > COPIES;
    items.truncate(COPIES);
    Copies { items, more }
}

/// A tile, a row or a group header: one part drawn for many items, laid out once for all.
fn repeats(part: DeskPart) -> bool {
    matches!(part, DeskPart::Tile | DeskPart::Row | DeskPart::Group)
}

/// The layout half of `Binder::visible`: an element takes space unless `visible = false` or its
/// `visible_if` / `hidden_if` say no. Opacity never takes an element out (it is paint only, so
/// fading one in never moves the others).
pub(super) fn takes_space(b: &Binder, c: &Common) -> bool {
    c.visible
        && c.visible_if.as_deref().is_none_or(|v| b.condition(v))
        && !c.hidden_if.as_deref().is_some_and(|h| b.condition(h))
}

/// Whether an element is laid out. Item data never changes a repeated part's layout: there only
/// `visible = false` takes an element out, and its conditions are checked when it is painted.
fn shows(b: &Binder, c: &Common, repeated: bool) -> bool {
    if repeated { c.visible } else { takes_space(b, c) }
}

/// The height a text of `spec`'s style takes over its lines, whatever it says: its line count
/// (`max_lines`, else one) at its line height, with the measurer's slack.
fn lines_height(spec: &TextSpec) -> f32 {
    let lines = spec.max_lines.unwrap_or(1).max(1) as f32;
    lines * line_height(spec.size.max(4.0), spec.line_spacing) + 1.0 / 64.0
}

/// The keys that place an element in its box.
fn place_keys(n: &mut BoxNode, c: &Common, sizes: &Sizes) {
    n.margin = sides(c.margin.as_deref());
    n.width = c.width.as_ref().and_then(|l| sizes.points(l));
    n.height = c.height.as_ref().and_then(|l| sizes.points(l));
    if let Some(m) = &c.min {
        n.min = m.each_ref().map(|v| finite(v.get()).max(0.0));
    }
    if let Some(m) = &c.max {
        n.max = m.each_ref().map(|v| if v.get().is_nan() { f32::INFINITY } else { v.get().max(0.0) });
    }
    n.ha = match c.halign {
        Some(HPlace::Left) => Al::Start,
        Some(HPlace::Center) => Al::Center,
        Some(HPlace::Right) => Al::End,
        Some(HPlace::Stretch) | None => Al::Stretch,
    };
    n.va = match c.valign {
        Some(VPlace::Top) => Al::Start,
        Some(VPlace::Center) => Al::Center,
        Some(VPlace::Bottom) => Al::End,
        Some(VPlace::Stretch) | None => Al::Stretch,
    };
}

/// Reads box and track sizes: numbers, `[palette]` numbers and `{ui.…}` settings. A size it
/// can't read (a name the palette hasn't got, an unreadable word, any other binding) is laid
/// out as `auto`, as if it weren't set: a width of 0 would hide the element.
struct Sizes<'s> {
    binder: &'s Binder<'s>,
    palette: &'s Palette,
}

impl Sizes<'_> {
    fn len(&self, l: &Length) -> Len {
        match self.read(l) {
            Len::Px(v) => Len::Px(v.min(LONGEST)),
            Len::Star(w) => Len::Star(w.min(LONGEST)),
            Len::Auto => Len::Auto,
        }
    }

    fn read(&self, l: &Length) -> Len {
        let from = |v: Option<f32>| v.filter(|v| v.is_finite() && *v >= 0.0).map_or(Len::Auto, Len::Px);
        match l.size() {
            Some(Size::Points(v)) => Len::Px(v),
            Some(Size::Share(w)) => Len::Star(w),
            Some(Size::Named(name)) => from(self.palette.number_named(name)),
            Some(Size::Setting(tpl)) => {
                let v = self.binder.resolve(tpl, true);
                match Size::read(&v) {
                    Some(Size::Share(w)) => Len::Star(w),
                    Some(_) => Len::Auto,
                    None => from(v.trim().parse().ok()),
                }
            }
            Some(Size::Auto) | None => Len::Auto,
        }
    }

    /// An element's `width` / `height` in points; None for `auto` and shares (it then takes
    /// the room it is given).
    fn points(&self, l: &Length) -> Option<f32> {
        match self.len(l) {
            Len::Px(v) => Some(v),
            Len::Auto | Len::Star(_) => None,
        }
    }

    fn track(&self, t: &Track) -> Def {
        match t {
            Track::Size(l) => Def::new(self.len(l)),
            Track::Limited(LimitedTrack { size, min, max, .. }) => {
                let mut d = Def::new(self.len(size));
                d.min = track_min(*min);
                d.max = max.filter(|v| !v.is_nan()).map_or(f32::INFINITY, |v| v.max(0.0));
                d
            }
        }
    }
}

/// The least a track with this `min` is laid out at.
fn track_min(min: Option<f32>) -> f32 {
    min.map_or(0.0, |v| finite(v).max(0.0))
}

/// A point number the layout can add up: 0 for one that isn't finite, the rest held within
/// `LONGEST` either way.
fn finite(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-LONGEST, LONGEST) } else { 0.0 }
}

fn sides(s: Option<&Sides>) -> [f32; 4] {
    s.map_or([0.0; 4], |s| s.to_array().map(finite))
}

/// A text's padding as `draw_text` applies it: the left on both sides, the top above and below.
fn text_padding(c: &Common) -> [f32; 4] {
    let [left, top, ..] = sides(c.padding.as_deref());
    [left, top, left, top]
}

fn text_spec(text: &str, style: &TextStyle, wrap: bool, max_lines: Option<u32>) -> TextSpec {
    // `draw_text` breaks a text into lines when it wraps or may take more than one line, and
    // cuts any other text at one line.
    let wrap = wrap || max_lines.is_some_and(|m| m > 1);
    TextSpec {
        text: text.to_string(),
        size: style.font_size.get(),
        bold: false,
        wrap,
        max_lines: if wrap { max_lines } else { Some(1) },
        family: style.font.clone(),
        letter_spacing: style.letter_spacing.get(),
        line_spacing: style.line_spacing.get(),
        case: style.case,
        align: style.align,
    }
}

fn scale(fit: Fit) -> Scale {
    match fit {
        Fit::Contain => Scale::Uniform,
        Fit::Cover => Scale::UniformToFill,
        Fit::Stretch => Scale::Fill,
    }
}

/// Measures a text as `draw_text` lays it out: the same `draw::layout` with the same style
/// keys (alignment too: it can change a galley's width), font size floor and line cut. Like the
/// controller stack's `measure_text`, it adds half a point to the width and 1/64 point to the
/// height, so the copy drawn in the measured box neither wraps nor loses a row that the
/// measurement didn't.
struct TextMeasurer<'a> {
    painter: &'a Painter,
    fonts: &'a FontRegistry,
    theme: &'a Theme,
}

impl Measurer for TextMeasurer<'_> {
    fn measure(&mut self, t: &TextSpec, max_w: f32) -> [f32; 2] {
        let style = TextStyle {
            letter_spacing: Ref::new(t.letter_spacing),
            line_spacing: Ref::new(t.line_spacing),
            case: t.case,
            align: t.align,
            ..TextStyle::default()
        };
        let family = self.fonts.family(self.theme, t.family.as_deref());
        let wrap_width = max_w.is_finite().then_some(max_w);
        let g = layout(self.painter, &t.text, family, t.size.max(4.0), Color32::WHITE, &style, wrap_width, t.max_lines);
        let size = [g.size().x + 0.5, g.size().y + 1.0 / 64.0];
        #[cfg(test)]
        tests::measured(g);
        size
    }
}

#[cfg(test)]
pub(super) mod tests;
