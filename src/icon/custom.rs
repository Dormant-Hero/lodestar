//! The user's own app icon: a PNG or SVG they pick (other images the image crate reads work
//! too). It is checked, padded to a square, made at most [`STORED_MAX`] px and kept as a PNG in
//! Lodestar's data folder ([`FILE`]); the picked file is read once and its path never kept.

use super::Art;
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
#[derive(Debug, PartialEq, Eq)]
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
            Problem::NotAnImage => write!(f, "That isn't a picture Lodestar can read. Pick a PNG or SVG image."),
            Problem::TooSmall { width, height } => {
                write!(
                    f,
                    "That picture is too small ({width} × {height}). Pick one at least {MIN_SIDE} × {MIN_SIDE} pixels."
                )
            }
            Problem::TooLarge { width, height } => write!(
                f,
                "That picture is too large ({width} × {height}). Pick one at most {MAX_SIDE} × {MAX_SIDE} pixels."
            ),
            Problem::Empty => write!(f, "That picture is see-through all over, so there's nothing to show."),
            Problem::NotSaved => write!(f, "Lodestar couldn't keep a copy of that picture in its data folder."),
        }
    }
}

/// Where the kept copy is.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// Check the picture at `src`, keep a square copy of it in `data_dir`, and return that copy.
pub fn import(src: &Path, data_dir: &Path) -> Result<Arc<image::RgbaImage>, Problem> {
    let bytes = read_limited(src)?;
    let img = normalise(decode(&bytes)?);
    save(&img, data_dir)?;
    Ok(Arc::new(img))
}

/// The kept copy, if there is one that reads as an icon.
pub fn load(data_dir: &Path) -> Option<Arc<image::RgbaImage>> {
    let bytes = std::fs::read(path(data_dir)).ok()?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.into_rgba8();
    let ok = img.width() == img.height() && (1..=STORED_MAX).contains(&img.width());
    ok.then(|| Arc::new(img))
}

/// The kept copy as an icon.
pub fn art(data_dir: &Path) -> Option<Art> {
    load(data_dir).map(Art::Image)
}

fn read_limited(src: &Path) -> Result<Vec<u8>, Problem> {
    use std::io::Read;
    let f = std::fs::File::open(src).map_err(|_| Problem::Unreadable)?;
    let meta = f.metadata().map_err(|_| Problem::Unreadable)?;
    if !meta.is_file() {
        return Err(Problem::Unreadable);
    }
    if meta.len() > MAX_BYTES {
        return Err(Problem::TooBig);
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Problem::Unreadable)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Problem::TooBig);
    }
    Ok(bytes)
}

/// The picture in `bytes`: an SVG drawn at [`STORED_MAX`], or a picture the image crate reads.
pub fn decode(bytes: &[u8]) -> Result<image::RgbaImage, Problem> {
    let img = if looks_like_svg(bytes) { decode_svg(bytes)? } else { decode_raster(bytes)? };
    if img.pixels().all(|p| p[3] == 0) {
        return Err(Problem::Empty);
    }
    Ok(img)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('<') && text.contains("<svg")
}

fn decode_svg(bytes: &[u8]) -> Result<image::RgbaImage, Problem> {
    let tree = resvg::usvg::Tree::from_data(bytes, &super::svg_options()).map_err(|_| Problem::NotAnImage)?;
    let px = super::render_tree(&tree, STORED_MAX).ok_or(Problem::NotAnImage)?;
    image::RgbaImage::from_raw(STORED_MAX, STORED_MAX, super::unpremultiply(px)).ok_or(Problem::NotAnImage)
}

fn decode_raster(bytes: &[u8]) -> Result<image::RgbaImage, Problem> {
    let reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| Problem::NotAnImage)?;
    if reader.format().is_none() {
        return Err(Problem::NotAnImage);
    }
    let (width, height) = reader.into_dimensions().map_err(|_| Problem::NotAnImage)?;
    if width.max(height) < MIN_SIDE {
        return Err(Problem::TooSmall { width, height });
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Problem::TooLarge { width, height });
    }
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| Problem::NotAnImage)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    Ok(reader.decode().map_err(|_| Problem::NotAnImage)?.into_rgba8())
}

/// Padded to a square (centred on see-through pixels) and at most [`STORED_MAX`] px.
pub fn normalise(img: image::RgbaImage) -> image::RgbaImage {
    let side = img.width().max(img.height());
    let square = if img.width() == img.height() {
        img
    } else {
        let mut sq = image::RgbaImage::new(side, side);
        let (x, y) = ((side - img.width()) / 2, (side - img.height()) / 2);
        image::imageops::replace(&mut sq, &img, x as i64, y as i64);
        sq
    };
    if side <= STORED_MAX {
        return square;
    }
    let px = super::resize(&square, STORED_MAX);
    image::RgbaImage::from_raw(STORED_MAX, STORED_MAX, px).expect("a square of STORED_MAX")
}

/// Keep `img` as the data folder's copy (written whole, then put in place).
fn save(img: &image::RgbaImage, data_dir: &Path) -> Result<(), Problem> {
    let png = super::png(&Art::Image(Arc::new(img.clone())), img.width()).map_err(|_| Problem::NotSaved)?;
    std::fs::create_dir_all(data_dir).map_err(|_| Problem::NotSaved)?;
    let dest = path(data_dir);
    let tmp = dest.with_extension("png.new");
    std::fs::write(&tmp, png).map_err(|_| Problem::NotSaved)?;
    std::fs::rename(&tmp, &dest).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        Problem::NotSaved
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let img = import(&src, &data).unwrap();
        assert_eq!((img.width(), img.height()), (64, 64));
        let kept = load(&data).unwrap();
        assert_eq!(*kept, *img);
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1, "only the copy, no temporary file");
        // The original can go: the copy is Lodestar's.
        std::fs::remove_file(&src).unwrap();
        assert!(load(&data).is_some());
    }

    /// A wide picture is padded to a square, centred on see-through pixels.
    #[test]
    fn a_wide_picture_is_padded_to_a_square() {
        let dir = tempfile::tempdir().unwrap();
        let src = pick(dir.path(), "wide.png", &png_bytes(100, 50, [0, 0, 255, 255]));
        let img = import(&src, dir.path()).unwrap();
        assert_eq!((img.width(), img.height()), (100, 100));
        assert_eq!(img.get_pixel(50, 10)[3], 0, "padding above");
        assert_eq!(img.get_pixel(50, 50).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(50, 90)[3], 0, "padding below");
    }

    /// A big picture is kept at STORED_MAX.
    #[test]
    fn a_big_picture_is_made_smaller() {
        let img = normalise(image::RgbaImage::from_pixel(1024, 1024, image::Rgba([1, 2, 3, 255])));
        assert_eq!((img.width(), img.height()), (STORED_MAX, STORED_MAX));
        assert_eq!(img.get_pixel(256, 256).0, [1, 2, 3, 255]);
    }

    /// An SVG is drawn at STORED_MAX, its own proportions kept.
    #[test]
    fn an_svg_is_drawn_square() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20" fill="red"/></svg>"#;
        let img = decode(svg).unwrap();
        assert_eq!((img.width(), img.height()), (STORED_MAX, STORED_MAX));
        assert_eq!(img.get_pixel(10, 256)[3], 0, "padding at the side");
        assert_eq!(img.get_pixel(256, 256).0, [255, 0, 0, 255]);
    }

    /// An SVG never reads other files it names.
    #[test]
    fn an_svg_does_not_read_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = pick(dir.path(), "other.png", &png_bytes(64, 64, [0, 255, 0, 255]));
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 64 64"><image width="64" height="64" xlink:href="{}"/></svg>"#,
            other.display()
        );
        assert_eq!(decode(svg.as_bytes()), Err(Problem::Empty));
    }

    /// What isn't a usable picture is refused, saying why, and nothing is kept.
    #[test]
    fn unusable_pictures_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let cases: [(&str, Vec<u8>, Problem); 5] = [
            ("notes.txt", b"just some words".to_vec(), Problem::NotAnImage),
            ("broken.png", png_bytes(64, 64, [9, 9, 9, 255])[..40].to_vec(), Problem::NotAnImage),
            ("tiny.png", png_bytes(16, 16, [9, 9, 9, 255]), Problem::TooSmall { width: 16, height: 16 }),
            ("clear.png", png_bytes(64, 64, [9, 9, 9, 0]), Problem::Empty),
            ("bad.svg", b"<svg xmlns='http://www.w3.org/2000/svg'".to_vec(), Problem::NotAnImage),
        ];
        for (name, bytes, want) in cases {
            let src = pick(dir.path(), name, &bytes);
            assert_eq!(import(&src, &data).err(), Some(want), "{name}");
        }
        assert_eq!(import(&dir.path().join("gone.png"), &data).err(), Some(Problem::Unreadable));
        assert_eq!(import(dir.path(), &data).err(), Some(Problem::Unreadable), "a folder");
        assert!(!data.exists(), "nothing kept");
        for p in [
            Problem::NotAnImage,
            Problem::TooSmall { width: 16, height: 16 },
            Problem::TooLarge { width: 9000, height: 10 },
            Problem::Empty,
        ] {
            assert!(p.to_string().ends_with('.'), "{p}");
        }
    }

    /// A picture wider than MAX_SIDE is refused before it is decoded.
    #[test]
    fn a_huge_picture_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let src = pick(dir.path(), "huge.png", &png_bytes(MAX_SIDE + 1, 1, [9, 9, 9, 255]));
        assert_eq!(import(&src, dir.path()).err(), Some(Problem::TooLarge { width: MAX_SIDE + 1, height: 1 }));
    }

    /// A kept copy that was changed by hand into something else isn't used.
    #[test]
    fn a_damaged_copy_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(path(dir.path()), b"not a png").unwrap();
        assert!(load(dir.path()).is_none());
        std::fs::write(path(dir.path()), png_bytes(64, 32, [1, 1, 1, 255])).unwrap();
        assert!(load(dir.path()).is_none(), "not square");
        assert!(load(&dir.path().join("none")).is_none());
    }
}
