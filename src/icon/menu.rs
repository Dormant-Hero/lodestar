//! The menu icon: the `lodestar` icon in the user's own icon theme folder
//! (`~/.local/share/icons/hicolor/<N>x<N>/apps/lodestar.png` and `scalable/apps/lodestar.svg`),
//! which install.sh puts there for its menu entries (`Icon=lodestar`). On Wayland the taskbar
//! shows it too: the window's app id "lodestar" leads to that entry.
//!
//! Lodestar changes these files only when every one of them is Lodestar's own ([`check`]): one of
//! its icons as Lodestar draws them, or a file it wrote before, by the list of hashes it keeps
//! ([`Record`]: the user's earlier picture, or a change that was cut off halfway). An AppImage
//! tool (Gear Lever, AppImageLauncher) keeps its own copy of the icon under another name, and a
//! menu entry Lodestar didn't write is never touched; then Settings says the menu icon can't be
//! changed from Lodestar. For a menu entry of its own (app_menu.rs) Lodestar puts the icons there
//! ([`put`]) and takes them away again ([`remove`]).

use super::{Art, custom};
use crate::fsutil::write_atomic;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The icon's name in the theme (`Icon=lodestar`).
pub const NAME: &str = "lodestar";

/// What is in the user's icon theme folder under Lodestar's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// No `lodestar` icon: Lodestar wasn't installed with install.sh (or was uninstalled).
    Missing,
    /// Lodestar's own icons. The candidates given to [`check`] that every file shows, by index:
    /// none for the user's earlier picture or a mix of icons.
    Ours(Vec<usize>),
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

/// The files Lodestar wrote as the menu icon: their SHA-256, one per line, in its data folder.
#[derive(Clone, Debug)]
pub struct Record(PathBuf);

impl Record {
    pub fn new(data_dir: &Path) -> Record {
        Record(data_dir.join("menu-icon.sha256"))
    }

    fn read(&self) -> BTreeSet<String> {
        let bytes = custom::read_limited(&self.0).unwrap_or_default();
        String::from_utf8_lossy(&bytes).lines().map(str::to_string).collect()
    }

    fn write(&self, hashes: &BTreeSet<String>) -> std::io::Result<()> {
        let mut text = hashes.iter().cloned().collect::<Vec<_>>().join("\n");
        text.push('\n');
        write_atomic(&self.0, text.as_bytes())
    }

    /// Beside the record from before the first icon of a change is written until the desktop was
    /// told: a start that finds it finishes the change ([`outdated`]).
    fn under_way(&self) -> PathBuf {
        self.0.with_extension("changing")
    }

    /// The change is over, or there is nothing of Lodestar's left to change.
    pub fn settled(&self) {
        if let Err(e) = gone(std::fs::remove_file(self.under_way())) {
            log::debug!("menu icon: {e}");
        }
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What is in a folder; None when there is no such folder. An error when it can't be read: whose
/// icons are in it isn't known then.
fn listed(dir: &Path) -> Result<Option<std::fs::ReadDir>, String> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::read_dir(dir) {
        Ok(entries) => Ok(Some(entries)),
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),
        Err(e) => Err(format!("{} can't be read ({e})", dir.display())),
    }
}

/// The files under Lodestar's name: `(size folder, file)`, the folder `None` for `scalable`. An
/// error says what is there that Lodestar never writes (so it writes nothing at all).
fn files(hicolor: &Path) -> Result<Vec<(Option<u32>, PathBuf)>, String> {
    let mut out = vec![];
    let Some(dirs) = listed(hicolor)? else { return Ok(out) };
    // A linked folder leads elsewhere (another theme, a dotfiles folder).
    let linked = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
    if linked(hicolor) {
        return Err(format!("{} is a link", hicolor.display()));
    }
    for d in dirs.flatten() {
        let apps = d.path().join("apps");
        if let Some(p) = [d.path(), apps.clone()].into_iter().find(|p| linked(p)) {
            return Err(format!("{} is a link", p.display()));
        }
        let Some(entries) = listed(&apps)? else { continue };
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
const SAME: f64 = 1.0;

/// Whether `bytes`, the file of `size`, show `art` as Lodestar draws it.
fn shows(bytes: &[u8], img: Option<&image::RgbaImage>, size: Option<u32>, art: &Art) -> bool {
    match (size, art) {
        (None, Art::Builtin(b)) => bytes == b.svg(),
        (None, Art::Image(_)) => false,
        (Some(n), art) => img.is_some_and(|i| art.render(n).is_some_and(|want| distance(i.as_raw(), &want) < SAME)),
    }
}

/// Whether the `lodestar` icons in `hicolor` are Lodestar's own, and which of `candidates`
/// (Lodestar's built-in icons and the user's own image) they show.
pub fn check(hicolor: &Path, record: &Record, candidates: &[Art]) -> Found {
    let files = match files(hicolor) {
        Ok(f) => f,
        Err(why) => return Found::Foreign(why),
    };
    if files.is_empty() {
        return Found::Missing;
    }
    let written = record.read();
    let mut all: Vec<usize> = (0..candidates.len()).collect();
    for (size, p) in &files {
        let Ok(bytes) = custom::read_limited(p) else {
            return Found::Foreign(format!("{} can't be read", p.display()));
        };
        // The picture, when it has its folder's size.
        let img = size.filter(|n| custom::dimensions(&bytes) == Some((*n, *n))).and_then(|_| {
            Some(image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.into_rgba8())
        });
        let these: Vec<usize> =
            (0..candidates.len()).filter(|&i| shows(&bytes, img.as_ref(), *size, &candidates[i])).collect();
        if these.is_empty() && !written.contains(&sha256(&bytes)) {
            return Found::Foreign(format!("{} isn't one of Lodestar's icons", p.display()));
        }
        all.retain(|i| these.contains(i));
    }
    Found::Ours(all)
}

/// Whether the menu doesn't show `now`, the icon in use, by a few of its files: quick enough for
/// every start. The scalable one is what [`apply`] changes last, so it tells of an icon Lodestar no
/// longer offers ([`super::RETIRED`]) and of the default that install.sh put over the chosen one; the
/// small ones tell of `now` as it was drawn before. A change that was cut off left its mark
/// ([`Record::under_way`]). ([`check`] says whether the files are Lodestar's.)
pub fn outdated(hicolor: &Path, record: &Record, now: &Art) -> bool {
    if record.under_way().exists() {
        return true;
    }
    let svg = custom::read_limited(&hicolor.join(format!("scalable/apps/{NAME}.svg")));
    let (Ok(svg), Art::Builtin(b)) = (&svg, now) else { return svg.is_ok() };
    let same = |n: u32| {
        let Ok(bytes) = custom::read_limited(&hicolor.join(format!("{n}x{n}/apps/{NAME}.png"))) else { return true };
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok();
        shows(&bytes, img.map(|i| i.into_rgba8()).as_ref(), Some(n), now)
    };
    b.svg() != svg.as_slice() || ![16, 24, 32].into_iter().all(same)
}

/// Write `art` over Lodestar's own icons in `hicolor` (only after [`check`] found them ours):
/// every usual size and any other size that was there, each file whole. A built-in icon also
/// gets the scalable SVG; the user's own image has none, so an old one is removed. `record` names
/// the new files before the first is written, so a change cut off halfway is still known as
/// Lodestar's. [`announce`] ends the change.
pub fn apply(hicolor: &Path, record: &Record, art: &Art) -> anyhow::Result<()> {
    let mut sizes = BTreeSet::from(super::EXPORT_SIZES);
    sizes.extend(files(hicolor).map_err(anyhow::Error::msg)?.into_iter().filter_map(|(size, _)| size));
    let mut new = vec![];
    for n in sizes {
        new.push((hicolor.join(format!("{n}x{n}/apps/{NAME}.png")), super::png(art, n)?));
    }
    let scalable = hicolor.join(format!("scalable/apps/{NAME}.svg"));
    if let Art::Builtin(b) = art {
        new.push((scalable.clone(), b.svg().to_vec()));
    }
    let hashes: BTreeSet<String> = new.iter().map(|(_, bytes)| sha256(bytes)).collect();
    write_atomic(&record.under_way(), b"")?;
    record.write(&record.read().union(&hashes).cloned().collect())?;
    for (p, bytes) in &new {
        write_atomic(p, bytes)?;
    }
    if let Art::Image(_) = art {
        gone(std::fs::remove_file(&scalable))?;
    }
    // Nothing of an earlier icon is left: only these are Lodestar's now.
    record.write(&hashes)?;
    Ok(())
}

/// Put `art` in the menu for an entry Lodestar adds there (app_menu.rs): the first icons under its
/// name, or in place of its own ([`check`] with `known`). False: another program's icon is there and
/// stays. [`announce`] ends the change.
pub fn put(hicolor: &Path, record: &Record, art: &Art, known: &[Art]) -> anyhow::Result<bool> {
    if let Found::Foreign(why) = check(hicolor, record, known) {
        log::info!("menu icon left as it is: {why}");
        return Ok(false);
    }
    apply(hicolor, record, art)?;
    Ok(true)
}

/// Remove Lodestar's icons from the menu, when every one there is its own. Whether they were. The
/// folders stay; [`announce`] ends the change.
pub fn remove(hicolor: &Path, record: &Record, known: &[Art]) -> std::io::Result<bool> {
    match check(hicolor, record, known) {
        Found::Ours(_) => {}
        Found::Missing => return Ok(false),
        Found::Foreign(why) => {
            log::info!("menu icon left as it is: {why}");
            return Ok(false);
        }
    }
    // The scalable one goes first (it sorts first), and no mark of a change stays: no start puts
    // back what is gone ([`outdated`]).
    record.settled();
    for (_, p) in files(hicolor).map_err(std::io::Error::other)? {
        gone(std::fs::remove_file(p))?;
    }
    gone(std::fs::remove_file(&record.0))?;
    Ok(true)
}

/// Removing a file that isn't there is fine.
fn gone(r: std::io::Result<()>) -> std::io::Result<()> {
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Tell the desktop the icons changed, the standard way: the theme folder's time is moved on
/// (icon caches older than it are no longer trusted), and GTK's cache of the folder is rebuilt
/// when there is one. On KDE its running programs are told too ([`super::kde`]).
pub fn refresh(hicolor: &Path) {
    if let Ok(dir) = std::fs::File::open(hicolor)
        && let Err(e) = dir.set_modified(std::time::SystemTime::now())
    {
        log::debug!("menu icon: touching {}: {e}", hicolor.display());
    }
    if cfg!(test) {
        return;
    }
    if hicolor.join("icon-theme.cache").is_file() {
        rebuild_gtk_cache(hicolor);
    }
    super::kde::icons_changed();
}

/// Tell the desktop of a change made with [`apply`], which is over then.
pub fn announce(hicolor: &Path, record: &Record) {
    refresh(hicolor);
    record.settled();
}

/// [`announce`] at a start, where the window waits for it: for at most `limit`, then it goes on by
/// itself (a session bus that doesn't answer, a tool that hangs).
pub fn announce_within(hicolor: &Path, record: &Record, limit: std::time::Duration) {
    let (done, wait) = std::sync::mpsc::channel();
    let (dir, record) = (hicolor.to_path_buf(), record.clone());
    let run = move || {
        announce(&dir, &record);
        let _ = done.send(());
    };
    if let Err(e) = std::thread::Builder::new().name("menu-icon".into()).spawn(run) {
        log::warn!("menu icon: no thread ({e})");
    } else if wait.recv_timeout(limit).is_err() {
        log::info!("menu icon: the desktop is still being told");
    }
}

fn rebuild_gtk_cache(hicolor: &Path) {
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

    fn own(shade: u8) -> Art {
        Art::Image(Arc::new(image::RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba([x as u8 * 4, y as u8 * 4, shade, 255])
        })))
    }

    fn candidates() -> Vec<Art> {
        BUILTINS.iter().map(Art::Builtin).collect()
    }

    fn index(id: &str) -> usize {
        BUILTINS.iter().position(|b| b.id == id).unwrap()
    }

    fn star() -> Art {
        Art::Builtin(builtin("star-chart").unwrap())
    }

    /// A theme folder with the icons install.sh puts there, and where the record goes.
    fn installed() -> (tempfile::TempDir, PathBuf, Record) {
        let dir = tempfile::tempdir().unwrap();
        let hicolor = dir.path().join("hicolor");
        export(&hicolor).unwrap();
        let record = Record::new(&dir.path().join("data"));
        (dir, hicolor, record)
    }

    /// No icon under Lodestar's name: missing (nothing is written then).
    #[test]
    fn an_empty_theme_folder_has_no_menu_icon() {
        let dir = tempfile::tempdir().unwrap();
        let (hicolor, record) = (dir.path().join("hicolor"), Record::new(dir.path()));
        assert_eq!(check(&hicolor, &record, &candidates()), Found::Missing);
        std::fs::create_dir_all(hicolor.join("48x48/apps")).unwrap();
        std::fs::write(hicolor.join("48x48/apps/other.png"), b"x").unwrap();
        assert_eq!(check(&hicolor, &record, &candidates()), Found::Missing);
    }

    /// What install.sh and `--export-icons` put there is Lodestar's own default icon.
    #[test]
    fn the_exported_icons_are_ours() {
        let (_dir, hicolor, record) = installed();
        assert_eq!(check(&hicolor, &record, &candidates()), Found::Ours(vec![index(default_builtin().id)]));
    }

    /// Changing to another built-in icon, to the user's own image and back: each time all files
    /// are that icon, still ours, and nothing else is written.
    #[test]
    fn each_choice_written_is_found_again() {
        let (_dir, hicolor, record) = installed();
        let mut all = candidates();
        all.push(own(90));
        std::fs::write(hicolor.join("48x48/apps/other.png"), b"x").unwrap();
        let before = walk(&hicolor);
        apply(&hicolor, &record, &star()).unwrap();
        assert_eq!(check(&hicolor, &record, &all), Found::Ours(vec![index("star-chart")]));
        apply(&hicolor, &record, &own(90)).unwrap();
        assert_eq!(check(&hicolor, &record, &all), Found::Ours(vec![BUILTINS.len()]));
        assert!(!hicolor.join("scalable/apps/lodestar.svg").exists(), "no scalable icon for a picture");
        apply(&hicolor, &record, &Art::Builtin(default_builtin())).unwrap();
        assert_eq!(check(&hicolor, &record, &all), Found::Ours(vec![index(default_builtin().id)]));
        assert_eq!(walk(&hicolor), before, "the same files as at first");
        assert_eq!(std::fs::read(hicolor.join("48x48/apps/other.png")).unwrap(), b"x");
    }

    /// The user's picture replaced by another one: the old one in the menu is still ours.
    #[test]
    fn an_earlier_picture_of_the_users_is_ours() {
        let (_dir, hicolor, record) = installed();
        apply(&hicolor, &record, &own(0)).unwrap();
        let mut all = candidates();
        all.push(own(255));
        assert_eq!(check(&hicolor, &record, &all), Found::Ours(vec![]));
        let lost = Record::new(Path::new("/nonexistent"));
        assert!(matches!(check(&hicolor, &lost, &all), Found::Foreign(_)), "without the record it could be anyone's");
    }

    /// A change that stopped halfway (a full disk) leaves files that are all ours, so it can be
    /// tried again.
    #[test]
    fn a_change_cut_off_halfway_can_be_tried_again() {
        let (_dir, hicolor, record) = installed();
        // Nothing can be put where 96x96's folder should be.
        std::fs::remove_dir_all(hicolor.join("96x96")).unwrap();
        std::fs::write(hicolor.join("96x96"), b"in the way").unwrap();
        assert!(apply(&hicolor, &record, &own(90)).is_err());
        assert_eq!(check(&hicolor, &record, &candidates()), Found::Ours(vec![]), "two icons mixed");
        std::fs::remove_file(hicolor.join("96x96")).unwrap();
        apply(&hicolor, &record, &own(90)).unwrap();
        let mut all = candidates();
        all.push(own(90));
        assert_eq!(check(&hicolor, &record, &all), Found::Ours(vec![BUILTINS.len()]));
    }

    /// Another program's icon under Lodestar's name is never Lodestar's: a picture of its own,
    /// another SVG, a link, a linked folder, a file in a folder Lodestar never writes.
    #[test]
    fn someone_elses_icon_is_not_ours() {
        type Spoil<'a> = &'a dyn Fn(&Path);
        let link = |from: PathBuf, to: PathBuf| {
            std::fs::rename(&from, &to).unwrap();
            std::os::unix::fs::symlink(&to, &from).unwrap();
        };
        let others: [(&str, Spoil); 8] = [
            ("another picture", &|h: &Path| {
                let img = image::RgbaImage::from_pixel(48, 48, image::Rgba([255, 0, 0, 255]));
                img.save(h.join("48x48/apps/lodestar.png")).unwrap();
            }),
            ("another svg", &|h: &Path| std::fs::write(h.join("scalable/apps/lodestar.svg"), b"<svg/>").unwrap()),
            ("another format", &|h: &Path| std::fs::write(h.join("48x48/apps/lodestar.xpm"), b"x").unwrap()),
            ("a link", &|h: &Path| link(h.join("48x48/apps/lodestar.png"), h.join("real.png"))),
            ("a linked folder", &|h: &Path| link(h.join("48x48"), h.with_file_name("elsewhere"))),
            ("a linked apps folder", &|h: &Path| link(h.join("48x48/apps"), h.with_file_name("elsewhere"))),
            ("a linked theme folder", &|h: &Path| link(h.to_path_buf(), h.with_file_name("elsewhere"))),
            ("an odd folder", &|h: &Path| {
                std::fs::create_dir_all(h.join("48x48@2/apps")).unwrap();
                std::fs::copy(h.join("96x96/apps/lodestar.png"), h.join("48x48@2/apps/lodestar.png")).unwrap();
            }),
        ];
        for (what, spoil) in others {
            let (_dir, hicolor, record) = installed();
            spoil(&hicolor);
            assert!(matches!(check(&hicolor, &record, &candidates()), Found::Foreign(_)), "{what}");
        }
    }

    /// For an entry of Lodestar's own: icons where there were none, any choice, and gone again with
    /// nothing else touched.
    #[test]
    fn icons_are_put_in_an_empty_folder_and_removed_again() {
        for art in [star(), own(90)] {
            let dir = tempfile::tempdir().unwrap();
            let (hicolor, record) = (dir.path().join("hicolor"), Record::new(&dir.path().join("data")));
            std::fs::create_dir_all(hicolor.join("48x48/apps")).unwrap();
            std::fs::write(hicolor.join("48x48/apps/other.png"), b"x").unwrap();
            let before = walk(&hicolor);
            assert!(!remove(&hicolor, &record, &candidates()).unwrap(), "nothing there");
            assert!(put(&hicolor, &record, &art, &candidates()).unwrap());
            announce(&hicolor, &record);
            let mut all = candidates();
            all.push(art.clone());
            assert!(matches!(check(&hicolor, &record, &all), Found::Ours(v) if !v.is_empty()));
            assert!(!outdated(&hicolor, &record, &art));
            assert!(remove(&hicolor, &record, &candidates()).unwrap());
            assert_eq!(walk(&hicolor), before);
            assert_eq!(walk(&dir.path().join("data")), BTreeSet::new(), "no list of icons that aren't there");
            assert!(!outdated(&hicolor, &record, &art), "no start puts them back");
        }
    }

    /// Another program's icon under Lodestar's name is neither replaced nor removed, and none of
    /// Lodestar's beside it.
    #[test]
    fn someone_elses_icon_is_neither_replaced_nor_removed() {
        let (_dir, hicolor, record) = installed();
        std::fs::write(hicolor.join("48x48/apps/lodestar.png"), b"theirs").unwrap();
        let before = walk(&hicolor);
        assert!(!put(&hicolor, &record, &star(), &candidates()).unwrap());
        assert!(!remove(&hicolor, &record, &candidates()).unwrap());
        assert_eq!(walk(&hicolor), before);
        assert_eq!(std::fs::read(hicolor.join("48x48/apps/lodestar.png")).unwrap(), b"theirs");
    }

    /// The same icon drawn slightly differently (an older SVG library) is still the same icon;
    /// another icon, or this one with a mark in a corner, isn't.
    #[test]
    fn small_drawing_differences_are_the_same_icon() {
        let a = Art::Builtin(default_builtin()).render(48).unwrap();
        let mut b = a.clone();
        b.iter_mut().step_by(7).for_each(|v| *v = v.saturating_add(3));
        assert!(distance(&a, &b) < SAME);
        assert!(distance(&a, &star().render(48).unwrap()) > SAME * 4.0);
        let mut badge = image::RgbaImage::from_raw(48, 48, a.clone()).unwrap();
        for (x, y) in (32..44).flat_map(|x| (32..44).map(move |y| (x, y))) {
            badge.put_pixel(x, y, image::Rgba([220, 40, 40, 255]));
        }
        assert!(distance(&a, badge.as_raw()) > SAME, "{}", distance(&a, badge.as_raw()));
    }

    fn walk(p: &Path) -> BTreeSet<PathBuf> {
        let mut v = BTreeSet::new();
        for e in std::fs::read_dir(p).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                v.extend(walk(&e.path()));
            } else {
                v.insert(e.path());
            }
        }
        v
    }
}
