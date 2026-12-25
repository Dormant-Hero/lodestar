//! Settings → Visuals → "Gamer card look" and "Gamer card icons": a list whose highlighted
//! choice is shown on the player's own card, in the room left of the menu (or inside it, on a
//! screen too narrow for both). Nothing changes until A keeps the choice.

use super::ControllerUi;
use super::look::Look;
use super::menu::{Act, Item, Menu, MenuKind, ease};
use crate::achievements::card::{Card, STYLE_PICTURE, Tier};
use crate::app::{AppState, DesktopOpen, Mode};
use crate::images::ImgSize;
use crate::theme::render::draw::{cr, layout_line};
use crate::ui::gamer_card::{self as gc, icons, paint};
use egui::{Rect, pos2, vec2};

/// The room left of the menu, in shares of the screen's height, from which the card is shown
/// there.
const BESIDE_FROM: f32 = 0.5;

impl ControllerUi {
    fn look_choices(st: &AppState) -> Vec<Item> {
        let chosen = gc::style(&st.config.gamer_card.style).id;
        gc::style_ids()
            .map(|id| {
                let value = match id {
                    _ if id == chosen => "Current",
                    STYLE_PICTURE if !gc::has_picture(st) => "Choose in desktop mode",
                    _ => "",
                };
                Item::value(gc::style(id).label, value, Act::SetCardLook(id))
            })
            .collect()
    }

    fn icon_choices(st: &AppState) -> Vec<Item> {
        let shown = icons::shown_value(&st.config.gamer_card.icons, &st.paths.data_dir);
        icons::choices(&st.paths.data_dir)
            .into_iter()
            .map(|(v, label)| Item::value(label, if v == shown { "Current" } else { "" }, Act::SetCardIcons(v)))
            .collect()
    }

    pub(super) fn open_card_looks(&mut self, st: &AppState, now: f64) {
        let mut m = Menu::new(MenuKind::CardLooks, "Gamer card look", Self::look_choices(st), now)
            .with_subtitle(Self::theme_menu_subtitle(st));
        m.select_act(&Act::SetCardLook(gc::style(&st.config.gamer_card.style).id));
        self.menus.push(m);
    }

    pub(super) fn open_card_icons(&mut self, st: &AppState, now: f64) {
        let mut m = Menu::new(MenuKind::CardIcons, "Gamer card icons", Self::icon_choices(st), now)
            .with_subtitle(Self::theme_menu_subtitle(st));
        m.select_act(&Act::SetCardIcons(icons::shown_value(&st.config.gamer_card.icons, &st.paths.data_dir)));
        self.menus.push(m);
    }

    /// A on a look: keep it. "Your picture" without one goes to the card in desktop mode, where
    /// one is chosen.
    pub(super) fn set_card_look(&mut self, st: &mut AppState, id: &str) {
        if id == STYLE_PICTURE && !gc::has_picture(st) {
            self.close_menus(st);
            st.desktop_open = Some(DesktopOpen::GamerCardLook);
            st.switch_mode(Mode::Desktop);
            return;
        }
        st.config.gamer_card.style = id.to_string();
        st.save_config();
        self.menus.pop();
        self.refresh_settings(st);
    }

    pub(super) fn set_card_icons(&mut self, st: &mut AppState, value: String) {
        st.config.gamer_card.icons = value;
        st.save_config();
        self.menus.pop();
        self.refresh_settings(st);
    }
}

/// Is `kind` one of the two choosers?
pub(super) fn chooses(kind: &MenuKind) -> bool {
    matches!(kind, MenuKind::CardLooks | MenuKind::CardIcons)
}

/// How much of the menu's bottom the preview takes: none where it fits beside the menu.
pub(super) fn reserve(menu: &Menu, screen: Rect, look: &Look) -> f32 {
    if menu.room_beside(screen, look).width() >= look.h(BESIDE_FROM) {
        0.0
    } else {
        menu.inner_width(screen, look) / paint::ASPECT + look.h(0.02)
    }
}

/// Show the card as it would be with the highlighted choice, and for icons every tier's
/// picture with its name. `inside`: the part of the menu kept for it, on a narrow screen.
pub(super) fn draw(
    p: &egui::Painter,
    st: &mut AppState,
    menu: &Menu,
    inside: Option<Rect>,
    screen: Rect,
    look: &Look,
    now: f64,
) {
    let cfg = &st.config.gamer_card;
    let (mut style, mut value, mut tiers) = (gc::style(&cfg.style), cfg.icons.clone(), false);
    match menu.selected_act() {
        Some(Act::SetCardLook(id)) => style = gc::style(id),
        Some(Act::SetCardIcons(v)) => (value, tiers) = (v.clone(), inside.is_none()),
        _ => return,
    }
    let area = inside.unwrap_or_else(|| menu.room_beside(screen, look).shrink(look.h(0.05)));
    let tiers_h = if tiers { look.h(0.2) } else { 0.0 };
    let w = area.width().min((area.height() - tiers_h) * paint::ASPECT);
    if w < 1.0 {
        return;
    }
    let mut p = p.clone();
    p.multiply_opacity(ease((((now - menu.opened) / 0.16) as f32).clamp(0.0, 1.0)));
    let size = vec2(w, w / paint::ASPECT);
    let top = area.center().y - (size.y + tiers_h) / 2.0;
    let rect = Rect::from_min_size(pos2(area.center().x - w / 2.0, top), size);

    let card = gc::card(st);
    let best = card.as_deref().and_then(Card::best_game);
    let model = gc::model(st).unwrap_or_else(|| gc::empty_model(st));
    let icons = icons::resolve_preview(st, &value, None, ImgSize::Thumb);
    let px = (w * p.pixels_per_point()).ceil() as u32;
    let back = gc::preview_back(p.ctx(), st, style, best, px).unwrap_or(paint::Backdrop::Plain);
    let fonts = paint::Fonts { regular: look.regular.clone(), bold: look.bold.clone() };
    paint::paint(&p, rect, &model, &style.palette, &back, None, &fonts, &icons);
    if tiers {
        draw_tiers(&p, look, &icons, Rect::from_min_size(rect.left_bottom(), vec2(w, tiers_h)));
    }
}

/// Rookie to Grandmaster in a row, on the menu's own surface.
fn draw_tiers(p: &egui::Painter, look: &Look, set: &icons::IconSet, area: Rect) {
    let strip = Rect::from_min_max(pos2(area.left(), area.top() + look.h(0.025)), area.max);
    p.rect_filled(strip, cr(look.h(0.015)), look.surface);
    let w = strip.width() / Tier::ALL.len() as f32;
    let r = look.h(0.042).min(w * 0.36);
    // As big as lets the longest name fit (large text, or a screen that isn't wide).
    let (mut font, room) = (look.medium(0.019), w - look.h(0.008));
    let widest = Tier::ALL
        .iter()
        .map(|t| layout_line(p, t.label(), font.clone(), look.text, f32::INFINITY).size().x)
        .fold(1.0, f32::max);
    if widest > room {
        font.size = (font.size * room / widest * 0.98).max(6.0);
    }
    for (k, t) in Tier::ALL.into_iter().enumerate() {
        let c = pos2(strip.left() + w * (k as f32 + 0.5), strip.top() + strip.height() * 0.42);
        paint::tier_badge(p, set, c, r, t, look.surface, set.strength(icons::Mark::Tier(t)));
        let g = layout_line(p, t.label(), font.clone(), look.text, room);
        p.galley(pos2(c.x - g.size().x / 2.0, strip.bottom() - look.h(0.018) - g.size().y), g, look.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui_in_settings(st: &AppState) -> ControllerUi {
        let mut ui = ControllerUi::new();
        ui.menus.push(Menu::new(MenuKind::Settings, "Settings", ControllerUi::settings_items(st, 0), 0.0));
        ui
    }

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.gamer_card.show = true;
        (dir, st)
    }

    #[test]
    fn a_keeps_the_highlighted_look_and_b_leaves_everything() {
        let (_dir, mut st) = state();
        let mut ui = ui_in_settings(&st);
        ui.menu_act(&mut st, Act::CardLooksMenu, 0.0);
        let m = ui.menus.last_mut().unwrap();
        assert_eq!(m.items.len(), 8);
        assert_eq!(m.selected_act(), Some(&Act::SetCardLook("starfall")), "opens on the one in use");
        let before = st.config.gamer_card.clone();
        m.move_sel(1);
        assert_eq!(m.selected_act(), Some(&Act::SetCardLook("neon-drive")));
        ui.pop_menu(&mut st);
        assert_eq!(st.config.gamer_card, before, "B: as it was");
        ui.menu_act(&mut st, Act::CardLooksMenu, 0.0);
        ui.menu_act(&mut st, Act::SetCardLook("abyss"), 0.0);
        assert_eq!(st.config.gamer_card.style, "abyss");
        assert_eq!(ui.menus.last().unwrap().kind, MenuKind::Settings, "back in Settings");
    }

    /// The mouse moves the highlight, and one left lying on the list doesn't hold it: the choice
    /// shown is the one A keeps.
    #[test]
    fn a_resting_pointer_leaves_the_highlight_to_the_pad() {
        let (_dir, mut st) = state();
        let mut ui = ui_in_settings(&st);
        ui.menu_act(&mut st, Act::CardLooksMenu, 0.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let look = Look::new(&st, screen);
        let ctx = st.ctx().clone();
        let mut frame = |ui: &mut ControllerUi, y: f32| {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_ui(input, |eui| {
                ui.draw_top_menu(eui, &mut st, &look, Some((pos2(1100.0, y), false)), 1.0, 0.016);
            });
            out.textures_delta.clear();
            ui.menus.last().unwrap().sel
        };
        // Opened under a pointer lying there: the one in use stays highlighted.
        assert_eq!(frame(&mut ui, 400.0), 0);
        assert_eq!(frame(&mut ui, 400.0), 0);
        // It moves: the row under it is highlighted, and shown.
        let pointed = frame(&mut ui, 403.0);
        assert!(pointed > 1, "{pointed}");
        // The pad takes over while it lies still.
        ui.menus.last_mut().unwrap().move_sel(-1);
        assert_eq!(frame(&mut ui, 403.0), pointed - 1);
        assert_eq!(frame(&mut ui, 403.0), pointed - 1);
    }

    #[test]
    fn a_picture_is_chosen_in_desktop_mode_while_there_is_none() {
        let (dir, mut st) = state();
        // One chosen earlier and deleted since is none.
        let picture = dir.path().join("picture.png");
        st.config.gamer_card.picture = Some(picture.clone());
        let mut ui = ui_in_settings(&st);
        ui.menu_act(&mut st, Act::CardLooksMenu, 0.0);
        let last = ui.menus.last().unwrap().items.last().unwrap();
        assert_eq!(last.value.as_deref(), Some("Choose in desktop mode"));
        ui.menu_act(&mut st, Act::SetCardLook(STYLE_PICTURE), 0.0);
        assert_eq!(st.config.gamer_card.style, "starfall", "nothing to show yet");
        assert_eq!(st.desktop_open, Some(DesktopOpen::GamerCardLook));
        assert!(ui.menus.is_empty());
        // With one it is a look like the others.
        std::fs::write(&picture, b"x").unwrap();
        ui.menu_act(&mut st, Act::SetCardLook(STYLE_PICTURE), 0.0);
        assert_eq!(st.config.gamer_card.style, STYLE_PICTURE);
    }

    #[test]
    fn a_set_no_longer_there_opens_on_the_stars() {
        let (_dir, mut st) = state();
        st.config.gamer_card.icons = "own:Gone".into();
        let mut ui = ui_in_settings(&st);
        ui.menu_act(&mut st, Act::CardIconsMenu, 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!(m.selected_act(), Some(&Act::SetCardIcons("stars".into())));
        assert_eq!(m.items[0].value.as_deref(), Some("Current"));
        assert_eq!(st.config.gamer_card.icons, "own:Gone", "kept, should the folder come back");
        ui.menu_act(&mut st, Act::SetCardIcons("crests".into()), 0.0);
        assert_eq!(st.config.gamer_card.icons, "crests");
    }

    #[test]
    fn the_card_is_shown_beside_the_menu_or_in_it_on_an_upright_screen() {
        let (_dir, st) = state();
        let menu = Menu::new(MenuKind::CardLooks, "Gamer card look", ControllerUi::look_choices(&st), 0.0);
        for (w, h, beside) in
            [(1920.0, 1080.0, true), (1280.0, 800.0, true), (1024.0, 768.0, true), (1080.0, 1920.0, false)]
        {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            let look = Look::new(&st, screen);
            let r = reserve(&menu, screen, &look);
            assert_eq!(r == 0.0, beside, "{w}x{h}");
            assert!(r < h * 0.5, "the list keeps its room at {w}x{h}");
        }
    }
}
