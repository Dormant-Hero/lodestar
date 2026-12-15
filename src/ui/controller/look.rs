//! Palette + fonts of the current controller theme, resolved once per frame for the
//! built-in (non-theme) parts of controller mode: menus, keyboard, details fallback.

use crate::app::AppState;
use crate::theme::Align;
use crate::theme::render::draw::{Hint, fade, paint_hints};
use egui::{Color32, FontFamily, FontId, Rect};

pub struct Look {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub selection: Color32,
    pub favorite: Color32,
    pub danger: Color32,
    pub regular: FontFamily,
    pub medium: FontFamily,
    pub bold: FontFamily,
    pub title: FontFamily,
    /// Screen height in points (font sizes are fractions of it).
    pub sh: f32,
    pub sw: f32,
    /// Button prompt style (the pad in use or the setting) and confirm / back swap.
    pub prompts: crate::input::Prompts,
    /// Settings → Visuals → Text size.
    pub text_scale: f32,
    /// Settings → Visuals → Blurred backgrounds: Hidden. The game page, achievements and the
    /// playing screen leave out their blurred picture of the game.
    pub hide_blurred: bool,
}

impl Look {
    pub fn new(st: &AppState, screen: Rect) -> Look {
        let t = &st.controller_theme;
        let p = &t.file.palette;
        let medium = if t.file.fonts.extra.contains_key("medium") { Some("medium") } else { Some("bold") };
        Look {
            bg: p.background.to_egui(),
            surface: p.surface.to_egui(),
            surface_alt: p.surface_alt.to_egui(),
            text: p.text.to_egui(),
            dim: p.text_dim.to_egui(),
            accent: p.accent.to_egui(),
            accent_text: p.accent_text.to_egui(),
            selection: p.selection.to_egui(),
            favorite: p.favorite.to_egui(),
            danger: p.danger.to_egui(),
            regular: st.fonts.family(t, None),
            medium: st.fonts.family(t, medium),
            bold: st.fonts.family(t, Some("bold")),
            title: st.fonts.family(t, Some("title")),
            sh: screen.height().max(1.0),
            sw: screen.width().max(1.0),
            prompts: st.prompts(),
            text_scale: st.config.controller.text_size.factor(),
            hide_blurred: st.config.controller.hides_blurred(),
        }
    }

    pub fn font(&self, frac: f32) -> FontId {
        FontId::new((frac * self.sh * self.text_scale).max(6.0), self.regular.clone())
    }
    pub fn medium(&self, frac: f32) -> FontId {
        FontId::new((frac * self.sh * self.text_scale).max(6.0), self.medium.clone())
    }
    pub fn bold(&self, frac: f32) -> FontId {
        FontId::new((frac * self.sh * self.text_scale).max(6.0), self.bold.clone())
    }
    pub fn title(&self, frac: f32) -> FontId {
        FontId::new((frac * self.sh * self.text_scale).max(6.0), self.title.clone())
    }
    /// Fraction of screen height in points.
    pub fn h(&self, frac: f32) -> f32 {
        frac * self.sh
    }

    /// The button legend along the bottom right of a full-screen page (built-in details, the
    /// artwork viewer, Now playing, the empty library).
    pub fn paint_screen_hints(&self, p: &egui::Painter, rect: Rect, hints: &[Hint], text: Color32) {
        paint_hints(
            p,
            rect,
            hints,
            self.prompts,
            self.medium.clone(),
            self.h(0.02),
            text,
            fade(Color32::WHITE, 0.92),
            Color32::from_rgb(20, 22, 28),
            Align::Right,
        );
    }
}

/// Does `paint` start loading the game's blurred picture, with "Blurred backgrounds: Hidden"
/// chosen or not? Hidden is tried both as chosen today and as an older settings file has it
/// (only "Blur the background" off); either one loading counts. For the tests of the built-in
/// pages that blur one behind themselves.
#[cfg(test)]
pub(super) fn loads_blurred_picture(
    hidden: bool,
    paint: impl Fn(&egui::Painter, Rect, &Look, &mut crate::images::ImageCache, &crate::model::Game),
) -> bool {
    use crate::config::{BlurredBackgrounds, ControllerConfig};
    let configs: &[fn(&mut ControllerConfig)] = if hidden {
        &[|c| c.set_blurred_backgrounds(BlurredBackgrounds::Hidden), |c| c.blur_background = false]
    } else {
        &[|c| c.set_blurred_backgrounds(BlurredBackgrounds::Blurred)]
    };
    configs.iter().any(|set| loads_blurred_picture_with(*set, &paint))
}

#[cfg(test)]
fn loads_blurred_picture_with(
    set: fn(&mut crate::config::ControllerConfig),
    paint: &impl Fn(&egui::Painter, Rect, &Look, &mut crate::images::ImageCache, &crate::model::Game),
) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    set(&mut st.config.controller);
    let hero = dir.path().join("hero.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40])).save(&hero).unwrap();
    let mut game = crate::model::Game::blank("Portal 2");
    game.art.hero = Some(hero.clone());
    let ctx = egui::Context::default();
    let mut images = crate::images::ImageCache::new(&ctx, dir.path().join("cache"));
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let look = Look::new(&st, screen);
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| paint(ui.painter(), screen, &look, &mut images, &game));
    let size = crate::images::ImgSize::Thumb;
    images.is_loading(&hero, size) || images.get(&hero, size).is_some()
}
