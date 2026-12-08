//! Desktop parts (`[desktop.views.<part>]`): their elements are laid out in boxes by the layout
//! engine (`theme::layout`), and each leaf is drawn in the rect it was given. Lengths are
//! points.
//!
//! A part's own elements sit in an overlay box that fills the part: each stretches to the part
//! unless it sets a `width`, a `height` or an alignment (`pos` and `size` count only in a canvas
//! box).

use super::*;
use crate::theme::layout::{self as engine, Al, Content, Measurer, Node, Panel, Scale, TextSpec, Vis};

/// A leaf to draw: its placed copy and the frame it is drawn in (`points::place`), in part
/// coordinates.
pub(super) struct Piece {
    key: usize,
    el: Element,
    frame: Rect,
}

/// What a node of a part's layout tree stands for: its element (None for the part itself), the
/// state key its fade and text scroll are kept under, and its place among its box's children
/// in the file (which paints first among equals, whatever order the layout takes them in).
struct Info<'v> {
    el: Option<&'v Element>,
    key: usize,
    index: usize,
}

type BoxNode<'v> = Node<Info<'v>>;

/// The state key of a part's root. Hashed from the part with the top bit set (`child_key`), so
/// no key under it meets a controller view's element index or another part's key.
fn part_key(part: DeskPart) -> usize {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    part.hash(&mut h);
    child_key(h.finish() as usize, 0)
}

impl Renderer {
    /// Lay out desktop part `part` in `rect` and draw it.
    pub(super) fn draw_part(&mut self, f: &mut Frame, view: &View, part: DeskPart, rect: Rect) {
        let pieces = self.arrange_part(f, view, part, rect.size());
        for p in &pieces {
            self.paint_piece(f, p, rect.min.to_vec2());
        }
    }

    fn arrange_part(&mut self, f: &mut Frame, view: &View, part: DeskPart, size: Vec2) -> Vec<Piece> {
        let key = part_key(part);
        let mut root = Node::new(Info { el: None, key, index: 0 });
        root.children = self.nodes(f, part, &view.elements, key);
        let mut m = TextMeasurer { painter: &f.painter, fonts: f.fonts, theme: f.theme };
        engine::layout(&mut root, [size.x, size.y], &mut m);
        #[cfg(test)]
        tests::record(&root);
        let mut out = vec![];
        pieces(&root, &mut out);
        out
    }

    fn nodes<'v>(&mut self, f: &mut Frame, part: DeskPart, els: &'v [Element], parent: usize) -> Vec<BoxNode<'v>> {
        els.iter().enumerate().map(|(i, e)| self.node(f, part, e, child_key(parent, i), i)).collect()
    }

    fn node<'v>(&mut self, f: &mut Frame, part: DeskPart, el: &'v Element, key: usize, index: usize) -> BoxNode<'v> {
        let mut n = Node::new(Info { el: Some(el), key, index });
        if !allow::allowed(ViewRef::Desktop(part), el.kind()) {
            n.vis = Vis::Collapsed;
            return n;
        }
        place_keys(&mut n, el.common());
        match el {
            Element::Box { keys, common, children } | Element::Scroll { keys, common, children } => {
                n.padding = sides(common.padding.as_ref());
                n.border = sides(keys.border_width.as_ref());
                n.children = self.nodes(f, part, children, key);
                lay_out_as(&mut n, keys);
            }
            Element::Text { common, text, style, overflow, max_lines, .. } => {
                let t = f.base.resolve(text, false);
                n.content = Content::Text(text_spec(t.trim_end(), style, overflow.wraps(), *max_lines));
                n.padding = text_padding(common);
            }
            Element::DateTime { common, value, style, clock, format, .. } => {
                let t = datetime_text(&f.base, value, *clock, format, crate::model::now_unix());
                n.content = Content::Text(text_spec(&t, style, false, Some(1)));
                n.padding = text_padding(common);
            }
            Element::Image { fit, .. } => {
                let natural = if n.width.is_some() && n.height.is_some() { None } else { self.natural_size(f, el) };
                n.content = Content::Image { natural, stretch: scale(*fit) };
            }
            Element::Rating { .. } => {
                let h = n.height.or(n.width.map(|w| w / 5.0)).unwrap_or(0.0);
                n.content = Content::Fixed([h * 5.0, h]);
            }
            _ => n.content = Content::Fixed([n.width.unwrap_or(0.0), n.height.unwrap_or(0.0)]),
        }
        n
    }

    /// A picture's own size: its texture at the medium size class (what a self-sizing picture
    /// is laid out at, whatever size class its drawn copy asks for), in points. None until
    /// that texture is ready.
    fn natural_size(&mut self, f: &mut Frame, el: &Element) -> Option<[f32; 2]> {
        let Element::Image { common, path, .. } = el else {
            return None;
        };
        let (first, rest) = path.split();
        let adjust = picture_adjust(common);
        let b = f.base;
        let file = self.pick_image_adjusted(f.theme, f.images, &b, first, rest, ImgSize::Medium, adjust)?;
        let size = f.images.get_adjusted(&file, ImgSize::Medium, adjust)?.size_vec2() / f.ppp;
        Some([size.x, size.y])
    }

    fn paint_piece(&mut self, f: &mut Frame, p: &Piece, at: Vec2) {
        if !f.base.visible(p.el.common()) {
            return;
        }
        let screen = std::mem::replace(&mut f.screen, p.frame.translate(at));
        self.draw_element(f, p.key, &p.el, false);
        f.screen = screen;
    }
}

/// The leaves of a laid-out tree in paint order: within a box, by `z`, file order among equals
/// (as a view's own elements, `Prepared::order`). A leaf under one point either way is left
/// out: there is nothing to see.
fn pieces(n: &BoxNode, out: &mut Vec<Piece>) {
    if n.vis == Vis::Collapsed {
        return;
    }
    match n.data.el {
        None | Some(Element::Box { .. } | Element::Scroll { .. }) => {
            let z = |k: &&BoxNode| k.data.el.map_or(0.0, |e| e.common().z);
            let mut kids: Vec<&BoxNode> = n.children.iter().collect();
            kids.sort_by_key(|k| k.data.index);
            kids.sort_by(|a, b| z(a).partial_cmp(&z(b)).unwrap_or(std::cmp::Ordering::Equal));
            for k in kids {
                pieces(k, out);
            }
        }
        Some(el) => {
            let rect = egui_rect(n.rect);
            if rect.width() >= 1.0 && rect.height() >= 1.0 {
                let (el, frame) = points::place(el, rect);
                out.push(Piece { key: n.data.key, el, frame });
            }
        }
    }
}

fn egui_rect(r: engine::Rect) -> Rect {
    Rect::from_min_size(pos2(r.x, r.y), vec2(r.w, r.h))
}

/// The engine panel for a box's `layout`, with its `gap`. A dock box lays its `fill` child out
/// last, and when no child says `fill` the last child takes the rest; a child that names no
/// edge is pinned left.
fn lay_out_as(n: &mut BoxNode, keys: &BoxKeys) {
    let g = keys.gap.as_ref().map_or(0.0, |g| finite(g.get()).max(0.0));
    n.gap = [g, g];
    let horizontal = keys.direction == Some(Direction::Horizontal);
    n.panel = match keys.layout {
        BoxLayout::Stack => Panel::Stack { horizontal },
        BoxLayout::Dock => {
            for ch in &mut n.children {
                ch.dock = match ch.data.el.and_then(|e| e.common().dock) {
                    Some(Dock::Top) => engine::Dock::Top,
                    Some(Dock::Right) => engine::Dock::Right,
                    Some(Dock::Bottom) => engine::Dock::Bottom,
                    Some(Dock::Left | Dock::Fill) | None => engine::Dock::Left,
                };
            }
            let fills = |ch: &BoxNode| ch.data.el.is_some_and(|e| e.common().dock == Some(Dock::Fill));
            if let Some(i) = n.children.iter().rposition(fills) {
                let fill = n.children.remove(i);
                n.children.push(fill);
            }
            Panel::Dock { fill_last: true }
        }
        _ => Panel::Single,
    };
}

/// The keys that place an element in its box.
fn place_keys(n: &mut BoxNode, c: &Common) {
    n.margin = sides(c.margin.as_ref());
    n.width = c.width.as_ref().and_then(points_of);
    n.height = c.height.as_ref().and_then(points_of);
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

/// A size given as a number of points.
fn points_of(l: &Length) -> Option<f32> {
    match l {
        Length::Fixed(v) if v.is_finite() && *v >= 0.0 => Some(*v),
        _ => None,
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn sides(s: Option<&Sides>) -> [f32; 4] {
    s.map_or([0.0; 4], |s| s.to_array().map(finite))
}

/// A text's padding as `draw_text` applies it: the left on both sides, the top above and below.
fn text_padding(c: &Common) -> [f32; 4] {
    let [left, top, ..] = sides(c.padding.as_ref());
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
/// keys, font size floor and line cut. Like the controller stack's `measure_text`, it adds
/// half a point to the width and 1/64 point to the height, so the copy drawn in the measured
/// box neither wraps nor loses a row that the measurement didn't.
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
            ..TextStyle::default()
        };
        let family = self.fonts.family(self.theme, t.family.as_deref());
        let wrap_width = max_w.is_finite().then_some(max_w);
        let g = layout(self.painter, &t.text, family, t.size.max(4.0), Color32::WHITE, &style, wrap_width, t.max_lines);
        [g.size().x + 0.5, g.size().y + 1.0 / 64.0]
    }
}

#[cfg(test)]
mod tests;
