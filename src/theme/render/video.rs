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

/// The selected game's own video, as drawn in a frame: how far it had faded in.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shown {
    pub kind: ViewKind,
    game: i64,
    frame: u64,
    amount: f32,
}

/// The game's video heard: its file and plays (its decoder), and the frame it was last drawn
/// in. Only one is heard at a time, the first drawn in a frame.
#[derive(Clone, Debug)]
pub(super) struct Heard {
    file: PathBuf,
    plays: u32,
    frame: u64,
}

/// How long a blurred picture of the game's background takes to fade out once the game's
/// video shows, and to come back after it.
pub(super) const UNDER_VIDEO_SECS: f32 = 0.35;

/// A picture of the game's background as the theme names it (`{game.backdrop}` in the
/// element's own path, before it is put in its place).
fn games_background(chain: &Chain) -> bool {
    chain.0.iter().any(|e| e == crate::theme::model::backdrop::BACKDROP)
}

/// A video entry that plays something of the game's own, not the theme's same file for every
/// game.
fn games_video(entry: &str) -> bool {
    entry.contains("{art.") || entry.contains("{game.")
}

impl Renderer {
    /// The frame to show, how far it has faded in (1 = fully) and whether it is the selected
    /// game's own video (not the theme's), or None: the still shows.
    pub(super) fn video_frame(
        &mut self,
        f: &mut Frame,
        idx: usize,
        common: &Common,
        path: &Chain,
        play: Play,
    ) -> Option<(TextureHandle, f32, bool)> {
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
        let (file, games) = path.videos().find_map(|v| {
            let file = self.pick_video(f.theme, &f.base, v).filter(|p| !self.videos.gave_up(p))?;
            Some((file, games_video(v) && f.base.game.map(|g| g.id) == f.scene.game.map(|g| g.id)))
        })?;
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
        // The selected game's own video has its sound decoded; a theme's own never has. Only
        // the first of the game's drawn in a frame is heard (a theme showing it twice, two
        // views drawn during a transition): the others stay quiet but keep their sound
        // decoding, so they don't start over when they are the one heard.
        let sound = games && self.opts.video_sound != VideoSound::Off;
        let frame = self.frame_nr;
        let taken = self.heard.as_ref().is_some_and(|h| h.frame == frame && (h.file != file || h.plays != play.plays));
        let claim = sound && !taken;
        if claim {
            // Heard this frame; one heard before (another game's) stops now.
            if let Some(h) = self.heard.take_if(|h| h.file != file || h.plays != play.plays) {
                self.videos.hear(&h.file, h.plays, false);
            }
            self.heard = Some(Heard { file: file.clone(), plays: play.plays, frame });
        }
        let tex = self.videos.frame_plays(&ctx, &file, px, play.plays, left > 0.0, sound);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.min(f64::from(limits::VIDEO_DELAY.max))));
            return None;
        }
        let tex = tex?;
        // Heard while it shows: once it waits, ends, leaves the screen or a menu opens, it
        // fades out.
        if sound {
            self.videos.hear(&file, play.plays, claim && self.opts.video_sound == VideoSound::Heard);
        }
        let clock = self.state(f.scene.kind, idx).video.as_mut()?;
        let shown = *clock.shown.get_or_insert(f.now);
        let amount = faded_in(f.now - shown, play.fade);
        if amount < 1.0 {
            ctx.request_repaint();
        }
        Some((tex, amount, games))
    }

    /// A video showed, `amount` faded in: when it is the selected game's own (`games`:
    /// `{art.video}`, `videos/{game.name}.mp4`), the blurred pictures of its background make way
    /// (`under_video`). A theme's own video, the same for every game, doesn't count.
    pub(super) fn video_shown(&mut self, f: &Frame, games: bool, amount: f32) {
        let Some(game) = f.scene.game.map(|g| g.id).filter(|_| games) else { return };
        self.game_video = Some(Shown { kind: f.scene.kind, game, frame: self.frame_nr, amount });
    }

    /// How much of a picture still shows under the selected game's video (1 = all of it): a
    /// blurred picture of the game's background (`path`, the element's own) fades out while the video shows (after
    /// its wait, while it plays, until it gives way to the still picture again) and comes back
    /// when it stops or another game is selected. Every other picture shows as it is.
    /// The video is drawn later in the frame than the blurred picture under it, so the frame
    /// before tells: one frame late, which no one sees.
    pub(super) fn under_video(&mut self, f: &mut Frame, idx: usize, common: &Common, path: &Chain) -> f32 {
        let game = f.scene.game.map(|g| g.id);
        if common.blur.get() <= 0.0 || game.is_none() || f.base.game.map(|g| g.id) != game || !games_background(path) {
            return 1.0;
        }
        let (kind, frame, now) = (f.scene.kind, self.frame_nr, f.now);
        let target = self
            .game_video
            .filter(|s| s.kind == kind && Some(s.game) == game && s.frame + 1 >= frame)
            .map_or(0.0, |s| s.amount);
        let st = self.state(kind, idx);
        let step = ((now - st.under_at).clamp(0.0, 0.05) as f32) / UNDER_VIDEO_SECS;
        st.under_at = now;
        st.under_video = if target > st.under_video {
            (st.under_video + step).min(target)
        } else {
            (st.under_video - step).max(target)
        };
        if st.under_video != target {
            f.out.animating = true;
        } else if st.under_video > 0.0 {
            // The video asks for its frames, but not for one after its last: this does, so the
            // picture comes back without waiting for something else to repaint.
            f.painter.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        1.0 - st.under_video
    }

    /// Once per egui frame: the game's video heard wasn't drawn in the last one (another game
    /// selected, it ended or waits again): its sound stops now, not when it runs out.
    pub(super) fn hush_unseen_video(&mut self) {
        let frame = self.frame_nr;
        if let Some(h) = self.heard.take_if(|h| h.frame + 1 < frame) {
            self.videos.hear(&h.file, h.plays, false);
        }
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
