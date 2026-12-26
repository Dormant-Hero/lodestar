//! The check a font file from a theme's folder passes before egui gets it.
//!
//! egui opens a font on the UI thread the first time text uses it, and panics when it can't.
//! So a theme's own file first goes through the same steps here, on the loader thread: it is
//! opened as egui opens it, registered with egui alone and a line of text laid out in it, and
//! every glyph is outlined, all within a time limit. A font that passes but takes far more to lay
//! out than any real one is told apart too (`heavy`). Fonts compiled into Lodestar or found on
//! the system are trusted.

use super::{MAX_FONT_BYTES, MAX_THEME_FONT_BYTES, MAX_THEME_FONT_FILES};
use crate::theme::model::limits::FONT_PX;
use egui::epaint::text::{Fonts, TextOptions};
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::outline::{DrawSettings, Hinting, HintingInstance, OutlineGlyphFormat, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::ps::cff::blend::BlendState;
use skrifa::raw::ps::cff::{CffFontRef, index::Index};
use skrifa::raw::ps::cs::{self, CharstringContext, CharstringKind, CommandSink};
use skrifa::raw::ps::error::Error as PsError;
use skrifa::raw::tables::glyf::Glyph;
use skrifa::raw::types::Fixed;
use skrifa::{GlyphId, MetadataProvider};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// What drawing a letter takes, one glyph, in text one pixel tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterSize {
    /// The box around it, in pixels.
    pub width: f32,
    pub height: f32,
    /// The length of its outline, in pixels, when that is out of the ordinary, else 0.
    pub outline: f32,
    /// The nanoseconds finding its outline takes at any size, when that is out of the ordinary,
    /// else 0.
    pub time: f32,
}

impl LetterSize {
    /// More than most letters take.
    pub const ORDINARY: LetterSize = LetterSize { width: 1.0, height: 1.0, outline: 0.0, time: 0.0 };
}

/// What the check saw in a font it let through.
#[derive(Debug, PartialEq)]
pub(super) struct Checked {
    /// What the glyphs out of the ordinary take.
    pub large: HashMap<u32, LetterSize>,
    /// Whether a few letters take so much to lay out that controller views don't use the font.
    pub heavy: bool,
    /// Glyphs of a line of text egui laid out in the font.
    pub laid_out: usize,
    /// Glyphs outlined: every glyph the font has.
    pub glyphs: u32,
    /// Glyphs whose outline can't be read or drawn. egui leaves those out of the text, as it
    /// always has, so they don't refuse the font.
    pub outline_errors: u32,
}

#[derive(Debug)]
pub(super) enum Refused {
    /// egui can't open it (the reader's reason).
    Unreadable(String),
    /// A glyph is this many times the size of its text across or down, or its box covers too
    /// many pixels in text of the tallest size drawn (see `MAX_GLYPH_PIXELS`).
    TooBig(f32),
    /// Checking it crashed.
    Panicked,
    /// Checking it took longer than its `Budget`, or one glyph took longer than
    /// `MAX_GLYPH_TIME`.
    TooSlow,
    /// Drawing a glyph means reading more than `MAX_GLYPH_PARTS` glyphs, running more than
    /// `MAX_GLYPH_PROGRAM` bytes of program or setting aside more than `MAX_GLYPH_MEMORY`, or
    /// its outline is longer than `MAX_GLYPH_OUTLINE`, or a CFF glyph's program can't be
    /// measured (see `CffPrograms`), or the font has glyphs past the number it counts, or its
    /// glyphs are variable composites (a `VARC` table).
    TooComplex,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::Unreadable(why) => write!(f, "it can't be opened ({why})"),
            Refused::TooBig(n) => write!(f, "a glyph is {n:.0} times the size of its text"),
            Refused::Panicked => f.write_str("reading it crashed"),
            Refused::TooSlow => f.write_str("it takes too long to draw"),
            Refused::TooComplex => f.write_str("a glyph is too complex to draw"),
        }
    }
}

/// The size text is laid out and glyphs are hinted at.
const SIZE: f32 = 16.0;

/// The most times the size of its text a glyph may be, across or down. Real fonts stay well
/// under it (wide Arabic ligatures reach about 12).
const MAX_GLYPH_SIZE: f32 = 64.0;

/// The most pixels the box of a glyph may cover in text of the tallest size drawn
/// (`FONT_PX`): 64 times the square of that size. egui draws a glyph into a picture of its whole
/// box, 4 bytes a pixel, and copies it once, so this is about 130 MB while it draws one. The
/// biggest glyphs of real fonts, wide Arabic ligatures, cover about 21 times the square of the
/// size of their text.
const MAX_GLYPH_PIXELS: f32 = 64.0 * FONT_PX * FONT_PX;

/// The longest a glyph's outline may be, in pixels in text of the tallest size drawn
/// (`FONT_PX`): 2,048 times that size. egui's time to fill a glyph grows with the length of its
/// outline, and this takes it about 20 ms at each size it draws the glyph at. The longest
/// outlines of real fonts, wide Arabic ligatures again, are about 63 times the size of their
/// text.
const MAX_GLYPH_OUTLINE: f32 = 2048.0 * FONT_PX;

/// The processor time the check of a font may take besides its glyphs: opening the font,
/// setting up its hinting and laying out a line of text.
const CHECK_TIME: Duration = Duration::from_millis(500);

/// The processor time the check of a font may take for each glyph it has outlined, on top of
/// `CHECK_TIME`. The slowest real fonts (Chinese fonts of 65,535 glyphs, 0.6 s in all on a fast
/// computer) use under a tenth of that at every point of their check, so a computer ten times
/// slower still checks them. A font slower than that is as slow for egui to draw, and the theme
/// fonts after it wait for it.
const GLYPH_TIME: Duration = Duration::from_micros(100);

/// The most processor time outlining one glyph may take. Real fonts take well under a
/// millisecond; egui would take as long on the UI thread at each new size of that glyph.
const MAX_GLYPH_TIME: Duration = Duration::from_millis(50);

/// The longest outline, in sizes of its text, and the longest time for finding it, of an
/// ordinary letter. Real fonts stay under both: 63 times the size and half a millisecond.
const ORDINARY_OUTLINE: f32 = 64.0;
const ORDINARY_TIME: Duration = Duration::from_millis(1);

/// The time outlining the built-in symbols takes on the computer these times were measured on.
const SYMBOLS_TIME: Duration = Duration::from_micros(6_500);

/// The most glyphs drawing one glyph may read: the glyph itself, its parts, their parts and so
/// on, a glyph counted each time it is used. Real fonts read a few dozen at most. The reader
/// limits only how deep parts nest, so a glyph of 1,024 parts that are each 1,024 parts, and so
/// on, could keep it busy for days.
const MAX_GLYPH_PARTS: u32 = 256;

/// The most memory drawing one glyph may take. The reader sets it aside before it refuses a
/// glyph of more than 65,535 points, so a glyph of many big parts could ask for more memory
/// than the computer has and end Lodestar. A glyph of 65,535 points needs a few megabytes.
const MAX_GLYPH_MEMORY: usize = 16 << 20;

/// The most bytes of drawing program drawing one glyph of a CFF font may run, a subroutine
/// counted each time it is called. Real fonts run a few kilobytes at most. The reader limits only
/// how deep calls nest, so a glyph whose subroutines each call the next a thousand times could
/// keep it busy for days.
const MAX_GLYPH_PROGRAM: usize = 1 << 20;

/// What a font may take for the letters and words tried in it before it is heavy: glyphs drawn for
/// each letter; the pixels of their boxes for each letter, in text one pixel tall; the time to
/// shape each glyph, and that in a long run of one letter. The most that 2,467 real fonts take is
/// 6 glyphs (Duployan shorthand 288), 2.1 pixels, 100 and 10 microseconds.
const HEAVY_GROWTH: usize = 400;
const HEAVY_PIXELS: f32 = 5.0;
const HEAVY_TIME: Duration = Duration::from_millis(1);
const HEAVY_RUN_TIME: Duration = Duration::from_micros(75);

/// How long letters and words are tried. Nearly all real fonts take under a tenth of a second.
const TRYING_TIME: Duration = Duration::from_secs(1);

/// Check a font the way egui will use it: open it, outline every glyph, then lay a line of text
/// out in egui. The outlines come first, so a glyph too big to draw is refused before egui
/// draws it.
pub(super) fn font(data: &FontData) -> Result<Checked, Refused> {
    within(data, CHECK_TIME, GLYPH_TIME)
}

/// `font`, refusing the font once its check has taken `time` plus `per_glyph` for each glyph
/// outlined so far.
fn within(data: &FontData, time: Duration, per_glyph: Duration) -> Result<Checked, Refused> {
    let budget = Budget { start: thread_time(), time, per_glyph };
    let font = skrifa::FontRef::from_index(data.bytes(), data.index).map_err(|e| Refused::Unreadable(e.to_string()))?;
    let count = glyph_count(&font)?;
    if most_parts(&font, count) > MAX_GLYPH_PARTS {
        return Err(Refused::TooComplex);
    }
    let Outlined { glyphs, errors, sizes } = outline_every_glyph(&font, count, &budget)?;
    let (laid_out, heavy) = lay_out_sample(data, &font, &budget, glyphs)?;
    Ok(Checked { large: large(&sizes, slowness()), heavy, laid_out, glyphs, outline_errors: errors })
}

/// What the glyphs of `sizes` out of the ordinary take, on a computer `slowness` times as slow
/// as the one the times were measured on.
fn large(sizes: &[LetterSize], slowness: f32) -> HashMap<u32, LetterSize> {
    let past = |n: f32, ordinary: f32| if n > ordinary { n } else { 0.0 };
    let size = |s: &LetterSize| LetterSize {
        width: s.width.max(1.0),
        height: s.height.max(1.0),
        outline: past(s.outline, ORDINARY_OUTLINE),
        time: past(s.time / slowness, ORDINARY_TIME.as_nanos() as f32),
    };
    (0..).zip(sizes.iter().map(size)).filter(|(_, s)| *s != LetterSize::ORDINARY).collect()
}

/// How many times as long as the computer the times were measured on this one takes to outline
/// the built-in symbols.
fn slowness() -> f32 {
    static SLOWNESS: OnceLock<f32> = OnceLock::new();
    *SLOWNESS.get_or_init(|| {
        let budget = Budget { start: thread_time(), time: Duration::MAX, per_glyph: Duration::ZERO };
        let outlined = skrifa::FontRef::new(super::BUILTIN_SYMBOLS_TTF)
            .map_err(|e| Refused::Unreadable(e.to_string()))
            .and_then(|font| outline_every_glyph(&font, glyph_count(&font)?, &budget));
        match outlined {
            Ok(_) => (thread_time() - budget.start).as_secs_f32() / SYMBOLS_TIME.as_secs_f32(),
            Err(_) => 1.0,
        }
    })
}

/// The processor time a check may take: `time`, plus `per_glyph` for each glyph outlined.
struct Budget {
    start: Duration,
    time: Duration,
    per_glyph: Duration,
}

impl Budget {
    /// Refuse the font if the check has taken more than its time for `glyphs` glyphs. Returns
    /// the thread's processor time.
    fn check(&self, glyphs: u32) -> Result<Duration, Refused> {
        let now = thread_time();
        if now - self.start > self.time + self.per_glyph * glyphs { Err(Refused::TooSlow) } else { Ok(now) }
    }
}

/// Processor time this thread has used.
fn thread_time() -> Duration {
    super::trial::clock(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// Run `check` on `data`; a panic inside it refuses the font instead of ending the thread.
pub(super) fn guarded(
    data: &FontData,
    check: impl FnOnce(&FontData) -> Result<Checked, Refused>,
) -> Result<Checked, Refused> {
    catch_unwind(AssertUnwindSafe(|| check(data))).unwrap_or(Err(Refused::Panicked))
}

/// egui's fonts with this one alone.
fn only_font(data: &FontData) -> Fonts {
    const NAME: &str = "checked";
    let mut defs = FontDefinitions::empty();
    defs.font_data.insert(NAME.into(), Arc::new(data.clone()));
    defs.families.insert(FontFamily::Proportional, vec![NAME.into()]);
    Fonts::new(TextOptions::default(), defs)
}

/// Register the font with egui as the only font and lay out a line of text in it: egui opens
/// the face, builds its hinting and shaping data, shapes the line and draws each glyph of it.
/// Returns how many glyphs the line has. The line is laid out in pieces, so a font slow to
/// shape is stopped within a piece once the check has used its `budget` for the font's `glyphs`.
/// Says too whether the font is `heavy`.
fn lay_out_sample(
    data: &FontData,
    font: &skrifa::FontRef,
    budget: &Budget,
    glyphs: u32,
) -> Result<(usize, bool), Refused> {
    let mut fonts = only_font(data);
    let mapped = font.charmap().mappings().filter_map(|(c, _)| char::from_u32(c)).filter(|c| !c.is_control());
    let sample: Vec<char> = (' '..='~').chain(mapped.take(256)).collect();
    let mut laid_out = 0;
    for piece in sample.chunks(32) {
        let text = piece.iter().collect();
        let line = fonts.with_pixels_per_point(1.0).layout_no_wrap(text, FontId::proportional(SIZE), Color32::WHITE);
        laid_out += line.rows.iter().map(|r| r.glyphs.len()).sum::<usize>();
        budget.check(glyphs)?;
    }
    Ok((laid_out, heavy(&mut fonts, &sample, slowness(), &thread_time)))
}

/// Whether a font takes far more to lay a text out than any real one (`text_is_heavy`), tried with
/// its letters side by side, a few words and each letter repeated: a rule may only work on the
/// letter it is for, or look 64 letters ahead. Each letter is tried once and twice too, as egui
/// leaves a short text alone when its rules make over 65,536 glyphs of it: a letter that is 10,000
/// doesn't show in a run of 8. The times are for a computer `slowness` times as slow as the one
/// they were measured on, read from `clock`.
fn heavy(fonts: &mut Fonts, sample: &[char], slowness: f32, clock: &impl Fn() -> Duration) -> bool {
    const WORDS: &str = "The quick brown fox jumps over the lazy dog, 1234567890 times.";
    let slowness = slowness.max(1.0);
    let end = clock() + TRYING_TIME.mul_f32(slowness);
    let run = |c: char, times| std::iter::repeat_n(c, times).collect::<String>();
    let side_by_side = sample.chunks(32).map(|piece| piece.iter().collect()).chain([WORDS.into()]);
    let few = sample.iter().flat_map(|c| [run(*c, 1), run(*c, 2)]);
    let eight = sample.iter().map(|c| run(*c, 8));
    let short = side_by_side.chain(few).chain(eight).map(|text| (text, HEAVY_TIME));
    let long = ('!'..='~').map(|c| (run(c, 128), HEAVY_RUN_TIME));
    let mut texts = short.chain(long).take_while(|_| clock() < end);
    texts.any(|(text, per_glyph)| text_is_heavy(fonts, &text, per_glyph.mul_f32(slowness), clock))
}

/// Whether `text` draws more glyphs or pixels than `HEAVY_GROWTH` and `HEAVY_PIXELS` allow its
/// letters, or takes longer than `per_glyph` for each glyph to shape. A text shorter than 32
/// letters may have the pixels of 32, as a real font can have a few very wide glyphs.
fn text_is_heavy(fonts: &mut Fonts, text: &str, per_glyph: Duration, clock: &impl Fn() -> Duration) -> bool {
    let mut lay_out = |color| {
        let started = clock();
        let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(text.into(), FontId::proportional(SIZE), color);
        (galley, clock() - started)
    };
    let (galley, took) = lay_out(Color32::BLACK);
    let glyphs: Vec<_> = galley.rows.iter().flat_map(|row| &row.glyphs).map(|glyph| glyph.uv_rect).collect();
    let drawings: HashMap<_, _> = glyphs.iter().map(|at| (at.min, at.size.x * at.size.y)).collect();
    let pixels = drawings.values().sum::<f32>() / (SIZE * SIZE);
    let letters = text.chars().count();
    let limit = per_glyph * glyphs.len().max(letters) as u32;
    glyphs.len() > HEAVY_GROWTH * letters
        || pixels > HEAVY_PIXELS * letters.max(32) as f32
        // Its glyphs are drawn by now, and in another colour it is only shaped again.
        || took > limit && lay_out(Color32::RED).1 > limit
}

/// The number of glyphs the font counts (in its `maxp` table): every glyph the check measures.
/// The reader draws any glyph a TrueType font's `loca` table gives some data, so a font that
/// gives data to a glyph past the count is refused. Entries past the count that give none, as
/// when the table's length is padded, are let through. (A CFF font's programs are counted
/// against it in `CffPrograms::new`.)
fn glyph_count(font: &skrifa::FontRef) -> Result<u16, Refused> {
    let count = font.maxp().map_or(0, |m| m.num_glyphs());
    let Ok(loca) = font.loca(None) else { return Ok(count) };
    let has_data = |g: usize| matches!((loca.get_raw(g), loca.get_raw(g + 1)), (Some(start), Some(end)) if start < end);
    if (usize::from(count)..loca.len()).any(has_data) { Err(Refused::TooComplex) } else { Ok(count) }
}

/// What outlining every glyph found.
struct Outlined {
    glyphs: u32,
    /// Those that couldn't be.
    errors: u32,
    /// What each glyph takes, in the font's order. egui sets the font's hinting up again whenever
    /// the size of the letters it draws changes, so each has that in its time.
    sizes: Vec<LetterSize>,
}

/// Outline every glyph as egui draws it, and read its advance. egui hints the glyphs it draws
/// (Lodestar never turns hinting off) and draws them unhinted only when the font's hinting
/// can't be set up.
fn outline_every_glyph(font: &skrifa::FontRef, count: u16, budget: &Budget) -> Result<Outlined, Refused> {
    let outlines = font.outline_glyphs();
    let (size, location) = (Size::new(SIZE), LocationRef::default());
    let target: skrifa::outline::Target = egui::FontTweak::default().hinting_target.into();
    let started = thread_time();
    let hinting = HintingInstance::new(&outlines, size, location, target).ok();
    let set_up = thread_time() - started;
    let settings = || match &hinting {
        Some(h) => DrawSettings::hinted(h, false),
        None => DrawSettings::unhinted(size, location),
    };
    let memory = if hinting.is_some() { Hinting::Embedded } else { Hinting::None };
    let programs = match outlines.format() {
        Some(OutlineGlyphFormat::Glyf) | None => None,
        Some(OutlineGlyphFormat::Cff) => Some(CffPrograms::new(font, false, count).ok_or(Refused::TooComplex)?),
        Some(OutlineGlyphFormat::Cff2) => Some(CffPrograms::new(font, true, count).ok_or(Refused::TooComplex)?),
        // Variable composites nest parts as TrueType glyphs do, but their parts aren't counted.
        Some(OutlineGlyphFormat::Varc) => return Err(Refused::TooComplex),
    };
    let metrics = font.glyph_metrics(size, location);
    let (mut glyphs, mut errors) = (0, 0);
    let mut sizes = Vec::with_capacity(count.into());
    let mut last = budget.check(0)?;
    for g in 0..count {
        let id = GlyphId::new(g.into());
        std::hint::black_box(metrics.advance_width(id));
        if programs.as_ref().is_some_and(|p| p.run(id).is_none_or(|run| run > MAX_GLYPH_PROGRAM)) {
            return Err(Refused::TooComplex);
        }
        let mut extent = Extent::default();
        let drawn = match outlines.get(id) {
            Some(o) if o.draw_memory_size(memory) > MAX_GLYPH_MEMORY => return Err(Refused::TooComplex),
            Some(o) => o.draw(settings(), &mut extent).is_ok(),
            None => false,
        };
        let mut letter = LetterSize { width: 0.0, height: 0.0, outline: extent.length / SIZE, time: 0.0 };
        if let Some(b) = extent.bounds.bounding_box() {
            let (across, down) = ((b.x_max - b.x_min) / SIZE, (b.y_max - b.y_min) / SIZE);
            (letter.width, letter.height) = (across, down);
            let times = across.max(down);
            // A size that isn't a number is refused too.
            if !(..=MAX_GLYPH_SIZE).contains(&times)
                || !(..=MAX_GLYPH_PIXELS).contains(&(across * down * FONT_PX * FONT_PX))
            {
                return Err(Refused::TooBig(times));
            }
        }
        if !(..=MAX_GLYPH_OUTLINE).contains(&(letter.outline * FONT_PX)) {
            return Err(Refused::TooComplex);
        }
        glyphs += 1;
        if !drawn {
            errors += 1;
        }
        let now = budget.check(glyphs)?;
        if now - last > MAX_GLYPH_TIME {
            return Err(Refused::TooSlow);
        }
        letter.time = (set_up + now - last).as_nanos() as f32;
        sizes.push(letter);
        last = now;
    }
    Ok(Outlined { glyphs, errors, sizes })
}

/// A glyph's outline as egui fills it: the box around it, and its length. A curve is measured
/// along the lines between its control points, which are never shorter than the curve.
#[derive(Default)]
struct Extent {
    bounds: ControlBoundsPen,
    start: (f32, f32),
    at: (f32, f32),
    length: f32,
}

impl Extent {
    fn to(&mut self, x: f32, y: f32) {
        self.length += (x - self.at.0).hypot(y - self.at.1);
        self.at = (x, y);
    }
}

impl OutlinePen for Extent {
    fn move_to(&mut self, x: f32, y: f32) {
        OutlinePen::move_to(&mut self.bounds, x, y);
        (self.start, self.at) = ((x, y), (x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        OutlinePen::line_to(&mut self.bounds, x, y);
        self.to(x, y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        OutlinePen::quad_to(&mut self.bounds, cx0, cy0, x, y);
        self.to(cx0, cy0);
        self.to(x, y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        OutlinePen::curve_to(&mut self.bounds, cx0, cy0, cx1, cy1, x, y);
        self.to(cx0, cy0);
        self.to(cx1, cy1);
        self.to(x, y);
    }

    /// egui fills each contour as if closed by a line back to its start.
    fn close(&mut self) {
        OutlinePen::close(&mut self.bounds);
        let (x, y) = self.start;
        self.to(x, y);
    }
}

/// The most glyphs drawing any one of the font's `count` glyphs reads, if it is a TrueType font
/// (see `MAX_GLYPH_PARTS`). Each glyph's parts are read once.
fn most_parts(font: &skrifa::FontRef, count: u16) -> u32 {
    let (Ok(loca), Ok(glyf)) = (font.loca(None), font.glyf()) else { return 0 };
    let parts = |g: u16| -> Vec<u16> {
        match loca.get_glyf(GlyphId::from(g), &glyf) {
            Ok(Some(Glyph::Composite(c))) => c.component_glyphs_and_flags().map(|(id, _)| id.to_u16()).collect(),
            _ => Vec::new(),
        }
    };
    // Glyphs read to draw each glyph so far; 0 while its parts are being counted.
    let mut counts: Vec<Option<u32>> = vec![None; 1 << 16];
    let mut most = 0;
    for root in 0..count {
        if counts[usize::from(root)].is_some() {
            continue;
        }
        counts[usize::from(root)] = Some(0);
        let mut stack = vec![(root, parts(root).into_iter(), 1u32)];
        while let Some((_, rest, sum)) = stack.last_mut() {
            if let Some(part) = rest.next() {
                match counts[usize::from(part)] {
                    // A part of itself. The reader gives up on such a glyph where parts nest 32
                    // deep, so it reads the glyphs counted here at most 32 times.
                    Some(0) => {}
                    Some(n) => *sum = sum.saturating_add(n),
                    None => {
                        counts[usize::from(part)] = Some(0);
                        stack.push((part, parts(part).into_iter(), 1));
                    }
                }
            } else if let Some((glyph, _, n)) = stack.pop() {
                counts[usize::from(glyph)] = Some(n);
                most = most.max(n);
                if let Some((_, _, sum)) = stack.last_mut() {
                    *sum = sum.saturating_add(n);
                }
            }
        }
    }
    most
}

/// The drawing programs of a CFF font's glyphs, found as the reader finds them. The reader
/// has its own code for finding them, so a font or glyph whose programs can't be found here is
/// refused: the reader might still find and run them.
struct CffPrograms<'a>(CffFontRef<'a>);

impl<'a> CffPrograms<'a> {
    /// The programs of the font's `CFF2` table, or of its `CFF ` table: the one the reader draws.
    /// None if it has more programs than the font's `count` of glyphs: the reader would draw
    /// those too.
    fn new(font: &skrifa::FontRef<'a>, cff2: bool, count: u16) -> Option<Self> {
        let upem = font.head().ok().map(|h| i32::from(h.units_per_em()));
        let cff = if cff2 {
            CffFontRef::new_cff2(font.cff2().ok()?.offset_data().as_bytes(), upem)
        } else {
            CffFontRef::new_cff(font.cff().ok()?.offset_data().as_bytes(), 0, upem)
        };
        cff.ok().filter(|cff| cff.charstrings().count() <= u32::from(count)).map(Self)
    }

    /// How many bytes of program drawing `glyph` runs, counted up to just past
    /// `MAX_GLYPH_PROGRAM`: the program is run here without drawing, and stopped there. 0 if the
    /// font's program for it can't be read: the reader reads it from the same place before it
    /// runs anything, so it can't draw the glyph either. None if its Private DICT, subroutines or
    /// variation data can't be found.
    fn run(&self, glyph: GlyphId) -> Option<usize> {
        let cff = &self.0;
        let Ok(program) = cff.charstrings().get(glyph.to_u32() as usize) else { return Some(0) };
        let subfont = cff.subfont(cff.subfont_index(glyph).unwrap_or(0), &[]).ok()?;
        let subrs = match subfont.subrs_offset() {
            0 => Index::Empty,
            at => Index::new(cff.data().get(at as usize..)?, cff.version() == 2).ok()?,
        };
        let blend =
            cff.var_store().map(|store| BlendState::new(store.clone(), &[], subfont.vs_index())).transpose().ok()?;
        let metered = Metered { cff: (cff.data(), cff.charstrings(), cff.global_subrs(), &subrs), run: Cell::new(0) };
        let _ = metered.enter(program).and_then(|program| cs::evaluate(&metered, blend, program, &mut NoPath));
        Some(metered.run.get())
    }
}

/// A CFF font's lookups for a glyph's program, counting the bytes of program they hand out.
struct Metered<'a> {
    cff: (&'a [u8], &'a Index<'a>, &'a Index<'a>, &'a Index<'a>),
    run: Cell<usize>,
}

impl Metered<'_> {
    /// Count `program`; past `MAX_GLYPH_PROGRAM`, an error stops the run. Any error stops it
    /// and the error is dropped: the count says why the run stopped.
    fn enter<'p>(&self, program: &'p [u8]) -> Result<&'p [u8], PsError> {
        self.run.set(self.run.get() + program.len() + 1);
        if self.run.get() > MAX_GLYPH_PROGRAM { Err(PsError::CharstringNestingDepthLimitExceeded) } else { Ok(program) }
    }
}

impl CharstringContext for Metered<'_> {
    fn kind(&self) -> CharstringKind {
        CharstringKind::Type2
    }

    fn seac_components(&self, base: i32, accent: i32) -> Result<[&[u8]; 2], PsError> {
        let [base, accent] = self.cff.seac_components(base, accent)?;
        Ok([self.enter(base)?, self.enter(accent)?])
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], PsError> {
        self.enter(self.cff.global_subr(index)?)
    }

    fn subr(&self, index: i32) -> Result<&[u8], PsError> {
        self.enter(self.cff.subr(index)?)
    }
}

/// Where a metered program's path goes: nowhere.
struct NoPath;

impl CommandSink for NoPath {
    fn move_to(&mut self, _: Fixed, _: Fixed) {}
    fn line_to(&mut self, _: Fixed, _: Fixed) {}
    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
    fn close(&mut self) {}
}

/// Whether a theme loads one of its font files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    Kept,
    /// Past the theme's limits: not loaded.
    Past,
    /// Missing or bigger than `MAX_FONT_BYTES`: not loaded, as always, and not counted.
    Refused,
}

/// Which of a theme's font files it loads, the files given in the order the theme names them.
/// The first `MAX_THEME_FONT_FILES` files that keep the total within `MAX_THEME_FONT_BYTES` are
/// kept; `size` (None: missing) is asked only until that many are kept. A file named twice
/// counts once and gets one verdict.
pub(super) fn caps<K: Eq + Hash>(files: &[K], mut size: impl FnMut(&K) -> Option<u64>) -> Vec<Fit> {
    let mut seen: HashMap<&K, Fit> = HashMap::new();
    let (mut count, mut total) = (0, 0);
    let mut verdicts = Vec::with_capacity(files.len());
    for file in files {
        let fit = match seen.get(file) {
            Some(fit) => *fit,
            None if count == MAX_THEME_FONT_FILES => Fit::Past,
            None => match size(file) {
                Some(n) if n > MAX_FONT_BYTES => Fit::Refused,
                Some(n) if total + n > MAX_THEME_FONT_BYTES => Fit::Past,
                Some(n) => {
                    count += 1;
                    total += n;
                    Fit::Kept
                }
                None => Fit::Refused,
            },
        };
        seen.insert(file, fit);
        verdicts.push(fit);
    }
    verdicts
}

/// The files of `kept` (with the sizes counted for them) that `files`, a theme's files in the
/// order the limits count them, keeps within the limits whatever the sizes of its other files:
/// each of those may be up to `MAX_FONT_BYTES`.
pub(super) fn still_kept(files: &[&String], kept: &HashMap<String, u64>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let (mut count, mut total) = (0, 0);
    let mut still = HashSet::new();
    for &file in files {
        if !seen.insert(file) {
            continue;
        }
        count += 1;
        total += kept.get(file).copied().unwrap_or(MAX_FONT_BYTES);
        if count <= MAX_THEME_FONT_FILES && total <= MAX_THEME_FONT_BYTES && kept.contains_key(file) {
            still.insert(file.clone());
        }
    }
    still
}

#[cfg(test)]
pub(super) mod tests;
