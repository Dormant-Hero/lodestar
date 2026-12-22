//! Small pictures of the built-in icon sets and looks, to choose from. Every set is on screen
//! at once there, so they are drawn on a thread of their own and kept apart from the chosen
//! set's (`icons`, which keeps one set only). Nothing is drawn before a chooser asks for it.

use super::icons::{Builtin, coloured};
use super::{Style, rasterize, rasterize_over};
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, ViewportId};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

/// At most this many are kept beyond the ones on screen (the choosers show about 45).
const KEPT: usize = 96;
/// Looks are drawn in steps of this many pixels, and never wider than `LOOK_MAX_PX`.
const LOOK_STEP: u32 = 64;
const LOOK_MAX_PX: u32 = 1800;
/// Asked for within this many ticks: still on screen, in one window or another.
const ON_SCREEN: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// A set's picture: its place, colour and size.
    Icon(Builtin, usize, [u8; 4], u32),
    /// A look's art with its frame, this wide.
    Look(&'static str, u32),
}

enum Picture {
    /// Being drawn.
    Waiting,
    /// None: it couldn't be drawn.
    Ready(Option<TextureHandle>),
}

struct Kept {
    picture: Picture,
    /// The tick it was last asked for in.
    used: u64,
}

type Job = (Key, Context);
type Done = (Key, Option<ColorImage>);

#[derive(Default)]
struct Previews {
    kept: HashMap<Key, Kept>,
    worker: Option<(Sender<Job>, Receiver<Done>)>,
    /// Counts frames of every window asking (each window numbers its own), and the last of them.
    tick: u64,
    seen: Option<(ViewportId, u64)>,
    /// How many were given to the worker, for the tests.
    asked: usize,
}

impl Previews {
    /// `key`'s picture (None: being drawn, a repaint follows; or it can't be).
    fn get(&mut self, ctx: &Context, key: Key) -> Option<TextureHandle> {
        self.collect(ctx);
        let seen = Some((ctx.viewport_id(), ctx.cumulative_frame_nr()));
        if self.seen != seen {
            (self.seen, self.tick) = (seen, self.tick + 1);
        }
        let now = self.tick;
        if let Some(k) = self.kept.get_mut(&key) {
            k.used = now;
            return match &k.picture {
                Picture::Ready(t) => t.clone(),
                Picture::Waiting => None,
            };
        }
        self.make_room(now);
        let picture = if self.ask(ctx, key) { Picture::Waiting } else { Picture::Ready(None) };
        self.kept.insert(key, Kept { picture, used: now });
        None
    }

    /// Take in what the worker has finished.
    fn collect(&mut self, ctx: &Context) {
        let Some((_, done)) = &self.worker else { return };
        let ended = loop {
            let (key, img) = match done.try_recv() {
                Ok(d) => d,
                Err(e) => break e == TryRecvError::Disconnected,
            };
            // Let go meanwhile: not wanted any more.
            if let Some(k) = self.kept.get_mut(&key) {
                k.picture =
                    Picture::Ready(img.map(|img| ctx.load_texture("gamer-card-preview", img, TextureOptions::LINEAR)));
            }
        };
        if ended {
            // The thread died: what it still had to draw stays without a picture, and the next
            // one asked for starts another.
            log::warn!("gamer card previews: their thread ended");
            self.worker = None;
            for k in self.kept.values_mut().filter(|k| matches!(k.picture, Picture::Waiting)) {
                k.picture = Picture::Ready(None);
            }
        }
    }

    /// Let go of the longest unused while `KEPT` are kept, never of one on screen.
    fn make_room(&mut self, now: u64) {
        while self.kept.len() >= KEPT {
            let oldest = self.kept.iter().filter(|(_, k)| k.used + ON_SCREEN < now).min_by_key(|(_, k)| k.used);
            let Some(key) = oldest.map(|(key, _)| *key) else { return };
            self.kept.remove(&key);
        }
    }

    /// Give `key` to the worker (started with the first one). False: there is no worker.
    fn ask(&mut self, ctx: &Context, key: Key) -> bool {
        if self.worker.is_none() {
            let (jobs, todo) = channel::<Job>();
            let (send, done) = channel();
            let spawned = std::thread::Builder::new().name("gamer-card-previews".into()).spawn(move || {
                for (key, ctx) in todo {
                    if send.send((key, draw(key))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
            if let Err(e) = spawned {
                log::warn!("gamer card previews: no thread to draw them on: {e}");
                return false;
            }
            self.worker = Some((jobs, done));
        }
        self.asked += 1;
        self.worker.as_ref().is_some_and(|(jobs, _)| jobs.send((key, ctx.clone())).is_ok())
    }
}

fn draw(key: Key) -> Option<ColorImage> {
    match key {
        Key::Icon(set, slot, [r, g, b, _], px) => {
            rasterize(coloured(set.svgs().get(slot)?, Color32::from_rgb(r, g, b)).as_bytes(), px)
        }
        Key::Look(id, px) => {
            let style = super::style(id);
            rasterize_over(style.art?, style.frame, px)
        }
    }
}

fn get(ctx: &Context, key: Key) -> Option<TextureHandle> {
    type Shared = Arc<Mutex<Previews>>;
    let shared: Shared =
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Shared>(egui::Id::unique("ls_gamer_card_previews")).clone());
    let mut p = shared.lock().unwrap_or_else(|e| e.into_inner());
    p.get(ctx, key)
}

/// A built-in set's picture for the place `slot`, in `colour`, `px` across.
pub(super) fn icon(ctx: &Context, set: Builtin, slot: usize, colour: Color32, px: u32) -> Option<TextureHandle> {
    get(ctx, Key::Icon(set, slot, colour.to_array(), px))
}

/// A drawn look's art with its frame, about `px` wide.
pub(super) fn look(ctx: &Context, style: &'static Style, px: u32) -> Option<TextureHandle> {
    get(ctx, Key::Look(style.id, look_px(px)))
}

fn look_px(px: u32) -> u32 {
    px.clamp(LOOK_STEP, LOOK_MAX_PX).div_ceil(LOOK_STEP).saturating_mul(LOOK_STEP).min(LOOK_MAX_PX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &Context) {
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
    }

    /// Ask for `keys` frame after frame until each is there.
    fn until_ready(ctx: &Context, p: &mut Previews, keys: &[Key]) {
        let start = std::time::Instant::now();
        while keys.iter().filter(|k| p.get(ctx, **k).is_none()).count() > 0 {
            assert!(start.elapsed().as_secs() < 60, "drawn in time");
            std::thread::sleep(std::time::Duration::from_millis(5));
            frame(ctx);
        }
    }

    #[test]
    fn every_set_shown_together_is_drawn_once() {
        let ctx = Context::default();
        let mut p = Previews::default();
        let keys: Vec<Key> =
            Builtin::ALL.iter().flat_map(|b| (0..7).map(|slot| Key::Icon(*b, slot, [200, 160, 80, 255], 16))).collect();
        assert!(p.worker.is_none(), "no thread before the first is asked for");
        until_ready(&ctx, &mut p, &keys);
        for _ in 0..5 {
            frame(&ctx);
            assert!(keys.iter().all(|k| p.get(&ctx, *k).is_some()));
        }
        assert_eq!(p.asked, keys.len());
    }

    #[test]
    fn a_look_is_drawn_with_its_frame_at_the_cards_shape() {
        for style in super::super::ALL.iter().filter(|s| s.art.is_some()) {
            let img = draw(Key::Look(style.id, 128)).unwrap_or_else(|| panic!("{} draws", style.id));
            assert_eq!(img.size, [128, 68], "{}", style.id);
        }
        let plain = rasterize(super::super::style("pixel-quest").art.unwrap(), 128).unwrap();
        assert_ne!(draw(Key::Look("pixel-quest", 128)).unwrap().pixels, plain.pixels, "the frame is on it");
        assert_eq!(draw(Key::Look("game", 128)), None, "a game's art isn't drawn here");
        assert_eq!([look_px(0), look_px(65), look_px(9999)], [64, 128, LOOK_MAX_PX]);
    }

    #[test]
    fn a_thread_that_ends_leaves_nothing_waiting() {
        let ctx = Context::default();
        let mut p = Previews::default();
        let (lost, icon) = (Key::Look("abyss", 64), Key::Icon(Builtin::ALL[0], 0, [200, 160, 80, 255], 16));
        p.worker = Some((channel().0, channel().1));
        p.kept.insert(lost, Kept { picture: Picture::Waiting, used: 0 });
        assert!(p.get(&ctx, lost).is_none());
        assert!(matches!(p.kept[&lost].picture, Picture::Ready(None)));
        until_ready(&ctx, &mut p, &[icon]);
    }

    #[test]
    fn the_longest_unused_go_first_and_never_one_on_screen() {
        let ctx = Context::default();
        let mut p = Previews::default();
        let kept = |used| Kept { picture: Picture::Ready(None), used };
        let key = |px| Key::Look("abyss", px);
        for k in 0..KEPT as u32 {
            p.kept.insert(key(k), kept(u64::from(k)));
        }
        p.make_room(KEPT as u64);
        assert_eq!(p.kept.len(), KEPT - 1);
        assert!(!p.kept.contains_key(&key(0)), "the longest unused");
        // All of them on screen: none goes.
        for k in p.kept.values_mut() {
            k.used = 500;
        }
        p.kept.insert(key(5000), kept(499));
        p.make_room(500);
        assert_eq!(p.kept.len(), KEPT);
        drop(ctx);
    }
}
