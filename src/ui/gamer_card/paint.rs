//! Drawing the gamer card: one fixed layout in a 1200 × 640 design space scaled to the rect,
//! over the style's art. The emblem, tier badges and rarity gems are Lodestar's own shapes:
//! stars and compass roses (a lodestar is the star you steer by), drawn as meshes with a
//! one-pixel soft edge, or one of the illustrated icon sets (`icons`).

use super::icons::{self, IconSet, Mark, Slot};
use super::{Model, Palette, previews};
use crate::achievements::card::{Grade, Tier};
use crate::theme::render::draw::layout_line;
use egui::epaint::{Mesh, RectShape};
use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The design space.
pub const W: f32 = 1200.0;
pub const H: f32 = 640.0;
/// Width over height.
pub const ASPECT: f32 = W / H;

/// The card's fonts (the desktop's or the controller theme's).
#[derive(Clone)]
pub struct Fonts {
    pub regular: FontFamily,
    pub bold: FontFamily,
}

/// What lies under the card's drawing.
pub enum Backdrop {
    /// A style's art or a picture, cropped to fill the card (uv: the part shown).
    Texture(egui::TextureId, Rect),
    /// Nothing loaded (yet): the palette's own night colours.
    Plain,
}

// Colours of metals and cut stones rather than bright paint: muted, a little deep, still apart
// from each other on the card's dark backdrops.

/// The level emblem's colour: garnet at first, then copper, gold, emerald, and the deep stones
/// past level 100 (never white: a pale badge looks unpainted).
pub fn level_colour(level: u32) -> Color32 {
    match level {
        0..=9 => Color32::from_rgb(0xc4, 0x5e, 0x4c),
        10..=24 => Color32::from_rgb(0xc8, 0x82, 0x47),
        25..=49 => Color32::from_rgb(0xd6, 0xb0, 0x5c),
        50..=99 => Color32::from_rgb(0x4f, 0xae, 0x86),
        100..=199 => Color32::from_rgb(0x62, 0x8a, 0xcc),
        _ => Color32::from_rgb(0x98, 0x76, 0xcf),
    }
}

/// Pewter, patina, moss, sapphire, amethyst, old gold.
pub fn tier_colour(t: Tier) -> Color32 {
    match t {
        Tier::Rookie => Color32::from_rgb(0x8e, 0x95, 0xa3),
        Tier::Apprentice => Color32::from_rgb(0x52, 0x9c, 0x8e),
        Tier::Journeyman => Color32::from_rgb(0x7a, 0x9e, 0x52),
        Tier::Expert => Color32::from_rgb(0x52, 0x82, 0xc4),
        Tier::Master => Color32::from_rgb(0x8f, 0x69, 0xc4),
        Tier::Grandmaster => Color32::from_rgb(0xd8, 0xb2, 0x62),
    }
}

/// Quartz, jade, sapphire, amethyst, amber.
pub fn grade_colour(g: Grade) -> Color32 {
    match g {
        Grade::Common => Color32::from_rgb(0xa0, 0xa7, 0xb5),
        Grade::Uncommon => Color32::from_rgb(0x4f, 0xa6, 0x9c),
        Grade::Rare => Color32::from_rgb(0x55, 0x78, 0xcc),
        Grade::VeryRare => Color32::from_rgb(0x93, 0x66, 0xcc),
        Grade::Legendary => Color32::from_rgb(0xd9, 0x86, 0x44),
    }
}

fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

/// A filled star-shaped outline (every corner seen from `c`) as a fan with a soft edge one
/// physical pixel wide, the way egui smooths its own shapes (as `widgets::star`).
pub fn fan(c: Pos2, pts: &[Pos2], fill: Color32, feather: f32) -> Mesh {
    let n = pts.len();
    let mut m = Mesh::default();
    if n < 3 {
        return m;
    }
    // Clockwise on screen: the outward normal of a→b is (d.y, −d.x).
    let normal = |a: Pos2, b: Pos2| {
        let d = (b - a).normalized();
        vec2(d.y, -d.x)
    };
    m.colored_vertex(c, fill);
    for k in 0..n {
        let (prev, p, next) = (pts[(k + n - 1) % n], pts[k], pts[(k + 1) % n]);
        let (n0, n1) = (normal(prev, p), normal(p, next));
        let miter = (n0 + n1) / (1.0 + n0.dot(n1)).max(0.05);
        m.colored_vertex(p - miter * feather / 2.0, fill);
        m.colored_vertex(p + miter * feather / 2.0, Color32::TRANSPARENT);
    }
    for k in 0..n as u32 {
        let n = n as u32;
        let (inner, outer) = (1 + 2 * k, 2 + 2 * k);
        let (next_inner, next_outer) = (1 + 2 * ((k + 1) % n), 2 + 2 * ((k + 1) % n));
        m.add_triangle(0, inner, next_inner);
        m.add_triangle(inner, outer, next_outer);
        m.add_triangle(inner, next_outer, next_inner);
    }
    m
}

/// The corners of an `n`-pointed star: points at `ro`, inner corners at `ri`, clockwise on
/// screen from the top (turned by `turn` radians).
pub fn star_points(c: Pos2, n: usize, ro: f32, ri: f32, turn: f32) -> Vec<Pos2> {
    (0..2 * n)
        .map(|k| {
            let r = if k % 2 == 0 { ro } else { ri };
            let a = -FRAC_PI_2 + turn + k as f32 * PI / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

fn star(p: &Painter, c: Pos2, n: usize, ro: f32, ri: f32, fill: Color32) {
    let feather = 1.0 / p.pixels_per_point();
    p.add(Shape::mesh(fan(c, &star_points(c, n, ro, ri, 0.0), fill, feather)));
}

/// A star cut like the gems: its right side in shade.
fn cut_star(p: &Painter, c: Pos2, n: usize, ro: f32, ri: f32, fill: Color32) {
    let feather = 1.0 / p.pixels_per_point();
    let pts = star_points(c, n, ro, ri, 0.0);
    p.add(Shape::mesh(fan(c, &pts, fill, feather)));
    // From the top point round to the corner straight below: the right half.
    let shade = Color32::from_black_alpha((fill.a() as f32 * 0.3) as u8);
    p.add(Shape::mesh(fan(c, &pts[..=n], shade, feather)));
}

/// A disc shaded from `top` to `bottom`, with a soft edge.
fn shaded_disc(p: &Painter, c: Pos2, r: f32, top: Color32, bottom: Color32) {
    let feather = 1.0 / p.pixels_per_point();
    let at = |y: f32| top.lerp_to_gamma(bottom, ((y - (c.y - r)) / (2.0 * r)).clamp(0.0, 1.0));
    let n = ((r * p.pixels_per_point()).sqrt() * 8.0).clamp(24.0, 128.0) as u32;
    let mut m = Mesh::default();
    m.colored_vertex(c, at(c.y));
    for k in 0..n {
        let a = k as f32 / n as f32 * TAU;
        let d = vec2(a.cos(), a.sin());
        let inner = c + d * (r - feather / 2.0);
        m.colored_vertex(inner, at(inner.y));
        m.colored_vertex(c + d * (r + feather / 2.0), Color32::TRANSPARENT);
    }
    for k in 0..n {
        let (i, o, ni, no) = (1 + 2 * k, 2 + 2 * k, 1 + 2 * ((k + 1) % n), 2 + 2 * ((k + 1) % n));
        m.add_triangle(0, i, ni);
        m.add_triangle(i, o, no);
        m.add_triangle(i, no, ni);
    }
    p.add(Shape::mesh(m));
}

/// The stars' level badge: a cut star in the level's colour behind a gold-rimmed enamel face
/// lit in that colour, with a glowing ring (like the illustrated sets' badges).
fn star_medallion(p: &Painter, c: Pos2, r: f32, col: Color32) {
    star(p, c, 8, r * 1.02, r * 0.66, fade(col, 0.3));
    cut_star(p, c, 5, r, r * 0.55, col);
    let face = r * 0.5;
    let dark = Color32::from_rgb(0x14, 0x0f, 0x0b);
    shaded_disc(p, c, face * 1.2 + 1.0, dark, dark);
    let (gold_l, gold, gold_d) =
        (Color32::from_rgb(0xff, 0xe9, 0xa8), Color32::from_rgb(0xe0, 0xb4, 0x4a), Color32::from_rgb(0x9b, 0x6a, 0x1d));
    shaded_disc(p, c, face * 1.2, gold_l, gold.lerp_to_gamma(gold_d, 0.6));
    shaded_disc(p, c, face, col.lerp_to_gamma(Color32::BLACK, 0.5), Color32::from_rgb(0x08, 0x07, 0x0c));
    let ring = face * 0.86;
    p.circle_stroke(c, ring, Stroke::new(face * 0.2, fade(col, 0.18)));
    p.circle_stroke(c, ring, Stroke::new(face * 0.1, fade(col, 0.45)));
    p.circle_stroke(c, ring, Stroke::new((face * 0.045).max(1.0), col.lerp_to_gamma(Color32::WHITE, 0.45)));
    arc(p, c, face * 0.66, -PI * 0.8, -PI * 0.2, Stroke::new(face * 0.07, Color32::from_white_alpha(34)));
}

/// A diamond gem, cut: its right side in shade, a lighter facet at the top.
pub fn gem(p: &Painter, c: Pos2, h: f32, fill: Color32) {
    let feather = 1.0 / p.pixels_per_point();
    let w = h * 0.62;
    let pts = [c - vec2(0.0, h), c + vec2(w, 0.0), c + vec2(0.0, h), c - vec2(w, 0.0)];
    p.add(Shape::mesh(fan(c, &pts, fill, feather)));
    let shade = Color32::from_black_alpha((fill.a() as f32 * 0.3) as u8);
    p.add(Shape::convex_polygon(vec![c - vec2(0.0, h), c + vec2(w, 0.0), c + vec2(0.0, h)], shade, Stroke::NONE));
    let light = Color32::from_white_alpha(70);
    let facet = [c - vec2(0.0, h), c + vec2(w * 0.35, -h * 0.1), c - vec2(w * 0.45, h * 0.05)];
    p.add(Shape::convex_polygon(facet.to_vec(), light, Stroke::NONE));
}

/// An arc of a circle as a line.
fn arc(p: &Painter, c: Pos2, r: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = ((to - from).abs() / TAU * 120.0).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(Shape::line(pts, stroke));
}

/// The icon set's picture for `mark`, `size` across: false when the set has none for it (the
/// star or gem is drawn instead). A picture still loading counts as drawn (nothing shows).
fn picture(p: &Painter, set: &IconSet, mark: Mark, c: Pos2, size: f32, colour: Color32, alpha: f32) -> bool {
    match set {
        IconSet::Stars => false,
        IconSet::Drawn(_) | IconSet::Preview(_) if matches!(mark, Mark::Grade(_)) => false,
        IconSet::Drawn(b) => {
            icons::draw_builtin(p, *b, mark, c, size, colour, alpha);
            true
        }
        IconSet::Preview(b) => {
            if let Some(t) = icons::drawn_px(size, p.pixels_per_point())
                .and_then(|px| previews::icon(p.ctx(), *b, mark.slot(), colour, px))
            {
                icons::image(p, &t, c, size, alpha);
            }
            true
        }
        IconSet::Own(_) => match set.own(mark) {
            Some(Slot::Ready(t)) => {
                icons::image(p, t, c, size, alpha);
                true
            }
            Some(Slot::Loading) => true,
            _ => false,
        },
    }
}

/// A rarity grade's mark, `h` high: a gem in the grade's colour (or the icon set's picture).
pub fn rarity_mark(p: &Painter, set: &IconSet, c: Pos2, h: f32, g: Grade, alpha: f32) {
    if !picture(p, set, Mark::Grade(g), c, h * 2.0, grade_colour(g), alpha) {
        gem(p, c, h, fade(grade_colour(g), alpha));
    }
}

/// A tier's badge, about `r` in radius: a compass-rose family, more points the higher the tier
/// (or the icon set's picture).
pub fn tier_badge(p: &Painter, set: &IconSet, c: Pos2, r: f32, t: Tier, ink: Color32, alpha: f32) {
    if picture(p, set, Mark::Tier(t), c, r * 2.3, tier_colour(t), alpha) {
        return;
    }
    let col = fade(tier_colour(t), alpha);
    match t {
        Tier::Rookie => {
            p.circle_stroke(c, r * 0.72, Stroke::new(r * 0.13, col));
            p.circle_filled(c, r * 0.3, col);
        }
        Tier::Apprentice => cut_star(p, c, 4, r, r * 0.4, col),
        Tier::Journeyman => cut_star(p, c, 5, r, r * 0.45, col),
        Tier::Expert => cut_star(p, c, 6, r, r * 0.5, col),
        Tier::Master => {
            cut_star(p, c, 8, r, r * 0.42, col);
            p.circle_filled(c, r * 0.16, fade(ink, alpha));
        }
        Tier::Grandmaster => {
            p.circle_filled(c, r * 1.18, fade(col, 0.16));
            p.circle_stroke(c, r * 1.06, Stroke::new(r * 0.09, col));
            cut_star(p, c, 8, r * 0.9, r * 0.36, col);
            p.circle_filled(c, r * 0.16, fade(ink, alpha));
        }
    }
}

/// The level emblem: a star (or the icon set's emblem) in the level's colour, and a ring
/// showing the way to the next level.
#[allow(clippy::too_many_arguments)]
pub fn emblem(p: &Painter, set: &IconSet, c: Pos2, r: f32, level: u32, fraction: f32, pal: &Palette, font: FontFamily) {
    let col = level_colour(level);
    let ring = r * 1.22;
    let width = r * 0.1;
    if level >= 500 {
        // A halo in every star colour.
        for k in 0..36 {
            let a = k as f32 / 36.0 * TAU;
            let tone = [100, 200, 25, 10, 1, 50][k % 6];
            arc(
                p,
                c,
                ring + width * 1.6,
                a,
                a + TAU / 36.0 + 0.01,
                Stroke::new(width * 0.6, fade(level_colour(tone), 0.8)),
            );
        }
    }
    p.circle_stroke(c, ring, Stroke::new(width, fade(pal.text, 0.16)));
    if fraction > 0.0 {
        arc(p, c, ring, -FRAC_PI_2, -FRAC_PI_2 + fraction.min(1.0) * TAU, Stroke::new(width, col));
    }
    level_badge(p, set, c, r, level, font);
}

/// The level's badge alone, its number in the middle: the emblem without its ring.
pub fn level_badge(p: &Painter, set: &IconSet, c: Pos2, r: f32, level: u32, font: FontFamily) {
    let col = level_colour(level);
    let drawn = picture(p, set, Mark::Level, c, r * 2.25, col, 1.0);
    if !drawn {
        star_medallion(p, c, r, col);
    }
    let text = level.to_string();
    let size = match text.len() {
        0..=2 => r * 0.5,
        3 => r * 0.42,
        _ => r * 0.32,
    };
    let font = FontId::new(size, font);
    let ink = Color32::from_rgb(0x1a, 0x14, 0x08);
    // On a badge's dark enamel, a light tint of the level's colour; on a player's picture (any
    // colours), white. Both with a dark edge, readable on light or dark.
    let light = match set {
        IconSet::Own(_) if drawn => Color32::WHITE,
        _ => col.lerp_to_gamma(Color32::WHITE, 0.8),
    };
    let drop = if drawn { set.number_drop() } else { IconSet::Stars.number_drop() };
    let at = c + vec2(0.0, r * drop);
    let e = (size * 0.06).max(1.0);
    for d in [vec2(-e, 0.0), vec2(e, 0.0), vec2(0.0, -e), vec2(0.0, e)] {
        number(p, at + d, &text, font.clone(), ink);
    }
    number(p, at, &text, font, light);
}

/// `text` with its digits' own outline centred on `at` (a line of text has room above and below
/// its digits, so centring the line would leave them off the badge's middle).
fn number(p: &Painter, at: Pos2, text: &str, font: FontId, colour: Color32) {
    let g = p.layout_no_wrap(text.to_owned(), font, colour);
    let ink = g
        .rows
        .iter()
        .flat_map(|r| {
            r.row
                .glyphs
                .iter()
                .map(move |gl| Rect::from_min_size(r.pos + gl.pos.to_vec2() + gl.uv_rect.offset, gl.uv_rect.size))
        })
        .fold(Rect::NOTHING, |a, b| a.union(b));
    let ink = if ink.is_positive() { ink } else { g.rect };
    p.galley(at - ink.center().to_vec2(), g, colour);
}

/// The level's small mark (the controller chip), `size` across, centred at `c`.
pub fn level_mark(p: &Painter, set: &IconSet, c: Pos2, size: f32, level: u32) {
    let col = level_colour(level);
    if !picture(p, set, Mark::Chip, c, size * 1.1, col, 1.0) {
        cut_star(p, c, 5, size / 2.0, size / 4.2, col);
    }
}

/// Paint the whole card into `rect` (which should be `ASPECT` wide).
#[allow(clippy::too_many_arguments)]
pub fn paint(
    p: &Painter,
    rect: Rect,
    m: &Model,
    pal: &Palette,
    back: &Backdrop,
    frame: Option<egui::TextureId>,
    f: &Fonts,
    icons: &IconSet,
) {
    let s = rect.width() / W;
    let at = |x: f32, y: f32| rect.min + vec2(x * s, y * s);
    let r_card = CornerRadius::same((22.0 * s).round().clamp(0.0, 255.0) as u8);
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    // Art.
    match back {
        Backdrop::Texture(id, uv) => {
            p.add(RectShape::filled(rect, r_card, Color32::WHITE).with_texture(*id, *uv));
        }
        Backdrop::Plain => {
            p.rect_filled(rect, r_card, pal.base);
        }
    }
    // Washes behind the text, light enough for the art to show; the text has a soft shadow.
    let panel_r = CornerRadius::same((18.0 * s).round().clamp(0.0, 255.0) as u8);
    let panel = fade(pal.panel, 0.78);
    p.circle_filled(at(200.0, 235.0), 150.0 * s, fade(pal.panel, 0.45));
    p.rect_filled(Rect::from_min_max(at(370.0, 48.0), at(1172.0, 352.0)), panel_r, panel);
    p.rect_filled(Rect::from_min_max(at(28.0, 380.0), at(770.0, 592.0)), panel_r, panel);
    p.rect_filled(Rect::from_min_max(at(786.0, 380.0), at(1172.0, 592.0)), panel_r, panel);
    let font = |size: f32| FontId::new(size * s, f.regular.clone());
    let bold = |size: f32| FontId::new(size * s, f.bold.clone());
    let off = vec2(1.5 * s, 2.0 * s).max(vec2(1.0, 1.0));
    let shade = fade(pal.ink, 0.55);
    let text = |pos: Pos2, align: Align2, t: &str, font: FontId, c: Color32| {
        p.text(pos + off, align, t, font.clone(), fade(shade, c.a() as f32 / 255.0));
        p.text(pos, align, t, font, c);
    };
    let line = |pos: Pos2, t: &str, font: FontId, c: Color32, w: f32| {
        p.galley(pos + off, layout_line(&p, t, font.clone(), shade, w), shade);
        p.galley(pos, layout_line(&p, t, font, c, w), c);
    };
    // Emblem.
    emblem(&p, icons, at(200.0, 235.0), 118.0 * s, m.level, m.fraction, pal, f.bold.clone());
    // Name and level.
    line(at(392.0, 66.0), &m.name, bold(56.0), pal.text, 760.0 * s);
    text(at(394.0, 150.0), Align2::LEFT_TOP, &m.level_line, font(26.0), pal.dim);
    let bar = Rect::from_min_max(at(394.0, 196.0), at(1148.0, 208.0));
    p.rect_filled(bar, CornerRadius::same((6.0 * s) as u8), fade(pal.ink, 0.45));
    p.rect_filled(bar, CornerRadius::same((6.0 * s) as u8), fade(pal.text, 0.16));
    let mut fill = bar;
    fill.set_width((bar.width() * m.fraction).max(bar.height().min(bar.width() * m.fraction.min(1.0) * 50.0)));
    if m.fraction > 0.0 {
        p.rect_filled(fill, CornerRadius::same((6.0 * s) as u8), level_colour(m.level));
    }
    text(at(1148.0, 216.0), Align2::RIGHT_TOP, &m.to_next, font(19.0), pal.dim);
    // Facts.
    let cols = [394.0, 590.0, 760.0, 940.0];
    for (k, (label, value)) in m.facts.iter().enumerate() {
        text(at(cols[k], 256.0), Align2::LEFT_TOP, label, font(19.0), pal.dim);
        text(at(cols[k], 282.0), Align2::LEFT_TOP, value, bold(38.0), pal.text);
    }
    text(at(cols[3], 256.0), Align2::LEFT_TOP, "Rarest award", font(19.0), pal.dim);
    match &m.rarest {
        Some((name, sub)) => {
            line(at(cols[3], 284.0), name, bold(24.0), pal.text, 212.0 * s);
            line(at(cols[3], 316.0), sub, font(17.0), pal.accent, 212.0 * s);
        }
        None => text(at(cols[3], 284.0), Align2::LEFT_TOP, "—", bold(24.0), pal.dim),
    }
    // Tiers.
    text(at(56.0, 394.0), Align2::LEFT_TOP, "Games by tier", font(17.0), pal.dim);
    for (k, t) in Tier::ALL.iter().enumerate() {
        let x = 100.0 + k as f32 * 116.0;
        let n = m.tiers[k];
        let alpha = if n > 0 { 1.0 } else { 0.35 };
        tier_badge(&p, icons, at(x, 462.0), 30.0 * s, *t, pal.ink, alpha);
        text(at(x, 506.0), Align2::CENTER_TOP, t.label(), font(16.0), fade(pal.dim, alpha.max(0.6)));
        text(at(x, 530.0), Align2::CENTER_TOP, &grouped(u64::from(n)), bold(30.0), fade(pal.text, alpha.max(0.6)));
    }
    // Rarity grades.
    text(at(808.0, 394.0), Align2::LEFT_TOP, "Achievements by rarity", font(17.0), pal.dim);
    for (k, g) in Grade::ALL.iter().enumerate() {
        let x = 836.0 + k as f32 * 74.0;
        let n = m.grades[k];
        let alpha = if n > 0 { 1.0 } else { 0.35 };
        rarity_mark(&p, icons, at(x, 462.0), 30.0 * s, *g, alpha);
        text(at(x, 506.0), Align2::CENTER_TOP, &grouped(u64::from(n)), bold(28.0), fade(pal.text, alpha.max(0.6)));
        let label = match g {
            Grade::VeryRare => "Very rare",
            g => g.label(),
        };
        text(at(x, 544.0), Align2::CENTER_TOP, label, font(14.0), fade(pal.dim, alpha.max(0.6)));
    }
    // Footer (clear of the frames' borders).
    text(at(96.0, 598.0), Align2::LEFT_TOP, "LODESTAR  ·  GAMER CARD", font(14.0), fade(pal.dim, 0.85));
    text(at(1156.0, 598.0), Align2::RIGHT_TOP, &m.date, font(14.0), fade(pal.dim, 0.85));
    if let Some(id) = frame {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.add(RectShape::filled(rect, r_card, Color32::WHITE).with_texture(id, uv));
    }
    p.rect_stroke(rect, r_card, Stroke::new((1.5 * s).max(1.0), fade(pal.text, 0.12)), StrokeKind::Inside);
}

/// A look in small, to choose from (`rect`: `ASPECT` wide): its art, its colours as bars where
/// the card has its name, points and progress, and the level badge. The card's own text would
/// be too small to read.
pub fn miniature(p: &Painter, rect: Rect, pal: &Palette, back: &Backdrop, icons: &IconSet, level: u32, f: &Fonts) {
    let s = rect.width() / W;
    let at = |x: f32, y: f32| rect.min + vec2(x * s, y * s);
    let round = |r: f32| CornerRadius::same((r * s).round().clamp(0.0, 255.0) as u8);
    let corner = CornerRadius::same(6);
    match back {
        Backdrop::Texture(id, uv) => {
            p.add(RectShape::filled(rect, corner, Color32::WHITE).with_texture(*id, *uv));
        }
        Backdrop::Plain => {
            p.rect_filled(rect, corner, pal.base);
        }
    }
    p.rect_filled(Rect::from_min_max(at(430.0, 170.0), at(1110.0, 470.0)), round(36.0), fade(pal.panel, 0.78));
    let bar = |x0: f32, x1: f32, y: f32, h: f32, c: Color32| {
        p.rect_filled(Rect::from_min_max(at(x0, y), at(x1, y + h)), round(h / 2.0), c);
    };
    bar(490.0, 930.0, 222.0, 56.0, pal.text);
    bar(490.0, 780.0, 312.0, 36.0, pal.dim);
    bar(490.0, 1050.0, 388.0, 28.0, fade(pal.text, 0.2));
    bar(490.0, 850.0, 388.0, 28.0, pal.accent);
    level_badge(p, icons, at(230.0, 320.0), 170.0 * s, level, f.bold.clone());
}

/// "13 480" (thousands grouped by a space).
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// The part of a `tw` × `th` picture that fills a card without stretching (centred).
pub fn cover_uv(tw: f32, th: f32) -> Rect {
    if tw <= 0.0 || th <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let a = tw / th;
    if a > ASPECT {
        let w = ASPECT / a;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = a / ASPECT;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1 000");
        assert_eq!(grouped(13_480), "13 480");
        assert_eq!(grouped(1_234_567), "1 234 567");
    }

    #[test]
    fn a_picture_fills_the_card_cropped_never_stretched() {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        assert_eq!(cover_uv(1200.0, 640.0), full);
        // A wide picture loses its sides, a tall one its top and bottom, centred.
        let wide = cover_uv(2400.0, 640.0);
        assert!((wide.width() - 0.5).abs() < 1e-5 && (wide.center().x - 0.5).abs() < 1e-5 && wide.height() == 1.0);
        let tall = cover_uv(600.0, 640.0);
        assert!(tall.width() == 1.0 && (tall.height() - 0.5).abs() < 1e-5 && (tall.center().y - 0.5).abs() < 1e-5);
        assert_eq!(cover_uv(0.0, 10.0), full);
    }

    #[test]
    fn the_emblem_warms_up_as_the_level_climbs() {
        let order = [1, 10, 25, 50, 100, 200, 5000];
        let colours: Vec<Color32> = order.iter().map(|l| level_colour(*l)).collect();
        for w in colours.windows(2).take(5) {
            assert_ne!(w[0], w[1]);
        }
        assert_eq!(level_colour(9), level_colour(1));
        assert_eq!(level_colour(5000), level_colour(200), "the colour holds; the halo shows the rest");
    }

    #[test]
    fn a_fan_has_a_soft_rim_around_every_corner() {
        let c = pos2(10.0, 10.0);
        let pts = star_points(c, 5, 8.0, 4.0, 0.0);
        let m = fan(c, &pts, Color32::WHITE, 1.0);
        assert_eq!(m.vertices.len(), 1 + 2 * pts.len());
        assert_eq!(m.indices.len(), 3 * 3 * pts.len());
        assert!(m.vertices.iter().skip(2).step_by(2).all(|v| v.color == Color32::TRANSPARENT));
    }
}
