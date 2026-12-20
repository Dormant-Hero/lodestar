//! A desktop part as paint steps: the part's pieces in paint order, split where Lodestar draws
//! one of its own controls (a `slot`), so whatever the theme paints above a control is painted
//! after it.

use super::actions::{self, Act, Acted};
use super::bind::{EachItem, SelfState};
use super::boxes::{Piece, What, in_frame};
use super::*;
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
}

impl<'u> Hits<'u> {
    pub(super) fn new(ui: &'u mut egui::Ui, on: bool, item: Option<u64>) -> Hits<'u> {
        let id = ui.scope_id().with("theme-actions");
        Hits { ui, above: None, over_slots: false, on, id, item, rects: vec![], acted: vec![] }
    }

    /// Register a piece that does something when clicked (`acts`), shows a tip or has a look
    /// for the pointer on it, with its state key and its rect cut to what shows. A click this
    /// frame writes its actions for it with `b`; resting the pointer on it shows its tip. Says
    /// whether the pointer is on it and, for one with actions, whether it is held down.
    fn interact(
        &mut self,
        b: &Binder,
        acts: Option<&[Act]>,
        each: Option<&EachItem>,
        key: usize,
        rect: Rect,
        common: &Common,
    ) -> SelfState {
        let tip = match common.tooltip.as_deref() {
            Some(Tooltip::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        let looks = common.states.is_some();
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
    pub(super) fn plan(&self, f: &Frame, pieces: &[Piece], at: Vec2, steps: &mut Vec<Step>) {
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
                        let clip =
                            p.clip.map_or(f.painter.clip_rect(), |c| f.painter.clip_rect().intersect(in_frame(c, at)));
                        steps.push(Step::Slot { piece: i, rect: in_frame(p.rect, at), clip });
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
        at: Vec2,
        item: Option<u64>,
    ) {
        let base = f.painter.clone();
        for p in pieces {
            let mut painter = match p.clip {
                Some(c) => base.with_clip_rect(in_frame(c, at)),
                None => base.clone(),
            };
            painter.multiply_opacity(p.alpha);
            let mine = |key: usize| item.map_or(key, |id| child_key(key, id as usize));
            let rect = in_frame(p.rect, at);
            let hit_rect = painter.clip_rect().intersect(rect);
            let each = p.each.as_deref();
            let b = match each {
                Some(each) => f.base.with_each(each),
                None => f.base,
            };
            let acts = p.acts.as_deref();
            match &mut p.what {
                What::Box { common, look, .. } => {
                    hits.interact(&b, acts, each, mine(p.key), hit_rect, common);
                    self.paint_box(&painter, rect, common, look);
                }
                What::Leaf { el } => {
                    if b.visible(el.common()) {
                        let key = mine(p.key);
                        let mut this = hits.interact(&b, acts, each, key, hit_rect, el.common());
                        this.active = el.common().active_if.as_deref().is_some_and(|c| b.condition(c));
                        let b = b.with_this(this);
                        let (frame, pos) = points::frame(pos2(p.rect.x, p.rect.y) + at, points::unit(p.rect.h));
                        el.common_mut().pos = pos;
                        let screen = std::mem::replace(&mut f.screen, frame);
                        f.painter = painter;
                        f.with_base(b, |f| self.draw_element(f, key, el, false));
                        f.screen = screen;
                    }
                }
            }
        }
        f.painter = base;
    }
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
