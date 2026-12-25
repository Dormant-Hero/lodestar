use super::*;
use crate::theme::fonts::{Loaded, Msg};
use crate::theme::paths::ThemeFolder;
use egui::{FontId, TextFormat};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

const LODESTAR: FontFamily = FontFamily::Proportional;

/// A theme with fonts of its own in a window, on a clock the test sets.
struct Shown {
    dir: tempfile::TempDir,
    ctx: Context,
    fonts: FontRegistry,
    theme: Box<Theme>,
    /// Texts laid out on the other thread, pieces included.
    tried: Arc<AtomicUsize>,
}

impl Shown {
    /// A text of one piece takes as many ms on the other thread as it has letters and draws
    /// `letters`. Each layout takes `here` ms on this one.
    fn new(files: &[&str], letters: usize, here: u64) -> Shown {
        let tried = Arc::new(AtomicUsize::new(0));
        let count = tried.clone();
        let mut shown = Shown {
            dir: tempfile::tempdir().unwrap(),
            ctx: Context::default(),
            fonts: FontRegistry::new(),
            theme: Box::new(Theme::new("t", Default::default(), None)),
            tried,
        };
        for file in files {
            std::fs::write(shown.dir.path().join(file), crate::theme::fonts::bundled::data("titillium-web").unwrap())
                .unwrap();
        }
        shown.fonts.guard = Guard::timed(here, move |job| {
            count.fetch_add(1, Ordering::SeqCst);
            (job.text.chars().count() as u64, letters)
        });
        shown.load(files);
        shown
    }

    /// Use `files` as the theme's fonts, once they are there.
    fn load(&mut self, files: &[&str]) {
        let named: String = files.iter().map(|f| format!("\"{f}\" = \"{f}\"\n")).collect();
        let file = crate::theme::ThemeFile::parse(&format!("[fonts]\n{named}")).unwrap();
        // Another theme, at an address of its own.
        let theme = Box::new(Theme::new("t", file, Some(ThemeFolder::open(self.dir.path().into()))));
        drop(std::mem::replace(&mut self.theme, theme));
        for _ in 0..100_000 {
            self.fonts.ensure(&self.ctx, &[&self.theme]);
            self.frame(&[]);
            if self.fonts.settled() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the fonts never arrived");
    }

    /// Lay out `texts` (font, text, size, width) in one frame. Returns the family of each.
    fn frame(&mut self, texts: &[(&str, String, f32, f32)]) -> Vec<FontFamily> {
        let mut families = vec![];
        let input = egui::RawInput { max_texture_side: Some(1_024), ..Default::default() };
        let mut out = self.ctx.run_ui(input, |ui| {
            for (font, text, size, width) in texts {
                let galley = self.fonts.lay_out(ui.painter(), &self.theme, Some(font), |family| {
                    let format = TextFormat::simple(FontId::new(*size, family), egui::Color32::WHITE);
                    let mut job = LayoutJob::single_section(text.clone(), format);
                    job.wrap.max_width = *width;
                    job
                });
                families.push(galley.job.sections[0].format.font_id.family.clone());
            }
        });
        out.textures_delta.clear();
        families
    }

    /// Which of `texts` were drawn in the theme's fonts.
    fn own(&mut self, texts: &[(&str, String, f32, f32)]) -> Vec<bool> {
        self.frame(texts).iter().map(|f| *f != LODESTAR).collect()
    }

    fn slow(&self) -> Vec<&str> {
        self.fonts.slow_fonts(&self.theme).iter().map(|f| f.file_name().unwrap().to_str().unwrap()).collect()
    }
}

/// A text that takes `ms` on the other thread, unlike one of another `nr`.
fn text(font: &str, nr: usize, ms: usize) -> (&str, String, f32, f32) {
    (font, "a".repeat(ms), 10.0 + nr as f32 / 16.0, 500.0)
}

#[test]
fn a_font_whose_texts_take_too_long_in_one_frame_isnt_used_any_more() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let texts: Vec<_> = (0..60).map(|i| text("own.ttf", i, 32)).collect();
    let generation = s.fonts.generation();
    let own = s.own(&texts);
    assert!(s.fonts.generation() > generation, "what is laid out in it is laid out again");
    assert_eq!(own.iter().filter(|own| **own).count(), 37, "37 of 32 ms are 1.2 s");
    assert!(own.is_sorted_by(|a, b| a >= b), "those after them are in Lodestar's font");
    assert_eq!(s.slow(), ["own.ttf"]);
    let tried = s.tried.load(Ordering::SeqCst);
    assert_eq!(s.own(&texts), [false; 60]);
    assert_eq!(s.tried.load(Ordering::SeqCst), tried, "not tried any more");
}

#[test]
fn the_font_that_took_most_goes_first_and_the_other_if_it_is_too_slow_too() {
    let mut s = Shown::new(&["a.ttf", "b.ttf"], 1, 0);
    let texts = |a: usize, b: usize| -> Vec<_> {
        let a = (0..a).map(|i| text("a.ttf", i, 20));
        a.chain((0..b).map(|i| text("b.ttf", i, 30))).collect()
    };
    s.frame(&texts(20, 40));
    assert_eq!(s.slow(), ["b.ttf"]);
    assert_eq!(s.own(&texts(20, 0)), [true; 20]);
    s.frame(&texts(100, 0));
    assert_eq!(s.slow(), ["a.ttf", "b.ttf"]);
}

#[test]
fn a_font_given_up_on_leaves_the_next_frame_less_time() {
    let texts = |font, n: usize| (0..n).map(|i| text(font, i, 20)).collect::<Vec<_>>();
    for (quiet, drawn) in [(0, 29), (1, 50)] {
        let mut s = Shown::new(&["a.ttf", "b.ttf"], 1, 0);
        s.frame(&[texts("a.ttf", 60), texts("b.ttf", 60)].concat());
        assert_eq!(s.slow(), ["a.ttf"]);
        for _ in 0..quiet {
            s.frame(&texts("b.ttf", 1));
        }
        let own = s.own(&texts("b.ttf", 50)).iter().filter(|own| **own).count();
        assert_eq!(own, drawn, "0.6 s in the next frame, 1.2 s in others");
    }
}

#[test]
fn a_text_given_up_on_takes_its_time_from_the_frame() {
    let mut s = Shown::new(&["a.ttf", "b.ttf"], 400_000, 0);
    // Too many letters after three pieces: that counts as the 500 ms a text may take.
    let more: Vec<_> = (0..50).map(|i| text("b.ttf", i, 1)).collect();
    let own = s.own(&[vec![text("a.ttf", 0, 100)], more].concat());
    assert_eq!(own.iter().filter(|own| **own).count(), 2, "41 ms each of the 100 left of 600");
    assert_eq!(s.slow(), ["a.ttf", "b.ttf"]);
}

#[test]
fn a_font_slow_in_each_of_a_few_frames_isnt_used_any_more() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let mut nr = 0;
    let mut slow = |s: &mut Shown| {
        nr += 4;
        s.own(&[0, 1, 2, 3].map(|i| text("own.ttf", nr + i, 32)))
    };
    for _ in 0..3 {
        for _ in 0..FRAMES - 1 {
            assert_eq!(slow(&mut s), [true; 4]);
        }
        assert_eq!(s.own(&[text("own.ttf", 0, 1)]), [true], "a quick frame between");
    }
    for _ in 0..FRAMES {
        assert_eq!(slow(&mut s), [true; 4]);
    }
    assert_eq!(slow(&mut s), [false; 4]);
    assert_eq!(s.slow(), ["own.ttf"]);
}

#[test]
fn several_fonts_slow_in_each_of_a_few_frames_go_until_the_rest_is_quick() {
    let mut s = Shown::new(&["a.ttf", "b.ttf", "c.ttf"], 1, 0);
    let mut nr = 0;
    // `a` takes 120 ms in a frame, `b` what is asked for and `c` 20.
    let mut frame = |s: &mut Shown, b: usize| {
        nr += 4;
        let texts = [0, 1, 2, 3].map(|i| [text("a.ttf", nr + i, 30), text("b.ttf", nr + i, b)]);
        s.frame(&[texts.concat(), vec![text("c.ttf", nr, 20)]].concat());
        s.slow().join(" ")
    };
    for _ in 0..FRAMES {
        assert_eq!(frame(&mut s, 28), "");
    }
    assert_eq!(frame(&mut s, 28), "a.ttf b.ttf", "both at once");
    for _ in 0..3 * FRAMES {
        assert_eq!(frame(&mut s, 28), "a.ttf b.ttf");
    }
    s.load(&["a.ttf"]);
    s.load(&["a.ttf", "b.ttf", "c.ttf"]);
    for _ in 0..FRAMES {
        assert_eq!(frame(&mut s, 10), "");
    }
    for _ in 0..3 * FRAMES {
        assert_eq!(frame(&mut s, 10), "a.ttf", "the others take 60 ms");
    }
    s.load(&["b.ttf"]);
    s.load(&["a.ttf", "b.ttf", "c.ttf"]);
    for _ in 0..FRAMES {
        assert_eq!(frame(&mut s, 10), "");
    }
    for _ in 0..FRAMES {
        assert_eq!(frame(&mut s, 28), "a.ttf", "`b` is slow from here on");
    }
    assert_eq!(frame(&mut s, 28), "a.ttf b.ttf");
}

#[test]
fn a_frame_in_which_the_interface_size_changed_isnt_one_of_them() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let mut nr = 0;
    let mut slow = |s: &mut Shown, zoom: usize| {
        nr += 4;
        s.ctx.set_zoom_factor(1.0 + zoom as f32 / 64.0);
        s.own(&[0, 1, 2, 3].map(|i| text("own.ttf", nr + i, 32)))
    };
    for zoom in 0..40 {
        assert_eq!(slow(&mut s, zoom), [true; 4]);
    }
    // With the first, which had none before it.
    for _ in 2..FRAMES {
        assert_eq!(slow(&mut s, 39), [true; 4]);
    }
    assert_eq!([slow(&mut s, 40), slow(&mut s, 41)], [[true; 4]; 2], "nor does it end them");
    assert_eq!(slow(&mut s, 41), [true; 4]);
    assert_eq!(slow(&mut s, 41), [false; 4]);
}

#[test]
fn a_frame_in_which_a_font_file_arrives_isnt_one_of_them_nor_is_the_next() {
    // A file arrives in every so many frames, and the font is slow in all of them.
    for (every, kept) in [(1, true), (2, true), (3, false)] {
        let mut s = Shown::new(&["own.ttf"], 1, 0);
        let mut nr = 0;
        let mut slow = |s: &mut Shown, arrives: bool| {
            if arrives {
                let file = Loaded { key: format!("file:{nr}.ttf"), data: None, own: None };
                s.fonts.tx.send(Msg::Font(file)).unwrap();
            }
            s.fonts.ensure(&s.ctx, &[&s.theme]);
            nr += 4;
            s.own(&[0, 1, 2, 3].map(|i| text("own.ttf", nr + i, 32))) == [true; 4]
        };
        let own: Vec<bool> = (0..40).map(|frame| slow(&mut s, frame % every == 0)).collect();
        assert_eq!(own.iter().all(|own| *own), kept, "a file every {every} frames");
        if !kept {
            continue;
        }
        slow(&mut s, true);
        slow(&mut s, false);
        // With the first, which had none before it.
        for _ in 1..FRAMES {
            assert!(slow(&mut s, false), "a file every {every} frames");
        }
        assert!(!slow(&mut s, false), "still slow after the last file");
        assert_eq!(s.slow(), ["own.ttf"]);
    }
}

#[test]
fn new_texts_quick_for_their_letters_count_for_less() {
    // Whether a font is kept when there is another set of texts in each frame, each of so many
    // letters and taking 90 ms on the other thread, and `here` on this one.
    let kept = |texts: usize, letters: usize, here: u64| {
        let mut s = Shown::new(&["own.ttf"], 1, 0);
        s.fonts.guard = Guard::timed(here, |job| (if job.text.len() > 32 { 90 } else { 0 }, 1));
        for frame in 0..20 {
            let text = |i: usize| ("own.ttf", format!("{:0letters$}", frame * texts + i), 10.0, 500.0);
            s.frame(&(0..texts).map(text).collect::<Vec<_>>());
        }
        s.slow().is_empty()
    };
    assert_eq!([kept(1, 5_000, 105), kept(1, 5_000, 120)], [true, false], "100 ms of 195 and 210 don't count");
    assert!(!kept(1, 500, 90), "a tenth of the letters in the same time");
    assert_eq!([kept(2, 5_000, 5), kept(2, 5_000, 15)], [true, false], "nor do more of 190 and 210");
}

#[test]
fn a_text_that_only_changes_its_width_counts_for_less() {
    let mut s = Shown::new(&["own.ttf"], 1, 150);
    let texts = |width: usize| [("own.ttf", "a name".to_string(), 14.0, 100.0 + width as f32)];
    for width in 0..60 {
        assert_eq!(s.own(&texts(width)), [true], "150 ms in a frame while it is dragged");
    }
    for _ in 0..FRAMES {
        assert_eq!(s.own(&texts(59)), [true]);
    }
    assert_eq!(s.own(&texts(59)), [false], "laid out anew without a reason");
}

#[test]
fn a_text_is_tried_once_however_many_there_are() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let tried = s.tried.clone();
    s.fonts.guard = Guard::timed(0, move |_| {
        tried.fetch_add(1, Ordering::SeqCst);
        (0, 1)
    });
    let n = TRIED + 1;
    let texts = |nr: usize| (0..n).map(|i| ("own.ttf", format!("{nr} {i}"), 10.0, 500.0)).collect::<Vec<_>>();
    let mut tried = |nr: usize| {
        s.frame(&texts(nr));
        s.tried.load(Ordering::SeqCst)
    };
    assert_eq!([0, 0, 0, 1, 1].map(&mut tried), [n, n, n, 2 * n, 2 * n]);
    assert_eq!(tried(0), 3 * n, "those no longer drawn are forgotten");
}

#[test]
fn a_text_is_tried_again_in_other_fonts_and_at_another_interface_size() {
    let mut s = Shown::new(&["own.ttf", "b.ttf"], 1, 0);
    let tried = |s: &mut Shown| {
        s.own(&[text("own.ttf", 0, 1)]);
        s.tried.load(Ordering::SeqCst)
    };
    assert_eq!([tried(&mut s), tried(&mut s)], [1, 1]);
    s.ctx.set_zoom_factor(1.5);
    assert_eq!([tried(&mut s), tried(&mut s)], [2, 2]);
    s.load(&["own.ttf"]);
    assert_eq!([tried(&mut s), tried(&mut s)], [3, 3]);
}

#[test]
fn a_text_is_tried_in_the_windows_fonts_and_at_its_size() {
    let ctx = Context::default();
    let (tell, told) = mpsc::channel();
    let tell = std::sync::Mutex::new(tell);
    let layout: Layout = Arc::new(move |fonts, job| {
        let faces = fonts.definitions().font_data.contains_key("more");
        let (size, side) = (fonts.layout_job(job).pixels_per_point, fonts.options().max_texture_side);
        tell.lock().unwrap().send((faces, size, side)).unwrap();
        1
    });
    let mut trial = Trial::start(layout, Arc::default()).unwrap();
    let mut seen = |generation, zoom, side| {
        ctx.set_zoom_factor(zoom);
        let input = egui::RawInput { max_texture_side: Some(side), ..Default::default() };
        ctx.run_ui(input, |_| {}).textures_delta.clear();
        let job = LayoutJob::simple_singleline("a".into(), FontId::default(), egui::Color32::WHITE);
        let clock: Clock = Arc::new(clock);
        trial.lay_out(&ctx, generation, job, Duration::from_secs(20), &clock).unwrap();
        told.recv().unwrap()
    };
    assert_eq!(seen(0, 1.0, 2_048), (false, 1.0, 2_048));
    assert_eq!(seen(0, 1.5, 2_048), (false, 1.5, 2_048));
    let mut fonts = egui::FontDefinitions::default();
    let data = fonts.font_data["Ubuntu-Light"].clone();
    fonts.font_data.insert("more".into(), data);
    ctx.set_fonts(fonts);
    assert_eq!(seen(1, 1.5, 16_384), (true, 1.5, 4_096), "in a texture of its own, no larger than this");
}

#[test]
fn a_font_that_fills_over_half_the_texture_in_a_frame_leaves_it_empty() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let texts = |letters: usize| -> Vec<_> {
        ('!'..='~').take(letters).map(|c| ("own.ttf", c.to_string(), 150.0, 500.0)).collect()
    };
    let full = |s: &Shown| s.ctx.fonts(|f| f.font_atlas_fill_ratio());
    // Rather more than half, but over a few frames.
    let mut letters = 0;
    while full(&s) < 0.65 {
        letters += 1;
        assert_eq!(s.own(&texts(letters)), vec![true; letters]);
    }
    s.frame(&[]);
    assert!(full(&s) >= 0.65, "kept");
    let mut s = Shown::new(&["own.ttf", "b.ttf"], 1, 0);
    let own = s.own(&[texts(letters), vec![text("b.ttf", 0, 1)]].concat());
    assert!(own[0] && !own[letters - 1], "{own:?}");
    assert_eq!((s.slow(), own[letters]), (vec!["own.ttf"], true), "not another font after it");
    s.frame(&[]);
    assert!(full(&s) < 0.1, "{}", full(&s));
}

/// Letters that each fill about a two hundredth of the texture, unlike those of another `nr`.
fn large(nrs: std::ops::Range<usize>) -> Vec<(&'static str, String, f32, f32)> {
    let letter = |nr: usize| char::from(b'A' + (nr % 26) as u8).to_string();
    nrs.map(|nr| ("own.ttf", letter(nr), 100.0 + (nr / 26 % 100) as f32 / 8.0, 500.0)).collect()
}

impl Shown {
    /// The pixels of the texture, which has 1,048,576 once it is more than half full.
    fn pixels(&self) -> usize {
        self.ctx.fonts(|f| f.font_image_size()).iter().product()
    }
}

#[test]
fn a_large_texture_that_a_font_fills_over_time_is_emptied_and_the_font_kept() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    s.fonts.guard.large = 1_024 * 1_024;
    let (mut emptied, mut before) = (0, 0);
    for nr in 0..1_000 {
        assert_eq!(s.own(&large(nr..nr + 2)), [true; 2], "frame {nr}");
        assert!(before.min(s.pixels()) < 1_024 * 1_024, "only for one frame");
        emptied += usize::from(s.pixels() < before);
        before = s.pixels();
    }
    assert!(emptied > 2, "{emptied} times");
}

#[test]
fn a_font_that_fills_a_large_texture_again_at_once_isnt_used_any_more() {
    let steps = [0..80, 80..140];
    for quiet in [0, AGAIN] {
        let mut s = Shown::new(&["own.ttf"], 1, 0);
        s.fonts.guard.large = 1_024 * 1_024;
        for step in &steps {
            assert_eq!(s.slow(), [""; 0]);
            s.frame(&large(step.clone()));
        }
        assert_eq!((s.pixels(), s.slow()), (1_024 * 1_024, vec![]), "in two steps, neither of them half of it");
        for _ in 0..quiet {
            s.frame(&large(0..1));
            assert!(s.pixels() < 1_024 * 1_024);
        }
        for step in &steps {
            s.frame(&large(step.clone()));
        }
        assert_eq!(s.slow().is_empty(), quiet > 0);
        s.frame(&large(0..1));
        assert!(s.pixels() < 1_024 * 1_024);
    }
}

#[test]
fn a_large_texture_that_lodestars_letters_fill_stays() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    s.fonts.guard.large = 1_024 * 1_024;
    for step in [0..80, 80..140, 0..1] {
        s.frame(&large(step));
    }
    assert!(s.pixels() < 1_024 * 1_024, "emptied of the theme's");
    let lodestars = |nr| large(nr..nr + 70).into_iter().map(|(_, text, size, width)| ("none", text, size, width));
    s.frame(&lodestars(0).collect::<Vec<_>>());
    for _ in 0..3 {
        s.frame(&lodestars(70).chain(large(0..10)).collect::<Vec<_>>());
        assert_eq!((s.pixels(), s.slow()), (1_024 * 1_024, vec![]));
    }
}

#[test]
fn a_font_that_turns_letters_into_thousands_isnt_used_any_more() {
    let mut s = Shown::new(&["own.ttf"], 400_000, 0);
    assert_eq!(s.own(&[text("own.ttf", 0, 100)]), [false]);
    assert_eq!(s.tried.load(Ordering::SeqCst), 3, "1.2 million letters after three pieces of four");
    assert_eq!(s.slow(), ["own.ttf"]);
    let mut s = Shown::new(&["own.ttf"], 100_000, 0);
    let texts: Vec<_> = (0..200).map(|i| text("own.ttf", i, 1)).collect();
    assert_eq!(s.own(&texts).iter().filter(|own| **own).count(), 109, "11 ms each");
}

#[test]
fn a_text_nobody_can_wait_for_is_given_up_in_the_piece_it_is_in() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let (go_on, wait) = mpsc::channel::<()>();
    let (tried, wait) = (s.tried.clone(), std::sync::Mutex::new(wait));
    s.fonts.guard = Guard::timed(0, move |_| {
        let piece = tried.fetch_add(1, Ordering::SeqCst);
        (if piece == 1 { 1_000 } else { 1 }, 1)
    });
    // The second piece takes until the test lets it go.
    let (lay_out, tried) = (s.fonts.guard.layout.clone(), s.tried.clone());
    s.fonts.guard.layout = Arc::new(move |fonts, job| {
        let letters = lay_out(fonts, job);
        if tried.load(Ordering::SeqCst) == 2 {
            let _ = wait.lock().unwrap().recv();
        }
        letters
    });
    assert_eq!(s.own(&[text("own.ttf", 0, 1_000)]), [false]);
    assert_eq!(s.slow(), ["own.ttf"]);
    drop(go_on);
    while Arc::strong_count(&s.fonts.guard.threads) > 1 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(s.tried.load(Ordering::SeqCst), 2, "of 32 pieces");
}

#[test]
fn a_font_is_tried_again_when_the_themes_fonts_are_loaded_again() {
    let mut s = Shown::new(&["own.ttf", "b.ttf"], 1, 0);
    let texts: Vec<_> = (0..60).map(|i| text("own.ttf", i, 32)).collect();
    s.frame(&texts);
    s.load(&["own.ttf", "b.ttf"]);
    assert_eq!(s.slow(), ["own.ttf"], "the same fonts");
    s.load(&["own.ttf"]);
    assert_eq!(s.slow(), [""; 0]);
    assert_eq!(s.own(&texts[..1]), [true]);
}

#[test]
fn a_text_waits_in_lodestars_font_while_too_many_threads_are_still_at_work() {
    let mut s = Shown::new(&["own.ttf"], 1, 0);
    let held = [(); THREADS].map(|()| s.fonts.guard.threads.clone());
    let generation = s.fonts.generation();
    let texts = [text("own.ttf", 0, 1)];
    assert_eq!([s.own(&texts), s.own(&texts)], [[false], [false]]);
    assert_eq!((s.slow(), s.fonts.generation()), (vec![], generation), "none is too slow");
    drop(held);
    assert_eq!(s.own(&texts), [true]);
    assert!(s.fonts.generation() > generation, "what was laid out meanwhile is laid out again");
}

#[test]
fn a_long_text_is_cut_in_pieces_and_a_short_one_isnt() {
    let job = |n: usize| {
        LayoutJob::single_section("é".repeat(n), TextFormat::simple(FontId::default(), egui::Color32::WHITE))
    };
    let lengths = |n: usize| {
        crate::theme::fonts::trial::pieces(&job(n)).iter().map(|p| p.text.chars().count()).collect::<Vec<_>>()
    };
    assert_eq!([lengths(0), lengths(1), lengths(32)], [[0; 0]; 3]);
    assert_eq!([lengths(33), lengths(64)], [[32, 1], [32, 32]]);
}
