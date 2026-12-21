//! The app icon. Lodestar has a few built-in icons (embedded SVGs, some with art drawn for 16
//! and 32 px) and can use the user's own image instead (`custom.rs`). The one in use
//! ([`current`]) is rendered for the window and the tray; [`export`] writes the default one as
//! PNGs for the icon theme (`lodestar --export-icons ~/.local/share/icons/hicolor`, used by
//! install.sh and the AppImage build), and `menu.rs` changes those files to the chosen icon when
//! they are Lodestar's own. Which one is used: Settings → Appearance → App icon
//! (`Config::app_icon`, app_icon_app.rs).

pub mod custom;
pub mod menu;

use parking_lot::RwLock;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A built-in icon. To add one, put its SVGs in assets/app-icons and a line in [`BUILTINS`].
pub struct Builtin {
    /// What config.toml says (`app_icon`); never changes once released.
    pub id: &'static str,
    /// What Settings shows.
    pub name: &'static str,
    /// The full art, used at every size without art of its own.
    full: &'static [u8],
    /// Art drawn for small sizes, `(size, svg)`: used from the size below the next one up to its
    /// own (a 24 px icon uses the 32 px art).
    small: &'static [(u32, &'static [u8])],
}

/// The icon Lodestar uses unless the user picks another one, and the one install.sh and the
/// AppImage put in the menu.
pub const DEFAULT: &str = "classic";

/// Every built-in icon, in the order Settings shows them.
pub const BUILTINS: &[Builtin] = &[
    Builtin { id: "classic", name: "Classic", full: include_bytes!("../packaging/lodestar.svg"), small: &[] },
    Builtin {
        id: "star-chart",
        name: "Star chart",
        full: include_bytes!("../assets/app-icons/star-chart.svg"),
        small: &[
            (16, include_bytes!("../assets/app-icons/star-chart-16.svg")),
            (32, include_bytes!("../assets/app-icons/star-chart-32.svg")),
        ],
    },
    Builtin {
        id: "star-chart-bold",
        name: "Star chart bold",
        full: include_bytes!("../assets/app-icons/star-chart-bold.svg"),
        small: &[
            (16, include_bytes!("../assets/app-icons/star-chart-bold-16.svg")),
            (32, include_bytes!("../assets/app-icons/star-chart-bold-32.svg")),
        ],
    },
];

/// The built-in icon `id` names.
pub fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

/// The default icon ([`DEFAULT`]).
pub fn default_builtin() -> &'static Builtin {
    builtin(DEFAULT).unwrap_or(&BUILTINS[0])
}

impl Builtin {
    /// The art drawn at `size`: the smallest hand-drawn art at least that big, else the full art.
    pub fn svg_for(&self, size: u32) -> &'static [u8] {
        self.small.iter().filter(|(s, _)| *s >= size).min_by_key(|(s, _)| *s).map_or(self.full, |(_, svg)| svg)
    }

    /// The full art (the icon theme's scalable icon).
    pub fn svg(&self) -> &'static [u8] {
        self.full
    }
}

/// An icon that can be drawn: a built-in one or the user's own image (square, as `custom.rs`
/// keeps it).
#[derive(Clone)]
pub enum Art {
    Builtin(&'static Builtin),
    Image(Arc<image::RgbaImage>),
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Art::Builtin(b) => write!(f, "Builtin({})", b.id),
            Art::Image(i) => write!(f, "Image({}x{})", i.width(), i.height()),
        }
    }
}

impl Art {
    /// The icon at `size`x`size` as straight (unpremultiplied) RGBA.
    pub fn render(&self, size: u32) -> Option<Vec<u8>> {
        match self {
            Art::Builtin(b) => render_svg(b.svg_for(size), size),
            Art::Image(img) => Some(resize(img, size)),
        }
    }
}

/// Draw `svg` into a `size`x`size` square, scaled to fit and centred, as straight RGBA.
pub(crate) fn render_svg(svg: &[u8], size: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_data(svg, &svg_options()).ok()?;
    Some(unpremultiply(render_tree(&tree, size)?))
}

/// What reading an SVG may use: nothing outside it (no files it names, no fonts).
pub(crate) fn svg_options() -> resvg::usvg::Options<'static> {
    let mut o = resvg::usvg::Options::default();
    o.image_href_resolver.resolve_string = Box::new(|_, _| None);
    o
}

/// `tree` drawn into a `size`x`size` square, scaled to fit and centred (premultiplied RGBA).
pub(crate) fn render_tree(tree: &resvg::usvg::Tree, size: u32) -> Option<Vec<u8>> {
    use resvg::tiny_skia;
    let s = tree.size();
    let scale = size as f32 / s.width().max(s.height());
    let (dx, dy) = ((size as f32 - s.width() * scale) / 2.0, (size as f32 - s.height() * scale) / 2.0);
    let mut pm = tiny_skia::Pixmap::new(size, size)?;
    let t = tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
    resvg::render(tree, t, &mut pm.as_mut());
    Some(pm.take())
}

/// Premultiplied RGBA → straight RGBA, in place.
pub(crate) fn unpremultiply(mut px: Vec<u8>) -> Vec<u8> {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    px
}

/// Straight RGBA → premultiplied RGBA, in place.
fn premultiply(mut px: Vec<u8>) -> Vec<u8> {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    px
}

/// A square image at `size`x`size` (straight RGBA). Scaled premultiplied, so see-through
/// pixels don't bleed their colour into the edges.
fn resize(img: &image::RgbaImage, size: u32) -> Vec<u8> {
    if img.width() == size && img.height() == size {
        return img.as_raw().clone();
    }
    let pre = image::RgbaImage::from_raw(img.width(), img.height(), premultiply(img.as_raw().clone()));
    let Some(pre) = pre else { return vec![0; (size * size * 4) as usize] };
    let out = image::imageops::resize(&pre, size, size, image::imageops::FilterType::Lanczos3);
    unpremultiply(out.into_raw())
}

/// The icon in use: None until the app sets one (the default then).
static CURRENT: RwLock<Option<Art>> = RwLock::new(None);
/// Bumped each time the icon in use changes (the tray draws it again).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The icon in use.
pub fn current() -> Art {
    CURRENT.read().clone().unwrap_or(Art::Builtin(default_builtin()))
}

/// Use `art` from now on (window and tray; the app sends the window its new icon).
pub fn set_current(art: Art) {
    *CURRENT.write() = Some(art);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Changes each time [`set_current`] is called.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The icon in use at `size`x`size` as straight (unpremultiplied) RGBA.
pub fn render(size: u32) -> Option<Vec<u8>> {
    current().render(size)
}

/// The window icon: the icon in use, as big as window managers ask for.
pub fn window_icon() -> Option<egui::IconData> {
    let size = 128;
    render(size).map(|rgba| egui::IconData { rgba, width: size, height: size })
}

/// The sizes of the icon theme's PNGs.
pub const EXPORT_SIZES: [u32; 10] = [16, 24, 32, 48, 64, 96, 128, 192, 256, 512];

/// `art` as PNG at `size`.
pub(crate) fn png(art: &Art, size: u32) -> anyhow::Result<Vec<u8>> {
    let rgba = art.render(size).ok_or_else(|| anyhow::anyhow!("icon render failed"))?;
    let mut out = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(&mut out, &rgba, size, size, image::ColorType::Rgba8, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// Write `<hicolor>/<N>x<N>/apps/lodestar.png` for the usual sizes plus the scalable SVG, of the
/// default icon (what install.sh and the AppImage put in the menu).
pub fn export(hicolor: &Path) -> anyhow::Result<()> {
    let art = Art::Builtin(default_builtin());
    for size in EXPORT_SIZES {
        let dir = hicolor.join(format!("{size}x{size}/apps"));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("lodestar.png"), png(&art, size)?)?;
    }
    let dir = hicolor.join("scalable/apps");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("lodestar.svg"), default_builtin().svg())?;
    Ok(())
}

#[cfg(test)]
mod tests;
