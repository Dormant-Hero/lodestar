//! Keeps a theme's own font from freezing the window in desktop parts. A font decides by rules of
//! its own what is drawn for a text, so nothing short of drawing says how long that takes. Each
//! text new to a font is laid out on another thread first (`trial`), and what each font takes is
//! added up in every frame, as is how full the texture gets. One that takes too much isn't used any
//! more in desktop parts, until a theme's fonts are loaded again: Lodestar's own font is.

use super::trial::{Clock, Layout, Trial, clock};
use super::{FontRegistry, OwnFont, Theme};
use egui::{Context, FontFamily, Galley, Painter, epaint::text::LayoutJob};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// The processor time one text may take on the other thread, and all the texts in themes' own
/// fonts in one frame, both threads together. The slowest real case measured takes 0.2 s: a
/// sentence of 300 Chinese letters in 13 sizes, up to 192 pixels tall.
const TEXT: Duration = Duration::from_millis(500);
const FRAME: Duration = Duration::from_millis(1_200);

/// The time they may take in each of `FRAMES` frames in a row. A text laid out before that only
/// has another width counts for a tenth: while the covers' size is dragged every name gets one in
/// each frame, which for 800 names takes the slowest real font 48 ms. A frame in which the size of
/// the interface or the theme's fonts changed isn't one of them: every text is laid out again in
/// it. No theme changes the size, and each of its font files arrives once, which is two frames.
const STEADY: Duration = Duration::from_millis(100);
const FRAMES: u8 = 5;

/// The time each letter of a new text may take on either thread without counting for `STEADY`, up to
/// as much again in a frame. It takes that once, but while a window full of games is scrolled there
/// are other texts in each frame. Real fonts take 0.5 to 6 microseconds, a slower computer more.
const ONCE: Duration = Duration::from_micros(20);

/// How much of the texture that egui keeps letters in one frame may fill. Those counted beforehand
/// (`render/letters.rs`) fill less, but a font may draw others. egui empties a texture that is
/// nearly full, so one frame that fills it would have every letter drawn again in each, and one
/// that is over half full can take 1 GB.
const FILL: f32 = 0.5;

/// The pixels a texture has when it takes too much memory to keep. At 16,384 by 16,384, the
/// largest there is, egui's copy and the graphics driver's take 1 GB each, and egui only empties it
/// at 0.8. A texture half that size takes half of it, and the next smaller width a quarter.
const LARGE: usize = 16_384 * 16_384;

/// A font that has egui make such a texture again within this many frames of starting with an
/// empty one isn't used any more. An ordinary one takes longer: 870 Chinese names that all have
/// another size in each frame fill it in twelve at the fastest.
const AGAIN: u64 = 5;

/// What each letter drawn counts for in every frame. A font that turns one letter into hundreds
/// takes no time once laid out, but all of them are kept, and copied for each frame.
const LETTER: Duration = Duration::from_nanos(100);

/// How many texts are remembered as tried before those the last frame didn't draw are forgotten.
const TRIED: usize = 20_000;

/// The most threads there may be, those given up on that are still at work included. New texts
/// wait for one in Lodestar's font, and are looked at again after `WAIT`.
const THREADS: usize = 4;
const WAIT: Duration = Duration::from_secs(1);

pub(super) struct Guard {
    clock: Clock,
    layout: Layout,
    trial: RefCell<Option<Trial>>,
    /// Held by each thread that lays texts out.
    threads: Arc<()>,
    /// Whether a text waits for a thread.
    waiting: Cell<bool>,
    /// The texts laid out on the other thread, by a hash of their words, font and size, with the
    /// width they had last and the frame they were in.
    tried: RefCell<HashMap<u64, (f32, u64)>>,
    frame: Cell<Use>,
    /// How much of the texture themes' own fonts have filled since it was last empty.
    filled: Cell<f32>,
    /// The frame in which it was last found `LARGE` for these fonts, and how large that is.
    emptied: Cell<u64>,
    large: usize,
}

/// What the themes' own fonts have used.
#[derive(Clone, Copy, Default)]
struct Use {
    /// The frame, and the fonts it is drawn in (`FontRegistry::generation`).
    nr: u64,
    generation: u64,
    spent: Duration,
    /// The part of `spent` that counts for `STEADY`, and what new texts took that doesn't.
    steady: Duration,
    once: Duration,
    pixels_per_point: f32,
    /// Whether all texts are laid out again in this frame, as the size of the interface or the
    /// fonts changed.
    all_again: bool,
    /// Frames in a row until this one that each took more than `STEADY`.
    slow: u8,
    /// How full the texture was before the first text.
    fill: f32,
    /// Fonts given up on in frames in a row until this one, and whether one was in this.
    lost: u32,
    losing: bool,
}

/// What is new about a text since it was last laid out: all of it, so many letters, or its width.
enum New {
    Text(usize),
    Width,
    Nothing,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            clock: Arc::new(clock),
            layout: Arc::new(|fonts, job| letters(&fonts.layout_job(job))),
            trial: RefCell::default(),
            threads: Arc::default(),
            waiting: Cell::default(),
            tried: RefCell::default(),
            frame: Cell::default(),
            filled: Cell::default(),
            emptied: Cell::default(),
            large: LARGE,
        }
    }
}

/// The letters `galley` draws.
fn letters(galley: &Galley) -> usize {
    galley.rows.iter().map(|row| row.glyphs.len()).sum()
}

/// How full the texture is.
fn fill(ctx: &Context) -> f32 {
    ctx.fonts(|f| f.font_atlas_fill_ratio())
}

/// Have egui start with an empty texture in the next frame, and draw one.
fn empty_texture(ctx: &Context) {
    // Lodestar has none of these, but setting them does this.
    ctx.set_glyph_rasterizers(vec![]);
}

impl FontRegistry {
    /// The family `font` draws in in a desktop part, with the theme's own font file if it is one.
    pub fn desk_font(&self, theme: &Theme, font: Option<&str>) -> (FontFamily, Option<&OwnFont>) {
        match self.own_font(theme, font) {
            Some(own) if own.slow.get() => (FontFamily::Proportional, None),
            own => (self.any_family(theme, font), own),
        }
    }

    /// Lay out a text of a desktop part, which `job` makes in the family it is given.
    pub fn lay_out(
        &self,
        painter: &Painter,
        theme: &Theme,
        font: Option<&str>,
        job: impl Fn(FontFamily) -> LayoutJob,
    ) -> Arc<Galley> {
        let ctx = painter.ctx();
        self.start_frame(ctx);
        let (family, own) = self.desk_font(theme, font);
        let text = job(family);
        let Some(own) = own else { return painter.layout_job(text) };
        if let Some(new) = self.fits(ctx, own, &text) {
            let (before, started) = (fill(ctx), (self.guard.clock)(libc::CLOCK_THREAD_CPUTIME_ID));
            let galley = painter.layout_job(text);
            let took = (self.guard.clock)(libc::CLOCK_THREAD_CPUTIME_ID).saturating_sub(started);
            let letters = LETTER * letters(&galley) as u32;
            let counts = match new {
                New::Text(letters) => took - self.once(took, letters),
                New::Width => took / 10,
                New::Nothing => took,
            };
            self.spend(ctx, own, took + letters, counts + letters);
            self.guard.filled.set(self.guard.filled.get() + fill(ctx) - before);
            self.keep_small(ctx);
            return galley;
        }
        painter.layout_job(job(FontFamily::Proportional))
    }

    /// The files of `theme` that were too slow.
    pub fn slow_fonts(&self, theme: &Theme) -> Vec<&Path> {
        self.own_files(theme, |own| own.slow.get())
    }

    /// The files of `theme` that are too heavy for controller views.
    pub fn heavy_fonts(&self, theme: &Theme) -> Vec<&Path> {
        self.own_files(theme, |own| own.heavy)
    }

    fn own_files(&self, theme: &Theme, which: impl Fn(&OwnFont) -> bool) -> Vec<&Path> {
        let keys = self.wanted.get(&theme.key).into_iter().flat_map(HashMap::values);
        let own = keys.filter_map(|key| self.own.get(key)).filter(|own| which(own));
        let mut files: Vec<&Path> = own.map(|own| own.file.as_path()).collect();
        files.sort_unstable();
        files.dedup();
        files
    }

    /// The time left for this frame's texts. Each font just given up on leaves less for the
    /// others, so a theme of many slow ones settles soon.
    fn left(&self) -> Option<Duration> {
        let now = self.guard.frame.get();
        (FRAME / (1 + now.lost)).checked_sub(now.spent)
    }

    /// Whether `job` can be laid out in `own`, as it was before or is now on the other thread, and
    /// then what is new about it.
    fn fits(&self, ctx: &Context, own: &OwnFont, job: &LayoutJob) -> Option<New> {
        let guard = &self.guard;
        let (now, width) = (guard.frame.get(), job.wrap.max_width);
        let limit = TEXT.min(self.left()?);
        let mut h = DefaultHasher::new();
        (&job.text, &job.sections[0].format.font_id, ctx.pixels_per_point().to_bits()).hash(&mut h);
        let text = h.finish();
        if let Some(last) = guard.tried.borrow_mut().get_mut(&text) {
            let same = std::mem::replace(last, (width, now.nr)).0 == width;
            return Some(if same { New::Nothing } else { New::Width });
        }
        let mut trial = guard.trial.borrow_mut();
        if trial.is_none() {
            if Arc::strong_count(&guard.threads) <= THREADS {
                *trial = Trial::start(guard.layout.clone(), guard.threads.clone());
            }
            if trial.is_none() {
                guard.waiting.set(true);
                ctx.request_repaint_after(WAIT);
            }
        }
        let Some((took, letters)) = trial.as_mut()?.lay_out(ctx, now.generation, job.clone(), limit, &guard.clock)
        else {
            *trial = None;
            self.give_up(ctx, own);
            self.spend(ctx, own, limit, limit);
            return None;
        };
        guard.tried.borrow_mut().insert(text, (width, now.nr));
        let took = took + LETTER * letters as u32;
        let count = job.text.chars().count();
        self.spend(ctx, own, took, took - self.once(took, count)).then_some(New::Text(count))
    }

    /// The part of what a new text of so many letters `took` that doesn't count for `STEADY`.
    fn once(&self, took: Duration, letters: usize) -> Duration {
        let now = self.guard.frame.get();
        let once = took.min(ONCE * letters as u32).min(STEADY - now.once);
        self.guard.frame.set(Use { once: now.once + once, ..now });
        once
    }

    /// Add what a text in `own` took, and what of it counts for `STEADY`. Whether there is time
    /// left for more in this frame.
    fn spend(&self, ctx: &Context, own: &OwnFont, took: Duration, steady: Duration) -> bool {
        let mut now = self.guard.frame.get();
        own.spent.set(own.spent.get() + steady);
        now.spent += took;
        now.steady += steady;
        self.guard.frame.set(now);
        let left = self.left().is_some() && fill(ctx) - now.fill <= FILL;
        if !left && !own.slow.get() {
            self.give_up_dearest(ctx);
        }
        left
    }

    /// Have egui start with an empty texture once these fonts have made it `LARGE`, be it over many
    /// frames.
    fn keep_small(&self, ctx: &Context) {
        let guard = &self.guard;
        let [width, height] = ctx.fonts(|f| f.font_image_size());
        if width * height < guard.large || guard.filled.get() < fill(ctx) / 2.0 {
            return;
        }
        let nr = guard.frame.get().nr;
        match nr - guard.emptied.replace(nr) {
            0 => {}
            1..=AGAIN => self.give_up_dearest(ctx),
            _ => empty_texture(ctx),
        }
    }

    /// Look at what the last frame took, in the first text of another.
    fn start_frame(&self, ctx: &Context) {
        let (last, nr, generation) = (self.guard.frame.get(), ctx.cumulative_frame_nr(), self.generation());
        if last.nr == nr {
            return;
        }
        if Arc::strong_count(&self.guard.threads) <= THREADS && self.guard.waiting.take() {
            self.fonts_changed();
        }
        let mut tried = self.guard.tried.borrow_mut();
        if last.generation != generation {
            tried.clear();
        } else if tried.len() > TRIED {
            tried.retain(|_, (_, frame)| *frame == last.nr);
        }
        let pixels_per_point = ctx.pixels_per_point();
        let mut now = Use { nr, generation, pixels_per_point, fill: fill(ctx), ..Use::default() };
        if last.nr + 1 == nr {
            now.lost = if last.losing { last.lost } else { 0 };
            // egui has fonts that arrive a frame before `generation` goes up. It goes up after
            // giving up on a font too, but that counts, as a theme can have many slow ones.
            let arrived = self.pending.is_some() || generation != last.generation && !last.losing;
            now.all_again = arrived || pixels_per_point != last.pixels_per_point;
            now.slow = if last.steady > STEADY { last.slow + u8::from(!last.all_again) } else { 0 };
        }
        self.guard.frame.set(now);
        // Not more than there is, once egui has emptied it.
        self.guard.filled.set(self.guard.filled.get().min(now.fill));
        if now.slow == FRAMES {
            self.give_up_dearest(ctx);
            while self.own.values().filter(|own| !own.slow.get()).map(|own| own.spent.get()).sum::<Duration>() > STEADY
            {
                self.give_up_dearest(ctx);
            }
        }
        for own in self.own.values() {
            own.spent.set(Duration::ZERO);
        }
    }

    fn give_up_dearest(&self, ctx: &Context) {
        let used = self.own.values().filter(|own| !own.slow.get() && !own.spent.get().is_zero());
        if let Some(own) = used.max_by_key(|own| own.spent.get()) {
            self.give_up(ctx, own);
        }
    }

    fn give_up(&self, ctx: &Context, own: &OwnFont) {
        own.slow.set(true);
        let now = self.guard.frame.get();
        self.guard.frame.set(Use { slow: 0, fill: fill(ctx), lost: now.lost + 1, losing: true, ..now });
        log::warn!("font {} is too slow: desktop parts use the built-in font instead", own.file.display());
        // What is laid out in the font is laid out again.
        self.fonts_changed();
        empty_texture(ctx);
    }
}

#[cfg(test)]
impl Guard {
    /// A guard on a clock of its own: `text` says how many ms a text takes on the other thread and
    /// how many letters it draws, and each layout takes `here` ms on this one.
    fn timed(here: u64, text: impl Fn(&LayoutJob) -> (u64, usize) + Send + Sync + 'static) -> Guard {
        use std::sync::atomic::{AtomicU64, Ordering};
        let there = Arc::new(AtomicU64::new(0));
        let (read, now) = (there.clone(), Cell::new(0));
        let clock = move |id| {
            Duration::from_millis(if id == libc::CLOCK_THREAD_CPUTIME_ID {
                now.replace(now.get() + here)
            } else {
                read.load(Ordering::SeqCst)
            })
        };
        let layout = move |_: &mut egui::epaint::text::FontsView<'_>, job: LayoutJob| {
            let (ms, letters) = text(&job);
            there.fetch_add(ms, Ordering::SeqCst);
            letters
        };
        Guard { clock: Arc::new(clock), layout: Arc::new(layout), ..Guard::default() }
    }
}

#[cfg(test)]
impl FontRegistry {
    /// Have each text new to a theme's own font take `ms`.
    pub fn slowed(ms: u64) -> FontRegistry {
        FontRegistry { guard: Guard::timed(0, move |_| (ms, 1)), ..FontRegistry::default() }
    }
}

#[cfg(test)]
mod tests;
