//! Pictures of the items next to the selection, loaded ahead: holding a direction through
//! the system carousel or a game list shows each item's background, logo and artwork as soon
//! as it is selected instead of a few frames later.
//!
//! The items' own pictures (carousel / grid cells) are prefetched where they are drawn
//! (lists.rs). This adds the view's pictures bound to the selection (`{collection.hero}`,
//! `{art.hero}` …) for the neighbours: ±1 and ±2 in carousels and lists, ±1 and
//! ± a row in grids, and ± a page (PageDown / PageUp; on a details page the next game). They are resolved
//! once per selection (and twice a second, for artwork that arrives meanwhile), not every
//! frame, and queued behind what is on screen (`ImageCache::prefetch`).
//!
//! `prefetch_view` does the same for the screen A opens next (the selected collection's game
//! list, the selected game's page), so entering it shows its pictures right away.

use super::*;
use crate::images::{BlurFit, PreBlur};

/// Pictures to load ahead, each at the size and with the change it is drawn with.
pub(super) type Ahead = Vec<(PathBuf, ImgSize, Adjust)>;

/// What the neighbour list was resolved for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NeighbourKey {
    kind: ViewKind,
    list_id: u64,
    selected: usize,
    n: usize,
    view: usize,
    tick: u64,
}

/// Neighbour offsets for a view's focus element: the next two each way (a grid: the next
/// one and the next row), then a page each way (PageDown / PageUp).
pub(super) fn neighbour_offsets(info: FocusInfo) -> Vec<i64> {
    let mut v = match info.kind {
        FocusKind::Grid { columns } if columns > 1 => vec![1, columns as i64, -1, -(columns as i64)],
        _ => vec![1, 2, -1, -2],
    };
    let page = info.page as i64;
    if page > 2 && !v.contains(&page) {
        v.extend([page, -page]);
    }
    v
}

/// Index `off` items away from `sel` (wrapping around when `wrap`), None past the ends or on
/// the selection itself.
pub(super) fn neighbour(sel: usize, off: i64, n: usize, wrap: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let i = sel as i64 + off;
    let i = if wrap { i.rem_euclid(n as i64) } else { i };
    (0..n as i64).contains(&i).then_some(i as usize).filter(|&i| i != sel)
}

impl Renderer {
    pub(super) fn prefetch_neighbours(&mut self, f: &mut Frame, prepared: &Prepared) {
        let n = f.scene.items.len();
        if n < 2 {
            return;
        }
        let key = NeighbourKey {
            kind: f.scene.kind,
            list_id: f.scene.list_id,
            selected: f.scene.selected,
            n,
            view: prepared as *const Prepared as usize,
            tick: (f.now * 2.0).max(0.0) as u64,
        };
        if self.neighbours.as_ref().is_none_or(|(k, _)| *k != key) {
            let list = self.resolve_neighbours(f, prepared);
            self.neighbours = Some((key, list));
        }
        if let Some((_, list)) = &self.neighbours {
            for (p, size, adjust) in list {
                f.images.prefetch_adjusted(p, *size, *adjust);
            }
        }
    }

    fn resolve_neighbours(&mut self, f: &mut Frame, prepared: &Prepared) -> Ahead {
        let n = f.scene.items.len();
        let sel = f.scene.selected.min(n - 1);
        let wrap = matches!(f.scene.items, Items::Collections(_));
        let variant = self.sig.as_ref().and_then(|s| s.2.clone());
        let mut out: Ahead = vec![];
        for off in neighbour_offsets(prepared.focus_info(f.screen)) {
            let Some(i) = neighbour(sel, off, n, wrap) else { continue };
            let b = f.scene.items.binder(i, f.base);
            // A collection's own view (its theme overrides), as it will be drawn.
            let own = match f.scene.items {
                Items::Collections(c) => {
                    c.get(i).and_then(|c| self.prepare(f.theme, f.scene.kind, Some(&c.collection), variant.as_deref()))
                }
                Items::Games { .. } => None,
            };
            let view = own.as_deref().unwrap_or(prepared);
            for &ei in &view.order {
                let Element::Image { common, path, fit, .. } = &view.view.elements[ei] else {
                    continue;
                };
                if !path.is_bound() || !b.visible(common) || self.hides(common) {
                    continue;
                }
                let path = &*self.backdrop(f.theme, b.game, path, common.blur.get() > 0.0);
                let (path, fallbacks) = path.split();
                let size = image_size(common, f.sw(), f.sh(), f.ppp);
                let (sw, sh, ppp) = (f.sw(), f.sh(), f.ppp);
                let adjust_of = |c: &Path| image_adjust(common, *fit, sw, sh, ppp, b.image_crop(path, fallbacks, c));
                if let Some(p) = self.pick_image_by(f.theme, f.images, &b, path, fallbacks, size, &adjust_of) {
                    let adjust = adjust_of(&p);
                    if !out.iter().any(|(q, s, a)| *q == p && *s == size && *a == adjust) {
                        out.push((p, size, adjust));
                    }
                }
            }
        }
        out
    }
}

impl Renderer {
    /// Load ahead the pictures `kind` will show for `coll` / `game` (the screen A opens: a
    /// collection's game list, a game's page). Only the pictures bound to them (a game-bound
    /// picture needs `game`), plus the item pictures of `items` (the first games the list
    /// shows) once the list was drawn before (its item size is known); resolved once per
    /// target and twice a second.
    #[allow(clippy::too_many_arguments)]
    pub fn prefetch_view(
        &mut self,
        theme: &Theme,
        kind: ViewKind,
        coll: Option<&CollectionItem>,
        game: Option<&Game>,
        items: &[&Game],
        variant: Option<&str>,
        images: &mut ImageCache,
        screen: Rect,
        ppp: f32,
        now: f64,
    ) {
        let key = NeighbourKey {
            kind,
            list_id: game.map_or(u64::MAX, |g| g.id as u64),
            selected: coll.map_or(0, |c| c as *const CollectionItem as usize),
            n: 0,
            view: theme as *const Theme as usize,
            tick: (now * 2.0).max(0.0) as u64,
        };
        if self.ahead.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut out: Ahead = vec![];
            if let Some(view) = self.prepare(theme, kind, coll.map(|c| &c.collection), variant) {
                let b = Binder {
                    game,
                    collection: coll,
                    theme_dir: theme.dir(),
                    list: None,
                    section: None,
                    focused: false,
                    page: kind == ViewKind::Details,
                    collection_art: (!theme.own_art().is_empty()).then_some(theme.own_art()),
                    desk: None,
                };
                for &ei in &view.order {
                    let Element::Image { common, path, fit, .. } = &view.view.elements[ei] else {
                        continue;
                    };
                    if !path.is_bound() || !b.visible(common) || self.hides(common) {
                        continue;
                    }
                    let path = &*self.backdrop(theme, b.game, path, common.blur.get() > 0.0);
                    let (path, fallbacks) = path.split();
                    // A `viewbox` view is laid out on its letterboxed frame, as drawing does.
                    let frame = view_frame(&view.view, screen);
                    let (sw, sh) = (frame.width(), frame.height());
                    let size = image_size(common, sw, sh, ppp);
                    let adjust_of =
                        |c: &Path| image_adjust(common, *fit, sw, sh, ppp, b.image_crop(path, fallbacks, c));
                    if let Some(p) = self.pick_image_by(theme, images, &b, path, fallbacks, size, &adjust_of) {
                        let adjust = adjust_of(&p);
                        if !out.iter().any(|(q, s, a)| *q == p && *s == size && *a == adjust) {
                            out.push((p, size, adjust));
                        }
                    }
                }
                // The list's own items (covers, logos) at the size it drew them last time.
                let focus = view.focus.and_then(|fi| Some((fi, self.item_sizes.get(&(kind, fi)).copied()?)));
                if let Some((fi, size)) = focus
                    && let Element::Carousel { item_image, .. } | Element::Grid { item_image, .. } =
                        &view.view.elements[fi]
                {
                    let (item_image, item_fallbacks) = item_image.split();
                    for g in items {
                        let b = b.with_game(Some(g));
                        if let Some(p) = self.pick_image(theme, images, &b, item_image, item_fallbacks, size) {
                            out.push((p, size, Adjust::NONE));
                        }
                    }
                }
            }
            self.ahead = Some((key, out));
        }
        if let Some((_, list)) = &self.ahead {
            for (p, size, adjust) in list {
                images.prefetch_adjusted(p, *size, *adjust);
            }
        }
    }
}

/// The change an image element's pictures are loaded with (`draw_image` and the prefetch
/// agree): its colour adjustment and, for a blurred picture, the blur, made once when it is
/// decoded. `crop` is the game's background placement when the picture is drawn with it.
pub(super) fn image_adjust(common: &Common, fit: Fit, sw: f32, sh: f32, ppp: f32, crop: Option<Crop>) -> Adjust {
    let adjust = super::picture_adjust(common);
    if common.blur.get() <= 0.0 || sh <= 0.0 {
        return adjust;
    }
    let fit = match fit {
        Fit::Contain => BlurFit::Contain,
        Fit::Cover => BlurFit::Cover,
        Fit::Stretch => BlurFit::Stretch,
    };
    let sigma = common.blur.get() * super::draw::BLUR_SPREAD;
    // A placement zoomed in (Arrange) magnifies a covering picture further, as a box that many
    // times bigger would: it needs that much less blur in its own pixels.
    let zoom = if fit == BlurFit::Cover { crop.map_or(1.0, |c| c.clamped().zoom) } else { 1.0 };
    let [w, h] = common.size;
    adjust.with_blur(if w > 0.0 || h > 0.0 {
        PreBlur::new(sigma, w * sw / sh * zoom, h * zoom, fit)
    } else {
        // No box: drawn at its own size, a pixel of the picture to a pixel of the screen.
        PreBlur::natural(sigma, sh * ppp / zoom)
    })
}

/// The cache size an image element is loaded at (`draw_image` and the prefetch agree):
/// blurred pictures small, auto-sized ones medium, else by the drawn size in pixels.
pub(super) fn image_size(common: &Common, sw: f32, sh: f32, ppp: f32) -> ImgSize {
    let longest = (common.size[0] * sw).max(common.size[1] * sh).max(1.0) * ppp;
    if common.blur.get() > 0.0 {
        ImgSize::Thumb
    } else if common.size == [0.0, 0.0] {
        ImgSize::Medium
    } else {
        size_class(longest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of `theme`'s games view over `games` with `sel` selected on `screen`, drawn by
    /// `r` the app's way (`Renderer::draw`) into `images`: the shapes it drew.
    #[allow(clippy::too_many_arguments)]
    fn draw_games(
        r: &mut Renderer,
        theme: &Theme,
        games: &[Game],
        sel: usize,
        screen: Rect,
        ctx: &egui::Context,
        images: &mut ImageCache,
    ) -> Vec<egui::epaint::ClippedShape> {
        let coll = CollectionItem {
            collection: Collection { kind: crate::library::CollectionKind::All, name: "All".into() },
            name: "All".into(),
            count: games.len(),
            art: Default::default(),
        };
        let indices: Vec<usize> = (0..games.len()).collect();
        let p = r.prepare(theme, ViewKind::Games, Some(&coll.collection), None).unwrap();
        let fonts = FontRegistry::new();
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        ctx.run_ui(input, |ui| {
            let scene = Scene {
                kind: ViewKind::Games,
                game: games.get(sel),
                collection: Some(&coll),
                items: Items::Games { games, indices: &indices },
                selected: sel,
                list_id: 1,
                hints: &[],
                prompts: Default::default(),
                opacity: 1.0,
                interactive: false,
                extra: Default::default(),
            };
            r.draw(ui, ui.max_rect(), theme, &p, &fonts, images, &scene);
        })
        .shapes
    }

    /// Did a frame drawn over `game` on `screen` (on a cache of its own) ask for `path` at
    /// `size` with `adjust`? For comparing what the prefetch loads with what drawing asks for.
    fn drawing_asks(theme: &Theme, game: &Game, screen: Rect, path: &Path, size: ImgSize, adjust: Adjust) -> bool {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        draw_games(&mut Renderer::new(), theme, std::slice::from_ref(game), 0, screen, &ctx, &mut images);
        images.is_loading_adjusted(path, size, adjust) || images.is_failed_adjusted(path, size, adjust)
    }

    /// What `prefetch_view` loads ahead for `path` on `screen`, at what size and with what change.
    fn ahead_of(theme: &Theme, game: &Game, screen: Rect, path: &Path) -> (ImgSize, Adjust) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        let mut r = Renderer::new();
        r.prefetch_view(theme, ViewKind::Games, None, Some(game), &[], None, &mut images, screen, 1.0, 0.0);
        let (_, list) = r.ahead.take().unwrap();
        let (_, size, adjust) = list.into_iter().find(|(p, _, _)| p == path).expect("loaded ahead");
        (size, adjust)
    }

    #[test]
    fn neighbours_wrap_in_carousels_and_stop_at_list_ends() {
        assert_eq!(neighbour(0, -1, 5, true), Some(4));
        assert_eq!(neighbour(0, -1, 5, false), None);
        assert_eq!(neighbour(4, 2, 5, false), None);
        assert_eq!(neighbour(3, 1, 5, false), Some(4));
        assert_eq!(neighbour(0, 2, 2, true), None, "wrapped onto the selection");
        let info = |kind, page| FocusInfo { kind, page };
        assert_eq!(neighbour_offsets(info(FocusKind::Grid { columns: 4 }, 12)), [1, 4, -1, -4, 12, -12]);
        assert_eq!(neighbour_offsets(info(FocusKind::Carousel { vertical: false }, 2)), [1, 2, -1, -2]);
        assert_eq!(neighbour_offsets(info(FocusKind::List, 8)), [1, 2, -1, -2, 8, -8]);
    }

    #[test]
    fn the_next_screen_loads_the_games_background_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        crate::test_support::write_file(&hero, b"x");
        let theme = Theme::new(
            "t",
            ThemeFile::parse("[[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\n").unwrap(),
            None,
        );
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        let mut r = Renderer::new();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        r.prefetch_view(&theme, ViewKind::Games, None, Some(&game), &[], None, &mut images, screen, 1.0, 0.0);
        let ahead = r.ahead.as_ref().map(|(_, list)| list.clone()).unwrap_or_default();
        assert!(ahead.iter().any(|(p, _, _)| *p == hero), "{ahead:?}");
    }

    #[test]
    fn a_hidden_blurred_picture_isnt_loaded_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        crate::test_support::write_file(&hero, b"x");
        let text = "[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\nsize = [1.0, 1.0]\nblur = 0.02\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        let ahead = |hide: bool| {
            let ctx = egui::Context::default();
            let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
            let mut r = Renderer::new();
            r.opts.hide_blurred = hide;
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
            r.prefetch_view(&theme, ViewKind::Games, None, Some(&game), &[], None, &mut images, screen, 1.0, 0.0);
            r.ahead.as_ref().is_some_and(|(_, list)| list.iter().any(|(p, _, _)| *p == hero))
        };
        assert!(ahead(false));
        assert!(!ahead(true));
    }

    #[test]
    fn a_blurred_picture_is_loaded_ahead_blurred_as_it_is_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        crate::test_support::write_file(&hero, b"x");
        let el = |blur: &str, size: &str| {
            format!("[[games.elements]]\ntype = \"image\"\npath = \"{{art.hero}}\"\nfit = \"cover\"\n{size}{blur}")
        };
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        let ahead = |text: &str| {
            let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
            let (size, adjust) = ahead_of(&theme, &game, screen, &hero);
            // The prefetch asks for what drawing asks for.
            assert!(drawing_asks(&theme, &game, screen, &hero, size, adjust), "{size:?} {adjust:?}");
            adjust
        };
        assert!(ahead(&el("blur = 0.05\n", "size = [1.0, 1.0]\n")).pre_blurred());
        // A box that takes the picture's own size, or one side of it, is blurred once too.
        assert!(ahead(&el("blur = 0.05\n", "")).pre_blurred());
        assert!(ahead(&el("blur = 0.05\n", "size = [0.0, 0.5]\n")).pre_blurred());
        // Sharp: as before.
        assert!(!ahead(&el("", "size = [1.0, 1.0]\n")).pre_blurred());
    }

    #[test]
    fn a_zoomed_in_background_is_blurred_as_a_bigger_picture_when_drawn_and_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        image::RgbImage::from_pixel(64, 32, image::Rgb([200, 40, 40])).save(&hero).unwrap();
        let text = "[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\nfit = \"cover\"\nsize = [1.0, 1.0]\nblur = 0.05\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let Element::Image { common, fit, .. } = &theme.file.games.elements[0] else { panic!("an image") };
        let placed = crate::model::BackgroundPlacement { x: 0.5, y: 0.5, zoom: 2.0 };
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        game.edits.background_placement = Some(placed);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let zoomed = image_adjust(common, *fit, 1280.0, 720.0, 1.0, Some(placed));
        // Zoomed in twice, the picture covers a box twice as big: its pixels need half the blur.
        let mut bigger = common.clone();
        bigger.size = [2.0, 2.0];
        assert_eq!(zoomed, image_adjust(&bigger, *fit, 1280.0, 720.0, 1.0, None));
        assert_ne!(zoomed, image_adjust(common, *fit, 1280.0, 720.0, 1.0, None));

        let (size, ahead) = ahead_of(&theme, &game, screen, &hero);
        assert_eq!(ahead, zoomed);
        // Drawn: the picture is asked for with the same blur.
        assert!(drawing_asks(&theme, &game, screen, &hero, size, zoomed));
    }

    #[test]
    fn a_viewbox_theme_loads_ahead_the_blurred_copy_it_draws_on_any_screen() {
        // Imported Playnite themes are laid out on a 1920 x 1080 box, letterboxed on a 16:10
        // screen: their blurred background is made for the box, ahead as when drawn.
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        image::RgbImage::from_pixel(64, 32, image::Rgb([200, 40, 40])).save(&hero).unwrap();
        let text = "[games]\nviewbox = [1920.0, 1080.0]\n\n[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\n\
                    fit = \"cover\"\nsize = [1.0, 1.0]\nblur = 0.05\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        for (w, h) in [(1280.0, 800.0), (1280.0, 720.0), (800.0, 1280.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let (size, adjust) = ahead_of(&theme, &game, screen, &hero);
            assert!(adjust.pre_blurred());
            assert!(drawing_asks(&theme, &game, screen, &hero, size, adjust), "{w}x{h}: {adjust:?}");
        }
    }

    #[test]
    fn a_blurred_picture_stays_on_screen_while_the_window_changes_shape() {
        let dir = tempfile::tempdir().unwrap();
        let hero = dir.path().join("hero.png");
        image::RgbImage::from_pixel(64, 32, image::Rgb([200, 40, 40])).save(&hero).unwrap();
        let text = "[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\nfit = \"cover\"\nsize = [1.0, 1.0]\nblur = 0.05\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let mut game = Game::blank("Portal 2");
        game.art.hero = Some(hero.clone());
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        let mut r = Renderer::new();
        let games = [game];
        let pictures = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().filter(|s| s.shape.texture_id() != egui::TextureId::default()).count()
        };
        let at = |w: f32| Rect::from_min_size(Pos2::ZERO, vec2(w, 720.0));
        let t0 = std::time::Instant::now();
        while pictures(&draw_games(&mut r, &theme, &games, 0, at(1280.0), &ctx, &mut images)) == 0 {
            assert!(t0.elapsed().as_secs() < 10, "the blurred picture never loaded");
            std::thread::sleep(std::time::Duration::from_millis(2));
            images.begin_frame();
        }
        // Dragging the window's edge: every frame a new shape, its blurred copy still loading.
        for w in [1284.0, 1290.0, 1300.0, 1320.0] {
            images.begin_frame();
            assert_eq!(pictures(&draw_games(&mut r, &theme, &games, 0, at(w), &ctx, &mut images)), 1, "at {w}");
        }
    }

    #[test]
    fn a_zoomed_in_background_fades_out_as_it_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let png = |name: &str, c: [u8; 3]| {
            let p = dir.path().join(name);
            image::RgbImage::from_pixel(64, 32, image::Rgb(c)).save(&p).unwrap();
            p
        };
        let text = "[[games.elements]]\ntype = \"image\"\npath = \"{art.hero}\"\nfit = \"cover\"\nsize = [1.0, 1.0]\n\
                    blur = 0.05\nfade_ms = 60000\n";
        let theme = Theme::new("t", ThemeFile::parse(text).unwrap(), None);
        let Element::Image { common, fit, .. } = &theme.file.games.elements[0] else { panic!("an image") };
        let placed = crate::model::BackgroundPlacement { x: 0.5, y: 0.5, zoom: 2.0 };
        let mut zoomed_in = Game::blank("Portal 2");
        zoomed_in.art.hero = Some(png("a.png", [200, 40, 40]));
        zoomed_in.edits.background_placement = Some(placed);
        let mut next = Game::blank("Half-Life");
        next.art.hero = Some(png("b.png", [40, 40, 200]));
        let games = [zoomed_in, next];
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let size = image_size(common, 1280.0, 720.0, 1.0);
        let zoomed = image_adjust(common, *fit, 1280.0, 720.0, 1.0, Some(placed));
        let ctx = egui::Context::default();
        let mut images = ImageCache::new(&ctx, dir.path().join("cache"));
        let mut r = Renderer::new();
        let hero = games[0].art.hero.clone().unwrap();
        let t0 = std::time::Instant::now();
        let shown = loop {
            images.begin_frame();
            draw_games(&mut r, &theme, &games, 0, screen, &ctx, &mut images);
            if let Some(t) = images.get_adjusted(&hero, size, zoomed) {
                break t;
            }
            assert!(t0.elapsed().as_secs() < 10, "the blurred picture never loaded");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        // A few frames shown, then the next game: its picture is still loading, so the zoomed-in
        // one is what shows, blurred and placed as it was.
        for _ in 0..3 {
            images.begin_frame();
            draw_games(&mut r, &theme, &games, 0, screen, &ctx, &mut images);
        }
        let shapes = draw_games(&mut r, &theme, &games, 1, screen, &ctx, &mut images);
        let uv = shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill_texture_id() == shown.id() => r.brush.as_ref().map(|b| b.uv),
                _ => None,
            })
            .expect("the zoomed-in picture fades out");
        // Zoomed in twice: half the picture's height across the screen.
        assert!((uv.height() - 0.5).abs() < 0.01, "{uv:?}");
    }
}
