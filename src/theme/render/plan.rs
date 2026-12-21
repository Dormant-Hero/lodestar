//! A desktop part as paint steps: the part's pieces in paint order, split where Lodestar draws
//! one of its own controls (a `slot`), so whatever the theme paints above a control is painted
//! after it.

use super::actions::{self, Act, Acted};
use super::bind::{EachItem, SelfState};
use super::boxes::{Piece, What, in_frame};
use super::scroll::Placed;
use super::states::{Drawn, Looks};
use super::*;
use crate::theme::layout as engine;
use std::ops::Range;

/// Where a part's clickable elements take the pointer. They are egui widgets, so egui decides
/// what is under the pointer from the rects the last frame registered: the last one registered
/// in the topmost layer wins, and a popup's layer above the part blocks them. The host
/// registers Lodestar's controls in the part's layer after the part draws, so an element painted
/// before a control is under it; one painted after a control registers on a layer just above
/// the part's, so it takes the click over the control.
pub(super) struct Hits<'u> {
    ui: &'u mut egui::Ui,
    /// The layer above the part's controls, once an element there needs it.
    above: Option<egui::Ui>,
    /// The pieces painted from here on are over a control.
    pub over_slots: bool,
    /// Clicks are taken (`Scene::interactive`).
    on: bool,
    id: egui::Id,
    /// The tile's, list row's or group header's item the part is drawn for.
    item: Option<u64>,
    /// What the part reports (`Output::action_rects`, `Output::acted`).
    pub rects: Vec<Rect>,
    pub acted: Vec<Acted>,
    /// While the pointer's states place elements: where each piece is without them, by its state
    /// key (part coordinates, and what it is cut to).
    pub free: Option<HashMap<usize, (engine::Rect, Option<engine::Rect>)>>,
    /// The clickable element that has the keyboard's focus: where it shows and the layer it is
    /// on.
    focused: Option<(Rect, egui::LayerId)>,
    /// The pointer's states that place an element and hold this frame, by the element's state
    /// key: what the next layout of a part drawn once places it by.
    pub pointed: Vec<(usize, u16)>,
}

/// A piece as the pointer sees it.
struct Target<'p> {
    acts: Option<&'p [Act]>,
    each: Option<&'p EachItem>,
    /// Its state key, and the rect the pointer finds it in, cut to what shows.
    key: usize,
    rect: Rect,
    /// Where it is drawn, cut to what shows.
    drawn: Rect,
    /// It has a look for the pointer on it.
    looks: bool,
}

impl<'u> Hits<'u> {
    pub(super) fn new(ui: &'u mut egui::Ui, on: bool, item: Option<u64>) -> Hits<'u> {
        let id = ui.scope_id().with("theme-actions");
        Hits {
            ui,
            above: None,
            over_slots: false,
            on,
            id,
            item,
            rects: vec![],
            acted: vec![],
            free: None,
            focused: None,
            pointed: vec![],
        }
    }

    /// Register a piece that does something when clicked (`acts`), shows a tip or has a look
    /// for the pointer on it, with its state key and its rect cut to what shows. A click this
    /// frame writes its actions for it with `b`; resting the pointer on it shows its tip. Says
    /// whether the pointer is on it and, for one with actions, whether it is held down.
    fn interact(&mut self, b: &Binder, t: Target, common: &Common) -> SelfState {
        let Target { acts, each, key, rect, drawn, looks } = t;
        let tip = match common.tooltip.as_deref() {
            Some(Tooltip::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        if !self.on || !rect.is_positive() || (acts.is_none() && tip.is_none() && !looks) {
            return SelfState::default();
        }
        let widget = self.id.with(key);
        let mut response = match acts {
            Some(_) => {
                self.ui().interact(rect, widget, egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
            }
            // A tip or a look alone never takes a click: one on it goes to whatever is under
            // it.
            None => self.ui.interact(rect, widget, egui::Sense::hover()),
        };
        // Pointer on it, even where another widget of the part's layer is over it (a box's
        // child): only a layer above the part (a popup) takes the pointer from it.
        let state = SelfState {
            hovered: response.contains_pointer(),
            pressed: acts.is_some() && response.is_pointer_button_down_on(),
            active: false,
        };
        if response.hovered()
            && let Some(text) = tip_text(b, tip, acts)
        {
            response = response.on_hover_text(text);
        }
        let Some(acts) = acts else {
            return state;
        };
        self.rects.push(rect);
        if response.has_focus() {
            self.focused = Some((drawn, response.layer_id));
        }
        if !response.clicked() {
            return state;
        }
        let mut write = |text: &str| b.resolve(text, false).into_owned();
        // An action that can't be written for this element runs none of the element's actions.
        match acts.iter().map(|a| a.bound(&mut write)).collect() {
            Some(acts) => {
                let id = common.id.clone();
                self.acted.push(Acted { acts, item: self.item, id, copy: each.map(|e| e.index) });
            }
            None => log::info!("theme element {:?}: a link whose address isn't a web one was not opened", common.id),
        }
        state
    }

    /// Register `rect` as `id` (under the part's own id) and say whether the pointer is on it,
    /// or on anything of the part over it, and not on a popup over the part.
    pub(super) fn pointer_on(&mut self, rect: Rect, id: impl Hash + std::fmt::Debug) -> bool {
        self.on
            && rect.is_positive()
            && self.ui.interact(rect, self.id.with(id), egui::Sense::hover()).contains_pointer()
    }

    /// Where the piece with state key `key` is without the pointer's states, cut to what shows in
    /// `clip`, the part's corner at `at`; None while none places anything or without such a piece.
    fn free_rect(&self, key: usize, at: Vec2, clip: Rect) -> Option<Rect> {
        let (rect, cut) = self.free.as_ref()?.get(&key)?;
        Some(cut.map_or(clip, |c| clip.intersect(in_frame(c, at))).intersect(in_frame(*rect, at)))
    }

    /// Keep the states of `was` that hide the element with state key `key` (it isn't drawn)
    /// while the pointer is where it would be: let go, it would come and go under the pointer.
    pub(super) fn keep_hidden(&mut self, key: usize, was: u16, at: Vec2, clip: Rect) {
        if let Some(rect) = self.free_rect(key, at, clip)
            && self.pointer_on(rect, key)
        {
            self.pointed.push((key, was));
        }
    }

    /// Lodestar's focus outline around the element Tab reached, over everything the part drew:
    /// themes have no focus look of their own yet.
    pub(super) fn outline_focused(&self, clip: Rect) {
        if let Some((rect, layer)) = self.focused {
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

    /// What a piece with states draws for those that hold, read with `b` (its own `{self.*}`
    /// in it): None for what it is as laid out. Notes the pointer's states that place it.
    fn look<'l>(&mut self, looks: &'l mut Option<Box<Looks>>, b: &Binder, key: usize) -> Option<&'l mut Drawn> {
        let looks = looks.as_deref_mut()?;
        let holding = looks.states.holding(b);
        let places = holding & looks.states.pointer & looks.states.places;
        if places != 0 {
            self.pointed.push((key, places));
        }
        looks.pick(holding)
    }

    fn ui(&mut self) -> &mut egui::Ui {
        if !self.over_slots {
            return self.ui;
        }
        self.above.get_or_insert_with(|| {
            let parent = self.ui.layer_id();
            let layer = egui::LayerId::new(parent.order, parent.id.with("theme-over-slots"));
            self.ui.ctx().set_sublayer(parent, layer);
            self.ui.new_child(egui::UiBuilder::new().layer_id(layer))
        })
    }
}

/// One step of painting a part.
pub(super) enum Step {
    /// Paint these pieces.
    Paint(Range<usize>),
    /// Lodestar draws its control for this slot piece here, cut to `clip` (screen points).
    Slot { piece: usize, rect: Rect, clip: Rect },
}

impl Renderer {
    /// The steps that paint `pieces` with the part's corner at `at`, into `steps` (cleared
    /// first). A box that doesn't show (`visible`, its conditions, opacity 0) leaves out
    /// everything in it, slots too.
    pub(super) fn plan(&self, f: &Frame, pieces: &[Piece], placed: Option<&[Placed]>, at: Vec2, steps: &mut Vec<Step>) {
        steps.clear();
        let mut start = 0;
        let mut i = 0;
        let close = |steps: &mut Vec<Step>, start: usize, end: usize| {
            if end > start {
                steps.push(Step::Paint(start..end));
            }
        };
        while i < pieces.len() {
            let p = &pieces[i];
            match &p.what {
                What::Box { common, end, .. } if !f.binder_for(p).visible(common) => {
                    close(steps, start, i);
                    i = *end;
                    start = i;
                    continue;
                }
                What::Leaf { el, .. } if matches!(**el, Element::Slot { .. }) => {
                    close(steps, start, i);
                    if f.binder_for(p).visible(el.common()) {
                        let (rect, clip) = placed.map_or((p.rect, p.clip), |m| (m[i].rect, m[i].clip));
                        let clip =
                            clip.map_or(f.painter.clip_rect(), |c| f.painter.clip_rect().intersect(in_frame(c, at)));
                        steps.push(Step::Slot { piece: i, rect: in_frame(rect, at), clip });
                    }
                    start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        close(steps, start, pieces.len());
    }

    /// Paint `pieces` (a `Step::Paint` range, whose boxes show) with the part's corner at `at`,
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
        for (i, p) in pieces.iter_mut().enumerate() {
            // Where its scroll boxes put it.
            let (spot, cut) = placed.map_or((p.rect, p.clip), |m| (m[i].rect, m[i].clip));
            let mut painter = match cut {
                Some(c) => base.with_clip_rect(in_frame(c, at)),
                None => base.clone(),
            };
            painter.multiply_opacity(p.alpha);
            let key = item.map_or(p.key, |id| child_key(p.key, id as usize));
            let rect = in_frame(spot, at);
            let drawn = painter.clip_rect().intersect(rect);
            let hit_rect = hits.free_rect(p.key, at, base.clip_rect()).unwrap_or(drawn);
            let each = p.each.as_deref();
            let b = match each {
                Some(each) => f.base.with_each(each),
                None => f.base,
            };
            let target = Target {
                acts: p.acts.as_deref(),
                each,
                key,
                rect: hit_rect,
                drawn,
                looks: p.looks.as_ref().is_some_and(|l| l.states.pointer != 0),
            };
            match &mut p.what {
                What::Box { common, look, .. } => {
                    let this = hits.interact(&b, target, common);
                    let b = b.with_this(SelfState { active: active(&b, common), ..this });
                    match hits.look(&mut p.looks, &b, key) {
                        Some(Drawn::Box(common, look)) => self.paint_box(&painter, rect, common, look),
                        _ => self.paint_box(&painter, rect, common, look),
                    }
                }
                What::Leaf { el } => {
                    if b.visible(el.common()) {
                        let this = hits.interact(&b, target, el.common());
                        let (frame, pos) = points::frame(pos2(spot.x, spot.y) + at, points::unit(spot.h));
                        let screen = std::mem::replace(&mut f.screen, frame);
                        f.painter = painter;
                        let b = b.with_this(SelfState { active: active(&b, el.common()), ..this });
                        let el = match hits.look(&mut p.looks, &b, key) {
                            Some(Drawn::Leaf(copy)) => copy,
                            _ => el,
                        };
                        el.common_mut().pos = pos;
                        f.with_base(b, |f| self.draw_element(f, key, el, false));
                        f.screen = screen;
                    }
                }
            }
        }
        f.painter = base;
    }
}

/// Whether an element is active (`active_if`, `{self.active}`).
fn active(b: &Binder, c: &Common) -> bool {
    c.active_if.as_deref().is_some_and(|a| b.condition(a))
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
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests;
