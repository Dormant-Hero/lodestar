//! The gamer card's icon sets: what stands for the level and for each tier. Stars are drawn as
//! meshes in `paint`; the illustrated sets are SVG (`assets/gamer-card/icons/<set>-<mark>.svg`)
//! whose colour placeholders are filled in with the tier's or level's colour, rasterised once
//! per colour and size.

use crate::achievements::card::Tier;
use egui::{Color32, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The drawings for levels and tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icons {
    /// Stars and compass roses.
    Stars,
    /// Shields: a wooden buckler up to a dragon crest.
    Crests,
    /// Weapons: a dagger up to a crowned greatsword.
    Blades,
    /// Emblems: a rune stone up to a great crown.
    Sigils,
}

/// The set the card uses.
pub const ICONS: Icons = Icons::Stars;

impl Icons {
    pub const ALL: [Icons; 4] = [Icons::Stars, Icons::Crests, Icons::Blades, Icons::Sigils];

    pub fn id(self) -> &'static str {
        match self {
            Icons::Stars => "stars",
            Icons::Crests => "crests",
            Icons::Blades => "blades",
            Icons::Sigils => "sigils",
        }
    }

    /// The set's drawings: the six tiers, the level emblem, the chip (None: stars).
    fn svgs(self) -> Option<&'static [&'static str; 8]> {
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
        static CRESTS: [&str; 8] = set!("crests");
        static BLADES: [&str; 8] = set!("blades");
        static SIGILS: [&str; 8] = set!("sigils");
        match self {
            Icons::Stars => None,
            Icons::Crests => Some(&CRESTS),
            Icons::Blades => Some(&BLADES),
            Icons::Sigils => Some(&SIGILS),
        }
    }

    /// Where the level's number sits in the emblem, below its centre (a share of its radius).
    pub fn number_drop(self) -> f32 {
        match self {
            Icons::Stars => 0.06,
            Icons::Crests => -0.03,
            Icons::Blades => 0.0,
            Icons::Sigils => 0.09,
        }
    }
}

/// The set in use: `ICONS`, or in a screenshot run with made-up achievements, the one its
/// `icons-<set>` names (to compare the sets).
pub fn current() -> Icons {
    static SET: OnceLock<Icons> = OnceLock::new();
    *SET.get_or_init(|| crate::ui::achievements::fake_kind().and_then(|k| chosen(&k)).unwrap_or(ICONS))
}

/// The set an `icons-<set>` among `kind`'s words names.
fn chosen(kind: &str) -> Option<Icons> {
    kind.split(',')
        .find_map(|w| w.trim().strip_prefix("icons-"))
        .and_then(|id| Icons::ALL.into_iter().find(|i| i.id() == id))
}

/// What a drawing stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Tier(Tier),
    /// The level emblem.
    Emblem,
    /// The level chip in controller mode.
    Chip,
}

impl Mark {
    fn index(self) -> usize {
        match self {
            Mark::Tier(t) => t.index(),
            Mark::Emblem => 6,
            Mark::Chip => 7,
        }
    }
}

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

/// Sizes are rendered in steps of this many pixels (a resize doesn't render every size).
const STEP: u32 = 16;
const MAX_PX: u32 = 512;

type Key = (Icons, Mark, [u8; 4], u32);
type Cache = Arc<Mutex<HashMap<Key, Option<TextureHandle>>>>;

fn texture(ctx: &Context, set: Icons, mark: Mark, colour: Color32, px: u32) -> Option<TextureHandle> {
    let svg = set.svgs()?[mark.index()];
    let cache: Cache =
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("ls_gamer_card_icons")).clone());
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    let key = (set, mark, colour.to_array(), px);
    cache
        .entry(key)
        .or_insert_with(|| {
            let img = super::rasterize(coloured(svg, colour).as_bytes(), px)?;
            let name = format!("gamer-card-icon-{}-{}-{px}", set.id(), mark.index());
            Some(ctx.load_texture(name, img, TextureOptions::LINEAR))
        })
        .clone()
}

/// Draw `mark` of `set` (not stars) `size` points across, centred at `c`, in `colour`, faded
/// to `alpha`.
pub fn draw(p: &Painter, set: Icons, mark: Mark, c: Pos2, size: f32, colour: Color32, alpha: f32) {
    let px = ((size * p.pixels_per_point()).ceil().max(1.0) as u32).div_ceil(STEP) * STEP;
    let Some(t) = texture(p.ctx(), set, mark, colour, px.min(MAX_PX)) else { return };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(t.id(), Rect::from_center_size(c, vec2(size, size)), uv, Color32::WHITE.gamma_multiply(alpha));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_renders_with_its_colours_filled_in() {
        for set in Icons::ALL {
            let Some(svgs) = set.svgs() else { continue };
            for (k, svg) in svgs.iter().enumerate() {
                let filled = coloured(svg, Color32::from_rgb(0x5a, 0xa2, 0xff));
                assert!(!filled.contains('$'), "{} {k}: a placeholder left", set.id());
                let img = crate::ui::gamer_card::rasterize(filled.as_bytes(), 48)
                    .unwrap_or_else(|| panic!("{} {k} doesn't render", set.id()));
                assert_eq!(img.size, [48, 48]);
                assert!(img.pixels.iter().any(|p| p.a() > 0), "{} {k} is empty", set.id());
            }
        }
    }

    #[test]
    fn a_screenshot_run_can_pick_a_set() {
        assert_eq!(chosen("steam,card,icons-crests"), Some(Icons::Crests));
        assert_eq!(chosen("steam, icons-sigils ,card"), Some(Icons::Sigils));
        assert_eq!(chosen("steam,card"), None);
        assert_eq!(chosen("icons-hearts"), None);
    }

    #[test]
    fn colours_are_filled_in_lighter_and_darker() {
        let s = coloured("$M $D $S $L $H", Color32::from_rgb(200, 100, 0));
        assert_eq!(s, "#c86400 #6e3700 #381c00 #e1aa73 #f4e0cc");
    }
}
