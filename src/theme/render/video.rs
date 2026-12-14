//! Drawing a theme video (an image element's leading `video:` entries): the newest decoded frame,
//! placed like the element's picture. False = nothing to show (yet), so the caller draws the
//! still picture: before the video starts, while it waits out `video_delay`, when the game has
//! none, and once it has played `video_plays` times.

use super::*;

/// How an element's video plays (`video_delay`, `video_fade`, `video_plays`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Play {
    pub delay: f32,
    pub fade: f32,
    pub plays: u32,
}

/// When a video on screen was first wanted (its game selected), and when its first frame showed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Clock {
    pub since: f64,
    shown: Option<f64>,
    /// The egui frame it was last drawn in: a gap means it left the screen and starts over.
    frame: u64,
}

/// Clocks kept at most (videos drawn lately); older ones go.
const CLOCKS: usize = 32;

impl Renderer {
    /// The frame to show and how far it has faded in (1 = fully), or None: the still shows.
    pub(super) fn video_frame(
        &mut self,
        f: &mut Frame,
        common: &Common,
        path: &Chain,
        play: Play,
    ) -> Option<(TextureHandle, f32)> {
        if !self.opts.videos || !crate::media::videos_available() {
            return None;
        }
        // A game's own video (`{art.video}`) plays for the selected game only, never for every
        // tile of a list: one decoder for the screen, as the decode budget assumes. A default
        // video after it doesn't start per tile instead.
        if path.videos().any(|v| v.contains("{art.")) && f.base.game.map(|g| g.id) != f.scene.game.map(|g| g.id) {
            return None;
        }
        let file = path.videos().find_map(|v| self.pick_video(f.theme, &f.base, v))?;
        let since = self.video_clock(&file, f.now).since;
        let (sw, sh) = (f.sw(), f.sh());
        // Auto-sized boxes take the screen's size as the decode budget.
        let px = [
            if common.size[0] > 0.0 { common.size[0] * sw } else { sw } * f.ppp,
            if common.size[1] > 0.0 { common.size[1] * sh } else { sh } * f.ppp,
        ];
        let ctx = f.painter.ctx().clone();
        // Decoding starts during the delay, so the first frame is there when it ends.
        let tex = self.videos.frame_plays(&ctx, &file, px, play.plays);
        let left = f64::from(play.delay) - (f.now - since);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            return None;
        }
        let tex = tex?;
        let clock = self.video_clocks.get_mut(&file)?;
        let shown = *clock.shown.get_or_insert(f.now);
        let amount =
            if play.fade > 0.0 { ((f.now - shown) / f64::from(play.fade)).clamp(0.0, 1.0) as f32 } else { 1.0 };
        if amount < 1.0 {
            ctx.request_repaint();
        }
        Some((tex, amount))
    }

    /// Paint a video frame in the element's box, `amount` faded in.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_video(
        &self,
        f: &mut Frame,
        common: &Common,
        tex: &TextureHandle,
        amount: f32,
        fit: Fit,
        tint: Option<Color>,
        corner_radius: f32,
    ) {
        let sh = f.sh();
        let natural = tex.size_vec2() / f.ppp;
        let rect = f.bleed(Self::elem_rect(f, common, natural));
        let tint = fade(tint.map(|c| c.to_egui()).unwrap_or(Color32::WHITE), common.opacity.get() * amount);
        paint_image_aligned(
            &f.painter,
            rect,
            tex,
            fit,
            tint,
            corner_radius * sh,
            common.rotation,
            Vec2::from(common.origin),
            None,
        );
    }

    /// The clock of `file`: kept while it is drawn frame after frame, started anew when it
    /// comes back on screen (its game selected again), which also plays it from the start.
    pub(super) fn video_clock(&mut self, file: &Path, now: f64) -> Clock {
        let frame = self.frame_nr;
        let fresh = Clock { since: now, shown: None, frame };
        let back = match self.video_clocks.get_mut(file) {
            Some(c) if c.frame + 1 >= frame => {
                c.frame = frame;
                return *c;
            }
            Some(_) => true,
            None => false,
        };
        if back {
            self.videos.rewind(file);
        }
        if self.video_clocks.len() >= CLOCKS {
            let oldest = self.video_clocks.iter().min_by_key(|(_, c)| c.frame).map(|(p, _)| p.clone());
            if let Some(p) = oldest {
                self.video_clocks.remove(&p);
            }
        }
        self.video_clocks.insert(file.to_path_buf(), fresh);
        fresh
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
