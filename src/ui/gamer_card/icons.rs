//! The gamer card's icon sets: the pictures for the level, each tier, the controller chip and
//! the rarity grades. The player picks one (`CardConfig::icons`): stars and gems (drawn as
//! meshes in `paint`), a built-in set (SVG in `assets/gamer-card/icons/<set>-<mark>.svg`
//! whose colour placeholders are filled in with the tier's or level's colour, rasterised once
//! per colour and size), or a set of their own: a folder of pictures under
//! `<data>/gamer-card-icons/`, loaded through the image cache like theme pictures. A picture
//! a set doesn't have (or can't be shown) falls back to the star or gem for its place.

use crate::achievements::card::{Grade, Tier};
use crate::app::AppState;
use crate::images::ImgSize;
use egui::{Color32, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// The places a set has a picture for; their names are also the player's file names.
pub const SLOTS: [&str; 13] = [
    "rookie",
    "apprentice",
    "journeyman",
    "expert",
    "master",
    "grandmaster",
    "level",
    "chip",
    "common",
    "uncommon",
    "rare",
    "very-rare",
    "legendary",
];
const LEVEL: usize = 6;
const CHIP: usize = 7;

/// What a picture stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Tier(Tier),
    /// The level emblem.
    Level,
    /// The level chip in controller mode.
    Chip,
    Grade(Grade),
}

impl Mark {
    pub fn slot(self) -> usize {
        match self {
            Mark::Tier(t) => t.index(),
            Mark::Level => LEVEL,
            Mark::Chip => CHIP,
            Mark::Grade(g) => 8 + Grade::ALL.iter().position(|x| *x == g).unwrap_or(0),
        }
    }
}

// ------------------------------------------------------------------ built-in sets

/// The sets that come with Lodestar (besides the stars).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Builtin {
    /// A wooden plaque up to a grand trophy.
    Trophies,
    /// Shields: a wooden buckler up to a dragon crest.
    Crests,
    /// Weapons: a dagger up to a crowned greatsword.
    Blades,
    /// Emblems: a rune stone up to a great crown.
    Sigils,
    /// An egg that hatches and grows into a great dragon.
    Dragons,
}

impl Builtin {
    pub const ALL: [Builtin; 5] =
        [Builtin::Trophies, Builtin::Crests, Builtin::Blades, Builtin::Sigils, Builtin::Dragons];

    pub fn id(self) -> &'static str {
        match self {
            Builtin::Trophies => "trophies",
            Builtin::Crests => "crests",
            Builtin::Blades => "blades",
            Builtin::Sigils => "sigils",
            Builtin::Dragons => "dragons",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Builtin::Trophies => "Trophies",
            Builtin::Crests => "Crests",
            Builtin::Blades => "Blades",
            Builtin::Sigils => "Sigils",
            Builtin::Dragons => "Dragons",
        }
    }

    /// The set's drawings: the six tiers, the level emblem, the chip (the rarity grades stay
    /// gems).
    pub fn svgs(self) -> &'static [&'static str; 8] {
        macro_rules! set {
            ($id:literal) => {
                [
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-rookie.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-apprentice.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-journeyman.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-expert.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-master.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-grandmaster.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-emblem.svg")),
                    include_str!(concat!("../../../assets/gamer-card/icons/", $id, "-chip.svg")),
                ]
            };
        }
        static TROPHIES: [&str; 8] = set!("trophies");
        static CRESTS: [&str; 8] = set!("crests");
        static BLADES: [&str; 8] = set!("blades");
        static SIGILS: [&str; 8] = set!("sigils");
        static DRAGONS: [&str; 8] = set!("dragons");
        match self {
            Builtin::Trophies => &TROPHIES,
            Builtin::Crests => &CRESTS,
            Builtin::Blades => &BLADES,
            Builtin::Sigils => &SIGILS,
            Builtin::Dragons => &DRAGONS,
        }
    }

    /// Where the level's number sits in the emblem, below its centre (a share of its radius):
    /// the middle of the badge's face (its drawing is 2.25 radii across).
    fn number_drop(self) -> f32 {
        let face_y = match self {
            Builtin::Trophies => 42.0,
            Builtin::Crests => 44.0,
            Builtin::Blades => 50.0,
            Builtin::Sigils => 54.0,
            Builtin::Dragons => 55.0,
        };
        (face_y - 50.0) / 100.0 * 2.25
    }
}

/// The setting's value for the stars (the default).
pub const STARS: &str = "stars";
/// A player's set is chosen as this and its folder's name.
const OWN: &str = "own:";

/// A drawing's SVG with its placeholders filled in from `colour`: $M itself, $D darker, $S much
/// darker, $L lighter, $H nearly white.
pub fn coloured(svg: &str, colour: Color32) -> String {
    let rgb = [colour.r(), colour.g(), colour.b()];
    let mix = |t: f32, to: f32| rgb.map(|v| (f32::from(v) + (to - f32::from(v)) * t).round() as u8);
    let hex = |v: [u8; 3]| format!("#{:02x}{:02x}{:02x}", v[0], v[1], v[2]);
    svg.replace("$M", &hex(rgb))
        .replace("$D", &hex(mix(0.45, 0.0)))
        .replace("$S", &hex(mix(0.72, 0.0)))
        .replace("$L", &hex(mix(0.45, 255.0)))
        .replace("$H", &hex(mix(0.8, 255.0)))
}

/// Built-in drawings are rendered in steps of this many pixels (a resize doesn't render every
/// size), and never larger than `MAX_PX`.
const STEP: u32 = 16;
const MAX_PX: u32 = 512;

/// At most this many built-in pictures are kept rendered (a card draws about 14; more come
/// with zooming and resizing).
const KEPT: usize = 64;

type Key = (Builtin, usize, [u8; 4], u32);
type Cache = Arc<Mutex<HashMap<Key, Option<TextureHandle>>>>;

fn builtin_texture(ctx: &Context, set: Builtin, slot: usize, colour: Color32, px: u32) -> Option<TextureHandle> {
    let svg = set.svgs().get(slot)?;
    let cache: Cache =
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("ls_gamer_card_icons")).clone());
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    remember(&mut cache, (set, slot, colour.to_array(), px), || {
        let img = super::rasterize(coloured(svg, colour).as_bytes(), px)?;
        let name = format!("gamer-card-icon-{}-{slot}-{px}", set.id());
        Some(ctx.load_texture(name, img, TextureOptions::LINEAR))
    })
}

/// `key`'s picture, made once. Another set's pictures are let go when one of this set is made,
/// and all of them when `KEPT` are kept.
fn remember<T: Clone>(cache: &mut HashMap<Key, T>, key: Key, make: impl FnOnce() -> T) -> T {
    if let Some(v) = cache.get(&key) {
        return v.clone();
    }
    cache.retain(|k, _| k.0 == key.0);
    if cache.len() >= KEPT {
        cache.clear();
    }
    cache.entry(key).or_insert_with(make).clone()
}

// ------------------------------------------------------------------ the player's sets

/// The player's sets live in this folder of Lodestar's data folder, one folder each.
pub fn own_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("gamer-card-icons")
}

/// At most this many of the player's sets are listed (by name).
pub const MAX_SETS: usize = 50;
/// A set's folder name is used up to this many characters (longer ones are left out).
pub const MAX_NAME_CHARS: usize = 60;
/// A picture over this size isn't shown (its place keeps the star or gem).
pub const MAX_PICTURE_BYTES: u64 = 8 * 1024 * 1024;
/// The picture types a set's files may be, in the order they are looked for.
pub const EXTENSIONS: [&str; 5] = ["png", "svg", "webp", "jpg", "jpeg"];
/// The folder is looked at again at most this often.
const RESCAN: Duration = Duration::from_secs(3);

/// A place's file in a player's set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum File {
    Missing,
    /// Over `MAX_PICTURE_BYTES`.
    TooBig(PathBuf),
    Found(PathBuf, (u64, SystemTime)),
}

/// One of the player's sets as found in its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSet {
    pub name: String,
    pub files: Vec<File>,
}

impl OwnSet {
    /// How many places have a picture that will be shown.
    pub fn found(&self) -> usize {
        self.files.iter().filter(|f| matches!(f, File::Found(..))).count()
    }
}

/// The icon folder and each set's folder are read up to this many entries.
const MAX_FOLDER_ENTRIES: usize = 1000;

/// Read the player's sets in `dir` (no cache): folders with a usable name, by name, at most
/// `MAX_SETS`; in each, the file `<place>.<ext>` per place (any upper or lower case).
pub fn scan(dir: &Path) -> Vec<OwnSet> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let entries = entries.take(MAX_FOLDER_ENTRIES);
    let is_dir =
        |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()));
    // Names first (no file looked at for a name that can't be a set), then folders only.
    let mut found: Vec<(String, std::fs::DirEntry)> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok().filter(|n| usable_name(n)).map(|n| (n, e)))
        .collect();
    found.sort_by_key(|(n, _)| n.to_lowercase());
    found
        .into_iter()
        .filter(|(_, e)| is_dir(e))
        .take(MAX_SETS)
        .map(|(name, _)| {
            let files = files(&dir.join(&name));
            OwnSet { name, files }
        })
        .collect()
}

/// A set folder's picture per place, from one listing of the folder.
fn files(folder: &Path) -> Vec<File> {
    let mut by_name: HashMap<String, PathBuf> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(folder) {
        for e in entries.flatten().take(MAX_FOLDER_ENTRIES) {
            if let Ok(n) = e.file_name().into_string() {
                by_name.entry(n.to_lowercase()).or_insert_with(|| e.path());
            }
        }
    }
    SLOTS.iter().map(|slot| find(&by_name, slot)).collect()
}

fn usable_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && n.chars().count() <= MAX_NAME_CHARS && !n.chars().any(char::is_control)
}

fn find(by_name: &HashMap<String, PathBuf>, slot: &str) -> File {
    for ext in EXTENSIONS {
        let Some(p) = by_name.get(&format!("{slot}.{ext}")).cloned() else { continue };
        // Only plain files (a link is followed; a device, pipe or folder isn't a picture).
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if !meta.is_file() {
            continue;
        }
        if meta.len() > MAX_PICTURE_BYTES {
            return File::TooBig(p);
        }
        let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        return File::Found(p, (meta.len(), at));
    }
    File::Missing
}

/// The last scan of a folder, when, and pictures changed since (to load them again).
struct Scanned {
    at: Instant,
    sets: Arc<Vec<OwnSet>>,
    changed: Vec<PathBuf>,
}

fn scans() -> &'static Mutex<HashMap<PathBuf, Scanned>> {
    static SCANS: OnceLock<Mutex<HashMap<PathBuf, Scanned>>> = OnceLock::new();
    SCANS.get_or_init(Default::default)
}

/// The player's sets in `dir`, looked at again at most every `RESCAN`.
pub fn own_sets(dir: &Path) -> Arc<Vec<OwnSet>> {
    let mut scans = scans().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = scans.get(dir)
        && s.at.elapsed() < RESCAN
    {
        return s.sets.clone();
    }
    let sets = Arc::new(scan(dir));
    let entry = scans.entry(dir.to_path_buf()).or_insert_with(|| Scanned {
        at: Instant::now(),
        sets: Arc::new(vec![]),
        changed: vec![],
    });
    // A picture replaced (another size or time) or added back is loaded again (one never loaded
    // isn't in the image cache, so forgetting it costs nothing).
    let before: HashMap<&PathBuf, &(u64, SystemTime)> = entry
        .sets
        .iter()
        .flat_map(|s| &s.files)
        .filter_map(|f| match f {
            File::Found(p, stamp) => Some((p, stamp)),
            _ => None,
        })
        .collect();
    for f in sets.iter().flat_map(|s| &s.files) {
        if let File::Found(p, stamp) = f
            && before.get(p).is_none_or(|b| *b != stamp)
        {
            entry.changed.push(p.clone());
        }
    }
    entry.at = Instant::now();
    entry.sets = sets.clone();
    sets
}

fn take_changed(dir: &Path) -> Vec<PathBuf> {
    let mut scans = scans().lock().unwrap_or_else(|e| e.into_inner());
    scans.get_mut(dir).map(|s| std::mem::take(&mut s.changed)).unwrap_or_default()
}

// ------------------------------------------------------------------ choosing

/// The choices for the setting, in order: (value, label).
pub fn choices(data_dir: &Path) -> Vec<(String, String)> {
    let mut v = vec![(STARS.to_string(), "Stars".to_string())];
    v.extend(Builtin::ALL.iter().map(|b| (b.id().to_string(), b.label().to_string())));
    v.extend(own_sets(&own_dir(data_dir)).iter().map(|s| (format!("{OWN}{}", s.name), format!("{} (yours)", s.name))));
    v
}

/// The label of the setting's value (a player's set that's gone: the stars it falls back to).
pub fn label(value: &str, data_dir: &Path) -> String {
    choices(data_dir).into_iter().find(|(v, _)| v == value).map_or_else(|| "Stars".to_string(), |(_, l)| l)
}

/// The setting's value as it shows: a player's set that's gone counts as the stars.
pub fn shown_value(value: &str, data_dir: &Path) -> String {
    choices(data_dir).into_iter().map(|(v, _)| v).find(|v| v == value).unwrap_or_else(|| STARS.to_string())
}

/// The player's set a setting's value names.
pub fn own_name(value: &str) -> Option<&str> {
    value.strip_prefix(OWN)
}

/// A place of a player's set this frame.
#[derive(Clone)]
pub enum Slot {
    /// No picture (or one that can't be shown): the star or gem.
    Fallback,
    /// Being loaded: nothing yet.
    Loading,
    Ready(TextureHandle),
}

/// The pictures to draw with this frame.
#[derive(Clone, Default)]
pub enum IconSet {
    #[default]
    Stars,
    Drawn(Builtin),
    /// A built-in set shown to choose from: drawn off the interface thread and kept beside the
    /// other sets' (`previews`).
    Preview(Builtin),
    Own(Arc<Vec<Slot>>),
}

impl IconSet {
    /// Where the level's number sits in the emblem, below its centre (a share of its radius).
    pub fn number_drop(&self) -> f32 {
        match self {
            IconSet::Stars => 0.0,
            IconSet::Drawn(b) | IconSet::Preview(b) => b.number_drop(),
            IconSet::Own(_) => 0.0,
        }
    }

    /// A player's set's picture for `mark` (None: not a player's set).
    pub fn own(&self, mark: Mark) -> Option<&Slot> {
        match self {
            IconSet::Own(slots) => Some(slots.get(mark.slot()).unwrap_or(&Slot::Fallback)),
            _ => None,
        }
    }
}

/// The set the player chose, with this frame's pictures.
pub fn resolve(st: &mut AppState) -> IconSet {
    let value = st.config.gamer_card.icons.clone();
    resolve_value(st, &value, None, ImgSize::Thumb)
}

/// The same with only the chip's picture loaded (controller mode's home screen).
pub fn resolve_chip(st: &mut AppState) -> IconSet {
    let value = st.config.gamer_card.icons.clone();
    resolve_value(st, &value, Some(Mark::Chip), ImgSize::Thumb)
}

/// The set a setting's `value` names, to choose from beside others (`only`: just that picture
/// of a player's set is loaded).
pub fn resolve_preview(st: &mut AppState, value: &str, only: Option<Mark>, size: ImgSize) -> IconSet {
    match resolve_value(st, value, only, size) {
        IconSet::Drawn(b) => IconSet::Preview(b),
        set => set,
    }
}

fn resolve_value(st: &mut AppState, value: &str, only: Option<Mark>, size: ImgSize) -> IconSet {
    if let Some(b) = Builtin::ALL.into_iter().find(|b| b.id() == value) {
        return IconSet::Drawn(b);
    }
    let Some(name) = own_name(value).map(str::to_string) else { return IconSet::Stars };
    let dir = own_dir(&st.paths.data_dir);
    let sets = own_sets(&dir);
    for p in take_changed(&dir) {
        st.images.invalidate(&p);
    }
    // The folder is gone (renamed, removed): the stars, until it's back.
    let Some(set) = sets.iter().find(|s| s.name == name) else { return IconSet::Stars };
    let slots = set
        .files
        .iter()
        .enumerate()
        .map(|(k, f)| match f {
            _ if only.is_some_and(|m| m.slot() != k) => Slot::Fallback,
            File::Found(p, _) => match st.images.get(p, size) {
                Some(t) => Slot::Ready(t),
                None if st.images.is_failed(p, size) => Slot::Fallback,
                None => Slot::Loading,
            },
            File::Missing | File::TooBig(_) => Slot::Fallback,
        })
        .collect();
    IconSet::Own(Arc::new(slots))
}

// ------------------------------------------------------------------ drawing

/// Draw a built-in set's `mark` `size` points across, centred at `c`, in `colour`, faded to
/// `alpha`.
pub fn draw_builtin(p: &Painter, set: Builtin, mark: Mark, c: Pos2, size: f32, colour: Color32, alpha: f32) {
    let Some(px) = drawn_px(size, p.pixels_per_point()) else { return };
    let Some(t) = builtin_texture(p.ctx(), set, mark.slot(), colour, px) else { return };
    image(p, &t, c, size, alpha);
}

/// The size a built-in drawing is rendered at to be shown `size` points across (None: not a
/// size to draw).
pub(super) fn drawn_px(size: f32, pixels_per_point: f32) -> Option<u32> {
    let px = (size * pixels_per_point).ceil();
    (px.is_finite() && px > 0.0).then(|| ((px.min(MAX_PX as f32) as u32).div_ceil(STEP) * STEP).min(MAX_PX))
}

/// A picture fitted into a square `size` across centred at `c` (its own shape kept).
pub fn image(p: &Painter, t: &TextureHandle, c: Pos2, size: f32, alpha: f32) {
    let [w, h] = t.size().map(|v| v.max(1) as f32);
    let s = size / w.max(h);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(t.id(), Rect::from_center_size(c, vec2(w * s, h * s)), uv, Color32::WHITE.gamma_multiply(alpha));
}

// ------------------------------------------------------------------ making one

/// What the folder's readme says.
const README: &str = "\
Gamer card icons
================

Each folder here is an icon set for your gamer card. Pick it in Settings → Achievements (or on the
gamer card's page) once its folder is here.

A set is a folder of pictures, named after what they stand for:

  rookie, apprentice, journeyman, expert, master, grandmaster   the six tiers of a game
  level                                                         the level badge (your level's number is written on top, in its middle)
  chip                                                          the small mark next to the clock in controller mode
  common, uncommon, rare, very-rare, legendary                  achievement rarity

each as .png, .svg, .webp, .jpg or .jpeg (for example rookie.png). Every picture is optional: a place
without one keeps the star (or the gem, for rarity). Square pictures with a see-through background
look best; up to 8 MB each. Lodestar notices new and changed pictures within a few seconds.

The folder \"Example\" holds the Trophies set as pictures to start from: copy it, rename the copy and
change or replace its pictures.

Your level and points work the same whichever set you use: only the pictures change.
";

/// The example set: the Trophies drawn in their tiers' colours, the level badge in gold.
fn example_files() -> Vec<(String, String)> {
    let svgs = Builtin::Trophies.svgs();
    let mut v: Vec<(String, String)> = Tier::ALL
        .iter()
        .map(|t| (format!("{}.svg", SLOTS[t.index()]), coloured(svgs[t.index()], super::paint::tier_colour(*t))))
        .collect();
    let gold = super::paint::level_colour(30);
    v.push((format!("{}.svg", SLOTS[LEVEL]), coloured(svgs[6], gold)));
    v.push((format!("{}.svg", SLOTS[CHIP]), coloured(svgs[7], gold)));
    v
}

/// The folder for the player's sets, with its readme and (when it has no set yet) the example
/// set written the first time.
pub fn prepare_folder(data_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = own_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    // The readme and the example are a help, not needed: the folder opens without them. Anything
    // already there by their names (whatever it is) is left alone.
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    let readme = dir.join("README.txt");
    if !there(&readme)
        && let Err(e) = crate::fsutil::write_atomic(&readme, README.as_bytes())
    {
        log::warn!("gamer card icons: couldn't write the readme: {e}");
    }
    let example = dir.join("Example");
    if scan(&dir).is_empty() && !there(&example) {
        let wrote = std::fs::create_dir(&example).and_then(|()| {
            example_files()
                .into_iter()
                .try_for_each(|(name, text)| crate::fsutil::write_atomic(&example.join(name), text.as_bytes()))
        });
        if let Err(e) = wrote {
            log::warn!("gamer card icons: couldn't write the example set: {e}");
        }
    }
    Ok(dir)
}

/// The choice after `value` in `choices` (a set no longer there counts as the stars, the one it
/// shows as).
pub fn next_choice(choices: &[(String, String)], value: &str) -> String {
    let at = choices.iter().position(|(v, _)| v == value).unwrap_or(0);
    choices.get((at + 1) % choices.len().max(1)).map_or_else(|| STARS.to_string(), |(v, _)| v.clone())
}

/// "Open icon folder": make it ready and show it.
pub fn open_folder(st: &mut AppState) {
    match prepare_folder(&st.paths.data_dir) {
        Ok(dir) => st.open_path(&dir),
        Err(e) => st.notify_error(format!("Couldn't make the icon folder: {e}")),
    }
}

#[cfg(test)]
mod tests;
