//! Tests: a picture's video through the renderer's own drawing (`Renderer::draw`), frame by
//! frame, with the generated test picture standing in for ffmpeg (`Videos::fake`): its wait,
//! its fade-in, playing a set number of times, starting over for the next game, and the
//! fallback from one video to the next. Each waits for what it checks, with a long backstop,
//! and asserts what was drawn, never how fast.

use super::*;
use crate::library::CollectionKind;
use crate::media::video::Videos;
use std::time::{Duration, Instant};

/// Gives up waiting for something after this long (a busy machine is slow, never wrong).
const BACKSTOP: Duration = Duration::from_secs(20);

struct Harness {
    theme: Theme,
    ctx: egui::Context,
    images: ImageCache,
    fonts: FontRegistry,
    r: Renderer,
    games: Vec<Game>,
    coll: CollectionItem,
    t0: Instant,
    _dirs: [tempfile::TempDir; 2],
}

/// What one frame drew: a video frame (its colour's highest alpha, and its lowest, which a
/// faded edge brings to 0), and the repaint asked for.
struct Drawn {
    video: Option<u8>,
    edge: Option<u8>,
    /// The highest alpha of the pictures drawn (none: 0).
    picture: u8,
    repaint: f64,
}

impl Harness {
    /// A games view with one picture (`keys`, its path among them) over `games`. The theme's
    /// folder holds `videos/default.mp4`.
    fn new(keys: &str, games: Vec<Game>) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::write_file(&dir.path().join("videos/default.mp4"), b"x");
        let src = format!("[[games.elements]]\ntype = \"image\"\nid = \"v\"\nsize = [0.5, 0.5]\n{keys}\n");
        let theme = Theme::new(
            "t",
            ThemeFile::parse(&src).unwrap(),
            Some(crate::theme::paths::ThemeFolder::open(dir.path().to_path_buf())),
        );
        let ctx = egui::Context::default();
        let cache = tempfile::tempdir().unwrap();
        let images = ImageCache::new(&ctx, cache.path().to_path_buf());
        let mut r = Renderer::new();
        r.videos = Videos::fake();
        let coll = CollectionItem {
            collection: Collection { kind: CollectionKind::All, name: "All".into() },
            name: "All".into(),
            count: games.len(),
            art: Default::default(),
        };
        Harness {
            theme,
            ctx,
            images,
            fonts: FontRegistry::new(),
            r,
            games,
            coll,
            t0: Instant::now(),
            _dirs: [dir, cache],
        }
    }

    fn secs(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// One frame with game `sel` selected; None: the view isn't drawn this frame.
    fn frame(&mut self, sel: Option<usize>) -> Drawn {
        let input = egui::RawInput {
            time: Some(self.secs()),
            predicted_dt: 1.0 / 60.0,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 360.0))),
            ..Default::default()
        };
        let p = self.r.prepare(&self.theme, ViewKind::Games, Some(&self.coll.collection), None).unwrap();
        let indices: Vec<usize> = (0..self.games.len()).collect();
        let Harness { theme, ctx, images, fonts, r, games, coll, .. } = self;
        let out = ctx.run_ui(input, |ui| {
            images.begin_frame();
            let Some(s) = sel else { return };
            let scene = Scene {
                kind: ViewKind::Games,
                game: games.get(s),
                collection: Some(coll),
                items: Items::Games { games, indices: &indices },
                selected: s,
                list_id: 1,
                hints: &[],
                prompts: Default::default(),
                opacity: 1.0,
                interactive: false,
                extra: Default::default(),
            };
            r.draw(ui, ui.max_rect(), theme, &p, fonts, images, &scene);
        });
        let videos: Vec<egui::TextureId> = ctx
            .tex_manager()
            .read()
            .allocated()
            .filter(|(_, m)| m.name.starts_with("video:"))
            .map(|(id, _)| *id)
            .collect();
        type Alphas = Option<(u8, u8)>;
        fn find(s: &egui::Shape, videos: &[egui::TextureId], out: &mut Alphas) {
            match s {
                egui::Shape::Mesh(m) if videos.contains(&m.texture_id) => {
                    let a = m.vertices.iter().map(|v| v.color.a());
                    *out = a.clone().max().zip(a.min());
                }
                egui::Shape::Rect(r) if videos.contains(&r.fill_texture_id()) => *out = Some((r.fill.a(), r.fill.a())),
                egui::Shape::Vec(all) => all.iter().for_each(|s| find(s, videos, out)),
                _ => {}
            }
        }
        fn pictures(s: &egui::Shape, videos: &[egui::TextureId], out: &mut u8) {
            let picture = |t: &egui::TextureId| !videos.contains(t) && *t != egui::TextureId::default();
            match s {
                egui::Shape::Mesh(m) if picture(&m.texture_id) => {
                    *out = m.vertices.iter().map(|v| v.color.a()).fold(*out, u8::max);
                }
                egui::Shape::Rect(r) if picture(&r.fill_texture_id()) => *out = (*out).max(r.fill.a()),
                egui::Shape::Vec(all) => all.iter().for_each(|s| pictures(s, videos, out)),
                _ => {}
            }
        }
        let mut alphas = None;
        let mut picture = 0;
        for s in &out.shapes {
            find(&s.shape, &videos, &mut alphas);
            pictures(&s.shape, &videos, &mut picture);
        }
        let (video, edge) = (alphas.map(|a| a.0), alphas.map(|a| a.1));
        let repaint =
            out.viewport_output.get(&egui::ViewportId::ROOT).map_or(f64::INFINITY, |v| v.repaint_delay.as_secs_f64());
        Drawn { video, edge, picture, repaint }
    }

    /// Draw frames until one shows a video (`true`) or none does (`false`); the seconds it
    /// took, or None at the backstop.
    fn until(&mut self, sel: usize, shows: bool) -> Option<f64> {
        let start = Instant::now();
        while start.elapsed() < BACKSTOP {
            if self.frame(Some(sel)).video.is_some() == shows {
                return Some(start.elapsed().as_secs_f64());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

fn game(id: i64, video: Option<&Path>) -> Game {
    Game {
        id,
        art: crate::model::Art { video: video.map(Path::to_path_buf), ..Default::default() },
        ..Game::blank("G")
    }
}

/// Two files that stand for the games' own videos.
fn own_videos() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a.mp4"), d.path().join("b.mp4"));
    crate::test_support::write_file(&a, b"x");
    crate::test_support::write_file(&b, b"x");
    (d, a, b)
}

#[test]
fn a_video_waits_then_starts_and_plays_its_times_even_when_the_wait_is_longer() {
    let (_d, a, _) = own_videos();
    // One play of the test picture lasts two seconds; the wait is longer than that, so a
    // video that decoded during the wait would be over before it could show.
    let mut h = Harness::new(
        "path = [\"video:{art.video}\", \"x.png\"]\nvideo_delay = 2.5\nvideo_plays = 1",
        vec![game(1, Some(&a))],
    );
    assert!(h.frame(Some(0)).video.is_none(), "the picture shows first");
    let after = h.until(0, true).expect("the video shows once the wait is over");
    assert!(h.secs() >= 2.5, "not before the wait is over ({after} s)");
    // It plays its one time, then the picture shows again.
    assert!(h.until(0, false).is_some(), "back to the picture once played");
}

#[test]
fn the_wait_starts_over_for_the_next_game_also_with_the_themes_own_video() {
    // Neither game has a video: both play the theme's.
    let mut h = Harness::new(
        "path = [\"video:{art.video}\", \"video:videos/default.mp4\", \"x.png\"]\nvideo_delay = 0.3",
        vec![game(1, None), game(2, None)],
    );
    assert!(h.until(0, true).is_some(), "the theme's video stands in for the game's");
    assert!(h.frame(Some(1)).video.is_none(), "the next game waits again");
    assert!(h.until(1, true).is_some());
}

#[test]
fn a_video_without_a_wait_or_a_count_carries_on_when_it_comes_back() {
    let (_d, a, b) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]", vec![game(1, Some(&a)), game(2, Some(&b))]);
    assert!(h.until(0, true).is_some());
    h.frame(Some(1));
    h.frame(None);
    // Back on the first game: its video is there at once, no still in between.
    assert!(h.frame(Some(0)).video.is_some());
}

#[test]
fn a_video_fades_in_over_its_picture() {
    let (_d, a, _) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]\nvideo_fade = 8", vec![game(1, Some(&a))]);
    assert!(h.until(0, true).is_some());
    let d = h.frame(Some(0));
    assert!(d.video.is_some_and(|a| a < 128), "eight seconds to fade in: barely there yet ({:?})", d.video);
    assert_eq!(d.repaint, 0.0, "the fade asks for the next frame");
}

#[test]
fn a_video_that_cant_play_gives_way_to_the_next() {
    let (_d, a, _) = own_videos();
    let mut h = Harness::new(
        "path = [\"video:{art.video}\", \"video:videos/default.mp4\", \"x.png\"]",
        vec![game(1, Some(&a))],
    );
    h.r.videos.fail(&a);
    assert!(h.until(0, true).is_some(), "the theme's video plays");
    let t = h.theme.dir().unwrap().join("videos/default.mp4");
    assert_eq!(h.r.state(ViewKind::Games, 0).video.as_ref().map(|c| c.file.clone()), Some(t));
}

#[test]
fn a_huge_wait_is_held_to_its_range_and_draws() {
    let (_d, a, _) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]\nvideo_delay = 1e20", vec![game(1, Some(&a))]);
    let Element::Image { video_delay, .. } = &h.theme.file.games.elements[0] else { panic!() };
    assert_eq!(*video_delay, limits::VIDEO_DELAY.max);
    let d = h.frame(Some(0));
    assert!(d.video.is_none() && d.repaint <= f64::from(limits::VIDEO_DELAY.max));
}

#[test]
fn a_video_fades_out_at_its_pictures_edges() {
    let (_d, a, _) = own_videos();
    let mut h =
        Harness::new("path = [\"video:{art.video}\", \"x.png\"]\nmask = [0.0, 0.0, 0.0, 0.5]", vec![game(1, Some(&a))]);
    assert!(h.until(0, true).is_some());
    let d = h.frame(Some(0));
    assert_eq!((d.video, d.edge), (Some(255), Some(0)), "whole in the middle, gone at the faded edge");
}

#[test]
fn a_blurred_picture_of_the_games_background_never_plays_its_video() {
    let (_d, a, _) = own_videos();
    let mut sharp = Harness::new("path = \"{game.backdrop}\"", vec![game(1, Some(&a))]);
    sharp.r.opts.game_background = crate::config::GameBackground::Video;
    let took = sharp.until(0, true).expect("a sharp one plays it");
    let mut blurred = Harness::new("path = \"{game.backdrop}\"\nblur = 0.02", vec![game(1, Some(&a))]);
    blurred.r.opts.game_background = crate::config::GameBackground::Video;
    // Watched well past the time the sharp one needed to start.
    let watch = Duration::from_secs_f64((took * 3.0).max(1.0));
    let start = Instant::now();
    while start.elapsed() < watch {
        assert!(blurred.frame(Some(0)).video.is_none(), "a blurred one shows pictures");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A game with its own video and a hero picture (`own_videos`'s first file), and one with the
/// picture only.
fn games_with_a_picture(dir: &Path, video: &Path) -> Vec<Game> {
    let hero = dir.join("hero.png");
    image::RgbImage::from_pixel(64, 32, image::Rgb([200, 40, 40])).save(&hero).unwrap();
    let mut with = game(1, Some(video));
    with.art.hero = Some(hero.clone());
    let mut without = game(2, None);
    without.art.hero = Some(hero);
    vec![with, without]
}

/// The game's video, sharp in its box over a blurred picture of the game's background filling
/// the screen, as the Lodestar themes draw them.
const VIDEO_OVER_BLUR: &str = "path = \"video:{art.video}\"\nz = 1\nvideo_delay = 0.6\nvideo_plays = 1\n\n\
    [[games.elements]]\ntype = \"image\"\nid = \"b\"\nsize = [1.0, 1.0]\nfit = \"cover\"\n\
    path = \"{game.backdrop}\"\nblur = 0.02";

/// Draw frames of game `sel` until `ok` holds for one; false at the backstop.
fn frames_until(h: &mut Harness, sel: usize, ok: impl Fn(&Drawn) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < BACKSTOP {
        if ok(&h.frame(Some(sel))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn the_blurred_background_makes_way_for_the_games_video_and_comes_back() {
    let (d, a, _) = own_videos();
    let mut h = Harness::new(VIDEO_OVER_BLUR, games_with_a_picture(d.path(), &a));
    // While the video waits, the blurred background shows.
    assert!(frames_until(&mut h, 0, |d| d.picture > 200 && d.video.is_none()), "the blurred picture shows first");
    // Once the video shows, the blurred background fades out (over a third of a second)…
    assert!(h.until(0, true).is_some());
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture == 0), "gone under the video");
    // … and comes back once the video has played its one time, asking for the frames that
    // takes itself (the video asks for none after its last).
    let start = Instant::now();
    let d = loop {
        let d = h.frame(Some(0));
        if d.video.is_none() || start.elapsed() > BACKSTOP {
            break d;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(d.video.is_none() && d.picture < 200, "the first frame without the video");
    assert!(d.repaint <= 0.1, "it asks for the frames that bring the picture back ({} s)", d.repaint);
    assert!(frames_until(&mut h, 0, |d| d.video.is_none() && d.picture > 200), "back after the video");
}

#[test]
fn the_blurred_background_stays_for_a_game_without_a_video_and_comes_back_for_the_next() {
    let (d, a, _) = own_videos();
    let keys = VIDEO_OVER_BLUR.replace("video_delay = 0.6\nvideo_plays = 1\n", "");
    let mut h = Harness::new(&keys, games_with_a_picture(d.path(), &a));
    // The next game's picture is the same file: loaded once it shows here.
    assert!(frames_until(&mut h, 1, |d| d.picture > 200), "the picture is loaded");
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture == 0), "gone under the video");
    // The next game has no video: its blurred background fades in and stays.
    assert!(frames_until(&mut h, 1, |d| d.picture > 200), "the next game's background shows");
    for _ in 0..30 {
        assert!(h.frame(Some(1)).picture > 200);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_themes_own_video_leaves_the_blurred_background() {
    let (d, a, _) = own_videos();
    let keys = VIDEO_OVER_BLUR
        .replace("video:{art.video}", "video:videos/default.mp4")
        .replace("video_delay = 0.6\nvideo_plays = 1\n", "");
    let mut h = Harness::new(&keys, games_with_a_picture(d.path(), &a));
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture > 200), "the theme's video plays");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        let d = h.frame(Some(0));
        assert!(d.video.is_none() || d.picture > 200, "the blurred picture stays under the theme's video");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_blurred_background_makes_way_also_at_full_strength() {
    let (d, a, _) = own_videos();
    // "Darken the background" off: the full-screen blurred picture is drawn at full strength,
    // its theme's opacity aside; it still makes way for the video.
    let keys = VIDEO_OVER_BLUR
        .replace("video_delay = 0.6\nvideo_plays = 1\n", "")
        .replace("blur = 0.02", "blur = 0.02\nopacity = 0.5");
    let mut h = Harness::new(&keys, games_with_a_picture(d.path(), &a));
    h.r.opts.darken_background = false;
    assert!(frames_until(&mut h, 1, |d| d.picture > 200), "at full strength");
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture == 0), "gone under the video");
}

#[test]
fn the_themes_video_standing_in_for_the_games_leaves_the_blurred_background() {
    let (d, a, _) = own_videos();
    // The second game has no video of its own: the theme's plays in its place.
    let keys = VIDEO_OVER_BLUR
        .replace("\"video:{art.video}\"", "[\"video:{art.video}\", \"video:videos/default.mp4\"]")
        .replace("video_delay = 0.6\nvideo_plays = 1\n", "");
    let mut h = Harness::new(&keys, games_with_a_picture(d.path(), &a));
    assert!(frames_until(&mut h, 1, |d| d.video.is_some() && d.picture > 200), "the theme's video plays");
    for _ in 0..40 {
        assert!(h.frame(Some(1)).picture > 200, "the blurred picture stays");
        std::thread::sleep(Duration::from_millis(10));
    }
    // The first game's own video does make it fade.
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture == 0), "gone under the game's video");
}

#[test]
fn only_a_blurred_picture_of_the_games_background_makes_way() {
    let (d, a, _) = own_videos();
    // Blurred, but the hero named by itself, not as the game's background.
    let keys =
        VIDEO_OVER_BLUR.replace("{game.backdrop}", "{art.hero}").replace("video_delay = 0.6\nvideo_plays = 1\n", "");
    let mut h = Harness::new(&keys, games_with_a_picture(d.path(), &a));
    assert!(frames_until(&mut h, 0, |d| d.video.is_some() && d.picture > 200));
    for _ in 0..40 {
        assert!(h.frame(Some(0)).picture > 200, "left as it is");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ------------------------------------------------------------------ the game video's sound

/// What reached the mixer: the ways opened to it and the sample frames handed on.
type Heard = std::sync::Arc<parking_lot::Mutex<(usize, usize)>>;
/// Whether each decoder started was asked for its sound.
type Asked = std::sync::Arc<parking_lot::Mutex<Vec<bool>>>;

impl Harness {
    /// Its videos' sounds go to a test mixer which, like the app's, plays the latest handed to
    /// it and lets the one before go; "Game video sound" as `sound`.
    fn listen(&mut self, sound: VideoSound) -> (Heard, Asked) {
        let heard: Heard = Default::default();
        let h = heard.clone();
        self.r.videos.sink = Some(std::sync::Arc::new(move |rx: crossbeam_channel::Receiver<Vec<f32>>| {
            let way = {
                let mut g = h.lock();
                g.0 += 1;
                g.0
            };
            let h = h.clone();
            std::thread::spawn(move || {
                while let Ok(b) = rx.recv() {
                    let mut g = h.lock();
                    if g.0 != way {
                        return; // another one handed over since
                    }
                    g.1 += b.len() / 2;
                }
            });
        }));
        let asked: Asked = Default::default();
        let a = asked.clone();
        let fake = crate::media::video::fake_starter();
        self.r.videos.starter = Some(std::sync::Arc::new(move |f: &Path, size: [u32; 2], plays: u32, sound: bool| {
            a.lock().push(sound);
            fake(f, size, plays, sound)
        }));
        self.r.opts.video_sound = sound;
        (heard, asked)
    }

    /// Sample frames handed on to the mixer while drawing `secs` of frames of game `sel`
    /// (None: the view isn't drawn).
    fn heard_over(&mut self, heard: &Heard, sel: Option<usize>, secs: f64) -> usize {
        let before = heard.lock().1;
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < secs {
            self.frame(sel);
            std::thread::sleep(Duration::from_millis(10));
        }
        heard.lock().1 - before
    }
}

/// Draw until the video's sound reaches the mixer; false at the backstop.
fn until_heard(h: &mut Harness, heard: &Heard, sel: usize) -> bool {
    let start = Instant::now();
    while start.elapsed() < BACKSTOP {
        h.frame(Some(sel));
        if heard.lock().1 > 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Draw game `sel` until `more` sample frames than now were handed on; false at the backstop.
fn heard_further(h: &mut Harness, heard: &Heard, sel: usize, more: usize) -> bool {
    let (start, before) = (Instant::now(), heard.lock().1);
    while start.elapsed() < BACKSTOP {
        h.frame(Some(sel));
        if heard.lock().1 - before > more {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Draw game `sel`, whose video is `video`, until half a second of its picture went by without a sound; false at
/// the backstop.
fn plays_on_unheard(h: &mut Harness, heard: &Heard, sel: usize, video: &Path) -> bool {
    let start = Instant::now();
    let (mut sound, mut since) = (heard.lock().1, h.r.videos.frames_read(video));
    while start.elapsed() < BACKSTOP {
        h.frame(Some(sel));
        std::thread::sleep(Duration::from_millis(10));
        let (now, at) = (heard.lock().1, h.r.videos.frames_read(video));
        if now != sound {
            (sound, since) = (now, at);
        } else if at - since > u64::from(crate::media::video::FPS / 2) {
            return true;
        }
    }
    false
}

/// A fifth of a second of sound: more than what fades out after it stops.
const SOME: usize = crate::media::decode::RATE as usize / 5;

#[test]
fn the_games_own_video_is_heard_once_it_shows_and_until_it_has_played() {
    let (_d, a, _) = own_videos();
    let mut h = Harness::new(
        "path = [\"video:{art.video}\", \"x.png\"]\nvideo_delay = 0.5\nvideo_plays = 1",
        vec![game(1, Some(&a))],
    );
    let (heard, asked) = h.listen(VideoSound::Heard);
    // While it waits, nothing is heard.
    let start = Instant::now();
    let mut waited = 0;
    while h.frame(Some(0)).video.is_none() {
        assert_eq!(heard.lock().1, 0, "silent while the picture waits");
        assert!(start.elapsed() < BACKSTOP);
        waited += 1;
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(waited > 0);
    assert!(until_heard(&mut h, &heard, 0));
    assert!(h.secs() >= 0.5, "not before the wait is over");
    assert!(h.frame(Some(0)).video.is_some(), "heard with its picture");
    assert!(heard_further(&mut h, &heard, 0, SOME), "goes on while it plays");
    // Played its one time: the still shows and nothing more is heard.
    assert!(h.until(0, false).is_some());
    // (The mixer takes what was handed on last.)
    let start = Instant::now();
    while h.heard_over(&heard, Some(0), 0.5) > 0 {
        assert!(start.elapsed() < BACKSTOP, "silent once it has played");
    }
    assert_eq!(heard.lock().0, 1, "one way to the mixer");
    assert_eq!(*asked.lock(), [true], "its sound decoded by the one decoder");
}

#[test]
fn moving_to_another_game_or_away_stops_its_sound() {
    let (_d, a, b) = own_videos();
    let mut h = Harness::new(
        "path = [\"video:{art.video}\", \"x.png\"]",
        vec![game(1, Some(&a)), game(2, Some(&b)), game(3, None)],
    );
    let (heard, _) = h.listen(VideoSound::Heard);
    assert!(until_heard(&mut h, &heard, 0));
    // A game without a video: what was handed on fades out, then nothing.
    h.heard_over(&heard, Some(2), 0.6);
    assert_eq!(h.heard_over(&heard, Some(2), 0.5), 0, "the last game's sound stopped");
    // The next game's own: heard.
    assert!(h.heard_over(&heard, Some(1), 1.0) > SOME);
    // The view no longer drawn (desktop mode, the window hidden): it fades out by itself.
    h.heard_over(&heard, None, 0.6);
    assert_eq!(h.heard_over(&heard, None, 0.5), 0, "silent once nothing draws it");
}

#[test]
fn a_quiet_moment_keeps_its_place_and_it_is_heard_again() {
    let (_d, a, _) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]", vec![game(1, Some(&a))]);
    let (heard, asked) = h.listen(VideoSound::Heard);
    assert!(until_heard(&mut h, &heard, 0));
    // A menu opens: it goes quiet (the picture plays on).
    h.r.opts.video_sound = VideoSound::Quiet;
    assert!(plays_on_unheard(&mut h, &heard, 0, &a), "quiet while the menu is open");
    assert!(h.frame(Some(0)).video.is_some(), "the picture plays on");
    // Closed: heard again from where the picture is, by the same decoder.
    h.r.opts.video_sound = VideoSound::Heard;
    assert!(heard_further(&mut h, &heard, 0, SOME));
    assert_eq!(*asked.lock(), [true], "not started again");
}

#[test]
fn a_themes_own_video_is_never_heard_and_off_decodes_no_sound() {
    // The theme's video, the same for every game, standing in for a game without one.
    let mut h =
        Harness::new("path = [\"video:{art.video}\", \"video:videos/default.mp4\", \"x.png\"]", vec![game(1, None)]);
    let (heard, asked) = h.listen(VideoSound::Heard);
    assert!(h.until(0, true).is_some());
    assert_eq!(h.heard_over(&heard, Some(0), 0.5), 0);
    assert_eq!(*asked.lock(), [false], "its sound not even decoded");
    // The setting off: the game's own video plays without its sound decoded.
    let (_d, a, _) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]", vec![game(1, Some(&a))]);
    let (heard, asked) = h.listen(VideoSound::Off);
    assert!(h.until(0, true).is_some());
    assert_eq!(h.heard_over(&heard, Some(0), 0.5), 0);
    assert_eq!(heard.lock().0, 0, "no way to the mixer opened");
    assert_eq!(*asked.lock(), [false]);
}

#[test]
fn back_on_a_game_its_sound_is_heard_again_at_once() {
    let (_d, a, b) = own_videos();
    let mut h = Harness::new("path = [\"video:{art.video}\", \"x.png\"]", vec![game(1, Some(&a)), game(2, Some(&b))]);
    let (heard, _) = h.listen(VideoSound::Heard);
    assert!(until_heard(&mut h, &heard, 0));
    assert!(h.heard_over(&heard, Some(1), 1.0) > SOME, "the next game's");
    // Back on the first (its video carries on where it was): heard again within moments.
    h.frame(Some(0));
    assert!(h.heard_over(&heard, Some(0), 0.4) > SOME / 2, "not held up by the way the mixer let go");
}

#[test]
fn a_theme_showing_the_games_video_twice_is_heard_once() {
    let (_d, a, _) = own_videos();
    let twice = "path = [\"video:{art.video}\", \"x.png\"]\n\n[[games.elements]]\ntype = \"image\"\nid = \"w\"\n\
        size = [0.2, 0.2]\npath = [\"video:{art.video}\", \"x.png\"]\nvideo_plays = 3";
    let mut h = Harness::new(twice, vec![game(1, Some(&a))]);
    let (heard, asked) = h.listen(VideoSound::Heard);
    assert!(until_heard(&mut h, &heard, 0));
    assert!(h.heard_over(&heard, Some(0), 1.0) > SOME);
    assert_eq!(heard.lock().0, 1, "one way to the mixer, not two taking turns");
    assert_eq!(*asked.lock(), [true, true], "both keep their sound decoding: neither starts over");
}
