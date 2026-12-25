//! Add-on icons: the PNG or SVG an add-on's manifest names, drawn in its own colours for the
//! add-on's card, its row in Settings → Libraries, its entry in the Sources filter and its games
//! (grid caption, list, game page, controller menu). Made once per (file, pixel size) on a
//! helper thread and kept as a texture; until it is there, or when the file is gone or can't be
//! read, nothing is painted, so callers fall back to the generic shape (`platform_icons`). An
//! SVG is drawn in a process with limits (`images::child`) and kept in the thumbnail cache.

use crossbeam_channel::{Sender, unbounded};
use egui::{Color32, Context, Painter, Rect, TextureHandle, pos2, vec2};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

/// Icons by (file, pixel size).
type Icons = Arc<Mutex<HashMap<(PathBuf, u32), Entry>>>;

struct Entry {
    /// The file's change time it was made for (made again when that moves).
    modified: Option<SystemTime>,
    /// What to paint: the icon or, while it is being made, the one it replaces or another size
    /// of it. None while there is neither, and for a file that can't be drawn.
    tex: Option<TextureHandle>,
}

fn icons_id() -> egui::Id {
    egui::Id::unique("ls_addon_icons")
}

/// Largest file read (the manifest check allows 512 KB; a file swapped later is read up to this).
const MAX_BYTES: u64 = 2 << 20;

/// Run `job` off the UI thread, on one of two threads for add-ons' icons: one that takes long to
/// refuse leaves the other for the rest.
pub(crate) fn in_background(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = unbounded::<Job>();
        for i in 0..2 {
            let rx = rx.clone();
            let run = move || {
                for job in rx {
                    // A decoder's panic is that icon's only.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            };
            if let Err(e) = std::thread::Builder::new().name(format!("addon-icon-{i}")).spawn(run) {
                log::error!("add-on icon thread: {e}");
            }
        }
        tx
    });
    let _ = jobs.send(Box::new(job));
}

/// Where drawn SVG icons are kept: the thumbnail cache (tests: a temporary folder).
fn cache_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(test) {
            let dir = std::env::temp_dir().join("lodestar-test-addon-icons");
            let _ = std::fs::create_dir_all(&dir);
            return dir;
        }
        crate::config::Paths::detect().thumbs_dir()
    })
}

/// Decode `path` into a `px` × `px` picture (PNG or SVG), centred and kept in proportion. Can
/// take seconds (a hostile SVG): never on the UI thread.
pub(crate) fn rasterize(path: &Path, px: u32) -> Option<egui::ColorImage> {
    rasterize_in(cache_dir(), path, px)
}

fn rasterize_in(cache_dir: &Path, path: &Path, px: u32) -> Option<egui::ColorImage> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if crate::addons::manifest::is_png_or_svg(&bytes[..bytes.len().min(512)]) && !bytes.starts_with(b"\x89PNG") {
        // An icon draws only itself: an <image> naming a file elsewhere (or a device) is never read.
        let drawn = crate::images::load_svg_alone(cache_dir, path, &bytes, px);
        return drawn.inspect_err(|e| log::info!("add-on icon {}: {e}", path.display())).ok().map(|i| square(&i, px));
    }
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let scale = px as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let small = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3).to_rgba8();
    Some(square(&egui::ColorImage::from_rgba_unmultiplied([nw as usize, nh as usize], small.as_raw()), px))
}

/// `img` (no side over `px`) in the middle of a see-through `px` × `px` picture.
fn square(img: &egui::ColorImage, px: u32) -> egui::ColorImage {
    let px = px as usize;
    let [w, h] = img.size;
    if w == 0 || [w, h] == [px, px] {
        return img.clone();
    }
    let mut out = egui::ColorImage::filled([px, px], Color32::TRANSPARENT);
    let (ox, oy) = ((px - w) / 2, (px - h) / 2);
    for (y, row) in img.pixels.chunks_exact(w).enumerate() {
        let at = (y + oy) * px + ox;
        out.pixels[at..at + w].copy_from_slice(row);
    }
    out
}

/// The texture of `path` at `px` pixels (rounded up to a multiple of 4). None while it is first
/// being made (a repaint follows) and when it can't be read as a PNG or SVG.
pub fn texture(ctx: &Context, path: &Path, px: u32) -> Option<TextureHandle> {
    let px = px.clamp(8, 512).div_ceil(4) * 4;
    let key = (path.to_path_buf(), px);
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let icons = ctx.data_mut(|d| d.get_temp_mut_or_default::<Icons>(icons_id()).clone());
    let mut all = icons.lock();
    if let Some(e) = all.get(&key)
        && e.modified == modified
    {
        return e.tex.clone();
    }
    if modified.is_none() {
        all.insert(key, Entry { modified, tex: None });
        return None;
    }
    let other_size = || {
        let same = all.iter().filter(|((p, _), e)| p == path && e.modified == modified && e.tex.is_some());
        same.min_by_key(|((_, s), _)| s.abs_diff(px)).and_then(|(_, e)| e.tex.clone())
    };
    let tex = all.get(&key).and_then(|e| e.tex.clone()).or_else(other_size);
    all.insert(key.clone(), Entry { modified, tex: tex.clone() });
    drop(all);
    let ctx = ctx.clone();
    in_background(move || {
        let made = rasterize(&key.0, px).map(|img| {
            let name = format!("ls_addon_icon_{}_{px}", key.0.display());
            ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
        });
        // Not when the file changed meanwhile: its new icon is on its way.
        if let Some(e) = icons.lock().get_mut(&key).filter(|e| e.modified == modified) {
            e.tex = made;
        }
        ctx.request_repaint();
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
pub(crate) mod tests {
    use super::*;

    const HEAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#;

    /// SVGs that would end Lodestar or never finish: a pattern of 230 GB, groups nested until
    /// the stack is full, patterns within patterns.
    pub(crate) fn hostile() -> [(&'static str, String); 3] {
        let tile = r##"<pattern id="p" width="30000" height="30000" patternUnits="userSpaceOnUse">
            <rect width="9" height="9"/></pattern><rect width="64" height="64" fill="url(#p)"/>"##;
        let nested = format!("{}<rect width='9' height='9'/>{}", "<g>".repeat(1_000), "</g>".repeat(1_000));
        let shapes = r#"<rect width="1" height="1"/>"#.repeat(4);
        let step = |i| format!(r##"<g fill="url(#p{})"><pattern id="p{i}" width="1" height="1">{shapes}"##, i + 1);
        let steps: String = (0..24).map(|i| step(i) + "</pattern></g>").collect();
        let endless = format!(r##"{steps}<rect width="9" height="9" fill="url(#p0)"/>"##);
        [("tile", tile.to_string()), ("nested", nested), ("endless", endless)]
            .map(|(name, body)| (name, format!("{HEAD}{body}</svg>")))
    }

    /// Asks for the icon until `done` likes the answer, as frames do; every single call is quick.
    fn wait_for(ctx: &Context, path: &Path, px: u32, done: impl Fn(&Option<TextureHandle>) -> bool) {
        let start = std::time::Instant::now();
        loop {
            let asked = std::time::Instant::now();
            let tex = texture(ctx, path, px);
            assert!(asked.elapsed().as_secs() < 2, "asking never waits for the drawing");
            if done(&tex) {
                return;
            }
            assert!(start.elapsed().as_secs() < 30, "{} at {px}", path.display());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A hostile icon is refused, and not tried again at another size or the next start.
    #[test]
    fn a_hostile_icon_is_refused_once() {
        let dir = tempfile::tempdir().unwrap();
        for (name, svg) in hostile() {
            let (cache, icon) = (dir.path().join(format!("{name}-cache")), dir.path().join(format!("{name}.svg")));
            std::fs::create_dir(&cache).unwrap();
            std::fs::write(&icon, svg).unwrap();
            assert!(rasterize_in(&cache, &icon, 64).is_none(), "{name}");
            // Drawing the endless one again would take the 3 s its process gets.
            let again = std::time::Instant::now();
            assert!(rasterize_in(&cache, &icon, 64).is_none() && rasterize_in(&cache, &icon, 128).is_none(), "{name}");
            assert!(again.elapsed().as_secs() < 2, "{name}");
            assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1, "{name}: one note for every size");
            // A repaired file is drawn.
            std::fs::write(&icon, format!("{HEAD}<rect width='64' height='64'/></svg>")).unwrap();
            assert!(rasterize_in(&cache, &icon, 64).is_some(), "{name}");
        }
    }

    /// Painting never waits for an icon: nothing until it is made, another size of it or the old
    /// one while a new one is, nothing again once the file is gone.
    #[test]
    fn painting_never_waits_for_an_icon() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let endless = dir.path().join("endless.svg");
        std::fs::write(&endless, &hostile()[2].1).unwrap();
        let asked = std::time::Instant::now();
        assert!(texture(&ctx, &endless, 32).is_none());
        assert!(asked.elapsed().as_secs() < 2);

        let icon = dir.path().join("i.svg");
        std::fs::write(&icon, format!("{HEAD}<rect width='64' height='64' fill='red'/></svg>")).unwrap();
        wait_for(&ctx, &icon, 32, |t| t.as_ref().is_some_and(|t| t.size() == [32, 32]));
        let other = texture(&ctx, &icon, 48).expect("the size there is stands in");
        assert!(other.size() == [32, 32] || other.size() == [48, 48]);
        wait_for(&ctx, &icon, 48, |t| t.as_ref().is_some_and(|t| t.size() == [48, 48]));

        let before = texture(&ctx, &icon, 48).unwrap().id();
        std::fs::write(&icon, format!("{HEAD}<circle cx='32' cy='32' r='30' fill='blue'/></svg>")).unwrap();
        let new = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&icon).unwrap().set_modified(new).unwrap();
        wait_for(&ctx, &icon, 48, |t| t.as_ref().expect("the old one until then").id() != before);
        std::fs::remove_file(&icon).unwrap();
        assert!(texture(&ctx, &icon, 48).is_none());
    }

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
