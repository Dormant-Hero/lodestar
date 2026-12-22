//! The gamer card's screens, shared by desktop and controller mode: the card's numbers as text
//! ([`Model`]), its styles (illustrated art drawn for Lodestar, a game's own art, or the
//! player's picture) and the painter (`paint.rs`). The numbers come from
//! `achievements::card`; nothing here runs before the card is opened (`Hub::card_start`).

pub mod icons;
pub mod paint;
pub mod previews;

use crate::achievements::card::{self, Card, CardConfig, STYLE_GAME, STYLE_PICTURE, STYLES};
use crate::app::AppState;
use crate::images::ImgSize;
use crate::model::GameId;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// The colours text is drawn in over a style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Under everything when no art is there (yet).
    pub base: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    /// The wash behind the text.
    pub panel: Color32,
    /// Dark marks inside badges.
    pub ink: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// A style the card can take.
pub struct Style {
    pub id: &'static str,
    pub label: &'static str,
    pub palette: Palette,
    /// The illustrated background and frame (SVG), for the drawn styles.
    pub art: Option<&'static [u8]>,
    pub frame: Option<&'static [u8]>,
}

const NIGHT: Palette = Palette {
    base: rgb(0x12, 0x18, 0x29),
    text: rgb(0xf4, 0xf6, 0xfb),
    dim: rgb(0xb4, 0xbe, 0xd8),
    accent: rgb(0xc5, 0x8c, 0xff),
    panel: Color32::from_rgba_premultiplied(6, 9, 20, 150),
    ink: rgb(0x12, 0x18, 0x29),
};

pub static ALL: [Style; 8] = [
    Style {
        id: "starfall",
        label: "Starfall",
        palette: Palette {
            base: rgb(0x12, 0x18, 0x29),
            text: rgb(0xf4, 0xf2, 0xff),
            dim: rgb(0xb9, 0xb4, 0xe0),
            accent: rgb(0x7d, 0xff, 0xc4),
            panel: Color32::from_rgba_premultiplied(7, 6, 22, 176),
            ink: rgb(0x05, 0x04, 0x0f),
        },
        art: Some(include_bytes!("../../assets/gamer-card/starfall.svg")),
        frame: None,
    },
    Style {
        id: "neon-drive",
        label: "Neon Drive",
        palette: Palette {
            base: rgb(0x1a, 0x0b, 0x2e),
            text: rgb(0xff, 0xf0, 0xfb),
            dim: rgb(0xe0, 0xa8, 0xd8),
            accent: rgb(0xff, 0x4f, 0xd8),
            panel: Color32::from_rgba_premultiplied(13, 2, 30, 184),
            ink: rgb(0x05, 0x01, 0x0c),
        },
        art: Some(include_bytes!("../../assets/gamer-card/neon-drive.svg")),
        frame: None,
    },
    Style {
        id: "pixel-quest",
        label: "Pixel Quest",
        palette: Palette {
            base: rgb(0x1d, 0x2b, 0x53),
            text: rgb(0xff, 0xf6, 0xd8),
            dim: rgb(0xa9, 0xa3, 0xdc),
            accent: rgb(0xff, 0xd4, 0x5a),
            panel: Color32::from_rgba_premultiplied(14, 12, 33, 200),
            ink: rgb(0x0d, 0x0b, 0x20),
        },
        art: Some(include_bytes!("../../assets/gamer-card/pixel-quest.svg")),
        frame: Some(include_bytes!("../../assets/gamer-card/pixel-quest-frame.svg")),
    },
    Style {
        id: "comic-burst",
        label: "Comic Burst",
        palette: Palette {
            base: rgb(0x23, 0x1a, 0x3a),
            text: rgb(0xff, 0xff, 0xff),
            dim: rgb(0xff, 0xe6, 0xa8),
            accent: rgb(0xff, 0xd2, 0x3f),
            panel: rgb(0x16, 0x12, 0x1a), // busy art: the strongest wash (paint fades it to 78 %)
            ink: rgb(0x16, 0x12, 0x1a),
        },
        art: Some(include_bytes!("../../assets/gamer-card/comic-burst.svg")),
        frame: Some(include_bytes!("../../assets/gamer-card/comic-burst-frame.svg")),
    },
    Style {
        id: "abyss",
        label: "Abyss",
        palette: Palette {
            base: rgb(0x03, 0x16, 0x1d),
            text: rgb(0xe9, 0xfd, 0xff),
            dim: rgb(0x8f, 0xc4, 0xcc),
            accent: rgb(0x5f, 0xf2, 0xff),
            panel: Color32::from_rgba_premultiplied(1, 14, 18, 176),
            ink: rgb(0x01, 0x0a, 0x0f),
        },
        art: Some(include_bytes!("../../assets/gamer-card/abyss.svg")),
        frame: None,
    },
    Style {
        id: "sakura-dusk",
        label: "Sakura Dusk",
        palette: Palette {
            base: rgb(0x2a, 0x1f, 0x4d),
            text: rgb(0xff, 0xf4, 0xf8),
            dim: rgb(0xd9, 0xb8, 0xcc),
            accent: rgb(0xf7, 0xb3, 0xc9),
            panel: Color32::from_rgba_premultiplied(14, 10, 30, 176),
            ink: rgb(0x1d, 0x11, 0x28),
        },
        art: Some(include_bytes!("../../assets/gamer-card/sakura-dusk.svg")),
        frame: None,
    },
    Style {
        id: STYLE_GAME,
        label: "Your game",
        palette: Palette { panel: Color32::from_rgba_premultiplied(4, 6, 12, 175), ..NIGHT },
        art: None,
        frame: None,
    },
    Style {
        id: STYLE_PICTURE,
        label: "Your picture",
        palette: Palette { panel: Color32::from_rgba_premultiplied(4, 6, 12, 175), ..NIGHT },
        art: None,
        frame: None,
    },
];

/// The style with this id (unknown ids: the first).
pub fn style(id: &str) -> &'static Style {
    ALL.iter().find(|s| s.id == id).unwrap_or(&ALL[0])
}

/// The card's numbers as the painter writes them.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub name: String,
    pub level: u32,
    /// Share of the way to the next level.
    pub fraction: f32,
    /// "Level 34 · 13 480 points".
    pub level_line: String,
    /// "620 points to level 35".
    pub to_next: String,
    /// (label, value): achievements, games, Grandmasters.
    pub facts: [(String, String); 3],
    /// The rarest award: (its name, "0.4 % · its game").
    pub rarest: Option<(String, String)>,
    pub tiers: [u32; 6],
    pub grades: [u32; 5],
    /// Today, as "17 December 2026".
    pub date: String,
}

/// "0.4 %", "12 %": one decimal below 10 %.
pub fn percent(p: f32) -> String {
    if p < 10.0 { format!("{:.1} %", (p * 10.0).round() / 10.0) } else { format!("{} %", p.round() as u32) }
}

impl Model {
    pub fn of(c: &Card, name: &str, game_name: &dyn Fn(GameId) -> String, today: i64) -> Model {
        let l = c.level;
        let pts = if c.points == 1 { "point".to_string() } else { "points".to_string() };
        Model {
            name: name.to_string(),
            level: l.level,
            fraction: l.fraction(),
            level_line: format!("Level {} · {} {pts}", l.level, paint::grouped(c.points)),
            to_next: format!("{} to level {}", paint::grouped(l.to_next()), l.level.saturating_add(1)),
            facts: [
                ("Achievements".into(), paint::grouped(u64::from(c.earned))),
                ("Games".into(), paint::grouped(c.games.len() as u64)),
                ("Grandmaster".into(), paint::grouped(u64::from(c.tiers[5]))),
            ],
            rarest: c.rarest.first().map(|(id, s)| {
                let r = s.rarity.map(percent).unwrap_or_default();
                (s.name.clone(), format!("{r} · {}", game_name(*id)))
            }),
            tiers: c.tiers,
            grades: c.grades,
            date: crate::theme::render::bind::format_date(today, "%e %B %Y").trim().to_string(),
        }
    }
}

/// The name on the card: the player's own, else (automatic) the Steam profile name, else the
/// RetroAchievements username, else the computer account's name.
pub fn display_name(st: &AppState) -> String {
    let own = st.config.gamer_card.name.trim();
    if !own.is_empty() {
        return own.to_string();
    }
    automatic_name(&st.config.achievements.ra_username)
}

pub fn automatic_name(ra_username: &str) -> String {
    static STEAM: OnceLock<Option<String>> = OnceLock::new();
    // Screenshot runs never read the real Steam folders' account names.
    let steam = STEAM.get_or_init(|| {
        if crate::art::net::local_only() {
            return None;
        }
        crate::achievements::steam::local::candidate_roots(&crate::model::Game::blank(""))
            .iter()
            .find_map(|r| crate::scan::steam::persona_name(r))
    });
    steam
        .clone()
        .or_else(|| Some(ra_username.trim().to_string()).filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("USER").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "Player".into())
}

/// The card last worked out, with what it was worked out for (`AppState::card_cache`).
#[derive(Default)]
pub struct CardCache(Mutex<Option<(CardKey, Arc<Card>)>>);

/// What a card was worked out for: the records' and the library's generations, and the
/// settings that leave games out.
type CardKey = (u64, u64, bool, bool, bool);

/// The card as it stands (None: the card isn't started). Worked out again only when the
/// records, the library or the switches change.
pub fn card(st: &AppState) -> Option<Arc<Card>> {
    let records = st.achievements.card_records()?;
    let a = &st.config.achievements;
    let key = (st.achievements.card_generation(), st.library.generation, a.show, a.steam, a.retroachievements);
    let mut c = st.card_cache.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, card)) = c.as_ref()
        && *k == key
    {
        return Some(card.clone());
    }
    let include = |id: GameId, service: crate::achievements::Service| {
        a.show
            && st.library.get(id).is_some()
            && match service {
                crate::achievements::Service::Steam => a.steam,
                crate::achievements::Service::RetroAchievements => a.retroachievements,
            }
    };
    let card = Arc::new(Card::compute(records, &include));
    *c = Some((key, card.clone()));
    Some(card)
}

/// The card's model for today.
pub fn model(st: &AppState) -> Option<Model> {
    let c = card(st)?;
    let name = display_name(st);
    let game_name = |id: GameId| crate::ui::game_name(st, id);
    Some(Model::of(&c, &name, &game_name, crate::model::now_unix()))
}

/// Open the card: start its pass (and remember it, so it keeps up from the next start).
pub fn open(st: &mut AppState) {
    st.achievements.card_start();
    if !st.config.gamer_card.started {
        st.config.gamer_card.started = true;
        st.save_config();
    }
}

/// The card may be shown: switched on and achievements on.
pub fn shown(cfg: &CardConfig, achievements: &crate::config::AchievementsConfig) -> bool {
    cfg.show && achievements.show
}

/// The level is in the desktop top bar: switched on, with the card itself on.
pub fn in_top_bar(st: &AppState) -> bool {
    st.config.gamer_card.bar_chip && shown(&st.config.gamer_card, &st.config.achievements)
}

// ------------------------------------------------------------------ art

/// Drawn styles' art, rendered once per style on a helper thread.
#[derive(Default)]
struct ArtState {
    done: HashMap<&'static str, Option<TextureHandle>>,
    pending: HashMap<&'static str, std::sync::mpsc::Receiver<Option<ColorImage>>>,
}

/// The art is rendered this wide (the card is shown smaller; saving it keeps it sharp).
const ART_PX: u32 = 1800;

fn rasterize(svg: &[u8], width: u32) -> Option<ColorImage> {
    rasterize_over(svg, None, width)
}

/// The same with `over` (of the same shape) drawn on top.
fn rasterize_over(svg: &[u8], over: Option<&[u8]>, width: u32) -> Option<ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = |svg: &[u8]| usvg::Tree::from_data(svg, &usvg::Options::default()).ok();
    let base = tree(svg)?;
    let s = base.size();
    let scale = width as f32 / s.width();
    let height = (s.height() * scale).round() as u32;
    let mut pm = tiny_skia::Pixmap::new(width, height)?;
    for t in std::iter::once(base).chain(over.and_then(tree)) {
        resvg::render(&t, tiny_skia::Transform::from_scale(scale, scale), &mut pm.as_mut());
    }
    Some(ColorImage::from_rgba_premultiplied([width as usize, height as usize], pm.data()))
}

/// The texture of a drawn style's art (`frame`: its frame layer). None while it renders (a
/// repaint follows) or when the style has none.
pub fn art(ctx: &Context, style: &'static Style, frame: bool) -> Option<TextureHandle> {
    let svg = if frame { style.frame? } else { style.art? };
    let key: &'static str = if frame { style.label } else { style.id };
    type Shared = Arc<Mutex<ArtState>>;
    let shared: Shared =
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Shared>(egui::Id::unique("ls_gamer_card_art")).clone());
    let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = a.done.get(key) {
        return t.clone();
    }
    if let Some(rx) = a.pending.get(key) {
        return match rx.try_recv() {
            Ok(img) => {
                let t = img.map(|img| ctx.load_texture(format!("gamer-card-{key}"), img, TextureOptions::LINEAR));
                a.pending.remove(key);
                a.done.insert(key, t.clone());
                t
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                a.pending.remove(key);
                a.done.insert(key, None);
                None
            }
        };
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let c = ctx.clone();
    let spawned = std::thread::Builder::new().name("gamer-card-art".into()).spawn(move || {
        let _ = tx.send(rasterize(svg, ART_PX));
        c.request_repaint();
    });
    if spawned.is_ok() {
        a.pending.insert(key, rx);
    } else {
        a.done.insert(key, None);
    }
    None
}

/// The picture behind the card for the settings: the style's art, a game's art (`game`: the
/// chosen one, else the best on the card) or the player's own picture. None: nothing yet.
pub fn picture_path(st: &AppState, best: Option<GameId>) -> Option<PathBuf> {
    picture_path_of(st, &st.config.gamer_card.style, best)
}

/// The same for the look `style`, chosen or not.
fn picture_path_of(st: &AppState, style: &str, best: Option<GameId>) -> Option<PathBuf> {
    let cfg = &st.config.gamer_card;
    match style {
        STYLE_GAME => {
            let id = cfg.game.filter(|id| st.library.get(*id).is_some()).or(best)?;
            st.library.get(id)?.art.background().cloned()
        }
        STYLE_PICTURE => cfg.picture.clone().filter(|p| p.is_file()),
        _ => None,
    }
}

/// There is a picture of the player's to show (one that was moved or deleted is none).
pub fn has_picture(st: &AppState) -> bool {
    picture_path_of(st, STYLE_PICTURE, None).is_some()
}

/// The model of a card with nothing on it (one not opened yet, in a preview).
pub fn empty_model(st: &AppState) -> Model {
    let c = Card::compute(&HashMap::new(), &|_, _| false);
    Model::of(&c, &display_name(st), &|_| String::new(), crate::model::now_unix())
}

/// The level previews show: the player's, or one of the gold levels before the card has one.
pub fn preview_level(st: &AppState) -> u32 {
    card(st).map_or(30, |c| c.level.level)
}

/// What lies behind the look `style` in a preview `width` pixels wide: its art, drawn off the
/// interface thread, or the picture it would show. None: that look has no picture to show.
pub fn preview_back(
    ctx: &Context,
    st: &mut AppState,
    style: &'static Style,
    best: Option<GameId>,
    width: u32,
) -> Option<paint::Backdrop> {
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    if style.art.is_some() {
        let back = previews::look(ctx, style, width).map(|t| paint::Backdrop::Texture(t.id(), full));
        return Some(back.unwrap_or(paint::Backdrop::Plain));
    }
    let path = picture_path_of(st, style.id, best)?;
    let size = match width {
        0..=512 => ImgSize::Thumb,
        513..=1024 => ImgSize::Medium,
        _ => ImgSize::Full,
    };
    Some(match st.images.get(&path, size) {
        Some(t) => {
            let [w, h] = t.size();
            paint::Backdrop::Texture(t.id(), paint::cover_uv(w as f32, h as f32))
        }
        None => paint::Backdrop::Plain,
    })
}

/// Where the player's own picture is kept: `<data>/gamer-card/picture.<ext>`.
pub fn picture_target(data_dir: &std::path::Path, source: &std::path::Path) -> PathBuf {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| ["png", "jpg", "jpeg", "webp"].contains(&e.as_str()))
        .unwrap_or_else(|| "png".into());
    data_dir.join("gamer-card").join(format!("picture.{ext}"))
}

/// Copy the player's picture into Lodestar's data folder (so it stays when the file moves) and
/// make it the card's.
pub fn set_picture(st: &mut AppState, source: &std::path::Path) -> Result<(), String> {
    let target = picture_target(&st.paths.data_dir, source);
    let bytes = std::fs::read(source).map_err(|e| format!("Couldn't read the picture: {e}"))?;
    if image::guess_format(&bytes).is_err() {
        return Err("That file isn't a picture Lodestar can show (PNG, JPEG or WebP).".into());
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the picture: {e}"))?;
        // An earlier picture of another type goes.
        for ext in ["png", "jpg", "jpeg", "webp"] {
            let old = dir.join(format!("picture.{ext}"));
            if old != target {
                let _ = std::fs::remove_file(old);
            }
        }
    }
    crate::fsutil::write_atomic(&target, &bytes).map_err(|e| format!("Couldn't save the picture: {e}"))?;
    st.images.invalidate(&target);
    st.config.gamer_card.picture = Some(target);
    st.config.gamer_card.style = STYLE_PICTURE.into();
    st.save_config();
    Ok(())
}

/// The style ids in the order the pickers list them.
pub fn style_ids() -> impl Iterator<Item = &'static str> {
    STYLES.iter().copied().chain([STYLE_GAME, STYLE_PICTURE])
}

/// Made-up records for screenshot runs (`LODESTAR_FAKE_ACHIEVEMENTS` with `card`): a spread
/// of games and rarities over the library's first games.
pub fn fake_records(games: &[crate::model::Game]) -> HashMap<GameId, card::Record> {
    let mut out = HashMap::new();
    for (k, g) in games.iter().enumerate().take(40) {
        let total = 10 + (k * 7) % 45;
        let earned = match k % 6 {
            0 => total,
            1 => total * 9 / 10,
            2 => total / 2,
            3 => total / 4,
            4 => 2,
            _ => 1,
        };
        let items: Vec<card::Item> = (0..total)
            .map(|i| {
                let r = [72.0, 48.0, 31.0, 22.0, 12.5, 8.0, 3.2, 1.6, 0.7, 0.3][(i * 3 + k) % 10];
                card::Item {
                    name: [
                        "First Light",
                        "Long Road",
                        "No-Hit Run",
                        "Night Owl",
                        "Collector",
                        "Speed Demon",
                        "Untouchable",
                        "Perfectionist",
                    ][(i + k) % 8]
                        .into(),
                    icon: None,
                    rarity: Some(r),
                    unlocked: (i < earned).then_some(1_760_000_000 + (k * 1000 + i) as i64 * 3600),
                }
            })
            .collect();
        out.insert(g.id, card::Record::build(crate::achievements::Service::Steam, &items, 1_765_000_000));
    }
    out
}

// ------------------------------------------------------------------ saving and copying

/// A picture of the card being taken: the screen is read after the next frame, then the card's
/// part is cut out.
pub struct Shot {
    pub copy: bool,
    /// The card's place on screen, in physical pixels.
    pub rect: egui::Rect,
    /// Its rounded corners' radius, in physical pixels.
    pub corner: f32,
    rx: std::sync::mpsc::Receiver<Arc<ColorImage>>,
}

impl Shot {
    /// Ask for the screen (`card`: where the card is, in points).
    pub fn take(ctx: &Context, card: egui::Rect, copy: bool) -> Shot {
        let ppp = ctx.pixels_per_point();
        let (tx, rx) = std::sync::mpsc::channel();
        let c = ctx.clone();
        ctx.request_screenshot(move |img| {
            let _ = tx.send(img);
            c.request_repaint();
        });
        let rect = egui::Rect::from_min_max((card.min.to_vec2() * ppp).to_pos2(), (card.max.to_vec2() * ppp).to_pos2());
        Shot { copy, rect, corner: 22.0 / paint::W * rect.width(), rx }
    }

    /// The card's picture once the screen was read (None: not yet; Some(None): it failed).
    pub fn poll(&self) -> Option<Option<ColorImage>> {
        match self.rx.try_recv() {
            Ok(img) => Some(crop(&img, self.rect, self.corner)),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// The card's part of a screen picture, its corners rounded off (see-through).
pub fn crop(img: &ColorImage, r: egui::Rect, corner: f32) -> Option<ColorImage> {
    let (iw, ih) = (img.size[0] as i64, img.size[1] as i64);
    let x0 = (r.min.x.round() as i64).clamp(0, iw);
    let y0 = (r.min.y.round() as i64).clamp(0, ih);
    let x1 = (r.max.x.round() as i64).clamp(0, iw);
    let y1 = (r.max.y.round() as i64).clamp(0, ih);
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if w < 8 || h < 8 {
        return None;
    }
    let mut out = ColorImage::filled([w, h], Color32::TRANSPARENT);
    for y in 0..h {
        for x in 0..w {
            let px = img.pixels[(y0 as usize + y) * iw as usize + x0 as usize + x];
            // Coverage of the rounded corner (a one-pixel soft edge).
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (corner - cx).max(cx - (w as f32 - corner)).max(0.0);
            let dy = (corner - cy).max(cy - (h as f32 - corner)).max(0.0);
            let cover =
                if dx > 0.0 && dy > 0.0 { (corner - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) } else { 1.0 };
            out.pixels[y * w + x] = if cover >= 1.0 { px } else { px.gamma_multiply(cover) };
        }
    }
    Some(out)
}

/// Where saved cards go: the Pictures folder's `Lodestar` folder.
pub fn save_dir(home: &std::path::Path) -> PathBuf {
    dirs::picture_dir().unwrap_or_else(|| home.join("Pictures")).join("Lodestar")
}

/// Save the card as `gamer-card-<date>.png` in `dir` (a number added when that name is taken).
pub fn save_png(img: &ColorImage, dir: &std::path::Path, today: i64) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the folder {}: {e}", dir.display()))?;
    let (y, m, d, _, _, _) = crate::history::local(today);
    let base = format!("gamer-card-{y:04}-{m:02}-{d:02}");
    let path = (1..1000)
        .map(|k| if k == 1 { dir.join(format!("{base}.png")) } else { dir.join(format!("{base}-{k}.png")) })
        .find(|p| !p.exists())
        .ok_or_else(|| "Too many cards saved today.".to_string())?;
    let mut raw = Vec::with_capacity(img.pixels.len() * 4);
    for p in &img.pixels {
        raw.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    let rgba = image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw)
        .ok_or_else(|| "Couldn't make the picture.".to_string())?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut bytes, image::ImageFormat::Png).map_err(|e| format!("Couldn't make the picture: {e}"))?;
    crate::fsutil::write_atomic(&path, bytes.get_ref()).map_err(|e| format!("Couldn't save the picture: {e}"))?;
    Ok(path)
}

/// The picture of the card is done: save it or put it on the clipboard. The line to show.
pub fn finish_shot(ctx: &Context, st: &AppState, shot: &Shot, img: Option<ColorImage>) -> String {
    let Some(img) = img else { return "Couldn't take the card's picture. Try again.".into() };
    if shot.copy {
        ctx.copy_image(img);
        return "Card copied. Paste it anywhere that takes pictures.".into();
    }
    match save_png(&img, &save_dir(&st.paths.home), crate::model::now_unix()) {
        Ok(p) => format!("Saved to {}", crate::saves::short_path(&p, &st.paths.home)),
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests;
