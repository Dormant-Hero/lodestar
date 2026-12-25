//! The pictures of one library add-on's collection: Lodestar's add-on art made the add-on's own.
//! The generic card and wordmark say "Add-on", which would contradict the add-on's name
//! ("DLsite") on its card, so:
//!
//! - card: the add-on card with the add-on's name in place of "Add-on", in the same type, and
//!   the add-on's icon in place of the drawing when it has one;
//! - device: the add-on's icon, else the add-on drawing;
//! - hero: the add-on background (no text in it);
//! - mark: none, so themes write the add-on's name instead.
//!
//! The icon is drawn once into a PNG (`ui::addon_icons`, which never reads files an SVG icon
//! names), and the card written next to it, in this version's art folder under `addon/`. That
//! happens off the UI thread; until then the pictures are those of an add-on without an icon.

use super::{ADDON_KEY, ArtKind, extracted, has, path, svg};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Pixel size of an icon drawn for the art.
const ICON_PX: u32 = 512;

/// One add-on's written pictures, for the icon file and name they were made from.
#[derive(Clone)]
struct Made {
    icon: Option<PathBuf>,
    name: String,
    /// The icon as a PNG (None: no icon, or it couldn't be drawn).
    png: Option<PathBuf>,
    card: Option<PathBuf>,
}

static MADE: Mutex<Option<HashMap<String, Made>>> = Mutex::new(None);

/// Lodestar's picture `kind` for the collection of add-on `addon`.
pub fn addon_path(addon: &str, kind: ArtKind) -> Option<PathBuf> {
    match kind {
        ArtKind::Mark => None,
        ArtKind::Hero => path(ADDON_KEY, ArtKind::Hero),
        ArtKind::Device => made(addon).png.or_else(|| path(ADDON_KEY, ArtKind::Device)),
        ArtKind::Card => made(addon).card,
    }
}

/// The add-on's pictures, written the first time they are asked for (and again when its icon
/// file or its name changes).
fn made(addon: &str) -> Made {
    let icon = crate::addons::registry::icon_of_group(addon);
    let name = crate::addons::registry::addon_label(addon);
    if let Some(m) = MADE.lock().as_ref().and_then(|m| m.get(addon)).filter(|m| m.icon == icon && m.name == name) {
        return m.clone();
    }
    let m = make(addon, icon.clone(), name, None);
    MADE.lock().get_or_insert_with(HashMap::new).insert(addon.to_string(), m.clone());
    if let Some(icon) = icon {
        let addon = addon.to_string();
        crate::ui::addon_icons::in_background(move || {
            let Some(png) = icon_png(&icon) else { return };
            let m = make(&addon, Some(icon), name, Some(&png));
            // Not when its icon or name changed meanwhile: those pictures are on their way.
            let mut all = MADE.lock();
            if let Some(old) = all.as_mut().and_then(|a| a.get_mut(&addon))
                && old.icon == m.icon
                && old.name == m.name
            {
                *old = m;
            }
            drop(all);
            if let Some(ctx) = SCREEN.get() {
                ctx.request_repaint();
            }
        });
    }
    m
}

/// What to draw again once an add-on's pictures are made.
static SCREEN: OnceLock<egui::Context> = OnceLock::new();

/// Tell this module the app's window (once, at start).
pub fn draws_on(ctx: &egui::Context) {
    let _ = SCREEN.set(ctx.clone());
}

/// The add-on's pictures, with its icon when that is drawn (`png`).
fn make(addon: &str, icon: Option<PathBuf>, name: &str, png: Option<&[u8]>) -> Made {
    let none = Made { icon, name: name.to_string(), png: None, card: None };
    let Some(dir) = extracted().map(|d| d.join("addon")) else { return none };
    if !has(ADDON_KEY, ArtKind::Card) || std::fs::create_dir_all(&dir).is_err() {
        return none;
    }
    let png = png.and_then(|b| write(&dir.join(format!("{addon}-{:016x}.png", crate::db::fnv1a(b))), b));
    let picture = match &png {
        Some(p) => Picture::Icon(p.file_name().unwrap_or_default().to_string_lossy().into_owned()),
        None => Picture::Drawing,
    };
    let card = svg(ADDON_KEY, ArtKind::Card).and_then(|generic| card_svg(&generic, &picture, name)).and_then(|svg| {
        write(&dir.join(format!("{addon}-{:016x}.svg", crate::db::fnv1a(svg.as_bytes()))), svg.as_bytes())
    });
    Made { png, card, ..none }
}

/// `bytes` at `p` unless it already holds them; the path when it does afterwards.
fn write(p: &Path, bytes: &[u8]) -> Option<PathBuf> {
    if std::fs::read(p).ok().as_deref() != Some(bytes) {
        let tmp = p.with_extension(format!("tmp{}", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, p)) {
            log::warn!("console artwork: can't write {}: {e}", p.display());
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
    }
    Some(p.to_path_buf())
}

/// The icon drawn as a square PNG. Slow for some: not on the UI thread.
fn icon_png(icon: &Path) -> Option<Vec<u8>> {
    let img = crate::ui::addon_icons::rasterize(icon, ICON_PX)?;
    let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let rgba = image::RgbaImage::from_raw(ICON_PX, ICON_PX, raw)?;
    let mut out = std::io::Cursor::new(vec![]);
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// What the card shows where the generic card has its drawing.
enum Picture {
    /// The PNG of the icon, by file name (next to the card).
    Icon(String),
    /// The generic add-on drawing.
    Drawing,
}

/// The generic add-on card (`generic`) made the add-on's: its background, glow and sparkles,
/// the picture, the dark fade and the line under the name, then `name` where "Add-on" was,
/// laid out as the generator lays out names, and the trim. The generator writes the drawing as
/// a floor shadow (`<ellipse`) and a group, the fade as `<rect x="0" y="520"`, then the line
/// under the name (one path), the name (a shadow and a fill path per line), the accent bar
/// (`<rect x="48"`) over the name and a star.
fn card_svg(generic: &str, picture: &Picture, name: &str) -> Option<String> {
    let drawing = generic.find("<ellipse")?;
    let fade = generic.find("<rect x=\"0\" y=\"520\"")?;
    let sub = fade + generic[fade..].find("/>")? + 2;
    let sub_end = sub + generic[sub..].find("/>")? + 2;
    let bar = sub_end + generic[sub_end..].find("<rect x=\"48\"")?;
    let bar_end = bar + generic[bar..].find("/>")? + 2;
    let end = generic.rfind("</svg>")?;
    if !(drawing < fade && generic[sub..].starts_with("<path") && bar_end <= end) {
        return None;
    }
    let mut out = String::with_capacity(generic.len());
    out.push_str(&generic[..drawing]);
    match picture {
        Picture::Icon(file) => {
            // In the drawing's place, a little smaller: an icon is flat and square.
            out.push_str(&format!(
                "<image x=\"130\" y=\"150\" width=\"340\" height=\"340\" preserveAspectRatio=\"xMidYMid meet\" href=\"{}\"/>",
                xml_attr(file)
            ));
        }
        Picture::Drawing => out.push_str(&generic[drawing..fade]),
    }
    out.push_str(&generic[fade..sub_end]);
    let top = name::draw(&mut out, name)?;
    // The accent bar sits over the first line, as on every card.
    let bar_el = &generic[bar..bar_end];
    let y_at = bar_el.find(" y=\"")? + 4;
    let y_end = y_at + bar_el[y_at..].find('"')?;
    out.push_str(&bar_el[..y_at]);
    out.push_str(&name::num(top - 34.0));
    out.push_str(&bar_el[y_end..]);
    out.push_str(&generic[bar_end..]);
    Some(out)
}

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

/// The name on the card, as outlines (Lodestar's SVG renderer draws no text): Titillium Web
/// SemiBold, 64 px down to 38 px, on one line or two, as `tools/gen-console-art.py` sets names.
/// Letters it lacks come from the built-in symbols font (Greek, Cyrillic), then the computer's
/// CJK font; a name with a letter none of them has gets no card.
mod name {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::{FontRef, GlyphId, MetadataProvider};
    use std::fmt::Write as _;

    const LEFT: f32 = 46.0;
    const MAX_W: f32 = 600.0 - 96.0;
    /// Baseline of the last line: the line under the name (21 px at 748) and a gap.
    const BASE: f32 = 748.0 - 21.0 - 16.0;

    /// The typefaces, in the order a letter is looked up.
    struct Faces(Vec<FontRef<'static>>);

    impl Faces {
        /// The faces that write every letter of `name`; None when one has no face.
        fn for_name(name: &str) -> Option<Faces> {
            let card = FontRef::new(crate::theme::fonts::bundled::data("titillium-web-semibold")?).ok()?;
            let mut faces = Faces(vec![card]);
            faces.0.extend(FontRef::new(crate::theme::fonts::builtin_symbols()).ok());
            let has = |f: &Faces, c: char| c.is_whitespace() || f.glyph(c).is_some();
            if !name.chars().all(|c| has(&faces, c)) {
                let cjk = crate::theme::fonts::cjk_fallback()?;
                faces.0.push(FontRef::from_index((*cjk.font).as_ref(), cjk.index).ok()?);
            }
            name.chars().all(|c| has(&faces, c)).then_some(faces)
        }

        /// The face and glyph that write `c`.
        fn glyph(&self, c: char) -> Option<(&FontRef<'static>, GlyphId)> {
            self.0.iter().find_map(|f| f.charmap().map(c).map(|g| (f, g)))
        }

        fn advance(&self, c: char, size: f32) -> f32 {
            match self.glyph(c) {
                Some((f, g)) => {
                    f.glyph_metrics(Size::new(size), LocationRef::default()).advance_width(g).unwrap_or(0.0)
                }
                None => self.0[0]
                    .glyph_metrics(Size::new(size), LocationRef::default())
                    .advance_width(GlyphId::new(0))
                    .unwrap_or(0.0),
            }
        }
    }

    /// Write the name's paths; returns the top of its first line (cap height). None when no
    /// typeface writes one of its letters (the card would show a gap there), so the add-on
    /// gets no card and themes write its name as text.
    pub(super) fn draw(out: &mut String, name: &str) -> Option<f32> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let faces = Faces::for_name(name)?;
        let (size, lines) = fit(&faces, name);
        let lh = size * 1.02;
        let mut y = BASE;
        for line in lines.iter().rev() {
            let d = outline(&faces, line, LEFT, y, size);
            let _ =
                write!(out, "<path d=\"{d}\" fill=\"#000000\" fill-opacity=\"0.35\" transform=\"translate(0 3)\"/>");
            let _ = write!(out, "<path d=\"{d}\" fill=\"#f6f8fb\"/>");
            y -= lh;
        }
        let cap = faces.0[0].metrics(Size::new(size), LocationRef::default()).cap_height.unwrap_or(size * 0.69);
        Some(y + lh - cap)
    }

    /// The biggest size at which `text` fits on one line, or on two split at a space; else the
    /// smallest size, cut short with "…".
    fn fit(faces: &Faces, text: &str) -> (f32, Vec<String>) {
        let words: Vec<&str> = text.split_whitespace().collect();
        for size in (38..=64).rev().step_by(2).map(|s| s as f32) {
            if width(faces, text, size) <= MAX_W {
                return (size, vec![text.to_string()]);
            }
            let best = (1..words.len())
                .map(|i| (words[..i].join(" "), words[i..].join(" ")))
                .map(|(a, b)| (width(faces, &a, size).max(width(faces, &b, size)), a, b))
                .filter(|(w, _, _)| *w <= MAX_W)
                .min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, a, b)) = best {
                return (size, vec![a, b]);
            }
        }
        let mut short: String = text.to_string();
        while !short.is_empty() && width(faces, &format!("{short}…"), 38.0) > MAX_W {
            short.pop();
        }
        (38.0, vec![format!("{}…", short.trim_end())])
    }

    fn width(faces: &Faces, text: &str, size: f32) -> f32 {
        text.chars().map(|c| faces.advance(c, size)).sum()
    }

    /// SVG path data of `text` at `size` px, its left edge at `x`, on baseline `y`.
    fn outline(faces: &Faces, text: &str, x: f32, y: f32, size: f32) -> String {
        let mut pen = Pen { d: String::new(), x, y };
        for c in text.chars() {
            if let Some((f, g)) = faces.glyph(c)
                && let Some(o) = f.outline_glyphs().get(g)
            {
                let _ = o.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut pen);
            }
            pen.x += faces.advance(c, size);
        }
        pen.d
    }

    /// One decimal, no trailing zeros (as the generator writes numbers).
    pub(super) fn num(v: f32) -> String {
        let s = format!("{v:.1}");
        s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
    }

    /// Writes outlines as path data, flipped into SVG's downward y.
    struct Pen {
        d: String,
        x: f32,
        y: f32,
    }

    impl Pen {
        fn pt(&mut self, x: f32, y: f32) {
            let (px, py) = (num(self.x + x), num(self.y - y));
            let _ = write!(self.d, "{px} {py}");
        }
    }

    impl OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.d.push('M');
            self.pt(x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.d.push('L');
            self.pt(x, y);
        }
        fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
            self.d.push('Q');
            self.pt(cx, cy);
            self.d.push(' ');
            self.pt(x, y);
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.d.push('C');
            self.pt(cx0, cy0);
            self.d.push(' ');
            self.pt(cx1, cy1);
            self.d.push(' ');
            self.pt(x, y);
        }
        fn close(&mut self) {
            self.d.push('Z');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic() -> String {
        svg(ADDON_KEY, ArtKind::Card).expect("the add-on card")
    }

    /// The `d` of every path that sets a name line (the white fill after its shadow).
    fn name_paths(svg: &str) -> Vec<&str> {
        svg.split("<path d=\"")
            .skip(1)
            .filter(|p| p.contains("fill=\"#f6f8fb\""))
            .map(|p| &p[..p.find('"').unwrap()])
            .collect()
    }

    fn renders(svg: &str, dir: Option<&Path>) -> resvg::tiny_skia::Pixmap {
        let opt = resvg::usvg::Options { resources_dir: dir.map(Path::to_path_buf), ..Default::default() };
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &opt).expect("parses");
        let mut pm = resvg::tiny_skia::Pixmap::new(600, 800).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pm.as_mut());
        pm
    }

    #[test]
    fn the_card_carries_the_addons_name() {
        let g = generic();
        let card = card_svg(&g, &Picture::Drawing, "Demo Store").unwrap();
        assert_eq!(name_paths(&g).len(), 1, "the generic card: one line, \"Add-on\"");
        let lines = name_paths(&card);
        assert_eq!(lines.len(), 1);
        assert!(!g.contains(lines[0]), "a name of its own");
        // The drawing, the fade, the line under the name and the trim are the generic card's.
        assert!(card.contains("<ellipse") && card.contains("<rect x=\"0\" y=\"520\""));
        assert!(card.contains("<rect x=\"48\" y=\"") && card.trim_end().ends_with("</svg>"));
        // The name's white is drawn where "Add-on" was (left, above the line under it).
        let pm = renders(&card, None);
        let lit = (46..400).filter(|&x| (650..712).any(|y| pm.pixel(x, y).unwrap().red() > 230)).count();
        assert!(lit > 100, "{lit} columns of the name lit");
    }

    /// Letters the card's typeface lacks would leave a gap where the name is: no card then,
    /// so the theme draws its own with the name as text.
    #[test]
    fn a_name_the_typeface_cannot_write_gets_no_card() {
        let g = generic();
        for name in ["தமிழ் கடை", "Store \u{13000}", "   "] {
            assert_eq!(card_svg(&g, &Picture::Drawing, name), None, "{name}");
        }
        assert_eq!(make("art-test-tamil", None, "தமிழ்", None).card, None);
    }

    /// Greek and Cyrillic come from the built-in symbols font, Japanese from the computer's CJK
    /// font when it has one: the name is lit where "Add-on" was.
    #[test]
    fn other_scripts_are_written_too() {
        let g = generic();
        let mut names = vec!["Café Ünïcode Store", "Книжный магазин", "Ελληνικά"];
        if crate::theme::fonts::cjk_fallback().is_some() {
            names.push("メロンブックス");
        } else {
            assert_eq!(card_svg(&g, &Picture::Drawing, "メロンブックス"), None);
        }
        for name in names {
            let card = card_svg(&g, &Picture::Drawing, name).unwrap_or_else(|| panic!("{name}"));
            let pm = renders(&card, None);
            let lit = (46..400).filter(|&x| (650..712).any(|y| pm.pixel(x, y).unwrap().red() > 230)).count();
            assert!(lit > 60, "{name}: {lit} columns lit");
        }
    }

    #[test]
    fn long_names_take_two_lines_then_get_cut_short() {
        let g = generic();
        let two = card_svg(&g, &Picture::Drawing, "The Quite Long Name of a Store").unwrap();
        assert_eq!(name_paths(&two).len(), 2);
        let cut = card_svg(&g, &Picture::Drawing, &"W".repeat(80)).unwrap();
        assert_eq!(name_paths(&cut).len(), 1);
        renders(&cut, None);
    }

    #[test]
    fn the_card_shows_the_icon_in_place_of_the_drawing() {
        let g = generic();
        let card = card_svg(&g, &Picture::Icon("demo-1.png".into()), "Demo Store").unwrap();
        assert!(card.contains("href=\"demo-1.png\""));
        assert!(!card.contains("<ellipse"), "no floor shadow under a flat icon");
    }

    /// Asking for an add-on's pictures never waits for its icon: they are the add-on drawing's
    /// until it is drawn, and stay so for a hostile one.
    #[test]
    fn an_addons_pictures_get_its_icon_once_it_is_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let endless = crate::ui::addon_icons::tests::hostile()[2].1.clone();
        let good =
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\"><rect width=\"9\" height=\"9\"/></svg>";
        for (id, icon) in [("art-late-bad", endless.as_str()), ("art-late-good", good)] {
            let folder = dir.path().join(id);
            std::fs::create_dir(&folder).unwrap();
            let manifest = format!(
                "contract = 2\nid = \"{id}\"\nname = \"Late\"\nversion = \"1.0.0\"\nexec = \"main.sh\"\n\
                 capabilities = [\"library\"]\nicon = \"icon.svg\"\n"
            );
            std::fs::write(folder.join("addon.toml"), manifest).unwrap();
            std::fs::write(folder.join("icon.svg"), icon).unwrap();
            std::fs::write(folder.join("main.sh"), "#!/bin/sh\n").unwrap();
        }
        crate::addons::AddonManager::new(dir.path().to_path_buf()).refresh();
        let device = |id| addon_path(id, ArtKind::Device).unwrap();
        let start = std::time::Instant::now();
        let generic = path(ADDON_KEY, ArtKind::Device).unwrap();
        assert!(crate::addons::registry::icon_of_group("art-late-bad").is_some());
        assert_eq!(device("art-late-bad"), generic);
        let card = addon_path("art-late-bad", ArtKind::Card).unwrap();
        assert!(start.elapsed().as_secs() < 2, "nothing waited for");
        while device("art-late-good") == generic {
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let text = std::fs::read_to_string(addon_path("art-late-good", ArtKind::Card).unwrap()).unwrap();
        assert!(text.contains("href=\"art-late-good-"), "the card has the icon too");
        // Past the 3 s the hostile one's process gets.
        std::thread::sleep(std::time::Duration::from_secs(5).saturating_sub(start.elapsed()));
        assert_eq!((device("art-late-bad"), addon_path("art-late-bad", ArtKind::Card)), (generic, Some(card)));
    }

    #[test]
    fn an_icon_becomes_a_png_and_a_card_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let icon = dir.path().join("icon.svg");
        std::fs::write(&icon, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" fill=\"#0a0\"/></svg>").unwrap();
        let png = icon_png(&icon).unwrap();
        let m = make("art-test-icon", Some(icon.clone()), "Green", Some(&png));
        let (png, card) = (m.png.unwrap(), m.card.unwrap());
        assert_eq!(png.parent(), card.parent());
        let img = image::open(&png).unwrap();
        assert_eq!((img.width(), img.height()), (ICON_PX, ICON_PX));
        let text = std::fs::read_to_string(&card).unwrap();
        assert!(text.contains(&format!("href=\"{}\"", png.file_name().unwrap().to_string_lossy())));
        // Drawn the way themes load it (relative to its folder): the icon fills the middle.
        let mid = renders(&text, card.parent()).pixel(300, 320).unwrap();
        assert_eq!((mid.red(), mid.green(), mid.blue()), (0, 170, 0), "the icon's green");

        // No icon (or one that can't be drawn): the add-on drawing, and no PNG.
        let m = make("art-test-none", Some(dir.path().join("missing.svg")), "Plain", None);
        assert!(m.png.is_none());
        assert!(std::fs::read_to_string(m.card.unwrap()).unwrap().contains("<ellipse"));
        // A name the add-on has nowhere (it is gone): no wordmark, so themes write the name.
        assert_eq!(addon_path("art-test-gone", ArtKind::Mark), None);
        assert!(addon_path("art-test-gone", ArtKind::Device).is_some_and(|p| p.ends_with("device/addon.svg")));
    }
}
