//! Add-on icons: the PNG or SVG an add-on's manifest names, drawn in its own colours for the
//! add-on's card, its row in Settings → Libraries, its entry in the Sources filter and its games
//! (grid caption, list, game page, controller menu). Rendered once per (file, pixel size) and
//! kept as a texture; a file that is gone or can't be read paints nothing, so callers fall back
//! to the generic shape (`platform_icons`).

use egui::{Color32, Context, Painter, Rect, TextureHandle, pos2, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Textures by (file, pixel size); `None` remembers a file that didn't render (looked at again
/// when its change time moves).
#[derive(Clone, Default)]
struct Cache(HashMap<(PathBuf, u32), Entry>);

#[derive(Clone)]
struct Entry {
    modified: Option<std::time::SystemTime>,
    tex: Option<TextureHandle>,
}

fn cache_id() -> egui::Id {
    egui::Id::unique("ls_addon_icons")
}

/// Largest file read (the manifest check allows 512 KB; a file swapped later is read up to this).
const MAX_BYTES: u64 = 2 << 20;

/// Decode `path` into a `px` × `px` picture (PNG or SVG), centred and kept in proportion.
pub(crate) fn rasterize(path: &Path, px: u32) -> Option<egui::ColorImage> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if crate::addons::manifest::is_png_or_svg(&bytes[..bytes.len().min(512)]) && !bytes.starts_with(b"\x89PNG") {
        return rasterize_svg(&bytes, px);
    }
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let scale = px as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let small = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3).to_rgba8();
    let mut out = egui::ColorImage::new([px as usize, px as usize], vec![Color32::TRANSPARENT; (px * px) as usize]);
    let (ox, oy) = ((px - nw) / 2, (px - nh) / 2);
    for (x, y, p) in small.enumerate_pixels() {
        let [r, g, b, a] = p.0;
        out.pixels[((y + oy) * px + x + ox) as usize] = Color32::from_rgba_unmultiplied(r, g, b, a);
    }
    Some(out)
}

fn rasterize_svg(bytes: &[u8], px: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    // An icon draws only itself: an <image> naming a file elsewhere (or a device) is never read.
    let mut opts = usvg::Options::default();
    opts.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_data(bytes, &opts).ok()?;
    let s = tree.size();
    let scale = px as f32 / s.width().max(s.height()).max(1.0);
    let (w, h) = (s.width() * scale, s.height() * scale);
    let mut pm = tiny_skia::Pixmap::new(px, px)?;
    let t = tiny_skia::Transform::from_scale(scale, scale).post_translate((px as f32 - w) / 2.0, (px as f32 - h) / 2.0);
    resvg::render(&tree, t, &mut pm.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pm.data()))
}

/// The texture of `path` at `px` pixels (rounded up to a multiple of 4), None when it can't be
/// read as a PNG or SVG.
pub fn texture(ctx: &Context, path: &Path, px: u32) -> Option<TextureHandle> {
    let px = px.clamp(8, 512).div_ceil(4) * 4;
    let key = (path.to_path_buf(), px);
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let hit = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(cache_id()).0.get(&key).cloned());
    if let Some(e) = hit
        && e.modified == modified
    {
        return e.tex;
    }
    let tex = rasterize(path, px).map(|img| {
        ctx.load_texture(format!("ls_addon_icon_{}_{px}", path.display()), img, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Cache>(cache_id()).0.insert(key, Entry { modified, tex: tex.clone() });
    });
    tex
}

/// Paint `path` into the square centred in `rect`, in its own colours (`alpha` 255 = as is).
/// Returns false when nothing was painted (the caller draws its fallback).
pub fn paint(p: &Painter, rect: Rect, path: &Path, alpha: u8) -> bool {
    let side = rect.width().min(rect.height());
    if side < 1.0 || alpha == 0 {
        return false;
    }
    let sq = Rect::from_center_size(rect.center(), vec2(side, side));
    let px = (side * p.ctx().pixels_per_point()).ceil() as u32;
    match texture(p.ctx(), path, px) {
        Some(tex) => {
            let tint = Color32::from_white_alpha(alpha);
            p.image(tex.id(), sq, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            true
        }
        None => false,
    }
}

/// The icon file of an add-on game's add-on (None for other games and add-ons without one).
pub fn of_game(g: &crate::model::Game) -> Option<PathBuf> {
    crate::addons::source_icon_path(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_svg_render_and_others_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("i.svg");
        std::fs::write(&svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 20\"><rect width=\"10\" height=\"20\" fill=\"#f00\"/></svg>").unwrap();
        let img = rasterize(&svg, 32).unwrap();
        assert_eq!(img.size, [32, 32]);
        // Kept in proportion and centred: the middle column is red, the left edge empty.
        assert_eq!(img.pixels[16 * 32 + 16], Color32::from_rgb(255, 0, 0));
        assert_eq!(img.pixels[16 * 32].a(), 0);

        let png = dir.path().join("i.png");
        let mut buf = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&png, buf.into_inner()).unwrap();
        let img = rasterize(&png, 16).unwrap();
        assert_eq!(img.size, [16, 16]);
        assert_eq!(img.pixels[8 * 16 + 8], Color32::from_rgb(0, 0, 255));
        assert_eq!(img.pixels[8].a(), 0, "letterboxed above");

        // An <image> naming another file draws nothing from it (that file is never read).
        let outside = dir.path().join("o.svg");
        std::fs::write(
            &outside,
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 8 8\">\
                 <image width=\"8\" height=\"8\" xlink:href=\"{}\"/></svg>",
                svg.display()
            ),
        )
        .unwrap();
        let img = rasterize(&outside, 16).unwrap();
        assert!(img.pixels.iter().all(|p| p.a() == 0), "nothing drawn from the other file");

        let txt = dir.path().join("i.txt");
        std::fs::write(&txt, "nope").unwrap();
        assert!(rasterize(&txt, 16).is_none());
        assert!(rasterize(&dir.path().join("missing.png"), 16).is_none());
    }
}
