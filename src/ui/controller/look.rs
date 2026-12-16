//! Palette + fonts of the current controller theme, resolved once per frame for the
//! built-in (non-theme) parts of controller mode: menus, keyboard, details fallback.

use crate::app::AppState;
use crate::images::{Adjust, ImageCache, ImgSize};
use crate::theme::render::draw::{Crop, Hint, cover_blur, fade, paint_hints, paint_pre_blurred};
use crate::theme::{Align, Fit};
use egui::{Color32, FontFamily, FontId, Rect};
use std::path::Path;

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

/// How one of Lodestar's own full-screen pages (a game's page, its achievements, Now playing)
/// blurs the game's picture behind itself. As on the theme screens, the picture is blurred once
/// when it is decoded and drawn as one picture, not as `paint_blurred`'s copies.
#[derive(Clone, Copy, Debug)]
pub struct BlurredBackdrop {
    /// How far it is blurred, as a share of the screen height (`paint_blurred`'s `blur_px`).
    pub blur: f32,
    /// How strongly it shows, as `paint_blurred`'s tint took it.
    pub alpha: f32,
}

impl BlurredBackdrop {
    /// The change the picture is loaded with to cover `screen` (with the game's background
    /// placement `crop`).
    pub fn adjust(self, screen: Rect, crop: Option<Crop>) -> Adjust {
        cover_blur(self.blur, screen.width(), screen.height(), screen.height(), crop)
    }

    /// `path` blurred over all of `screen`; nothing while it loads.
    pub fn paint(self, p: &egui::Painter, images: &mut ImageCache, path: &Path, screen: Rect, crop: Option<Crop>) {
        if let Some(t) = images.get_blurred(path, ImgSize::Thumb, self.adjust(screen, crop)) {
            paint_pre_blurred(p, screen, &t, Fit::Cover, Color32::WHITE, self.alpha, crop);
        }
    }

    /// Load it ahead, for a page about to open.
    pub fn prefetch(self, images: &mut ImageCache, path: &Path, screen: Rect, crop: Option<Crop>) {
        images.prefetch_adjusted(path, ImgSize::Thumb, self.adjust(screen, crop));
    }
}

/// Does `paint` start loading the game's picture blurred as `blurred`, or its plain thumbnail
/// (what the pages blurred before), with "Blurred backgrounds: Hidden" chosen or not? Hidden is
/// tried both as chosen today and as an older settings file has it (only "Blur the background"
/// off); either one loading counts. For the tests of the built-in pages that blur one behind
/// themselves.
#[cfg(test)]
pub(super) fn loads_blurred_picture(
    hidden: bool,
    blurred: BlurredBackdrop,
    paint: impl Fn(&egui::Painter, Rect, &Look, &mut ImageCache, &crate::model::Game),
) -> bool {
    use crate::config::{BlurredBackgrounds, ControllerConfig};
    let configs: &[fn(&mut ControllerConfig)] = if hidden {
        &[|c| c.set_blurred_backgrounds(BlurredBackgrounds::Hidden), |c| c.blur_background = false]
    } else {
        &[|c| c.set_blurred_backgrounds(BlurredBackgrounds::Blurred)]
    };
    configs.iter().any(|set| loads_blurred_picture_with(*set, blurred, &paint))
}

#[cfg(test)]
fn loads_blurred_picture_with(
    set: fn(&mut crate::config::ControllerConfig),
    blurred: BlurredBackdrop,
    paint: &impl Fn(&egui::Painter, Rect, &Look, &mut ImageCache, &crate::model::Game),
) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    set(&mut st.config.controller);
    let hero = dir.path().join("hero.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40])).save(&hero).unwrap();
    let mut game = crate::model::Game::blank("Portal 2");
    game.art.hero = Some(hero.clone());
    let ctx = egui::Context::default();
    let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let look = Look::new(&st, screen);
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| paint(ui.painter(), screen, &look, &mut images, &game));
    // Nothing is uploaded until the next frame: anything asked for is still loading.
    let asked = |adjust| images.is_loading_adjusted(&hero, ImgSize::Thumb, adjust);
    asked(blurred.adjust(screen, None)) || asked(Adjust::NONE)
}

/// How often each texture `paint` draws once every picture it asks for has loaded, and the
/// texture of the game's picture blurred as `blurred`. For the tests of the built-in pages that
/// blur one behind themselves: it is drawn once, not as copies.
#[cfg(test)]
pub(super) fn blurred_picture_draws(
    blurred: BlurredBackdrop,
    paint: impl Fn(&egui::Painter, Rect, &Look, &mut ImageCache, &crate::model::Game),
) -> (usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::for_test(dir.path());
    let hero = dir.path().join("hero.png");
    image::RgbImage::from_fn(64, 32, |x, y| image::Rgb([(x * 4) as u8, (y * 8) as u8, 90])).save(&hero).unwrap();
    let mut game = crate::model::Game::blank("Portal 2");
    game.art.hero = Some(hero.clone());
    let ctx = egui::Context::default();
    let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let look = Look::new(&st, screen);
    let adjust = blurred.adjust(screen, None);
    let t0 = std::time::Instant::now();
    loop {
        images.begin_frame();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| paint(ui.painter(), screen, &look, &mut images, &game));
        let blurred_tex = images.get_adjusted(&hero, ImgSize::Thumb, adjust);
        if let Some(t) = blurred_tex.filter(|_| images.waiting() == 0) {
            let draws = |id| out.shapes.iter().filter(|s| s.shape.texture_id() == id).count();
            let plain = images.get(&hero, ImgSize::Thumb).map_or(0, |p| draws(p.id()));
            return (draws(t.id()), plain);
        }
        assert!(t0.elapsed().as_secs() < 10, "the blurred picture never loaded");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pages_blurred_picture_stays_on_screen_while_the_window_changes_shape() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        image::RgbImage::from_pixel(64, 32, image::Rgb([200, 40, 40])).save(&hero).unwrap();
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        let blurred = BlurredBackdrop { blur: 0.1, alpha: 0.45 };
        let mut draw = |w: f32| {
            images.begin_frame();
            let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 720.0));
            let out = ctx
                .run_ui(egui::RawInput::default(), |ui| blurred.paint(ui.painter(), &mut images, &hero, screen, None));
            out.shapes.iter().filter(|s| s.shape.texture_id() != egui::TextureId::default()).count()
        };
        let t0 = std::time::Instant::now();
        while draw(1280.0) == 0 {
            assert!(t0.elapsed().as_secs() < 10, "the blurred picture never loaded");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Dragging the window's edge: every frame a new shape, its blurred copy still loading.
        for w in [1284.0, 1290.0, 1300.0, 1320.0] {
            assert_eq!(draw(w), 1, "at {w}");
        }
    }
}
