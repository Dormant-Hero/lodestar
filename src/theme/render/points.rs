//! A desktop part measures its lengths in points; the element drawers take them as fractions
//! of the frame they draw in (`Frame::screen`). A leaf placed in a box is drawn as a copy whose
//! lengths are fractions of a frame made for it: a square at the leaf's corner whose side is a
//! power of two near the leaf's height. Dividing by a power of two and multiplying back is
//! exact, so the drawn font size is the measured one to the bit, and the copy's box is its
//! rect exactly.

use super::*;

/// The side of the frame a leaf `height` points tall is drawn in.
pub(super) fn unit(height: f32) -> f32 {
    2f32.powi(height.max(1.0).log2().round() as i32)
}

/// The copy of `el` drawn in `rect` (points), and the frame to draw it in: the copy's box is
/// `rect`, and its point lengths, times `scale` (what the viewboxes above it scale it by), are
/// fractions of the frame's side.
pub(super) fn place(el: &Element, rect: Rect, scale: f32) -> (Element, Rect) {
    let s = unit(rect.height());
    let mut out = el.clone();
    let of_s = |r: &mut Ref<f32>| r.set(r.get() * scale / s);
    let c = out.common_mut();
    c.pos = [0.0, 0.0];
    c.origin = [0.0, 0.0];
    c.size = [rect.width() / s, rect.height() / s];
    if let Some(p) = &mut c.padding {
        p.each_mut().into_iter().for_each(|(_, r)| of_s(r));
    }
    if let Some(k) = &mut c.corner_radius {
        k.each_mut().into_iter().for_each(|(_, r)| of_s(r));
    }
    match &mut out {
        Element::Text { style, .. } | Element::DateTime { style, .. } => of_s(&mut style.font_size),
        Element::Image { fallback_style: Some(style), .. } => of_s(&mut style.font_size),
        _ => {}
    }
    (out, Rect::from_min_size(rect.min, vec2(s, s)))
}
