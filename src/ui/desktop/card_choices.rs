//! Choosing the gamer card's icons and look from pictures of them: the icon sets as tiles with
//! the tiers of one of them above (Settings → Achievements and the card's page), and the looks
//! (the card's page).

use super::Pal;
use super::tiles::{THUMB, picture_tile, plus};
use crate::achievements::card::{Card, STYLE_PICTURE, Tier};
use crate::app::AppState;
use crate::images::ImgSize;
use crate::theme::render::draw::layout_line;
use crate::ui::gamer_card::icons::{self, IconSet, Mark, Slot};
use crate::ui::gamer_card::{self as gc, paint};
use egui::{FontId, Rect, Sense, Ui, Vec2, pos2, vec2};

const SET_TILE: Vec2 = vec2(96.0, 84.0);
/// Looks in a row (the eight make two), and in a narrow window.
const LOOKS_IN_ROW: [usize; 2] = [4, 2];

/// The tiers of the icon set pointed at (else the chosen one), and under them the sets, each
/// with its level badge. Returns a set just chosen.
pub(super) fn icon_sets(ui: &mut Ui, st: &mut AppState, pal: &Pal, fonts: &paint::Fonts) -> Option<String> {
    let choices = icons::choices(&st.paths.data_dir);
    let value = st.config.gamer_card.icons.clone();
    let chosen = icons::shown_value(&value, &st.paths.data_dir);
    let chosen = chosen.as_str();
    let level = gc::preview_level(st);
    let mut clicked = None;
    let mut shown = chosen;
    // The tiers' place comes first: they stay in view while the pointer goes over the sets.
    let strip = tiers_place(ui);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (v, label) in &choices {
            let name = tile_name(&choices, v, label);
            let r = picture_tile(ui, pal, SET_TILE, vec2(THUMB, THUMB), name, v == chosen, |p, img| {
                let set = icons::resolve_preview(st, v, Some(Mark::Level), ImgSize::Icon);
                let mut p = p.clone();
                p.multiply_opacity(set.strength(Mark::Level));
                paint::level_badge(&p, &set, img.center(), THUMB / 2.25, level, fonts.bold.clone());
            });
            if r.hovered() {
                shown = v;
            }
            if r.clicked() && v != &value {
                clicked = Some(v.clone());
            }
        }
    });
    tiers(ui, st, pal, strip, shown, &value);
    clicked
}

/// A set's name under its tile: a player's own folder's, marked as theirs only where a built-in
/// set has the same name.
fn tile_name<'a>(choices: &'a [(String, String)], value: &'a str, label: &'a str) -> &'a str {
    let built_in = |n: &str| choices.iter().any(|(v, l)| icons::own_name(v).is_none() && l.eq_ignore_ascii_case(n));
    icons::own_name(value).filter(|n| !built_in(n)).unwrap_or(label)
}

const TIER_ROW: f32 = 68.0;
const TIER_CAPTION: f32 = 20.0;

/// Room for the tiers with their caption, as tall for every set, so nothing moves while the
/// pointer goes over the tiles.
fn tiers_place(ui: &mut Ui) -> Rect {
    let columns = tier_columns(ui.available_width());
    let w = (ui.available_width() / columns as f32).min(96.0) * columns as f32;
    let h = TIER_CAPTION + TIER_ROW * Tier::ALL.len().div_ceil(columns) as f32;
    ui.allocate_exact_size(vec2(w, h), Sense::hover()).0
}

/// The six tiers of the set `shown` in `rect` (`value`: the setting's). A place a player's set has no picture for shows
/// the star standing in, faded.
fn tiers(ui: &Ui, st: &mut AppState, pal: &Pal, rect: Rect, shown: &str, value: &str) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let columns = tier_columns(rect.width());
    let w = rect.width() / columns as f32;
    let set = icons::resolve_preview(st, shown, None, ImgSize::Icon);
    let p = ui.painter();
    let g = layout_line(p, &caption(st, shown, value, &set), FontId::proportional(12.0), pal.dim, rect.width());
    p.galley(rect.min, g, pal.dim);
    for (k, t) in Tier::ALL.into_iter().enumerate() {
        let c = pos2(
            rect.left() + w * ((k % columns) as f32 + 0.5),
            rect.top() + TIER_CAPTION + TIER_ROW * (k / columns) as f32 + 25.0,
        );
        paint::tier_badge(p, &set, c, 19.0, t, pal.bg, set.strength(Mark::Tier(t)));
        let g = layout_line(p, t.label(), FontId::proportional(11.5), pal.dim, w - 4.0);
        p.galley(pos2(c.x - g.size().x / 2.0, c.y + 25.0), g, pal.dim);
    }
}

/// All six tiers in a row, or two rows of three where the names wouldn't fit.
fn tier_columns(width: f32) -> usize {
    if width >= 6.0 * 78.0 { 6 } else { 3 }
}

/// The line over the tiers: whose they are, and what a player's set leaves out.
fn caption(st: &AppState, shown: &str, value: &str, pictures: &IconSet) -> String {
    let sets = icons::own_sets(&icons::own_dir(&st.paths.data_dir));
    if let Some(set) = icons::own_name(shown).and_then(|n| sets.iter().find(|s| s.name == n)) {
        return own_caption(set, pictures);
    }
    if let Some(gone) = icons::own_name(value).filter(|_| shown == icons::STARS)
        && !sets.iter().any(|s| s.name == gone)
    {
        return format!("\"{gone}\" isn't in the icon folder: stars for now");
    }
    format!("{}: a game's tiers, from its first achievement to every one", icons::label(shown, &st.paths.data_dir))
}

/// `pictures`: the set's as far as they are loaded.
fn own_caption(set: &icons::OwnSet, pictures: &IconSet) -> String {
    // There, but not a picture that can be shown.
    let unreadable = match pictures {
        IconSet::Own(slots) => set
            .files
            .iter()
            .zip(slots.iter())
            .filter(|(f, s)| matches!(f, icons::File::Found(..)) && matches!(s, Slot::Fallback))
            .count(),
        _ => 0,
    };
    let (found, all) = (set.found().saturating_sub(unreadable), icons::SLOTS.len());
    let big = set.files.iter().filter(|f| matches!(f, icons::File::TooBig(_))).count();
    let mut s = format!("{}: {found} of {all} pictures", set.name);
    if big > 0 {
        s.push_str(&format!(", {big} over 8 MB"));
    }
    if unreadable > 0 {
        s.push_str(&format!(", {unreadable} can't be read"));
    }
    if found < all {
        s.push_str("; stars and gems stand in for the rest");
    }
    s
}

/// The looks, each in small with the chosen icons. Returns the one clicked.
pub(super) fn looks(
    ui: &mut Ui,
    st: &mut AppState,
    pal: &Pal,
    fonts: &paint::Fonts,
    card: Option<&Card>,
) -> Option<&'static str> {
    let chosen = gc::style(&st.config.gamer_card.style).id;
    let level = gc::preview_level(st);
    let value = st.config.gamer_card.icons.clone();
    let icons = icons::resolve_preview(st, &value, Some(Mark::Level), ImgSize::Icon);
    let picture = look_size(ui.available_width());
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for id in gc::style_ids() {
            let style = gc::style(id);
            let ctx = ui.ctx().clone();
            let r = picture_tile(ui, pal, picture + vec2(16.0, 36.0), picture, style.label, id == chosen, |p, img| {
                look(p, img, &ctx, st, pal, style, card, &icons, level, fonts);
            });
            if r.clicked() {
                clicked = Some(id);
            }
        }
    });
    clicked
}

/// A look's picture with `width` for a row of them: the tiles fill it.
fn look_size(width: f32) -> Vec2 {
    let n = LOOKS_IN_ROW[usize::from(width < 480.0)] as f32;
    let w = ((width - 8.0 * (n - 1.0)) / n - 16.0).floor().max(60.0);
    vec2(w, (w / paint::ASPECT).round())
}

#[allow(clippy::too_many_arguments)]
fn look(
    p: &egui::Painter,
    img: Rect,
    ctx: &egui::Context,
    st: &mut AppState,
    pal: &Pal,
    style: &'static gc::Style,
    card: Option<&Card>,
    icons: &IconSet,
    level: u32,
    fonts: &paint::Fonts,
) {
    let px = (img.width() * p.pixels_per_point()).ceil() as u32;
    match gc::preview_back(ctx, st, style, card.and_then(Card::best_game), px) {
        // No picture chosen yet: a click asks for one.
        None if style.id == STYLE_PICTURE => plus(p, img, pal),
        back => {
            let back = back.unwrap_or(paint::Backdrop::Plain);
            paint::miniature(p, img, &style.palette, &back, icons, level, fonts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn a_players_set_says_what_is_missing() {
        let found = || icons::File::Found("x.png".into(), (1, SystemTime::UNIX_EPOCH));
        let mut files: Vec<icons::File> = icons::SLOTS.iter().map(|_| found()).collect();
        let set = |files: &[icons::File]| icons::OwnSet { name: "Knights".into(), files: files.to_vec() };
        let loading = IconSet::Own(icons::SLOTS.iter().map(|_| Slot::Loading).collect::<Vec<_>>().into());
        assert_eq!(own_caption(&set(&files), &loading), "Knights: 13 of 13 pictures");
        let mut slots: Vec<Slot> = icons::SLOTS.iter().map(|_| Slot::Loading).collect();
        slots[0] = Slot::Fallback;
        assert_eq!(
            own_caption(&set(&files), &IconSet::Own(slots.into())),
            "Knights: 12 of 13 pictures, 1 can't be read; stars and gems stand in for the rest"
        );
        files[2] = icons::File::Missing;
        assert_eq!(
            own_caption(&set(&files), &loading),
            "Knights: 12 of 13 pictures; stars and gems stand in for the rest"
        );
        files[3] = icons::File::TooBig("y.png".into());
        assert_eq!(
            own_caption(&set(&files), &loading),
            "Knights: 11 of 13 pictures, 1 over 8 MB; stars and gems stand in for the rest"
        );
    }

    #[test]
    fn a_players_set_named_like_a_built_in_one_is_marked() {
        let c = |v: &str, l: &str| (v.to_string(), l.to_string());
        let choices = [c("crests", "Crests"), c("own:crests", "crests (yours)"), c("own:Knights", "Knights (yours)")];
        let names: Vec<&str> = choices.iter().map(|(v, l)| tile_name(&choices, v, l)).collect();
        assert_eq!(names, ["Crests", "crests (yours)", "Knights"]);
    }

    #[test]
    fn a_set_no_longer_there_is_named_and_shows_as_the_stars() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        assert_eq!(
            caption(&st, "stars", "own:Gone", &IconSet::Stars),
            "\"Gone\" isn't in the icon folder: stars for now"
        );
        assert!(caption(&st, "crests", "own:Gone", &IconSet::Stars).starts_with("Crests: "), "the one pointed at");
        assert!(caption(&st, "stars", "stars", &IconSet::Stars).starts_with("Stars: "));
    }

    #[test]
    fn the_tiers_take_two_rows_where_their_names_would_not_fit() {
        assert_eq!([tier_columns(600.0), tier_columns(400.0)], [6, 3]);
        // The strip's own width gives the same columns as the room it was cut from.
        for w in (200..1200).step_by(7) {
            let columns = tier_columns(w as f32);
            let strip = (w as f32 / columns as f32).min(96.0) * columns as f32;
            assert_eq!(tier_columns(strip), columns, "{w}");
        }
    }

    #[test]
    fn the_looks_fill_their_rows() {
        for (width, n) in [(980.0, 4.0), (600.0, 4.0), (400.0, 2.0)] {
            let tile = look_size(width).x + 16.0;
            let row = tile * n + 8.0 * (n - 1.0);
            assert!(row <= width && row > width - 2.0 * n, "{width}: {row}");
        }
    }
}
