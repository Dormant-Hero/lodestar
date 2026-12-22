//! Picture tiles to choose from (a picture over its name, the chosen one framed), as Settings →
//! Appearance → App icon shows them.

use super::Pal;
use egui::{Color32, Sense, TextureHandle, Ui};

/// Thumbnail size (points) and tile size.
pub(super) const THUMB: f32 = 48.0;
const TILE: egui::Vec2 = egui::vec2(96.0, 84.0);

/// One tile: the icon (or a plus for "Your own image…") over its name; the chosen one framed
/// in the accent colour.
pub(super) fn tile(ui: &mut Ui, pal: &Pal, tex: Option<&TextureHandle>, name: &str, chosen: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(TILE, Sense::click());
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
    let img = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 8.0 + THUMB / 2.0),
        egui::vec2(THUMB, THUMB),
    );
    match tex {
        Some(t) => {
            p.image(t.id(), img, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            p.rect_stroke(img.shrink(4.0), 10.0, egui::Stroke::new(1.5, pal.dim), egui::StrokeKind::Inside);
            p.text(img.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(26.0), pal.dim);
        }
    }
    let color = if chosen { pal.text } else { pal.dim };
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 6.0),
        egui::Align2::CENTER_BOTTOM,
        name,
        egui::FontId::proportional(12.0),
        color,
    );
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
