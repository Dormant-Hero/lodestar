//! A desktop part as paint steps: the part's pieces in paint order, split where Lodestar draws
//! one of its own controls (a `slot`), so whatever the theme paints above a control is painted
//! after it.

use super::actions::{self, Act, Acted};
use super::bind::SelfState;
use super::boxes::{Piece, What, in_frame, takes_space};
use super::scroll::Placed;
use super::states::{Drawn, Tally};
use super::*;
use std::ops::Range;

/// Where a part's clickable elements take the pointer. They are egui widgets, so egui decides
/// what is under the pointer from the rects the last frame registered: the last one registered
/// in the topmost layer wins, and a popup's layer above the part blocks them. The host draws
/// Lodestar's controls after the part, each in the layer the part gives it (`SlotSpot::layer`):
/// the one of the pieces painted before the control. What is painted after a control is drawn
/// and registered in the next layer up, so the last thing painted gets the click.
pub(super) struct Hits<'u> {
    ui: &'u mut egui::Ui,
    /// The part's layers above the window's own, lowest first, as far as they have been needed.
    above: Vec<egui::LayerId>,
    /// Where the layers' ids come from: the part, so its tiles share them.
    layers: egui::Id,
    /// Clicks are taken (`Scene::interactive`).
    on: bool,
    /// Where the pointer is, unless something over the part (a popup) has it. Hover is told from
    /// this and an element's rect, not from egui's widgets: egui leaves out a box under a widget
    /// of a layer above it, and the box is under the pointer all the same.
    pub pointer: Option<Pos2>,
    id: egui::Id,
    /// The tile's, list row's or group header's item the part is drawn for.
    item: Option<u64>,
    /// What the part reports (`Output::action_rects`, `Output::acted`).
    pub rects: Vec<Rect>,
    pub acted: Vec<Acted>,
    /// While the pointer's states place elements: where the pointer finds each piece, which is
    /// where it is without them, by its state key.
    pub free: Option<HashMap<usize, Rect>>,
    /// The pieces painted have been settled for this frame (`Renderer::register`), as they look
    /// with none held down.
    settled: bool,
    /// The state key of the first element that isn't drawn whole, as the part is cut off while it
    /// is painted.
    pub cut_at: Option<usize>,
    /// The state key of the element held down.
    pressed: Option<usize>,
    /// The clickable element that has the keyboard's focus and the layer it is on.
    focused: Option<(usize, egui::LayerId)>,
    /// Where that element shows.
    outline: Option<Rect>,
    /// The pointer's states that place an element and hold this frame, by the element's state
    /// key: what the next layout of a part drawn once places it by.
    pub pointed: Vec<(usize, u16)>,
    /// What the part has used of its limits this frame.
    pub tally: Tally,
    part: DeskPart,
    /// The limit on what is left for the part to read.
    pub reads_up_to: Limit,
}

impl<'u> Hits<'u> {
    pub(super) fn new(ui: &'u mut egui::Ui, part: DeskPart, on: bool, item: Option<u64>) -> Hits<'u> {
        let id = ui.scope_id().with("theme-actions");
        let (ctx, layer) = (ui.ctx(), ui.layer_id());
        let pointer = ctx.input(|i| i.pointer.interact_pos()).filter(|p| on && ctx.layer_id_at(*p) == Some(layer));
        Hits {
            above: vec![],
            layers: layer.id.with(("theme-over-slots", part)),
            ui,
            on,
            pointer,
            id,
            item,
            rects: vec![],
            acted: vec![],
            free: None,
            settled: false,
            cut_at: None,
            pressed: None,
            focused: None,
            outline: None,
            pointed: vec![],
            tally: Tally::default(),
            part,
            reads_up_to: Limit::Reading,
        }
    }

    /// Register a piece that does something when clicked or shows a tip, where the pointer finds
    /// it (`rect`), in its layer. A click this frame writes its actions for it with `b`; resting
    /// the pointer on it shows its tip.
    fn interact(&mut self, b: &Binder, p: &Piece, rect: Rect) {
        let common = p.common();
        let acts = p.acts.as_deref();
        let tip = match common.tooltip.as_deref() {
            Some(Tooltip::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        if !rect.is_positive() || (acts.is_none() && tip.is_none()) {
            return;
        }
        let reading = Reading::new(reading::TIP);
        let b = &b.reading_from(&reading);
        let widget = self.id.with(self.item.map_or(p.key, |id| child_key(p.key, id as usize)));
        let mut response = match acts {
            Some(_) => {
                let click = egui::Sense::click();
                let response = match self.layer(p.level) {
                    layer if layer == self.ui.layer_id() => self.ui.interact(rect, widget, click),
                    layer => self.ui.new_child(egui::UiBuilder::new().layer_id(layer)).interact(rect, widget, click),
                };
                response.on_hover_cursor(egui::CursorIcon::PointingHand)
            }
            // A tip alone never takes a click: one on it goes to whatever is under it, so it stays
            // in the lowest layer.
            None => self.ui.interact(rect, widget, egui::Sense::hover()),
        };
        if response.hovered()
            && let Some(text) = tip_text(b, tip, acts)
        {
            response = response.on_hover_text(text);
        }
        let Some(acts) = acts else {
            return;
        };
        self.rects.push(rect);
        // Held with the main button, for as long as letting go would click it.
        if response.is_pointer_button_down_on() && self.ctx().input(|i| i.pointer.primary_down()) {
            self.pressed = Some(p.key);
        }
        if response.has_focus() {
            self.focused = Some((p.key, response.layer_id));
        }
        if !response.clicked() {
            return;
        }
        match written(b, acts) {
            Some(acts) if acts.is_empty() => {}
            Some(acts) => {
                let id = common.id.clone();
                self.acted.push(Acted { acts, item: self.item, id, copy: p.each.as_ref().map(|e| e.index) });
            }
            None => log::info!(
                "theme element {:?}: not run, as a link's address isn't a web one or its values are too long",
                common.id
            ),
        }
    }

    /// Whether the pointer is on `rect`, or on anything over it but a popup over the part.
    pub(super) fn pointer_on(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|p| rect.is_positive() && rect.contains(p))
    }

    /// Where the pointer finds a piece drawn in `drawn`.
    fn found_at(&self, p: &Piece, drawn: Rect) -> Rect {
        self.free.as_ref().map_or(drawn, |free| free.get(&p.key).copied().unwrap_or(Rect::NOTHING))
    }

    /// Work out what `p`, which the pointer finds in `rect`, looks like this frame: whether the
    /// pointer is on it and holds it down, which of its states hold and the opacity it is drawn
    /// at, None when its conditions take it out or the part has read all it may.
    fn settle(&mut self, b: &Binder, p: &mut Piece, rect: Rect, palette: &Palette) {
        p.holding = 0;
        p.opacity = self.opacity_of(b, p, rect, palette);
    }

    fn opacity_of(&mut self, b: &Binder, p: &mut Piece, rect: Rect, palette: &Palette) -> Option<f32> {
        if b.read_out() {
            return None;
        }
        b.charge(reading::ELEMENT);
        let common = match &p.what {
            What::Box { common, .. } => &**common,
            What::Leaf { el } => el.common(),
        };
        if !takes_space(b, common) {
            return None;
        }
        p.this = SelfState {
            hovered: self.pointer_on(rect),
            pressed: self.pressed == Some(p.key),
            active: common.active_if.as_deref().is_some_and(|a| b.condition(a)),
        };
        let mut opacity = common.opacity.get();
        if let Some(looks) = &mut p.looks {
            p.holding = looks.states.holding(&b.with_this(p.this));
            let size = looks.states.size;
            if let Some(copy) = looks.pick(p.holding, palette, &mut self.tally) {
                // A copy of its own for each mix, words and all.
                b.charge(size);
                opacity = match copy {
                    Drawn::Box(common, _) => common.opacity.get(),
                    Drawn::Leaf(el) => el.common().opacity.get(),
                };
            }
        }
        (!b.read_out()).then(|| opacity.clamp(0.0, 1.0))
    }

    /// Report in `f` the limits that `p`, just looked at, was the first to pass.
    fn note_cuts(&mut self, f: &mut Frame, p: &Piece) {
        if let Some(limit) = f.base.stopped_by(self.reads_up_to) {
            f.out.cut(self.part, limit, p.kind(), &p.common().id);
        }
        if std::mem::take(&mut self.tally.over) {
            f.out.cut(self.part, Limit::Looks, p.kind(), &p.common().id);
        }
        if p.looks.as_ref().is_some_and(|l| !l.ahead) {
            f.out.cut(self.part, Limit::Ahead, p.kind(), &p.common().id);
        }
    }

    /// Note the pointer's states that place `p` and hold.
    fn note_pointed(&mut self, p: &Piece) {
        let places = p.looks.as_ref().map_or(0, |l| p.holding & l.states.pointer & l.states.places);
        if places != 0 {
            self.pointed.push((p.key, places));
        }
    }

    /// Work out the pointer's states of the pieces of `free` (the part laid out without them)
    /// that `pieces`, laid out with them, leaves out: a state that hides an element under the
    /// pointer holds while the pointer is where it would be, and one that hides it otherwise
    /// lets go there.
    pub(super) fn note_hidden(&mut self, f: &Frame, free: &mut [Piece], pieces: &[Piece]) {
        let laid_out: HashSet<usize> = pieces.iter().map(|p| p.key).collect();
        for p in free {
            if p.looks.as_ref().is_none_or(|l| l.states.pointer & l.states.places == 0) || laid_out.contains(&p.key) {
                continue;
            }
            let each = p.each.clone();
            let rect = self.found_at(p, Rect::NOTHING);
            self.settle(&f.binder_with(each.as_deref()), p, rect, &f.theme.file.palette);
            self.note_pointed(p);
        }
    }

    /// Lodestar's focus outline around the element Tab reached, over everything the part drew:
    /// themes have no focus look of their own yet.
    pub(super) fn outline_focused(&self, clip: Rect) {
        if let (Some((_, layer)), Some(rect)) = (self.focused, self.outline) {
            let painter = self.ctx().layer_painter(layer).with_clip_rect(clip);
            painter.rect_stroke(rect, 2.0, self.ui.visuals().selection.stroke, StrokeKind::Inside);
        }
    }

    pub(super) fn ctx(&self) -> &egui::Context {
        self.ui.ctx()
    }

    pub(super) fn ui_ref(&self) -> &egui::Ui {
        self.ui
    }

    /// The part's layer `level` up from the window's own, made with those under it, so they
    /// keep their order.
    pub(super) fn layer(&mut self, level: usize) -> egui::LayerId {
        let window = self.ui.layer_id();
        while self.above.len() < level {
            let layer = egui::LayerId::new(window.order, self.layers.with(self.above.len()));
            self.ui.ctx().set_sublayer(window, layer);
            self.above.push(layer);
        }
        if level == 0 { window } else { self.above[level - 1] }
    }
}

/// One step of painting a part.
pub(super) enum Step {
    /// Paint these pieces, all of one layer (`Piece::level`).
    Paint(Range<usize>),
    /// Lodestar draws its control for this slot piece here, cut to `clip` (screen points).
    Slot { piece: usize, rect: Rect, clip: Rect },
}

impl Renderer {
    /// Register what can be clicked or shows a tip in `pieces`, where the pointer finds them:
    /// before the part is painted, as an element looks held down in the frame it is pressed.
    pub(super) fn register(
        &self,
        f: &mut Frame,
        hits: &mut Hits,
        pieces: &mut [Piece],
        placed: Option<&[Placed]>,
        at: Vec2,
    ) {
        if !hits.on || (hits.free.is_none() && !pieces.iter().any(Piece::takes_pointer)) {
            return;
        }
        // The pieces painted are settled here, those of a layout made only to find the pointer
        // (`Hits::free`) for this alone.
        hits.settled = hits.free.is_none();
        let undrawn = self.undrawn.get(&(hits.part, hits.item)).map(|(_, keys)| keys);
        let shows = f.painter.clip_rect();
        let mut i = 0;
        while i < pieces.len() {
            let (_, rect) = spot(shows, pieces, placed, i, at);
            let p = &mut pieces[i];
            let each = p.each.clone();
            let b = f.binder_with(each.as_deref());
            hits.settle(&b, p, rect, &f.theme.file.palette);
            if hits.settled {
                hits.note_cuts(f, p);
            }
            // The pointer finds a piece at opacity 0 too: a state for the pointer holds on it.
            if let (Some(_), Some(free)) = (p.opacity, &mut hits.free) {
                free.insert(p.key, rect);
            }
            if p.opacity.is_none_or(|opacity| opacity == 0.0) {
                i = p.end(i);
                continue;
            }
            if !p.is_slot() && undrawn.is_none_or(|keys| !keys.contains(&p.key)) {
                hits.interact(&b, p, rect);
            }
            i += 1;
        }
    }

    /// The steps that paint `pieces` with the part's corner at `at`, into `steps` (cleared
    /// first), each piece as it looks this frame. A box that doesn't show (`visible`, its
    /// conditions, opacity 0) leaves out everything in it, slots too.
    pub(super) fn plan(
        &self,
        f: &mut Frame,
        hits: &mut Hits,
        pieces: &mut [Piece],
        placed: Option<&[Placed]>,
        at: Vec2,
        steps: &mut Vec<Step>,
    ) {
        steps.clear();
        let mut start = 0;
        let mut i = 0;
        let close = |steps: &mut Vec<Step>, start: usize, end: usize| {
            if end > start {
                steps.push(Step::Paint(start..end));
            }
        };
        // The boxes the piece is in, innermost last: where their pieces end, and the opacity
        // those are drawn at.
        let mut open: Vec<(usize, f32)> = vec![];
        let shows = f.painter.clip_rect();
        while i < pieces.len() {
            while open.last().is_some_and(|(end, _)| *end <= i) {
                open.pop();
            }
            let (whole, drawn) = spot(shows, pieces, placed, i, at);
            let clip = placed.map_or(pieces[i].clip, |m| m[i].clip);
            let p = &mut pieces[i];
            if !hits.settled || hits.pressed == Some(p.key) {
                let each = p.each.clone();
                let b = f.binder_with(each.as_deref());
                let found_at = hits.found_at(p, drawn);
                hits.settle(&b, p, found_at, &f.theme.file.palette);
                hits.note_cuts(f, p);
            }
            hits.note_pointed(p);
            p.alpha = open.last().map_or(1.0, |(_, alpha)| *alpha);
            let Some(opacity) = p.opacity.filter(|o| *o > 0.0) else {
                close(steps, start, i);
                i = p.end(i);
                start = i;
                continue;
            };
            if let What::Box { end, .. } = p.what {
                p.alpha *= opacity;
                open.push((end, p.alpha));
            } else if p.is_slot() {
                close(steps, start, i);
                let clip = clip.map_or(shows, |c| shows.intersect(in_frame(c, at)));
                steps.push(Step::Slot { piece: i, rect: whole, clip });
                start = i + 1;
            }
            i += 1;
        }
        close(steps, start, pieces.len());
    }

    /// Paint `pieces` (a `Step::Paint` range, all of which show) with the part's corner at `at`,
    /// for `item` when a repeated part is drawn for one: its leaves keep their state under the
    /// item, so a fade on one tile never restarts another's.
    pub(super) fn paint_range(
        &mut self,
        f: &mut Frame,
        hits: &mut Hits,
        pieces: &mut [Piece],
        placed: Option<&[Placed]>,
        at: Vec2,
        item: Option<u64>,
    ) {
        let base = f.painter.clone();
        let shows = base.clip_rect();
        for i in 0..pieces.len() {
            let (rect, drawn) = spot(shows, pieces, placed, i, at);
            // Where its scroll boxes put it.
            let (corner, cut) = placed.map_or((pieces[i].rect, pieces[i].clip), |m| (m[i].rect, m[i].clip));
            let p = &mut pieces[i];
            let mut painter = match cut {
                Some(c) => base.with_clip_rect(in_frame(c, at)),
                None => base.clone(),
            };
            painter.multiply_opacity(p.alpha);
            if hits.focused.is_some_and(|(key, _)| key == p.key) {
                hits.outline = Some(drawn);
            }
            let b = f.binder_with(p.each.as_deref()).with_this(p.this);
            let copy = p.looks.as_mut().and_then(|l| l.pick(p.holding, &f.theme.file.palette, &mut hits.tally));
            match &mut p.what {
                What::Box { common, look, .. } => {
                    let vertices = match copy {
                        Some(Drawn::Box(common, look)) => self.paint_box(&painter, rect, common, look),
                        _ => self.paint_box(&painter, rect, common, look),
                    };
                    b.charge(vertices * reading::VERTEX);
                }
                What::Leaf { el } => {
                    let key = item.map_or(p.key, |id| child_key(p.key, id as usize));
                    let (frame, pos) = points::frame(pos2(corner.x, corner.y) + at, points::unit(corner.h));
                    let screen = std::mem::replace(&mut f.screen, frame);
                    f.painter = painter;
                    let el = match copy {
                        Some(Drawn::Leaf(copy)) => copy,
                        _ => el,
                    };
                    el.common_mut().pos = pos;
                    f.with_base(b, |f| self.draw_element(f, key, el, false));
                    f.screen = screen;
                }
            }
            hits.note_cuts(f, &pieces[i]);
            if f.base.read_out() {
                // A box is drawn, what is in it isn't.
                let first = i + usize::from(matches!(pieces[i].what, What::Box { .. }));
                hits.cut_at = pieces.get(first).map(|p| p.key);
                break;
            }
        }
        f.painter = base;
    }
}

/// Where piece `i` is with the part's corner at `at`, whole and cut to what shows of it in
/// `shows`.
fn spot(shows: Rect, pieces: &[Piece], placed: Option<&[Placed]>, i: usize, at: Vec2) -> (Rect, Rect) {
    let (rect, clip) = placed.map_or((pieces[i].rect, pieces[i].clip), |m| (m[i].rect, m[i].clip));
    let rect = in_frame(rect, at);
    (rect, clip.map_or(shows, |c| shows.intersect(in_frame(c, at))).intersect(rect))
}

/// `acts` written for the element clicked, in turn, each reading the variables as the ones
/// before it leave them, without the filters whose value comes out empty. None when one can't be
/// written or they are too long (`reading::TIP`): then the element does none of them.
fn written(b: &Binder, acts: &[Act]) -> Option<Vec<Act>> {
    let mut vars = b.desk.and_then(|d| d.vars).cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(acts.len());
    for act in acts {
        let act = act.bound(&mut |text| b.with_vars(&vars).resolve(text, false).into_owned())?;
        act.set_vars(&mut vars);
        if !act.filters_by_nothing() {
            out.push(act);
        }
    }
    (!b.read_out()).then_some(out)
}

/// The tip of an element: the theme's text, and where a link goes, each on its own line.
fn tip_text(b: &Binder, tip: Option<&str>, acts: Option<&[Act]>) -> Option<String> {
    let mut text = tip.map(|t| b.resolve(t, false).trim().to_string()).unwrap_or_default();
    if let Some([Act::Link(url)]) = acts
        && let Some(url) = actions::web(&b.resolve(url, false))
    {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(url);
    }
    (!text.is_empty() && !b.read_out()).then_some(text)
}

#[cfg(test)]
mod tests;
