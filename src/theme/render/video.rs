//! Drawing a theme video (an image element's `video`): the newest decoded frame, placed like
//! the element's picture. False = nothing to show yet, so the caller draws the still picture.

use super::*;

impl Renderer {
    pub(super) fn draw_video(
        &mut self,
        f: &mut Frame,
        common: &Common,
        video: &str,
        fit: Fit,
        tint: Option<Color>,
        corner_radius: f32,
    ) -> bool {
        if !self.opts.videos || !crate::media::videos_available() {
            return false;
        }
        // A game's own video (`{art.video}`) plays for the selected game only, never for every
        // tile of a list: one decoder for the screen, as the decode budget assumes.
        if video.contains("{art.") && f.base.game.map(|g| g.id) != f.scene.game.map(|g| g.id) {
            return false;
        }
        let Some(path) = self.pick_video(f.theme, &f.base, video) else {
            return false;
        };
        let (sw, sh) = (f.sw(), f.sh());
        // Auto-sized boxes take the screen's size as the decode budget.
        let px = [
            if common.size[0] > 0.0 { common.size[0] * sw } else { sw } * f.ppp,
            if common.size[1] > 0.0 { common.size[1] * sh } else { sh } * f.ppp,
        ];
        let ctx = f.painter.ctx().clone();
        let Some(tex) = self.videos.frame(&ctx, &path, px) else {
            return false;
        };
        let natural = tex.size_vec2() / f.ppp;
        let rect = f.bleed(Self::elem_rect(f, common, natural));
        let tint = fade(tint.map(|c| c.to_egui()).unwrap_or(Color32::WHITE), common.opacity.get());
        paint_image_aligned(
            &f.painter,
            rect,
            &tex,
            fit,
            tint,
            corner_radius * sh,
            common.rotation,
            Vec2::from(common.origin),
            None,
        );
        true
    }

    /// The first existing file among the video's candidates: the game's own video
    /// (`{art.video}`, a stored path), or a file of the theme's folder, bindings filled in
    /// (`videos/{game.name}.mp4`). None when there is none, so the pictures show.
    pub(super) fn pick_video(&mut self, theme: &Theme, base: &Binder, video: &str) -> Option<PathBuf> {
        let mut cands = std::mem::take(&mut self.candidates);
        cands.clear();
        base.path_candidates(video, &mut cands);
        let stored = super::expr::template(video).stored();
        let found = cands.iter().find_map(|c| self.candidate_path(theme, stored, c));
        self.candidates = cands;
        found
    }
}
