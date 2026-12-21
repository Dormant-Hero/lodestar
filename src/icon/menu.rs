//! The menu icon: the `lodestar` icon in the user's own icon theme folder
//! (`~/.local/share/icons/hicolor/<N>x<N>/apps/lodestar.png` and `scalable/apps/lodestar.svg`),
//! which install.sh puts there for its menu entries (`Icon=lodestar`). On Wayland the taskbar
//! shows it too: the window's app id "lodestar" leads to that entry.
//!
//! Lodestar changes these files only when every one of them is Lodestar's own: one of its
//! built-in icons or the user's own image, as Lodestar draws them ([`check`]). An AppImage tool
//! (Gear Lever, AppImageLauncher) keeps its own copy of the icon under another name, and a menu
//! entry Lodestar didn't write is never touched; then Settings says the menu icon can't be
//! changed from Lodestar.

use super::Art;
use std::path::{Path, PathBuf};

/// The icon's name in the theme (`Icon=lodestar`).
pub const NAME: &str = "lodestar";

/// What is in the user's icon theme folder under Lodestar's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No `lodestar` icon: Lodestar wasn't installed with install.sh (or was uninstalled).
    Missing,
    /// Lodestar's own icons, all of one icon: the index into the candidates given to [`check`].
    Ours(usize),
    /// Something else is there under Lodestar's name (the reason, for the log).
    Foreign(String),
}

/// The user's icon theme folder (`$XDG_DATA_HOME/icons/hicolor`). In a test home
/// (`LODESTAR_HOME`) a folder in it, where no desktop looks; in tests one under `home`.
pub fn user_hicolor(home: &Path) -> PathBuf {
    if cfg!(test) {
        return home.join(".local/share/icons/hicolor");
    }
    if let Some(root) = std::env::var_os("LODESTAR_HOME") {
        return PathBuf::from(root).join("icons/hicolor");
    }
    dirs::data_dir().unwrap_or_else(|| home.join(".local/share")).join("icons/hicolor")
}

/// The files under Lodestar's name: `(size folder, file)`, the folder `None` for `scalable`.
fn files(hicolor: &Path) -> Result<Vec<(Option<u32>, PathBuf)>, String> {
    let mut out = vec![];
    let Ok(dirs) = std::fs::read_dir(hicolor) else { return Ok(out) };
    for d in dirs.flatten() {
        let apps = d.path().join("apps");
        let Ok(entries) = std::fs::read_dir(&apps) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.file_stem().and_then(|s| s.to_str()) != Some(NAME) {
                continue;
            }
            let folder = d.file_name().to_string_lossy().into_owned();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            let size = match (folder.as_str(), ext) {
                ("scalable", "svg") => None,
                (f, "png") => match f.split_once('x').map(|(a, b)| (a.parse::<u32>(), b.parse::<u32>())) {
                    Some((Ok(a), Ok(b))) if a == b && a > 0 => Some(a),
                    _ => return Err(format!("{} isn't in a size folder Lodestar writes", p.display())),
                },
                _ => return Err(format!("{} isn't a file Lodestar writes", p.display())),
            };
            let real_file = std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file());
            if !real_file {
                return Err(format!("{} isn't a plain file", p.display()));
            }
            out.push((size, p));
        }
    }
    out.sort();
    Ok(out)
}

/// How far apart two pictures of the same size are: the mean difference of their premultiplied
/// channels (0 – 255).
fn distance(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return f64::MAX;
    }
    let pre = |p: &[u8; 4], c: usize| if c == 3 { p[3] as i32 } else { p[c] as i32 * p[3] as i32 / 255 };
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    let sum: u64 =
        a.iter().zip(b).map(|(p, q)| (0..4).map(|c| (pre(p, c) - pre(q, c)).unsigned_abs() as u64).sum::<u64>()).sum();
    sum as f64 / (a.len() * 4) as f64
}

/// Drawn by an older Lodestar (another version of the SVG library) still counts as the same
/// icon below this mean difference.
const SAME: f64 = 4.0;

/// Whether the `lodestar` icons in `hicolor` are Lodestar's own, and which of `candidates`
/// (Lodestar's built-in icons and the user's own image) they all are.
pub fn check(hicolor: &Path, candidates: &[Art]) -> Found {
    let files = match files(hicolor) {
        Ok(f) => f,
        Err(why) => return Found::Foreign(why),
    };
    if files.is_empty() {
        return Found::Missing;
    }
    let mut left: Vec<usize> = (0..candidates.len()).collect();
    for (size, p) in &files {
        let Ok(bytes) = std::fs::read(p) else { return Found::Foreign(format!("{} can't be read", p.display())) };
        left.retain(|&i| match (size, &candidates[i]) {
            (None, Art::Builtin(b)) => bytes == b.svg(),
            (None, Art::Image(_)) => false,
            (Some(n), art) => {
                let Ok(img) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) else {
                    return false;
                };
                let img = img.into_rgba8();
                img.width() == *n
                    && img.height() == *n
                    && art.render(*n).is_some_and(|want| distance(img.as_raw(), &want) < SAME)
            }
        });
        if left.is_empty() {
            return Found::Foreign(format!("{} isn't one of Lodestar's icons", p.display()));
        }
    }
    Found::Ours(left[0])
}

/// Write `art` over Lodestar's own icons in `hicolor` (only after [`check`] found them ours):
/// every usual size and any other size that was there, each file written whole and then put in
/// place. A built-in icon also gets the scalable SVG; the user's own image has none, so an old
/// one is removed.
pub fn apply(hicolor: &Path, art: &Art) -> anyhow::Result<()> {
    let mut sizes: Vec<u32> = super::EXPORT_SIZES.to_vec();
    for (size, _) in files(hicolor).map_err(anyhow::Error::msg)? {
        if let Some(n) = size.filter(|n| !sizes.contains(n)) {
            sizes.push(n);
        }
    }
    for n in sizes {
        let dir = hicolor.join(format!("{n}x{n}/apps"));
        std::fs::create_dir_all(&dir)?;
        put(&dir.join(format!("{NAME}.png")), &super::png(art, n)?)?;
    }
    let scalable = hicolor.join(format!("scalable/apps/{NAME}.svg"));
    match art {
        Art::Builtin(b) => {
            std::fs::create_dir_all(scalable.parent().unwrap_or(hicolor))?;
            put(&scalable, b.svg())?;
        }
        Art::Image(_) => match std::fs::remove_file(&scalable) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        },
    }
    Ok(())
}

/// Write `bytes` to `dest` whole: into a file beside it, then put in its place.
fn put(dest: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".lodestar-new");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Tell the desktop the icons changed, the standard way: the theme folder's time is moved on
/// (icon caches older than it are no longer trusted), and GTK's cache of the folder is rebuilt
/// when there is one.
pub fn refresh(hicolor: &Path) {
    if let Ok(dir) = std::fs::File::open(hicolor)
        && let Err(e) = dir.set_modified(std::time::SystemTime::now())
    {
        log::debug!("menu icon: touching {}: {e}", hicolor.display());
    }
    if cfg!(test) || !hicolor.join("icon-theme.cache").is_file() {
        return;
    }
    let mut cmd = std::process::Command::new("gtk-update-icon-cache");
    cmd.args(["-q", "-t"]).arg(hicolor).stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(crate::launch::strip_env_var) {
            cmd.env_remove(k);
        }
    }
    match cmd.status() {
        Ok(s) if !s.success() => log::info!("menu icon: gtk-update-icon-cache ended with {s}"),
        Err(e) => log::debug!("menu icon: no gtk-update-icon-cache ({e})"),
        Ok(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BUILTINS, builtin, default_builtin, export};
    use super::*;
    use std::sync::Arc;

    fn candidates(own: Option<&image::RgbaImage>) -> Vec<Art> {
        let mut v: Vec<Art> = BUILTINS.iter().map(Art::Builtin).collect();
        v.extend(own.map(|i| Art::Image(Arc::new(i.clone()))));
        v
    }

    fn index(id: &str) -> usize {
        BUILTINS.iter().position(|b| b.id == id).unwrap()
    }

    /// No icon under Lodestar's name: missing (nothing is written then).
    #[test]
    fn an_empty_theme_folder_has_no_menu_icon() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check(&dir.path().join("hicolor"), &candidates(None)), Found::Missing);
        std::fs::create_dir_all(dir.path().join("hicolor/48x48/apps")).unwrap();
        std::fs::write(dir.path().join("hicolor/48x48/apps/other.png"), b"x").unwrap();
        assert_eq!(check(&dir.path().join("hicolor"), &candidates(None)), Found::Missing);
    }

    /// What install.sh and `--export-icons` put there is Lodestar's own default icon.
    #[test]
    fn the_exported_icons_are_ours() {
        let dir = tempfile::tempdir().unwrap();
        export(dir.path()).unwrap();
        assert_eq!(check(dir.path(), &candidates(None)), Found::Ours(index(default_builtin().id)));
    }

    /// Changing to another built-in icon, to the user's own image and back: each time all files
    /// are that icon, and still ours.
    #[test]
    fn each_choice_written_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        export(dir.path()).unwrap();
        let own = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8 * 4, y as u8 * 4, 90, 255]));
        let all = candidates(Some(&own));
        apply(dir.path(), &Art::Builtin(builtin("star-chart").unwrap())).unwrap();
        assert_eq!(check(dir.path(), &all), Found::Ours(index("star-chart")));
        apply(dir.path(), &all[BUILTINS.len()]).unwrap();
        assert_eq!(check(dir.path(), &all), Found::Ours(BUILTINS.len()));
        assert!(!dir.path().join("scalable/apps/lodestar.svg").exists(), "no scalable icon for a picture");
        apply(dir.path(), &Art::Builtin(default_builtin())).unwrap();
        assert_eq!(check(dir.path(), &all), Found::Ours(index(default_builtin().id)));
        // Nothing left over beside the icons.
        let stray: Vec<_> =
            walk(dir.path()).into_iter().filter(|p| p.to_string_lossy().contains(".lodestar-new")).collect();
        assert!(stray.is_empty(), "{stray:?}");
    }

    /// Another program's icon under Lodestar's name is never Lodestar's: a picture of its own,
    /// another SVG, a link, a file in a folder Lodestar never writes.
    #[test]
    fn someone_elses_icon_is_not_ours() {
        type Spoil<'a> = &'a dyn Fn(&Path);
        let others: [(&str, Spoil); 4] = [
            ("another picture", &|h: &Path| {
                let img = image::RgbaImage::from_pixel(48, 48, image::Rgba([255, 0, 0, 255]));
                img.save(h.join("48x48/apps/lodestar.png")).unwrap();
            }),
            ("another svg", &|h: &Path| std::fs::write(h.join("scalable/apps/lodestar.svg"), b"<svg/>").unwrap()),
            ("a link", &|h: &Path| {
                let p = h.join("48x48/apps/lodestar.png");
                std::fs::rename(&p, h.join("real.png")).unwrap();
                std::os::unix::fs::symlink(h.join("real.png"), &p).unwrap();
            }),
            ("an odd folder", &|h: &Path| {
                std::fs::create_dir_all(h.join("48x48@2/apps")).unwrap();
                std::fs::copy(h.join("96x96/apps/lodestar.png"), h.join("48x48@2/apps/lodestar.png")).unwrap();
            }),
        ];
        for (what, spoil) in others {
            let dir = tempfile::tempdir().unwrap();
            export(dir.path()).unwrap();
            spoil(dir.path());
            assert!(matches!(check(dir.path(), &candidates(None)), Found::Foreign(_)), "{what}");
        }
    }

    /// Files of two different icons together are not one of Lodestar's icons.
    #[test]
    fn a_mix_of_icons_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        export(dir.path()).unwrap();
        let other = Art::Builtin(builtin("star-chart").unwrap());
        std::fs::write(dir.path().join("64x64/apps/lodestar.png"), crate::icon::png(&other, 64).unwrap()).unwrap();
        assert!(matches!(check(dir.path(), &candidates(None)), Found::Foreign(_)));
    }

    /// The same icon drawn slightly differently (an older SVG library) is still the same icon.
    #[test]
    fn small_drawing_differences_are_the_same_icon() {
        let a = Art::Builtin(default_builtin()).render(32).unwrap();
        let mut b = a.clone();
        for (i, v) in b.iter_mut().enumerate() {
            if i % 7 == 0 {
                *v = v.saturating_add(3);
            }
        }
        assert!(distance(&a, &b) < SAME);
        let other = Art::Builtin(builtin("star-chart").unwrap()).render(32).unwrap();
        assert!(distance(&a, &other) > SAME * 4.0);
    }

    fn walk(p: &Path) -> Vec<PathBuf> {
        let mut v = vec![];
        for e in std::fs::read_dir(p).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                v.extend(walk(&e.path()));
            } else {
                v.push(e.path());
            }
        }
        v
    }
}
