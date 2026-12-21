//! The user's own app icon: a PNG or SVG they pick (other pictures Lodestar's decoder reads work
//! too). It is checked, fitted into a square of at most [`STORED_MAX`] px and kept as a PNG in
//! Lodestar's data folder ([`FILE`]). The picked file is read once ([`read`]) and its path never
//! kept; an SVG is drawn from what it holds itself, never from files it names.

use super::Art;
use crate::images::decode;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The kept copy, in the data folder.
pub const FILE: &str = "app-icon.png";
/// A picked file bigger than this isn't read.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// The smallest picture taken (longer side).
pub const MIN_SIDE: u32 = 32;
/// The biggest picture taken (each side).
pub const MAX_SIDE: u32 = 8192;
/// The kept copy is at most this big (each side).
pub const STORED_MAX: u32 = 512;

/// Why a picked file can't be the icon, in words Settings shows.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Problem {
    /// The file couldn't be read.
    Unreadable,
    /// More than [`MAX_BYTES`].
    TooBig,
    /// Not a picture Lodestar reads.
    NotAnImage,
    /// Smaller than [`MIN_SIDE`] on its longer side.
    TooSmall { width: u32, height: u32 },
    /// Bigger than [`MAX_SIDE`].
    TooLarge { width: u32, height: u32 },
    /// It takes too long or too much memory to draw (`child.rs`).
    TooComplex,
    /// Nothing visible in it.
    Empty,
    /// The copy couldn't be kept.
    NotSaved,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Unreadable => write!(f, "That file couldn't be read."),
            Problem::TooBig => write!(f, "That file is too big for an icon (over 20 MB)."),
            Problem::NotAnImage => write!(f, "That isn't a picture Lodestar can use. Pick a PNG or SVG image."),
            Problem::TooSmall { width, height } => {
                write!(f, "That picture is too small ({width} × {height}). Pick one at least {MIN_SIDE} pixels wide.")
            }
            Problem::TooLarge { width, height } => {
                write!(f, "That picture is too large ({width} × {height}). Pick one up to {MAX_SIDE} × {MAX_SIDE}.")
            }
            Problem::TooComplex => {
                write!(f, "That picture is too complicated for Lodestar to use. Save it as a plain PNG and pick that.")
            }
            Problem::Empty => {
                write!(
                    f,
                    "Nothing shows in that picture. If it's an SVG with text in it, save it as a PNG and pick that."
                )
            }
            Problem::NotSaved => write!(f, "Lodestar couldn't keep a copy of that picture in its data folder."),
        }
    }
}

/// Where the kept copy is.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// Read and check the picture at `src`, as the square icon it becomes. Slow for a big picture:
/// off the UI thread.
pub fn read(src: &Path) -> Result<Arc<image::RgbaImage>, Problem> {
    super::child::read(&read_limited(src)?)
}

/// Keep `img` as the data folder's copy.
pub fn save(img: &Arc<image::RgbaImage>, data_dir: &Path) -> Result<(), Problem> {
    crate::fsutil::write_atomic(&path(data_dir), &to_png(img)?).map_err(|e| {
        log::warn!("app icon: {}: {e}", path(data_dir).display());
        Problem::NotSaved
    })
}

/// `img` as the copy is kept.
pub(super) fn to_png(img: &Arc<image::RgbaImage>) -> Result<Vec<u8>, Problem> {
    super::png(&Art::Image(img.clone()), img.width()).map_err(|_| Problem::NotSaved)
}

/// The kept copy, if there is one that reads as an icon.
pub fn load(data_dir: &Path) -> Option<Arc<image::RgbaImage>> {
    kept(&read_limited(&path(data_dir)).ok()?)
}

/// The picture [`to_png`] made; None for anything else.
pub(super) fn kept(png: &[u8]) -> Option<Arc<image::RgbaImage>> {
    let (w, h) = dimensions(png)?;
    if w != h || !(1..=STORED_MAX).contains(&w) {
        return None;
    }
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?;
    Some(Arc::new(img.into_rgba8()))
}

/// The bytes of the plain file at `path`, up to [`MAX_BYTES`]. A device or a pipe is never
/// waited for.
pub(super) fn read_limited(path: &Path) -> Result<Vec<u8>, Problem> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    // Checked before opening, and again in case it was swapped in between.
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(Problem::Unreadable);
    }
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path);
    let f = f.map_err(|_| Problem::Unreadable)?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Problem::Unreadable);
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Problem::Unreadable)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Problem::TooBig);
    }
    Ok(bytes)
}

/// A picture's size from its header.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// The icon the picture in `bytes` becomes. Only `child.rs` calls it, in a process with limits.
pub(super) fn decode(bytes: &[u8]) -> Result<image::RgbaImage, Problem> {
    let px = if looks_like_svg(bytes) {
        decode::svg_alone(bytes, STORED_MAX)
    } else {
        let (width, height) = dimensions(bytes).ok_or(Problem::NotAnImage)?;
        if width.max(height) < MIN_SIDE {
            return Err(Problem::TooSmall { width, height });
        }
        if width > MAX_SIDE || height > MAX_SIDE {
            return Err(Problem::TooLarge { width, height });
        }
        decode::raster_alone(bytes, STORED_MAX)
    };
    let img = square(px.map_err(|e| {
        log::info!("app icon: {e}");
        Problem::NotAnImage
    })?);
    if img.pixels().all(|p| p[3] == 0) {
        return Err(Problem::Empty);
    }
    Ok(img)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    // The tag can come late, after a licence in a comment.
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes).trim_ascii_start();
    text.starts_with(b"<") && text.windows(4).any(|w| w == b"<svg")
}

/// `px` centred on a see-through square as wide as its longer side.
fn square(px: decode::Pixels) -> image::RgbaImage {
    let side = px.w.max(px.h);
    let (dx, dy) = ((side - px.w) / 2, (side - px.h) / 2);
    let ch = px.channels as usize;
    let mut out = image::RgbaImage::new(side, side);
    for (i, p) in px.data.chunks_exact(ch).enumerate() {
        let (x, y) = (i as u32 % px.w, i as u32 / px.w);
        let a = if ch == 4 { p[3] } else { 255 };
        out.put_pixel(x + dx, y + dy, image::Rgba(super::straight([p[0], p[1], p[2], a])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str =
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 64 64">"#;

    fn png_bytes(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn pick(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// A square PNG is kept as it is, in the data folder, under Lodestar's own name.
    #[test]
    fn a_square_png_is_kept_in_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let src = pick(dir.path(), "mine.png", &png_bytes(64, 64, [200, 10, 10, 255]));
        let data = dir.path().join("data");
        let img = read(&src).unwrap();
        assert!(!data.exists(), "reading keeps nothing");
        save(&img, &data).unwrap();
        assert_eq!((img.width(), img.height()), (64, 64));
        // The original can go: the copy is Lodestar's.
        std::fs::remove_file(&src).unwrap();
        assert_eq!(*load(&data).unwrap(), *img);
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1, "only the copy, no temporary file");
    }

    /// A wide picture is padded to a square, centred on see-through pixels.
    #[test]
    fn a_wide_picture_is_padded_to_a_square() {
        let img = decode(&png_bytes(100, 50, [0, 0, 255, 255])).unwrap();
        assert_eq!((img.width(), img.height()), (100, 100));
        assert_eq!(img.get_pixel(50, 10)[3], 0, "padding above");
        assert_eq!(img.get_pixel(50, 50).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(50, 90)[3], 0, "padding below");
    }

    /// A big picture is kept at STORED_MAX, a see-through one with its own colour.
    #[test]
    fn a_big_picture_is_made_smaller() {
        let img = decode(&png_bytes(1024, 1024, [200, 100, 50, 128])).unwrap();
        assert_eq!((img.width(), img.height()), (STORED_MAX, STORED_MAX));
        let p = img.get_pixel(256, 256).0;
        assert_eq!(p[3], 128);
        assert!(p[0].abs_diff(200) < 3 && p[1].abs_diff(100) < 3 && p[2].abs_diff(50) < 3, "{p:?}");
    }

    /// An SVG is drawn at STORED_MAX, its own proportions kept, whatever its file is called.
    #[test]
    fn an_svg_is_drawn_square() {
        let svg = br#"<?xml version="1.0"?>
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20" fill="red"/></svg>"#;
        let img = decode(svg).unwrap();
        assert_eq!((img.width(), img.height()), (STORED_MAX, STORED_MAX));
        assert_eq!(img.get_pixel(10, 256)[3], 0, "padding at the side");
        assert_eq!(img.get_pixel(256, 256).0, [255, 0, 0, 255]);
    }

    /// An SVG never reads other files it names, by any kind of link.
    #[test]
    fn an_svg_does_not_read_other_files() {
        let dir = tempfile::tempdir().unwrap();
        pick(dir.path(), "other.png", &png_bytes(64, 64, [0, 255, 0, 255]));
        let abs = dir.path().join("other.png").display().to_string();
        for href in [abs.clone(), format!("file://{abs}"), "other.png".into(), "/dev/zero".into()] {
            let svg = format!(r#"{HEAD}<image width="64" height="64" xlink:href="{href}"/></svg>"#);
            let src = pick(dir.path(), "link.svg", svg.as_bytes());
            assert_eq!(read(&src).err(), Some(Problem::Empty), "{href}");
        }
        let entity = format!(r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file://{abs}">]>{HEAD}<text>&x;</text></svg>"#);
        assert!(decode(entity.as_bytes()).is_err());
    }

    /// An SVG draws the pictures it holds itself, but no SVG within it: that one could be packed
    /// small and unpack to anything. One packed whole (svgz) isn't taken either.
    #[test]
    fn an_svg_draws_only_plain_pictures_it_holds() {
        let with = |mime: &str, data: &[u8]| {
            let data: String = data.iter().map(|b| format!("%{b:02x}")).collect();
            format!(r#"{HEAD}<image width="64" height="64" xlink:href="data:{mime},{data}"/></svg>"#)
        };
        let img = decode(with("image/png", &png_bytes(64, 64, [0, 255, 0, 255])).as_bytes()).unwrap();
        assert_eq!(img.get_pixel(256, 256).0, [0, 255, 0, 255]);
        let inner = format!(r#"{HEAD}<rect width="64" height="64"/></svg>"#);
        for mime in ["image/svg+xml", "image/png", "text/plain"] {
            assert_eq!(decode(with(mime, inner.as_bytes()).as_bytes()).err(), Some(Problem::Empty), "{mime}");
        }
        assert_eq!(decode(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0]).err(), Some(Problem::NotAnImage));
    }

    /// Ordinary drawings are drawn: colours by class and media rule, a shadow, Illustrator's
    /// entities, a long licence before the drawing.
    #[test]
    fn ordinary_svgs_are_drawn() {
        let styled = format!(
            r##"{HEAD}<style>@media (prefers-color-scheme:dark){{.a{{fill:url(#g)}}}} .a:hover{{fill:url(#g)}}</style>
            <linearGradient id="g"><stop offset="0" stop-color="red"/></linearGradient>
            <filter id="f"><feMorphology radius="1" operator="dilate"/><feGaussianBlur stdDeviation="1"/></filter>
            <g filter="url(#f)"><rect class="a" width="64" height="64"/></g></svg>"##
        );
        let entities = r#"<!DOCTYPE svg [<!ENTITY ns_svg "http://www.w3.org/2000/svg">]>
            <svg xmlns="&ns_svg;" viewBox="0 0 64 64"><rect width="64" height="64"/></svg>"#;
        let licence = format!("<!--{}-->{HEAD}<rect width='64' height='64'/></svg>", "words ".repeat(2000));
        for svg in [styled.as_str(), entities, &licence] {
            assert_eq!(decode(svg.as_bytes()).unwrap().get_pixel(256, 256)[3], 255, "{}", &svg[..40]);
        }
    }

    /// What isn't a usable picture is refused, saying why.
    #[test]
    fn unusable_pictures_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cases: [(&str, Vec<u8>, Problem); 7] = [
            ("empty", vec![], Problem::NotAnImage),
            ("notes.txt", b"just some words".to_vec(), Problem::NotAnImage),
            ("broken.png", png_bytes(64, 64, [9, 9, 9, 255])[..40].to_vec(), Problem::NotAnImage),
            ("tiny.png", png_bytes(16, 16, [9, 9, 9, 255]), Problem::TooSmall { width: 16, height: 16 }),
            ("huge.png", png_bytes(MAX_SIDE + 1, 1, [9; 4]), Problem::TooLarge { width: MAX_SIDE + 1, height: 1 }),
            ("clear.png", png_bytes(64, 64, [9, 9, 9, 0]), Problem::Empty),
            ("bad.svg", b"<svg xmlns='http://www.w3.org/2000/svg'".to_vec(), Problem::NotAnImage),
        ];
        for (name, bytes, want) in cases {
            assert!(want.to_string().ends_with('.'), "{want}");
            assert_eq!(read(&pick(dir.path(), name, &bytes)).err(), Some(want), "{name}");
        }
        assert_eq!(read(&dir.path().join("gone.png")).err(), Some(Problem::Unreadable));
        assert_eq!(read(dir.path()).err(), Some(Problem::Unreadable), "a folder");
        assert_eq!(read(Path::new("/dev/zero")).err(), Some(Problem::Unreadable), "a device");
        let big = std::fs::File::create(dir.path().join("big.png")).unwrap();
        big.set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(read(&dir.path().join("big.png")).err(), Some(Problem::TooBig));
    }

    /// A pipe is refused at once, not waited for.
    #[test]
    fn a_pipe_is_not_waited_for() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe.png");
        let c = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: mkfifo on a NUL-terminated path we own.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(read(&pipe).err(), Some(Problem::Unreadable));
    }

    /// A kept copy that was changed by hand into something else isn't used.
    #[test]
    fn a_damaged_copy_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_none());
        std::fs::write(path(dir.path()), b"not a png").unwrap();
        assert!(load(dir.path()).is_none());
        std::fs::write(path(dir.path()), png_bytes(64, 32, [1, 1, 1, 255])).unwrap();
        assert!(load(dir.path()).is_none(), "not square");
        std::fs::write(path(dir.path()), png_bytes(STORED_MAX + 1, STORED_MAX + 1, [1, 1, 1, 255])).unwrap();
        assert!(load(dir.path()).is_none(), "too big");
    }
}
