//! Picture tiles to choose from (a picture over its name, the chosen one framed), as Settings →
//! Appearance → App icon and the gamer card's choosers show them.

use super::Pal;
use crate::theme::render::draw::layout_line;
use egui::{Color32, Painter, Rect, Sense, TextureHandle, Ui, Vec2, pos2, vec2};

/// Thumbnail size (points) and tile size.
pub(super) const THUMB: f32 = 48.0;
const TILE: Vec2 = vec2(96.0, 84.0);

/// One tile: the icon (or a plus for "Your own image…") over its name; the chosen one framed
/// in the accent colour.
pub(super) fn tile(ui: &mut Ui, pal: &Pal, tex: Option<&TextureHandle>, name: &str, chosen: bool) -> egui::Response {
    picture_tile(ui, pal, TILE, vec2(THUMB, THUMB), name, chosen, |p, img| match tex {
        Some(t) => {
            p.image(t.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => plus(p, img, pal),
    })
}

/// A tile `size` big whose `picture` (its size) `paint` draws, only while the tile is on screen.
/// A name too long for the tile ends in "…".
pub(super) fn picture_tile(
    ui: &mut Ui,
    pal: &Pal,
    size: Vec2,
    picture: Vec2,
    name: &str,
    chosen: bool,
    paint: impl FnOnce(&Painter, Rect),
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if chosen {
            pal.sel_bg
        } else if r.hovered() {
            pal.hover
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if chosen { egui::Stroke::new(2.0, pal.accent) } else { egui::Stroke::new(1.0, pal.border) };
        p.rect(rect.shrink(1.0), 8.0, fill, stroke, egui::StrokeKind::Inside);
        let img = Rect::from_center_size(pos2(rect.center().x, rect.top() + 8.0 + picture.y / 2.0), picture);
        paint(p, img);
        let color = if chosen { pal.text } else { pal.dim };
        let g = layout_line(p, name, egui::FontId::proportional(12.0), color, size.x - 12.0);
        p.galley(pos2(rect.center().x - g.size().x / 2.0, rect.bottom() - 6.0 - g.size().y), g, color);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A framed plus where a picture of the player's would be.
pub(super) fn plus(p: &Painter, img: Rect, pal: &Pal) {
    p.rect_stroke(img.shrink(4.0), 10.0, egui::Stroke::new(1.5, pal.dim), egui::StrokeKind::Inside);
    p.text(img.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(26.0), pal.dim);
}
