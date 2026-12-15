//! Drawing a theme video (an image element's leading `video:` entries): the newest decoded frame,
//! placed like the element's picture. None = nothing to show (yet), so the caller draws the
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

impl Play {
    /// It starts over, from its first frame, each time its game is selected.
    fn starts_over(self) -> bool {
        self.delay > 0.0 || self.plays > 0
    }
}

/// An element's video on screen: since when it was wanted (its game selected) and when its
/// first frame showed, for its wait and its fade-in. Kept with the element's state.
#[derive(Clone, Debug)]
pub(super) struct Clock {
    since: f64,
    shown: Option<f64>,
    /// The egui frame it was last drawn in: a gap means it left the screen.
    frame: u64,
    /// The selected game and the file: another one starts it over.
    game: Option<i64>,
    pub file: PathBuf,
}

impl Renderer {
    /// The frame to show and how far it has faded in (1 = fully), or None: the still shows.
    pub(super) fn video_frame(
        &mut self,
        f: &mut Frame,
        idx: usize,
        common: &Common,
        path: &Chain,
        play: Play,
    ) -> Option<(TextureHandle, f32)> {
        if !self.opts.videos || !self.videos.available() {
            return None;
        }
        // A game's own video (`{art.video}`) plays for the selected game only, never for every
        // tile of a list: one decoder for the screen, as the decode budget assumes. A default
        // video after it doesn't start per tile instead.
        if path.videos().any(|v| v.contains("{art.")) && f.base.game.map(|g| g.id) != f.scene.game.map(|g| g.id) {
            return None;
        }
        // The first that exists and hasn't failed to play: a broken file of the game's own
        // gives way to the theme's.
        let file =
            path.videos().find_map(|v| self.pick_video(f.theme, &f.base, v).filter(|p| !self.videos.gave_up(p)))?;
        let game = f.scene.game.map(|g| g.id);
        let since = self.video_clock(f.scene.kind, idx, &file, game, f.now, play);
        let (sw, sh) = (f.sw(), f.sh());
        // Auto-sized boxes take the screen's size as the decode budget.
        let px = [
            if common.size[0] > 0.0 { common.size[0] * sw } else { sw } * f.ppp,
            if common.size[1] > 0.0 { common.size[1] * sh } else { sh } * f.ppp,
        ];
        let ctx = f.painter.ctx().clone();
        // While it waits, it starts and stays at its first frame, so it begins there at once.
        let left = f64::from(play.delay) - (f.now - since);
        let tex = self.videos.frame_plays(&ctx, &file, px, play.plays, left > 0.0);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.min(f64::from(limits::VIDEO_DELAY.max))));
            return None;
        }
        let tex = tex?;
        let clock = self.state(f.scene.kind, idx).video.as_mut()?;
        let shown = *clock.shown.get_or_insert(f.now);
        let amount = faded_in(f.now - shown, play.fade);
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
        // Faded towards its edges like the picture it plays over.
        if let Some(mask) = common.mask {
            paint_image_masked(&f.painter, rect, tex, fit, tint, mask, Vec2::from(common.origin), None);
            return;
        }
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

    /// When the element's video was first wanted: kept while it is drawn frame after frame for
    /// the same game, started anew when it comes back on screen or another game is selected.
    /// A video that waits or plays a set number of times then plays again from its start; one
    /// without (looping at once, as videos always did) carries on where it was.
    fn video_clock(&mut self, kind: ViewKind, idx: usize, file: &Path, game: Option<i64>, now: f64, play: Play) -> f64 {
        let frame = self.frame_nr;
        let st = self.state(kind, idx);
        if let Some(c) = st.video.as_mut().filter(|c| c.frame + 1 >= frame && c.game == game && c.file == file) {
            c.frame = frame;
            return c.since;
        }
        st.video = Some(Clock { since: now, shown: None, frame, game, file: file.to_path_buf() });
        if play.starts_over() {
            self.videos.rewind(file, play.plays);
        }
        now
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

/// How far a video `secs` after its first frame has faded in over `fade` seconds (1 = fully).
fn faded_in(secs: f64, fade: f32) -> f32 {
    if fade > 0.0 { (secs / f64::from(fade)).clamp(0.0, 1.0) as f32 } else { 1.0 }
}
