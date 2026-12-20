//! A desktop part as paint steps: the part's pieces in paint order, split where Lodestar draws
//! one of its own controls (a `slot`), so whatever the theme paints above a control is painted
//! after it.

use super::boxes::{Piece, What, in_frame};
use super::*;
use std::ops::Range;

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
    pub(super) fn paint_range(&mut self, f: &mut Frame, pieces: &mut [Piece], at: Vec2, item: Option<u64>) {
        let base = f.painter.clone();
        for p in pieces {
            let mut painter = match p.clip {
                Some(c) => base.with_clip_rect(in_frame(c, at)),
                None => base.clone(),
            };
            painter.multiply_opacity(p.alpha);
            match &mut p.what {
                What::Box { common, look, .. } => self.paint_box(&painter, in_frame(p.rect, at), common, look),
                What::Leaf { key, el } => {
                    let base = match &p.each {
                        Some(each) => f.base.with_each(each),
                        None => f.base,
                    };
                    if base.visible(el.common()) {
                        let (frame, pos) = points::frame(pos2(p.rect.x, p.rect.y) + at, points::unit(p.rect.h));
                        el.common_mut().pos = pos;
                        let screen = std::mem::replace(&mut f.screen, frame);
                        f.painter = painter;
                        let key = item.map_or(*key, |id| child_key(*key, id as usize));
                        f.with_base(base, |f| self.draw_element(f, key, el, false));
                        f.screen = screen;
                    }
                }
            }
        }
        f.painter = base;
    }
}

#[cfg(test)]
mod tests;
