//! The first layout of a text, on a thread of its own. Nothing can interrupt the layout of a text,
//! and a font can make it take minutes, by rules that take long to try or by turning a letter
//! into thousands. Whoever waits for this thread can give up on it instead.

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use egui::epaint::text::{Fonts, FontsView, LayoutJob, TextOptions, ViewportKey};
use egui::{Context, FontDefinitions};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A clock of the system by its id (`clock_gettime`). Tests set their own.
pub(super) type Clock = Arc<dyn Fn(libc::clockid_t) -> Duration>;

/// Lays a text out and says how many letters that draws, in egui but for tests.
pub(super) type Layout = Arc<dyn Fn(&mut FontsView<'_>, LayoutJob) -> usize + Send + Sync>;

/// How long a wait lasts before the thread's time is looked at.
const LOOK: Duration = Duration::from_millis(5);

/// A longer text is laid out in pieces of this many letters first, as a thread given up on goes on
/// until the end of its piece.
const PIECE: usize = 32;

/// The most letters one text may draw, its pieces included. Each takes about 200 bytes.
const LETTERS: usize = 1_000_000;

/// The widest and tallest texture the thread draws letters into. egui's own may be 16 times as
/// large.
const SIDE: usize = 4_096;

/// What the clock `id` reads. That of a thread is the processor time it has used: unlike the time
/// of day, it doesn't run on while other programs have the processor, so a busy computer doesn't
/// make a font too slow.
pub(super) fn clock(id: libc::clockid_t) -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` is a timespec to write to. The clock of a thread that has ended can't be read,
    // which leaves `t` as it is.
    unsafe { libc::clock_gettime(id, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

struct Text {
    /// The fonts to use from here on, when they aren't those of the text before.
    fonts: Option<(TextOptions, FontDefinitions)>,
    pixels_per_point: f32,
    job: LayoutJob,
}

pub(super) struct Trial {
    texts: Sender<Text>,
    /// How many letters each text drew.
    done: Receiver<usize>,
    given_up: Arc<AtomicBool>,
    /// The thread's own clock.
    clock: libc::clockid_t,
    /// The `FontRegistry::generation` of the fonts the thread has.
    generation: Option<u64>,
}

impl Trial {
    /// Start the thread, which holds `alive` until it ends.
    pub fn start(layout: Layout, alive: Arc<()>) -> Option<Trial> {
        let (texts, rx) = bounded(1);
        let (tx, done) = bounded(1);
        let (id, clock) = bounded(1);
        let given_up = Arc::new(AtomicBool::new(false));
        let stop = given_up.clone();
        let run = move || {
            let mut clock = 0;
            // SAFETY: `clock` is a clock id to write to, and this thread is running.
            unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut clock) };
            if id.send(clock).is_ok() {
                serve(&rx, &tx, &stop, &layout);
            }
            drop(alive);
        };
        let spawned = std::thread::Builder::new().name("font-trial".into()).spawn(run);
        if let Err(e) = spawned {
            log::warn!("font trial thread: {e}");
            return None;
        }
        Some(Trial { texts, done, given_up, clock: clock.recv().ok()?, generation: None })
    }

    /// Lay `job` out in the fonts `ctx` has, which are of `generation`. Returns the processor time
    /// that took and how many letters it drew, or None once it takes more than `limit` or draws too
    /// many: then nothing more can be tried here.
    pub fn lay_out(
        &mut self,
        ctx: &Context,
        generation: u64,
        job: LayoutJob,
        limit: Duration,
        clock: &Clock,
    ) -> Option<(Duration, usize)> {
        let fonts = (self.generation != Some(generation)).then(|| {
            let side = |o: TextOptions| TextOptions { max_texture_side: o.max_texture_side.min(SIDE), ..o };
            ctx.fonts(|f| (side(*f.options()), f.definitions().clone()))
        });
        self.generation = Some(generation);
        let before = clock(self.clock);
        let taken = || clock(self.clock).saturating_sub(before);
        self.texts.send(Text { fonts, pixels_per_point: ctx.pixels_per_point(), job }).ok()?;
        loop {
            match self.done.recv_timeout(LOOK) {
                Ok(letters) => return Some((taken(), letters)),
                Err(RecvTimeoutError::Timeout) if taken() <= limit => {}
                Err(_) => return None,
            }
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.given_up.store(true, Ordering::Relaxed);
    }
}

/// Lay out each of `texts` and say so, until this is `given_up`.
fn serve(texts: &Receiver<Text>, done: &Sender<usize>, given_up: &AtomicBool, layout: &Layout) {
    let mut fonts: Option<Fonts> = None;
    for text in texts {
        if let Some((options, definitions)) = text.fonts {
            fonts = Some(Fonts::new(options, definitions));
        }
        let Some(fonts) = &mut fonts else { return };
        let options = *fonts.options();
        fonts.begin_pass(options, ViewportKey::default());
        let mut letters = 0;
        for job in pieces(&text.job).into_iter().chain([text.job]) {
            if given_up.load(Ordering::Relaxed) || letters > LETTERS {
                return;
            }
            letters += layout(&mut fonts.with_pixels_per_point(text.pixels_per_point), job);
        }
        if done.send(letters).is_err() {
            return;
        }
    }
}

/// `job`, a text in one format, in pieces of `PIECE` letters. None for a text no longer than one.
pub(super) fn pieces(job: &LayoutJob) -> Vec<LayoutJob> {
    let mut ends: Vec<usize> = job.text.char_indices().step_by(PIECE).map(|(i, _)| i).collect();
    ends.push(job.text.len());
    if ends.len() < 3 {
        return vec![];
    }
    let format = &job.sections[0].format;
    ends.windows(2).map(|p| LayoutJob::single_section(job.text[p[0]..p[1]].into(), format.clone())).collect()
}
