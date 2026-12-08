//! A desktop part measures its lengths in points; the element drawers take them as fractions
//! of the frame they draw in (`Frame::screen`). A leaf placed in a box is drawn as a copy whose
//! lengths are fractions of a frame made for it: a square at the leaf's corner whose side is a
//! power of two near the leaf's height. Dividing by a power of two and multiplying back is
//! exact, so the drawn font size is the measured one to the bit, and the copy's box is its
//! rect exactly.
//!
//! The patterns below name every field of the kinds a desktop part takes, so a key added to
//! one of them doesn't build until it is converted here or left as it is on purpose.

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
    let k = scale / s;
    let c = out.common_mut();
    c.pos = [0.0, 0.0];
    c.origin = [0.0, 0.0];
    c.size = [rect.width() / s, rect.height() / s];
    convert(&mut out, k);
    (out, Rect::from_min_size(rect.min, vec2(s, s)))
}

/// Every length of a desktop leaf other than its position and size, times `k`.
fn convert(el: &mut Element, k: f32) {
    let len = |r: &mut Ref<f32>| r.set(r.get() * k);
    match el {
        Element::Image {
            common,
            path: _,
            fit: _,
            tint: _,
            tile,
            overlay: _,
            fallback_text: _,
            fallback_style,
            shadow,
        } => {
            common_lengths(common, k);
            if let Some(size) = tile.as_mut().and_then(|t| t.size.as_mut()) {
                *size = size.map(|v| v * k);
            }
            if let Some(style) = fallback_style {
                style_lengths(style, k);
            }
            shadow_lengths(shadow.as_mut(), k);
        }
        Element::Text { common, text: _, style, background: _, overflow: _, max_lines: _ }
        | Element::DateTime { common, value: _, style, clock: _, format: _, background: _ } => {
            common_lengths(common, k);
            style_lengths(style, k);
        }
        Element::Rect { common, color: _, border_color: _, border_width, fill: _, track: _, shadow } => {
            common_lengths(common, k);
            border_width.each_mut().into_iter().for_each(|(_, r)| len(r));
            shadow_lengths(shadow.as_mut(), k);
        }
        Element::Rating { common, value: _, filled_path: _, unfilled_path: _, color: _ }
        | Element::Slot { common, slot: _ } => common_lengths(common, k),
        Element::Badges {
            common,
            slots: _,
            column: _,
            lines: _,
            per_line: _,
            badge_gap,
            align: _,
            icons: _,
            color: _,
        } => {
            common_lengths(common, k);
            badge_gap.iter_mut().for_each(len);
        }
        // Not leaves of a desktop part: boxes lay out, and the other kinds aren't taken.
        _ => {}
    }
}

fn common_lengths(c: &mut Common, k: f32) {
    let len = |r: &mut Ref<f32>| r.set(r.get() * k);
    let Common {
        // Lengths.
        corner_radius,
        blur,
        padding,
        margin,
        selected_border_width,
        selected_radius,
        selected_glow,
        // Set by `place`, or read by the layout before it: not drawn from.
        pos: _,
        size: _,
        origin: _,
        dock: _,
        cell: _,
        width: _,
        height: _,
        min: _,
        max: _,
        halign: _,
        valign: _,
        // Fractions of the element, angles, counts, times and switches.
        rotation: _,
        rotation_origin: _,
        mask: _,
        z: _,
        opacity: _,
        brightness: _,
        saturation: _,
        fade_ms: _,
        visible: _,
        chips: _,
        shrink: _,
        controller_badge: _,
        favorite_badge: _,
        placeholder: _,
        inherit_corners: _,
        // Not lengths.
        name: _,
        id: _,
        visible_if: _,
        hidden_if: _,
        item_fit: _,
        item_background: _,
        item_subtext: _,
        item_caption: _,
        uninstalled_scrim: _,
        caption_background: _,
        action: _,
        tooltip: _,
        extra: _,
        unread: _,
        // Lists' item templates, and transitions, which desktop parts don't run yet.
        item_elements: _,
        transitions: _,
    } = c;
    if let Some(r) = corner_radius {
        r.each_mut().into_iter().for_each(|(_, r)| len(r));
    }
    len(blur);
    for sides in [padding, margin].into_iter().flatten() {
        sides.each_mut().into_iter().for_each(|(_, r)| len(r));
    }
    selected_border_width.iter_mut().chain(selected_radius.iter_mut()).for_each(len);
    if let Some(g) = selected_glow {
        len(&mut g.blur);
    }
}

fn style_lengths(s: &mut TextStyle, k: f32) {
    let TextStyle {
        font_size,
        shadow,
        // A multiplier, and a fraction of the font size.
        line_spacing: _,
        letter_spacing: _,
        font: _,
        color: _,
        align: _,
        valign: _,
        case: _,
        based_on: _,
        own: _,
        unread: _,
    } = s;
    font_size.set(font_size.get() * k);
    shadow_lengths(shadow.as_mut(), k);
}

fn shadow_lengths(s: Option<&mut Shadow>, k: f32) {
    let len = |r: &mut Ref<f32>| r.set(r.get() * k);
    let Some(Shadow { color: _, blur, offset, spread }) = s else {
        return;
    };
    blur.iter_mut().chain(spread.iter_mut()).chain(offset.iter_mut().flatten()).for_each(len);
}
