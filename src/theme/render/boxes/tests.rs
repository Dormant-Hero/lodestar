use super::*;
use std::cell::RefCell;

thread_local! {
    /// The last arrangement made on this thread: every node with an `id`, its rect (part
    /// coordinates) and whether it takes no space.
    static ARRANGED: RefCell<Vec<(String, engine::Rect, bool)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Every text measured on this thread since the last `take_measured`.
    static MEASURED: RefCell<Vec<Arc<egui::Galley>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn measured(g: Arc<egui::Galley>) {
    MEASURED.with(|m| m.borrow_mut().push(g));
}

fn take_measured() -> Vec<Arc<egui::Galley>> {
    MEASURED.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

thread_local! {
    /// Copies every `repeat` box lays out on this thread (None: as its value says). Values are
    /// text until list values come, which give one copy or none.
    static COPIES_FORCED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    /// The options the last part drawn on this thread was drawn with.
    static DRAWN_WITH: std::cell::Cell<Option<ViewOpts>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    /// Arrangements made on this thread.
    static LAID_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn laid_out() {
    LAID_OUT.with(|n| n.set(n.get() + 1));
}

fn layouts() -> usize {
    LAID_OUT.with(std::cell::Cell::get)
}

pub(super) fn drawn_with(opts: ViewOpts) {
    DRAWN_WITH.with(|d| d.set(Some(opts)));
}

pub(super) fn forced_copies() -> Option<usize> {
    COPIES_FORCED.with(std::cell::Cell::get)
}

fn force_copies(n: usize) {
    COPIES_FORCED.with(|c| c.set(Some(n)));
}

/// How many nodes with `id` the last arrangement laid out.
fn count_of(id: &str) -> usize {
    ARRANGED.with(|a| a.borrow().iter().filter(|(i, _, collapsed)| i == id && !collapsed).count())
}

pub(super) fn record(root: &BoxNode) {
    let mut out = vec![];
    engine::walk(root, &mut |n, _| {
        if let Some(el) = n.data.el.filter(|e| !e.common().id.is_empty()) {
            out.push((el.common().id.clone(), n.rect, n.vis == Vis::Collapsed));
        }
    });
    ARRANGED.with(|a| *a.borrow_mut() = out);
}

fn egui_rect(r: engine::Rect) -> Rect {
    Rect::from_min_size(pos2(r.x, r.y), vec2(r.w, r.h))
}

/// The rect element `id` was arranged in, the last time this thread laid a part out.
pub(super) fn rect_of(id: &str) -> Rect {
    egui_rect(arranged(id))
}

/// The engine's own rect of `id` (its size as laid out, before it becomes a min and a max).
pub(super) fn arranged(id: &str) -> engine::Rect {
    ARRANGED.with(|a| a.borrow().iter().find(|(i, ..)| i == id).map(|(_, r, _)| *r)).unwrap_or_else(|| panic!("{id}"))
}

/// Element `id` takes no space.
pub(super) fn collapsed(id: &str) -> bool {
    ARRANGED.with(|a| a.borrow().iter().find(|(i, ..)| i == id).map(|(.., c)| *c)).unwrap_or_else(|| panic!("{id}"))
}

/// What a test's host draws after the part, given what the part said.
pub(crate) type Host = Box<dyn FnMut(&mut egui::Ui, &Output)>;

/// A theme with desktop parts, drawn headless one frame at a time.
pub(crate) struct Harness {
    pub theme: Theme,
    pub ctx: egui::Context,
    pub images: ImageCache,
    pub fonts: FontRegistry,
    pub r: Renderer,
    pub part: DeskPart,
    /// Where in the window the part's corner is.
    pub corner: Vec2,
    /// The item a repeated part is drawn for.
    pub item: Option<u64>,
    /// The desktop's settings the part follows.
    pub ui: DeskUi,
    pub game: Game,
    /// The time of the next frame, seconds.
    pub time: f64,
    /// What the renderer said of the last frame.
    pub last_output: Output,
    /// The pointer and keyboard events of the next frame.
    pub events: Vec<egui::Event>,
    /// Whether the part takes clicks (`Scene::interactive`).
    pub interactive: bool,
    /// What the host draws after the part, each frame.
    pub host: Option<Host>,
    _dir: tempfile::TempDir,
}

impl Harness {
    pub fn new(src: &str) -> Harness {
        Harness::with_files(src, &[])
    }

    /// A theme whose folder holds `pictures` (relative path, width, height).
    pub fn with_files(src: &str, pictures: &[(&str, u32, u32)]) -> Harness {
        Harness::from_file(ThemeFile::parse(src).unwrap(), pictures)
    }

    /// A theme made of `file`, its folder holding `pictures` (relative path, width, height; a
    /// file that isn't a `.png` holds a few bytes).
    pub fn from_file(file: ThemeFile, pictures: &[(&str, u32, u32)]) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("theme");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, w, h) in pictures {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            if name.ends_with(".png") {
                image::RgbImage::from_pixel(*w, *h, image::Rgb([200, 40, 40])).save(&path).unwrap();
            } else {
                std::fs::write(&path, b"not a picture").unwrap();
            }
        }
        let theme = Theme::new("boxes", file, Some(crate::theme::paths::ThemeFolder::open(folder)));
        let ctx = egui::Context::default();
        let images = ImageCache::new(&ctx, dir.path().join("cache"));
        let game = Game { id: 7, ..Game::blank("Celeste") };
        Harness {
            theme,
            ctx,
            images,
            fonts: FontRegistry::new(),
            r: Renderer::new(),
            part: DeskPart::Page,
            corner: Vec2::ZERO,
            item: None,
            ui: DeskUi::default(),
            game,
            time: 0.0,
            last_output: Output::default(),
            events: vec![],
            interactive: true,
            host: None,
            _dir: dir,
        }
    }

    /// Draw the part in a `size` window, one frame.
    pub fn draw(&mut self, size: Vec2) -> egui::FullOutput {
        let part = self.part;
        let prepared = self.r.prepare(&self.theme, ViewRef::Desktop(part), None, None).expect("the theme has the part");
        self.draw_view(size, &prepared, Some(part), ViewKind::Games)
    }

    pub fn draw_view(
        &mut self,
        size: Vec2,
        prepared: &Prepared,
        desk: Option<DeskPart>,
        kind: ViewKind,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            time: Some(self.time),
            predicted_dt: 1.0 / 60.0,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        self.time += 1.0 / 60.0;
        self.images.begin_frame();
        self.fonts.ensure(&self.ctx, &[&self.theme]);
        let scene = Scene {
            kind,
            game: Some(&self.game),
            collection: None,
            items: Items::Games { games: &[], indices: &[] },
            selected: 0,
            list_id: 1,
            hints: &[],
            prompts: Default::default(),
            opacity: 1.0,
            interactive: self.interactive,
            extra: SceneExtra {
                desk: desk.map(|part| DeskScene { item: self.item, ui: self.ui, ..DeskScene::new(part) }),
                ..Default::default()
            },
        };
        let (r, theme, fonts, images) = (&mut self.r, &self.theme, &self.fonts, &mut self.images);
        let corner = self.corner;
        let mut said = Output::default();
        let host = &mut self.host;
        let mut out = self.ctx.run_ui(input, |ui| {
            let screen = ui.max_rect().translate(corner);
            said = r.draw(ui, screen, theme, prepared, fonts, images, &scene);
            if let Some(host) = host {
                host(ui, &said);
            }
        });
        self.last_output = said;
        out.textures_delta.clear();
        out
    }

    /// Draw the part once per game in one frame, as tiles of `tile` size side by side (the
    /// item being each game's id).
    pub fn draw_items(&mut self, tile: Vec2, games: &[Game]) -> egui::FullOutput {
        let at = |i: usize| pos2((i % 10) as f32 * tile.x, (i / 10 % 10) as f32 * tile.y);
        let rects: Vec<Rect> = (0..games.len()).map(|i| Rect::from_min_size(at(i), tile)).collect();
        self.draw_tiles(&rects, games)
    }

    /// Draw the part once in each of `rects` in one frame, for each game in turn, each tile at
    /// its place in the list and the second one the hovered item. What they said of clicks is
    /// put together.
    pub fn draw_tiles(&mut self, rects: &[Rect], games: &[Game]) -> egui::FullOutput {
        let part = self.part;
        let prepared = self.r.prepare(&self.theme, ViewRef::Desktop(part), None, None).unwrap();
        let input = egui::RawInput {
            time: Some(self.time),
            predicted_dt: 1.0 / 60.0,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0))),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        self.time += 1.0 / 60.0;
        self.images.begin_frame();
        self.fonts.ensure(&self.ctx, &[&self.theme]);
        let (desk_ui, interactive) = (self.ui, self.interactive);
        let (r, theme, fonts, images) = (&mut self.r, &self.theme, &self.fonts, &mut self.images);
        let mut said = Output::default();
        let mut out = self.ctx.run_ui(input, |ui| {
            for (i, (rect, g)) in rects.iter().zip(games.iter().cycle()).enumerate() {
                let place = ItemPlace { hovered: i == 1, selected: false, index: i, count: rects.len() };
                let scene = Scene {
                    kind: ViewKind::Games,
                    game: Some(g),
                    collection: None,
                    items: Items::Games { games: &[], indices: &[] },
                    selected: 0,
                    list_id: 1,
                    hints: &[],
                    prompts: Default::default(),
                    opacity: 1.0,
                    interactive,
                    extra: SceneExtra {
                        desk: Some(DeskScene { item: Some(g.id as u64), ui: desk_ui, place, ..DeskScene::new(part) }),
                        ..Default::default()
                    },
                };
                let mut tile = r.draw(ui, *rect, theme, &prepared, fonts, images, &scene);
                said.acted.append(&mut tile.acted);
                said.action_rects.append(&mut tile.action_rects);
                said.cuts.append(&mut tile.cuts);
                said.slots.append(&mut tile.slots);
            }
        });
        self.last_output = said;
        out.textures_delta.clear();
        out
    }

    /// Draw each of `parts` across the whole screen of `size`, all in one frame, as a window
    /// draws its parts.
    pub fn draw_parts(&mut self, size: Vec2, parts: &[DeskPart]) {
        let prepared: Vec<_> =
            parts.iter().map(|p| self.r.prepare(&self.theme, ViewRef::Desktop(*p), None, None).unwrap()).collect();
        let input = egui::RawInput {
            time: Some(self.time),
            predicted_dt: 1.0 / 60.0,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        self.time += 1.0 / 60.0;
        self.images.begin_frame();
        self.fonts.ensure(&self.ctx, &[&self.theme]);
        let desk_ui = self.ui;
        let (r, theme, fonts, images, game) = (&mut self.r, &self.theme, &self.fonts, &mut self.images, &self.game);
        let mut said = Output::default();
        let mut out = self.ctx.run_ui(input, |ui| {
            for (part, prepared) in parts.iter().zip(&prepared) {
                let scene = Scene {
                    kind: ViewKind::Games,
                    game: Some(game),
                    collection: None,
                    items: Items::Games { games: &[], indices: &[] },
                    selected: 0,
                    list_id: 1,
                    hints: &[],
                    prompts: Default::default(),
                    opacity: 1.0,
                    interactive: false,
                    extra: SceneExtra {
                        desk: Some(DeskScene { ui: desk_ui, ..DeskScene::new(*part) }),
                        ..Default::default()
                    },
                };
                said.cuts.append(&mut r.draw(ui, ui.max_rect(), theme, prepared, fonts, images, &scene).cuts);
            }
        });
        self.last_output = said;
        out.textures_delta.clear();
    }

    /// Move the pointer to `at`, press and let go there, a frame each, and return what the part
    /// said of the last one (egui finds what is under the pointer from the frame before).
    pub fn click(&mut self, size: Vec2, at: Pos2) -> Output {
        self.draw(size);
        self.events.push(egui::Event::PointerMoved(at));
        self.draw(size);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.events.push(button(true));
        self.draw(size);
        self.events.push(button(false));
        self.draw(size);
        self.last_output.clone()
    }

    /// Run `f` with a frame of the page drawn at `ppp` points to a pixel, as `draw` makes one.
    pub fn with_frame<T>(&mut self, ppp: f32, f: &mut dyn FnMut(&mut Renderer, &mut Frame) -> T) -> T {
        let scene = Scene {
            kind: ViewKind::Games,
            game: Some(&self.game),
            collection: None,
            items: Items::Games { games: &[], indices: &[] },
            selected: 0,
            list_id: 1,
            hints: &[],
            prompts: Default::default(),
            opacity: 1.0,
            interactive: false,
            extra: SceneExtra {
                desk: Some(DeskScene { ui: self.ui, ..DeskScene::new(DeskPart::Page) }),
                ..Default::default()
            },
        };
        let (r, theme, fonts, images) = (&mut self.r, &self.theme, &self.fonts, &mut self.images);
        let mut result = None;
        self.ctx
            .run_ui(egui::RawInput::default(), |ui| {
                let mut frame = Frame {
                    painter: ui.painter().clone(),
                    screen: ui.max_rect(),
                    bounds: ui.max_rect(),
                    letterbox: None,
                    theme,
                    fonts,
                    images,
                    scene: &scene,
                    base: Binder { game: scene.game, page: true, ..Binder::default() },
                    now: 0.0,
                    dt: 0.0,
                    ppp,
                    out: Output::default(),
                    hits: vec![],
                    row_hits: vec![],
                    rail_hits: vec![],
                    view_bg: None,
                    ts: 1.0,
                    frame: 0,
                    bar_buttons: None,
                    bar_drawn: false,
                };
                result = Some(f(r, &mut frame));
            })
            .textures_delta
            .clear();
        result.expect("the frame ran")
    }

    /// Load every font the theme and egui ask for, so no font arriving later lays a part out
    /// again while a test counts layouts.
    pub fn settle_fonts(&mut self) {
        for _ in 0..100_000 {
            self.fonts.ensure(&self.ctx, &[&self.theme]);
            self.ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
            if self.fonts.settled() {
                return;
            }
            give_way();
        }
        panic!("the fonts never arrived");
    }

    /// Draw until `done` holds, at most `frames` frames (pictures decode on other threads).
    pub fn draw_until(&mut self, size: Vec2, frames: usize, done: &dyn Fn(&Harness) -> bool) {
        for _ in 0..frames {
            self.draw(size);
            if done(self) {
                return;
            }
            give_way();
        }
        panic!("not done after {frames} frames");
    }
}

/// Between two tries of a wait for a font or a picture, which load on other threads: a sleep
/// and not a yield, so a busy machine can't use the tries up before that thread gets a turn.
pub(super) fn give_way() {
    std::thread::sleep(std::time::Duration::from_millis(1));
}

/// The filled rects a frame painted, in paint order.
pub(crate) fn filled(out: &egui::FullOutput) -> Vec<(Rect, Color32)> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) => Some((r.rect, r.fill)),
            _ => None,
        })
        .collect()
}

const PAGE: &str = "[[desktop.views.page.elements]]\n";

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

#[test]
fn a_parts_elements_fill_it_unless_they_set_a_size_or_alignment() {
    let src = format!(
        "{PAGE}type = \"rect\"\nid = \"fill\"\ncolor = \"#ff0000\"\n\
         {PAGE}type = \"rect\"\nid = \"corner\"\ncolor = \"#00ff00\"\nwidth = 100\nheight = 40\n\
         halign = \"right\"\nvalign = \"bottom\"\nmargin = [0, 0, 10, 20]\n\
         {PAGE}type = \"rect\"\nid = \"band\"\ncolor = \"#0000ff\"\nheight = 50\nvalign = \"top\"\n\
         {PAGE}type = \"rect\"\nid = \"middle\"\ncolor = \"#ffffff\"\nwidth = 60\nheight = 30\n\
         min = [80, 0]\nmax = [200, 20]\n"
    );
    let mut h = Harness::new(&src);
    for (w, ht) in [(1600.0, 900.0), (900.0, 600.0), (2000.0, 1100.0)] {
        let out = h.draw(vec2(w, ht));
        assert_eq!(rect_of("fill"), r(0.0, 0.0, w, ht));
        assert_eq!(rect_of("corner"), r(w - 110.0, ht - 60.0, 100.0, 40.0));
        assert_eq!(rect_of("band"), r(0.0, 0.0, w, 50.0));
        // `min` and `max` win over the size; a stretched element they stop is centred.
        assert_eq!(rect_of("middle"), r((w - 80.0) / 2.0, (ht - 20.0) / 2.0, 80.0, 20.0));
        let painted = filled(&out);
        let red = Color32::from_rgb(255, 0, 0);
        assert!(painted.contains(&(r(0.0, 0.0, w, ht), red)), "{painted:?}");
        assert!(painted.contains(&(r(w - 110.0, ht - 60.0, 100.0, 40.0), Color32::from_rgb(0, 255, 0))));
    }
}

#[test]
fn each_leaf_kind_takes_the_size_it_measures() {
    let top_left = "halign = \"left\"\nvalign = \"top\"\n";
    let src = format!(
        "{PAGE}type = \"text\"\nid = \"text\"\ntext = \"Hello\"\npadding = [4, 2, 30, 30]\n\
         style = {{ font_size = 20 }}\n{top_left}\
         {PAGE}type = \"datetime\"\nid = \"date\"\nvalue = \"Never\"\nstyle = {{ font_size = 20 }}\n{top_left}\
         {PAGE}type = \"rating\"\nid = \"stars\"\nheight = 16\n{top_left}\
         {PAGE}type = \"rating\"\nid = \"wide-stars\"\nwidth = 50\n{top_left}\
         {PAGE}type = \"rect\"\nid = \"rect\"\nwidth = 30\nheight = 10\n{top_left}\
         {PAGE}type = \"slot\"\nid = \"slot\"\nslot = \"play\"\nwidth = 120\nheight = 30\n{top_left}\
         {PAGE}type = \"badges\"\nid = \"badges\"\nwidth = 60\nheight = 20\n{top_left}\
         {PAGE}type = \"image\"\nid = \"nothing\"\npath = \"missing.png\"\n{top_left}"
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(1200.0, 800.0));
    let style = TextStyle::default();
    let measured = |text: &str| {
        let mut size = Vec2::ZERO;
        h.ctx
            .run_ui(egui::RawInput::default(), |ui| {
                size = layout(
                    ui.painter(),
                    text,
                    egui::FontFamily::Proportional,
                    20.0,
                    Color32::WHITE,
                    &style,
                    None,
                    Some(1),
                )
                .size();
            })
            .textures_delta
            .clear();
        size + vec2(0.5, 1.0 / 64.0)
    };
    let hello = measured("Hello");
    assert_eq!(
        rect_of("text").size(),
        hello + vec2(8.0, 4.0),
        "the left padding on both sides, the top above and below"
    );
    assert_eq!(rect_of("date").size(), measured("Never"), "a date is measured as the text it shows");
    assert_eq!(rect_of("stars").size(), vec2(80.0, 16.0));
    assert_eq!(rect_of("wide-stars").size(), vec2(50.0, 10.0));
    assert_eq!(rect_of("rect").size(), vec2(30.0, 10.0));
    assert_eq!(rect_of("slot").size(), vec2(120.0, 30.0));
    assert_eq!(rect_of("badges").size(), vec2(60.0, 20.0));
    assert_eq!(rect_of("nothing").size(), Vec2::ZERO, "a picture without a file has no size of its own");
}

#[test]
fn a_picture_showing_the_games_background_is_measured_by_that_picture() {
    let src = format!("{PAGE}type = \"image\"\nid = \"bg\"\npath = \"{{game.backdrop}}\"\n");
    let mut h = Harness::with_files(&src, &[("hero.png", 40, 20)]);
    // Without a picture it takes no space (`each_leaf_kind_takes_the_size_it_measures`).
    h.game.art.hero = Some(h.theme.dir().unwrap().join("hero.png"));
    h.draw_until(vec2(800.0, 400.0), 2_000, &|_| rect_of("bg").width() > 0.0);
}

#[test]
fn a_leaf_under_half_a_pixel_is_not_drawn() {
    let src = format!(
        "{PAGE}type = \"rect\"\nid = \"r\"\ncolor = \"#ff0000\"\n\
         {PAGE}type = \"rating\"\nid = \"stars\"\n\
         {PAGE}type = \"image\"\nid = \"i\"\npath = \"a.png\"\nwidth = 50\n"
    );
    let mut h = Harness::with_files(&src, &[("a.png", 10, 10)]);
    for height in [0.0, 0.25] {
        let out = h.draw(vec2(800.0, height));
        assert_eq!(rect_of("r").height(), height);
        assert!(out.shapes.iter().all(|s| !s.shape.visual_bounding_rect().any_nan()));
        assert!(filled(&out).is_empty(), "nothing is drawn in less than half a pixel");
        assert!(h.r.states.is_empty(), "the picture wasn't drawn either");
    }
}

#[test]
fn a_hairline_is_drawn_down_to_half_a_pixel() {
    let line =
        |h: f32| format!("type = \"rect\"\nid = \"line\"\ncolor = \"#ff0000\"\nheight = {h}\nvalign = \"top\"\n");
    let in_viewbox = format!(
        "{PAGE}type = \"box\"\nlayout = \"viewbox\"\n[[desktop.views.page.elements.children]]\ntype = \"box\"\n\
         width = 400\nheight = 200\n[[desktop.views.page.elements.children.children]]\n{}",
        line(1.0)
    );
    let drawn = |src: &str, ppp: f32, size: Vec2| {
        let mut h = Harness::new(src);
        h.ctx.set_pixels_per_point(ppp);
        // egui settles a new scale over its next frames.
        let mut out = h.draw(size);
        for _ in 0..3 {
            out = h.draw(size);
        }
        let red = filled(&out).into_iter().filter(|(_, c)| *c == Color32::RED).map(|(r, _)| r.height());
        (arranged("line").h, red.collect::<Vec<f32>>())
    };
    for (src, ppp, size, line_h, shows) in [
        (format!("{PAGE}{}", line(0.5)), 1.0, vec2(400.0, 200.0), 0.5, true),
        (format!("{PAGE}{}", line(0.99)), 1.0, vec2(400.0, 200.0), 0.99, true),
        (format!("{PAGE}{}", line(0.45)), 1.0, vec2(400.0, 200.0), 0.45, false),
        (format!("{PAGE}{}", line(0.25)), 2.0, vec2(400.0, 200.0), 0.25, true),
        (format!("{PAGE}{}", line(0.2)), 2.0, vec2(400.0, 200.0), 0.2, false),
        (in_viewbox.clone(), 1.0, vec2(396.0, 198.0), 0.99, true),
        (in_viewbox.clone(), 1.0, vec2(200.0, 100.0), 0.5, true),
        (in_viewbox.clone(), 1.0, vec2(196.0, 98.0), 0.49, false),
        (in_viewbox, 2.0, vec2(196.0, 98.0), 0.49, true),
    ] {
        let (laid_out, red) = drawn(&src, ppp, size);
        assert_eq!(laid_out, line_h, "{size:?} at {ppp}");
        assert_eq!(red, if shows { vec![line_h] } else { vec![] }, "{line_h} points at {ppp} pixels a point");
    }
}

/// The state keys of the two pictures in the box of `PICTURES`.
fn picture_keys(part: DeskPart) -> [usize; 2] {
    let b = child_key(part_key(part), 0);
    [child_key(b, 0), child_key(b, 1)]
}

const PICTURES: &str = "[[desktop.views.page.elements]]\ntype = \"box\"\nid = \"b\"\nlayout = \"overlay\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"image\"\nid = \"a\"\npath = \"a.png\"\nfade_ms = 300\n\
    width = 100\nheight = 50\nhalign = \"left\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"image\"\nid = \"b2\"\npath = \"b.png\"\nfade_ms = 300\n\
    width = 100\nheight = 50\nhalign = \"right\"\n";

#[test]
fn two_pictures_in_one_box_fade_on_their_own() {
    let mut h = Harness::with_files(PICTURES, &[("a.png", 40, 20), ("b.png", 20, 40)]);
    let keys = picture_keys(DeskPart::Page);
    let size = vec2(800.0, 400.0);
    let ready = |h: &Harness, k: usize| h.r.states.get(&(ViewKind::Games, k)).and_then(|s| s.fade.ready_at);
    h.draw_until(size, 100_000, &|h| keys.iter().all(|&k| ready(h, k).is_some()));
    let started = keys.map(|k| ready(&h, k).unwrap());
    let shown = |h: &Harness, k: usize| h.r.states[&(ViewKind::Games, k)].fade.cur.clone().unwrap();
    assert!(shown(&h, keys[0]).ends_with("a.png") && shown(&h, keys[1]).ends_with("b.png"));
    for _ in 0..40 {
        h.draw(size);
    }
    assert_eq!(keys.map(|k| ready(&h, k).unwrap()), started, "neither fade started again");
    assert!(!h.draw(size).viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero(), "both fades finished");
}

#[test]
fn a_part_and_a_controller_view_keep_their_own_states() {
    // Element 0 of the page, of the panel and of a controller view is a picture each.
    let src = "[[desktop.views.page.elements]]\ntype = \"image\"\npath = \"a.png\"\n\
               [[desktop.views.panel.elements]]\ntype = \"image\"\npath = \"b.png\"\n\
               [[games.elements]]\ntype = \"image\"\npath = \"c.png\"\nsize = [0.5, 0.5]\n";
    let mut h = Harness::with_files(src, &[("a.png", 40, 20), ("b.png", 20, 40), ("c.png", 30, 30)]);
    let size = vec2(800.0, 400.0);
    let games = h.r.prepare(&h.theme, ViewKind::Games, None, None).unwrap();
    let panel = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Panel), None, None).unwrap();
    for _ in 0..3 {
        h.draw(size);
        h.draw_view(size, &games, None, ViewKind::Games);
        h.draw_view(size, &panel, Some(DeskPart::Panel), ViewKind::Games);
    }
    let mut shown: Vec<String> =
        h.r.states
            .values()
            .filter_map(|s| s.fade.cur.as_ref())
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
    shown.sort();
    assert_eq!(shown, ["a.png", "b.png", "c.png"], "one state each, none shared");
    let desk: Vec<usize> = h.r.states.keys().map(|(_, k)| *k).filter(|k| *k != 0).collect();
    assert!(desk.iter().all(|k| k.leading_ones() >= 1), "a part's keys never meet a view's element index");
}

#[test]
fn boxes_32_deep_lay_out_on_a_small_stack() {
    // A file nests boxes at most 31 deep; the creator's model can go one further.
    let src = format!("{PAGE}type = \"rect\"\nid = \"leaf\"\ncolor = \"#ff0000\"\n");
    let mut file = ThemeFile::parse(&src).unwrap();
    let view = file.desktop.views.get_mut(DeskPart::Page).unwrap();
    let mut el = view.elements.remove(0);
    for _ in 0..32 {
        let common = Common { padding: Some(Box::new(Sides::all(1.0))), ..Common::default() };
        let keys = BoxKeys { layout: BoxLayout::Overlay, ..BoxKeys::default() };
        el = Element::Box { keys, common, children: vec![el] };
    }
    view.elements.push(el);
    let draw = move || {
        let mut h = Harness::from_file(file, &[]);
        let out = h.draw(vec2(400.0, 300.0));
        (rect_of("leaf"), filled(&out).len())
    };
    let small = std::thread::Builder::new().stack_size(256 * 1024).spawn(draw.clone()).unwrap().join().unwrap();
    assert_eq!(small, (r(32.0, 32.0, 336.0, 236.0), 1));
    assert_eq!(draw(), small);
}

#[test]
fn elements_of_a_box_paint_by_z_then_in_file_order() {
    let src = format!(
        "{PAGE}type = \"rect\"\ncolor = \"#010000\"\nz = 2\n\
         {PAGE}type = \"rect\"\ncolor = \"#020000\"\n\
         {PAGE}type = \"box\"\nlayout = \"overlay\"\nz = 1\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#030000\"\nz = 5\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#040000\"\n\
         {PAGE}type = \"rect\"\ncolor = \"#050000\"\n"
    );
    let mut h = Harness::new(&src);
    let reds: Vec<u8> = filled(&h.draw(vec2(100.0, 100.0))).iter().map(|(_, c)| c.r()).collect();
    assert_eq!(reds, [2, 5, 4, 3, 1]);
}

#[test]
fn kinds_a_part_doesnt_take_take_no_space_and_draw_nothing() {
    // The loader leaves such a part out, but the creator's model can hold one (a pasted
    // element) while it is open.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"overlay\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"#ff0000\"\n\
         [[games.elements]]\ntype = \"helpbar\"\nid = \"bar\"\n"
    );
    let mut file = ThemeFile::parse(&src).unwrap();
    let bar = file.games.elements[0].clone();
    if let Element::Box { children, .. } = &mut file.desktop.views.get_mut(DeskPart::Page).unwrap().elements[0] {
        children.insert(0, bar);
    }
    let mut h = Harness::from_file(file, &[]);
    let out = h.draw(vec2(100.0, 100.0));
    assert!(collapsed("bar"));
    assert_eq!(filled(&out).len(), 1, "only the rect is drawn");
}

/// A box of three rects (`a` 40 × 20, `b` 60 × 30, `c` 20 × 10) with `keys`, aligned left / top.
fn three(keys: &str, extra: [&str; 3]) -> String {
    let child = |id: &str, w: u32, h: u32, more: &str| {
        format!(
            "[[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"{id}\"\n\
             width = {w}\nheight = {h}\n{more}\n"
        )
    };
    format!(
        "{PAGE}type = \"box\"\nid = \"box\"\n{keys}\n{}{}{}",
        child("a", 40, 20, extra[0]),
        child("b", 60, 30, extra[1]),
        child("c", 20, 10, extra[2])
    )
}

#[test]
fn a_stack_lines_its_children_up_with_gaps() {
    let top_left = "halign = \"left\"\nvalign = \"top\"";
    let mut h = Harness::new(&three(&format!("layout = \"stack\"\ngap = 5\n{top_left}"), [top_left; 3]));
    h.draw(vec2(400.0, 300.0));
    assert_eq!(rect_of("a"), r(0.0, 0.0, 40.0, 20.0), "unset direction: down");
    assert_eq!(rect_of("b"), r(0.0, 25.0, 60.0, 30.0));
    assert_eq!(rect_of("c"), r(0.0, 60.0, 20.0, 10.0));
    assert_eq!(rect_of("box"), r(0.0, 0.0, 60.0, 70.0));
    let mut h =
        Harness::new(&three(&format!("layout = \"stack\"\ndirection = \"horizontal\"\ngap = 5\n{top_left}"), [""; 3]));
    h.draw(vec2(400.0, 300.0));
    assert_eq!(rect_of("a"), r(0.0, 5.0, 40.0, 20.0), "centred across, where a stretch stops");
    assert_eq!(rect_of("b"), r(45.0, 0.0, 60.0, 30.0));
    assert_eq!(rect_of("c"), r(110.0, 10.0, 20.0, 10.0));
}

#[test]
fn a_dock_pins_children_to_its_edges_and_fills_the_rest() {
    let size = vec2(400.0, 300.0);
    let dock = |a: &str, b: &str, c: &str| {
        let mut h = Harness::new(&three("layout = \"dock\"", [a, b, c]));
        h.draw(size);
        [rect_of("a"), rect_of("b"), rect_of("c")]
    };
    // Each edge, the last child filling what is left (each centred in its place, as its size
    // stops it stretching).
    let [a, b, c] = dock("dock = \"top\"", "dock = \"right\"", "dock = \"bottom\"");
    assert_eq!(a, r(180.0, 0.0, 40.0, 20.0));
    assert_eq!(b, r(340.0, 145.0, 60.0, 30.0));
    assert_eq!(c, r(160.0, 155.0, 20.0, 10.0), "the last fills what is left, whatever edge it names");
    let [a, b, c] = dock("dock = \"left\"", "dock = \"bottom\"", "dock = \"top\"");
    assert_eq!(a, r(0.0, 140.0, 40.0, 20.0));
    assert_eq!(b, r(190.0, 270.0, 60.0, 30.0));
    assert_eq!(c, r(210.0, 130.0, 20.0, 10.0));
    // `fill` is laid out last, wherever it is in the file; the others keep their edges.
    let [a, b, c] = dock("dock = \"fill\"", "dock = \"top\"", "dock = \"right\"");
    assert_eq!(b, r(170.0, 0.0, 60.0, 30.0));
    assert_eq!(c, r(380.0, 160.0, 20.0, 10.0));
    assert_eq!(a, r(170.0, 155.0, 40.0, 20.0));
    // A child that names no edge is pinned left.
    let [a, b, _] = dock("", "", "dock = \"fill\"");
    assert_eq!((a, b), (r(0.0, 140.0, 40.0, 20.0), r(40.0, 135.0, 60.0, 30.0)));
    // Of two `fill` children the last fills; the other is pinned left.
    let [a, _, c] = dock("dock = \"fill\"", "dock = \"top\"", "dock = \"fill\"");
    assert_eq!((a, c), (r(0.0, 140.0, 40.0, 20.0), r(210.0, 160.0, 20.0, 10.0)));
    // A last child that takes no space leaves the rest empty: the one before it keeps its edge.
    let [_, b, _] = dock("", "", "visible = false");
    assert_eq!(b, r(40.0, 135.0, 60.0, 30.0));
}

/// A child of the box above it in a test theme.
fn child(id: &str, keys: &str) -> String {
    format!("[[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"{id}\"\n{keys}\n")
}

#[test]
fn a_grid_sizes_fixed_automatic_and_shared_tracks_within_their_limits() {
    let src = format!(
        "{PAGE}type = \"box\"\nid = \"grid\"\nlayout = \"grid\"\nrow_sizes = [\"auto\", \"*\"]\n\
         column_sizes = [100, \"auto\", \"*\", {{ size = \"2*\", min = 150, max = 400 }}]\n{}{}{}{}{}{}",
        child("a", "width = 50\nheight = 20\ncell = [0, 1]\nhalign = \"left\"\nvalign = \"top\""),
        child("all", "cell = [1, 0, 1, 4]"),
        child("star", "cell = [0, 2]"),
        child("two", "cell = [0, 3]"),
        child("first", ""),
        child("past", "cell = [5, 9]"),
    );
    let mut h = Harness::new(&src);
    // (width, the "*" column's x and width, the "2*" column's x and width)
    for (w, star, two) in [
        (600.0, (150.0, 150.0), (300.0, 300.0)),
        (900.0, (150.0, 350.0), (500.0, 400.0)),
        (300.0, (150.0, 0.0), (150.0, 150.0)),
    ] {
        h.draw(vec2(w, 500.0));
        assert_eq!(rect_of("a"), r(100.0, 0.0, 50.0, 20.0), "{w}");
        assert_eq!(rect_of("all"), r(0.0, 20.0, w, 480.0), "a span takes every track it names");
        assert_eq!(
            rect_of("star"),
            r(star.0, 0.0, star.1, 20.0),
            "{w}: the rest after the fixed and automatic columns"
        );
        assert_eq!(rect_of("two"), r(two.0, 0.0, two.1, 20.0), "{w}: twice the share, within its limits");
        assert_eq!(rect_of("first"), r(0.0, 0.0, 100.0, 20.0), "no cell: the first row and column");
        assert_eq!(rect_of("past"), r(two.0, 20.0, two.1, 480.0), "a cell past the tracks: the last ones");
    }
}

#[test]
fn equal_shares_split_evenly() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"grid\"\ncolumn_sizes = [\"*\", \"*\", \"*\"]\n{}{}{}",
        child("a", "cell = [0, 0]"),
        child("b", "cell = [0, 1]"),
        child("c", "cell = [0, 2]"),
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(1000.0, 100.0));
    let w = ["a", "b", "c"].map(|id| arranged(id).w);
    assert_eq!((w[0], w[1]), (w[1], w[2]));
    assert!((w.iter().sum::<f32>() - 1000.0).abs() < 1e-3, "{w:?}");
}

#[test]
fn a_stretched_part_stopped_by_max_is_centred() {
    let src = format!("{PAGE}type = \"box\"\nid = \"b\"\nlayout = \"overlay\"\nmax = [200, 100]\n");
    let mut h = Harness::new(&src);
    h.draw(vec2(600.0, 400.0));
    assert_eq!(rect_of("b"), r(200.0, 150.0, 200.0, 100.0));
}

#[test]
fn a_wrap_starts_a_new_line_where_the_next_part_wont_fit() {
    let kids: String = (0..5).map(|i| child(&format!("k{i}"), "width = 60\nheight = 20")).collect();
    let src = format!("{PAGE}type = \"box\"\nlayout = \"wrap\"\ndirection = \"horizontal\"\ngap = 10\n{kids}");
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    assert_eq!(rect_of("k3"), r(210.0, 0.0, 60.0, 20.0));
    assert_eq!(rect_of("k4"), r(0.0, 30.0, 60.0, 20.0));
    h.draw(vec2(200.0, 200.0));
    assert_eq!(rect_of("k2"), r(140.0, 0.0, 60.0, 20.0));
    assert_eq!(rect_of("k3"), r(0.0, 30.0, 60.0, 20.0));
}

#[test]
fn a_canvas_places_its_parts_at_their_position_from_its_content_edge() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"canvas\"\npadding = 5\n{}{}",
        child("a", "pos = [10, 20]\nsize = [30, 40]"),
        child("b", "pos = [100, 0]\nsize = [30, 40]\nwidth = 70"),
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(400.0, 300.0));
    assert_eq!(rect_of("a"), r(15.0, 25.0, 30.0, 40.0));
    assert_eq!(rect_of("b"), r(105.0, 5.0, 70.0, 40.0), "`width` wins over `size`");
}

#[test]
fn a_viewbox_scales_its_part_and_its_text_to_fit() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"viewbox\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"inside\"\nlayout = \"overlay\"\n\
         width = 400\nheight = 200\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"Hi\"\n\
         style = {{ font_size = 20 }}\n"
    );
    let mut h = Harness::new(&src);
    let font = |out: &egui::FullOutput| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.size),
                _ => None,
            })
            .unwrap()
    };
    let out = h.draw(vec2(800.0, 800.0));
    assert_eq!(rect_of("inside"), r(0.0, 200.0, 800.0, 400.0));
    assert_eq!(font(&out), 40.0);
    let out = h.draw(vec2(400.0, 100.0));
    assert_eq!(rect_of("inside"), r(100.0, 0.0, 200.0, 100.0));
    assert_eq!(font(&out), 10.0);

    // A share anywhere in the part lays it out twice, and the text is still scaled once.
    let shared = format!(
        "{src}{PAGE}type = \"box\"\nlayout = \"grid\"\n\
         column_sizes = [{{ size = \"auto\", share = \"label\" }}, \"*\"]\n"
    );
    assert_eq!(font(&Harness::new(&shared).draw(vec2(800.0, 800.0))), 40.0);
}

fn rect_shapes(out: &egui::FullOutput) -> Vec<(&egui::epaint::RectShape, Rect)> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) => Some((r, s.clip_rect)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_viewbox_scales_the_look_of_a_box_in_it_as_it_scales_its_leaves() {
    // The viewbox's own border is drawn as written: the viewbox is not inside itself.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"viewbox\"\nborder_color = \"#0000ff\"\nborder_width = 3\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"inside\"\nlayout = \"overlay\"\n\
         width = 400\nheight = 200\nclip = true\nbackground = \"#102030\"\ncorner_radius = [10, 10, 10, 10]\n\
         border_color = \"#ffffff\"\nborder_width = 2\n\
         shadow = {{ color = \"#00000080\", blur = 12, offset = [4, 6], spread = 2 }}\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nid = \"leaf\"\ncolor = \"#ff0000\"\n\
         corner_radius = [10, 10, 10, 10]\nborder_color = \"#00ff00\"\nborder_width = 2\n"
    );
    let mut h = Harness::new(&src);
    for s in [1.0, 2.0, 4.0, 0.5] {
        let out = h.draw(vec2(400.0 * s + 6.0, 200.0 * s + 6.0));
        let inside = rect_of("inside");
        assert_eq!(inside, r(3.0, 3.0, 400.0 * s, 200.0 * s));
        let shapes = rect_shapes(&out);
        let find = |what: &str, pick: &dyn Fn(&egui::epaint::RectShape) -> bool| {
            shapes.iter().find(|(r, _)| pick(r)).unwrap_or_else(|| panic!("x{s}: no {what} in {shapes:?}")).0
        };
        let shadow = find("shadow", &|r| r.blur_width > 0.0);
        assert_eq!(shadow.blur_width, 12.0 * s, "x{s}");
        assert_eq!(shadow.rect, inside.translate(vec2(4.0, 6.0) * s).expand(2.0 * s), "x{s}: offset and spread");
        let corners = (10.0 * s) as u8;
        let fill = find("background", &|r| r.fill == Color32::from_rgb(16, 32, 48));
        assert_eq!((fill.rect, fill.corner_radius.nw), (inside, corners), "x{s}");
        let border = find("border", &|r| r.stroke.color == Color32::WHITE);
        assert_eq!((border.stroke.width, border.corner_radius.nw), (2.0 * s, corners), "x{s}");
        let leaf = find("leaf border", &|r| r.stroke.color == Color32::GREEN);
        assert_eq!((leaf.stroke.width, leaf.corner_radius.nw), (border.stroke.width, corners), "x{s}: as the box's");
        let viewbox = find("viewbox border", &|r| r.stroke.color == Color32::BLUE);
        assert_eq!(viewbox.stroke.width, 3.0, "x{s}");
        let (_, clip) = shapes.iter().find(|(r, _)| r.fill == Color32::RED).unwrap();
        assert_eq!(*clip, inside, "x{s}: cut to the box as scaled");
    }
}

#[test]
fn viewboxes_in_viewboxes_scale_a_box_look_by_both() {
    // The outer one scales its 200 x 100 box by 4, in which the inner one scales a 100 x 50 box
    // by 2; its sides of their own widths come out 8 times as wide.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"viewbox\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"viewbox\"\nwidth = 200\nheight = 100\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"box\"\nid = \"inside\"\nwidth = 100\n\
         height = 50\nborder_color = \"#00ff00\"\nborder_width = [1, 2, 3, 4]\n"
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(800.0, 400.0));
    assert_eq!(rect_of("inside"), r(0.0, 0.0, 800.0, 400.0));
    let strips: Vec<Rect> = filled(&out).into_iter().filter(|(_, c)| *c == Color32::GREEN).map(|(r, _)| r).collect();
    assert_eq!(
        strips,
        [r(0.0, 0.0, 8.0, 400.0), r(0.0, 0.0, 800.0, 16.0), r(776.0, 0.0, 24.0, 400.0), r(0.0, 368.0, 800.0, 32.0)]
    );
}

#[test]
fn a_size_names_a_palette_number_and_one_it_cant_read_is_automatic() {
    let src = format!(
        "[palette]\ngap = 48\n{PAGE}type = \"box\"\nlayout = \"stack\"\ndirection = \"horizontal\"\n\
         row_sizes = [\"@gap\"]\n{}{}{}{}",
        child("named", "width = \"@gap\"\nheight = \"@gap\"\nvalign = \"top\""),
        child("nope", "width = \"@nope\"\nheight = 10\nvalign = \"top\""),
        child("data", "width = \"{game.playtime}\"\nheight = 10\nvalign = \"top\""),
        child("odd", "width = \"3x\"\nheight = 10\nvalign = \"top\""),
    );
    let mut h = Harness::new(&src);
    h.game.playtime_secs = 3600;
    h.draw(vec2(400.0, 100.0));
    assert_eq!(rect_of("named").size(), vec2(48.0, 48.0));
    for id in ["nope", "data", "odd"] {
        assert_eq!(rect_of(id).size(), vec2(0.0, 10.0), "{id}: as wide as its content, as if unset");
    }
}

#[test]
fn a_track_size_names_a_palette_number() {
    let src = format!(
        "[palette]\nside = 120\n{PAGE}type = \"box\"\nlayout = \"grid\"\n\
         column_sizes = [\"@side\", \"@nope\", \"*\"]\n{}{}{}",
        child("a", "cell = [0, 0]"),
        child("b", "cell = [0, 1]\nwidth = 30"),
        child("c", "cell = [0, 2]"),
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(400.0, 100.0));
    assert_eq!(rect_of("a").width(), 120.0);
    assert_eq!(rect_of("b").min.x, 120.0);
    assert_eq!(rect_of("c"), r(150.0, 0.0, 250.0, 100.0), "the unknown name sized as `auto`");
}

/// Text is drawn in the theme's own font, and no other font is still on its way: the host's
/// symbol fonts load beside it, and each one arriving lays a part out once more.
fn theme_font_in_use(h: &Harness) -> bool {
    h.fonts.settled() && h.fonts.family(&h.theme, None) != egui::FontFamily::Proportional
}

/// The galley was cut short, with a "…".
fn cut(g: &egui::Galley) -> bool {
    g.rows.last().and_then(|r| r.glyphs.last()).is_some_and(|glyph| glyph.chr == '…')
}

#[test]
fn box_text_is_measured_as_it_is_drawn() {
    let texts: [(&str, &str); 7] = [
        ("Measured", ""),
        ("Spaced out", "style = { font_size = 20, letter_spacing = 0.15 }"),
        ("upper case", "style = { font_size = 20, case = \"upper\" }"),
        ("Centred", "style = { font_size = 20, align = \"center\" }"),
        ("Padded", "padding = [6.5, 4.25, 50, 50]"),
        ("A longer line of text that wraps onto a second line", "overflow = \"wrap\""),
        (
            "Cut after two lines, however long the text goes on and on and on and on and on and on, it stops there",
            "overflow = \"wrap\"\nmax_lines = 2",
        ),
    ];
    let mut src = format!(
        "[fonts]\nregular = \"builtin:titillium-web\"\n{PAGE}type = \"box\"\nlayout = \"grid\"\n\
         row_sizes = [\"*\", \"*\", \"*\", \"*\", \"*\", \"*\", \"*\"]\ncolumn_sizes = [\"*\", \"*\", \"*\"]\n"
    );
    for (row, (text, keys)) in texts.iter().enumerate() {
        let style = if keys.contains("style") { "" } else { "style = { font_size = 20 }" };
        for (col, place) in [(0, ""), (1, "halign = \"left\"\nvalign = \"top\"")] {
            src += &format!(
                "[[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{text}\"\ncell = [{row}, {col}]\n\
                 {keys}\n{style}\n{place}\n"
            );
        }
    }
    let mut h = Harness::new(&src);
    h.ctx.set_pixels_per_point(1.25);
    let size = vec2(1100.0, 900.0);
    h.draw_until(size, 100_000, &theme_font_in_use);
    h.r.arranged.clear();
    take_measured();
    let out = h.draw(size);
    let measured = take_measured();
    let drawn: Vec<Arc<egui::Galley>> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), 14);
    let family = h.fonts.family(&h.theme, None);
    let mut odd_sizes = 0;
    for g in &drawn {
        let font = &g.job.sections[0].format.font_id;
        assert_eq!(font.family, family, "drawn in the theme's font");
        let same = measured.iter().find(|m| m.job.text == g.job.text && m.job.sections[0].format.font_id == *font);
        let m = same.unwrap_or_else(|| {
            let all: Vec<_> = measured.iter().map(|m| (&m.job.text, &m.job.sections[0].format.font_id)).collect();
            panic!("{:?} {font:?} was never measured: {all:?}", g.job.text)
        });
        assert_eq!((m.size(), m.rows.len()), (g.size(), g.rows.len()), "{:?}", g.job.text);
        assert_eq!(cut(m), cut(g), "{:?}", g.job.text);
        odd_sizes += usize::from(g.size().x.fract() != 0.0);
    }
    assert!(odd_sizes > 0, "some texts are drawn at sizes between whole points");
    let upper = drawn.iter().find(|g| g.job.text == "UPPER CASE");
    assert!(upper.is_some(), "drawn in capitals");
    let short = drawn.iter().find(|g| g.job.text.starts_with("Cut after")).unwrap();
    assert_eq!((short.rows.len(), cut(short)), (2, true));
    let wrapped = drawn.iter().find(|g| g.job.text.starts_with("A longer")).unwrap();
    assert_eq!(wrapped.rows.len(), 2);
}

const PILLS: &str = "Alpha | Beta | Gamma";
const PILL_FILL: Color32 = Color32::from_rgb(0x20, 0x40, 0x60);

/// A `chips` text in table `table` (`"page.elements.children"`, say): pills on a background,
/// with padding inside each.
fn chips_in(table: &str, id: &str, text: &str, keys: &str) -> String {
    format!(
        "[[desktop.views.{table}]]\ntype = \"text\"\nid = \"{id}\"\nchips = true\ntext = \"{text}\"\n\
         background = \"#204060\"\npadding = [6, 3, 6, 3]\nstyle = {{ font_size = 20 }}\n{keys}\n"
    )
}

/// The pills a frame painted, left to right.
fn pills(out: &egui::FullOutput) -> Vec<Rect> {
    filled(out).into_iter().filter(|(_, c)| *c == PILL_FILL).map(|(r, _)| r).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_chips_text_takes_the_room_of_the_pills_it_draws() {
    let src = format!(
        "{PAGE}type = \"box\"\ndirection = \"horizontal\"\nhalign = \"left\"\nvalign = \"top\"\n{}{}",
        chips_in("page.elements.children", "chips", PILLS, ""),
        child("after", "width = 10\nheight = 10"),
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(800.0, 400.0));
    let p = pills(&out);
    assert_eq!(p.len(), 3, "every pill is drawn");
    let row = Rect::from_min_max(p[0].min, p[2].max);
    let chips = rect_of("chips");
    assert!(near(chips.left(), row.left()) && near(chips.width(), row.width()), "{chips:?} {row:?}");
    assert!(near(chips.height(), row.height()), "{chips:?} {row:?}");
    assert!(near(rect_of("after").left(), row.right()), "the next child starts where the last pill ends");
}

#[test]
fn a_chips_text_sizes_its_place_in_each_layout() {
    let kid = |id: &str, keys: &str| chips_in("page.elements.children", id, PILLS, keys);
    let mut h =
        Harness::new(&format!("{PAGE}type = \"box\"\nhalign = \"left\"\nvalign = \"top\"\n{}", kid("chips", "")));
    h.draw(vec2(800.0, 400.0));
    let [w, ht] = [arranged("chips").w, arranged("chips").h];
    let lay_out = |src: String| {
        Harness::new(&src).draw(vec2(800.0, 400.0));
    };

    lay_out(format!(
        "{PAGE}type = \"box\"\nlayout = \"grid\"\ncolumn_sizes = [\"auto\", \"*\"]\n{}{}",
        kid("chips", "cell = [0, 0]"),
        child("value", "cell = [0, 1]"),
    ));
    assert!(near(arranged("value").x, w), "an automatic column is as wide as the pills");

    let grid = |n: usize, first: String| {
        format!(
            "[[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"grid\"\nheight = 40\n\
             column_sizes = [{{ size = \"auto\", share = \"label\" }}, \"*\"]\n{first}\
             [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nid = \"value{n}\"\ncell = [0, 1]\n"
        )
    };
    let rect = "[[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nwidth = 10\n".to_string();
    lay_out(format!(
        "{PAGE}type = \"box\"\n{}{}",
        grid(1, chips_in("page.elements.children.children", "chips", PILLS, "")),
        grid(2, rect)
    ));
    assert!(near(arranged("value2").x, w), "a shared track takes the pills' width in the other grid too");

    let wrap = |width: f32| {
        lay_out(format!(
            "{PAGE}type = \"box\"\nlayout = \"wrap\"\ndirection = \"horizontal\"\nwidth = {width}\n\
             halign = \"left\"\nvalign = \"top\"\n{}{}",
            kid("chips", ""),
            child("next", "width = 30\nheight = 10"),
        ));
        rect_of("next").min
    };
    assert_eq!(wrap((w + 40.0).ceil()), pos2(w, 0.0), "room for both on one line");
    assert_eq!(wrap((w + 20.0).ceil()), pos2(0.0, ht), "the next one wraps");

    lay_out(format!(
        "{PAGE}type = \"box\"\nlayout = \"dock\"\n{}{}",
        kid("chips", "dock = \"left\""),
        child("rest", "dock = \"fill\""),
    ));
    assert!(near(arranged("rest").x, w), "a dock edge is as wide as the pills");

    lay_out(format!("{PAGE}type = \"box\"\nlayout = \"canvas\"\n{}", kid("chips", "pos = [5, 7]")));
    assert_eq!(rect_of("chips"), r(5.0, 7.0, w, ht), "a canvas without `size`");

    lay_out(format!(
        "{PAGE}type = \"scroll\"\ndirection = \"horizontal\"\nwidth = 50\nhalign = \"left\"\n{}",
        kid("chips", "halign = \"left\"")
    ));
    assert!(near(arranged("chips").w, w), "a horizontal scroll lays the pills out at full width");

    lay_out(format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n{}{}{}",
        child("first", "height = 10"),
        chips_in("page.elements.children", "empty", "{game.developer} | {game.publisher}", ""),
        child("last", "height = 10"),
    ));
    assert!(collapsed("empty"), "every part empty: no pills, no space");
    assert_eq!(rect_of("last").min.y, 10.0);
}

#[test]
fn a_chips_text_with_less_room_than_its_pills_draws_those_that_fit() {
    let mut h = Harness::new(&format!(
        "{PAGE}type = \"box\"\nhalign = \"left\"\nvalign = \"top\"\n{}",
        chips_in("page.elements.children", "chips", PILLS, "")
    ));
    h.draw(vec2(800.0, 400.0));
    let w = arranged("chips").w;
    assert!(w > 150.0);
    // A box 100 wide, its pills (those clipped too) and the box after the text.
    let narrow = |keys: &str, text_keys: &str| {
        let out = Harness::new(&format!(
            "{PAGE}type = \"box\"\nwidth = 100\nhalign = \"left\"\nvalign = \"top\"\n{keys}\n{}{}",
            chips_in("page.elements.children", "chips", PILLS, text_keys),
            child("after", "width = 10\nheight = 10"),
        ))
        .draw(vec2(800.0, 400.0));
        let clipped = out.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == PILL_FILL));
        (pills(&out), clipped.map(|s| s.clip_rect.right()).fold(f32::INFINITY, f32::min), rect_of("after").left())
    };

    for keys in ["direction = \"vertical\"", "layout = \"wrap\"", "layout = \"dock\"", "layout = \"grid\""] {
        let (p, _, _) = narrow(keys, "");
        assert!(near(rect_of("chips").width(), 100.0), "{keys}: as wide as the box");
        assert_eq!(p.len(), 1, "{keys}: only the pill that fits");
        assert!(p[0].right() <= 100.0, "{keys}");
    }

    let (p, clip, after) = narrow("direction = \"horizontal\"", "");
    assert!(near(rect_of("chips").width(), w), "a horizontal stack gives it its whole length, as a text");
    assert_eq!((p.len(), clip), (3, 800.0), "and it runs past the box");
    assert!(near(after, w));
    let (p, _, after) = narrow("direction = \"horizontal\"", "width = 100");
    assert_eq!((p.len(), after), (1, 100.0), "a width keeps it to the pills that fit");
    let (p, clip, _) = narrow("direction = \"horizontal\"\nclip = true", "");
    assert_eq!((p.len(), clip), (3, 100.0), "a clipping box cuts it at its edge");
}

#[test]
fn a_chips_text_in_a_viewbox_draws_every_pill_it_was_measured_with() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"viewbox\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"inside\"\nhalign = \"left\"\n{}",
        chips_in("page.elements.children.children", "chips", PILLS, "halign = \"left\""),
    );
    let mut h = Harness::new(&src);
    for size in [vec2(1600.0, 900.0), vec2(150.0, 100.0), vec2(333.0, 50.0)] {
        let out = h.draw(size);
        let p = pills(&out);
        assert_eq!(p.len(), 3, "{size:?}");
        let inside = rect_of("inside");
        assert!(p[2].max.x <= inside.max.x + 0.5, "{size:?}: {p:?} {inside:?}");
    }
}

#[test]
fn in_a_tile_a_chips_text_with_a_binding_is_as_tall_as_a_line() {
    let src = stacked(
        "tile",
        &[
            chips_in("tile.elements.children", "bound", "{game.genrelist}", ""),
            chips_in("tile.elements.children", "plain", PILLS, "halign = \"left\""),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    h.part = DeskPart::Tile;
    let out = h.draw(vec2(600.0, 300.0));
    let line = line_height(20.0, TextStyle::default().line_spacing.get()) + 1.0 / 64.0;
    assert_eq!(arranged("bound").h, line + 6.0, "one line and the padding above and below, whatever the game");
    let p = pills(&out);
    assert_eq!(p.len(), 3, "the game has no genres: only the text without a binding draws pills");
    let (plain, row) = (rect_of("plain"), Rect::from_min_max(p[0].min, p[2].max));
    assert!(near(plain.width(), row.width()) && near(plain.height(), row.height()), "{plain:?} {row:?}");
}

#[test]
fn a_chips_text_lays_its_part_out_again_when_its_pills_change() {
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n{}",
        chips_in("page.elements.children", "chips", "{game.genrelist} | {game.controllershort}", "halign = \"left\"")
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    let size = vec2(400.0, 300.0);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    assert!(collapsed("chips"), "no genres and no controller: no pills");
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0, "nothing changed");
    h.game.meta.genres = vec!["Puzzle".into()];
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1, "a pill came");
    let one = arranged("chips").w;
    h.game.meta.controller = Some(crate::model::ControllerSupport::Full);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1, "a pill with an icon came");
    assert!(arranged("chips").w > one);
}

#[test]
fn a_box_paints_its_shadow_background_and_border_then_its_children() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"overlay\"\nwidth = 200\nheight = 100\nhalign = \"left\"\nvalign = \"top\"\n\
         background = \"#102030\"\ncorner_radius = [8, 9, 10, 11]\nborder_color = \"#ffffff\"\nborder_width = 2\n\
         shadow = {{ color = \"#00000080\", blur = 12, offset = [3, 4], spread = 1 }}\n{}",
        child("inside", "color = \"#ff0000\"\nwidth = 20\nheight = 20")
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(400.0, 300.0));
    let rects: Vec<&egui::epaint::RectShape> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(rects.len(), 4, "{rects:?}");
    let corners = egui::CornerRadius { nw: 8, ne: 9, se: 10, sw: 11 };
    assert!(rects[0].blur_width > 0.0, "the shadow first");
    assert_eq!(rects[0].rect.center(), pos2(103.0, 54.0), "moved by its offset");
    assert_eq!(
        (rects[1].rect, rects[1].fill, rects[1].corner_radius),
        (r(0.0, 0.0, 200.0, 100.0), Color32::from_rgb(16, 32, 48), corners)
    );
    assert_eq!((rects[2].stroke.width, rects[2].stroke.color, rects[2].corner_radius), (2.0, Color32::WHITE, corners));
    assert_eq!(rects[3].fill, Color32::from_rgb(255, 0, 0), "then what is inside");
}

#[test]
fn a_box_with_sides_of_their_own_widths_draws_an_edge_strip_each() {
    let src = format!(
        "{PAGE}type = \"box\"\nwidth = 100\nheight = 50\nhalign = \"left\"\nvalign = \"top\"\n\
         border_color = \"#00ff00\"\nborder_width = [1, 2, 3, 4]\n\
         {PAGE}type = \"box\"\n\
         background = {{ angle = 90, stops = [[\"#000000\", 0], [\"#ff0000\", 0.5], [\"#ffffff\", 1]] }}\n"
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(400.0, 300.0));
    let green = Color32::from_rgb(0, 255, 0);
    let strips: Vec<Rect> = filled(&out).into_iter().filter(|(_, c)| *c == green).map(|(r, _)| r).collect();
    assert_eq!(
        strips,
        [r(0.0, 0.0, 1.0, 50.0), r(0.0, 0.0, 100.0, 2.0), r(97.0, 0.0, 3.0, 50.0), r(0.0, 46.0, 100.0, 4.0)]
    );
    assert!(out.shapes.iter().any(|s| matches!(s.shape, egui::Shape::Mesh(_))), "a gradient background");
}

#[test]
fn a_clipping_box_cuts_what_is_in_it_to_its_rect() {
    let boxed = |clip: bool| {
        format!(
            "{PAGE}type = \"box\"\nlayout = \"overlay\"\nclip = {clip}\nwidth = 100\nheight = 50\nhalign = \"left\"\n\
             valign = \"top\"\nmargin = [10, 10, 0, 0]\n{}",
            child("wide", "color = \"#ff0000\"\nwidth = 300\nheight = 30\nhalign = \"left\"")
        )
    };
    let clip_of = |src: &str| {
        let mut h = Harness::new(src);
        let out = h.draw(vec2(400.0, 300.0));
        let red = out.shapes.iter().find(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == Color32::RED));
        red.unwrap().clip_rect
    };
    assert_eq!(clip_of(&boxed(true)), r(10.0, 10.0, 100.0, 50.0));
    assert_eq!(clip_of(&boxed(false)), r(0.0, 0.0, 400.0, 300.0), "without clip it overflows its box");
}

#[test]
fn opacity_on_a_box_fades_it_and_everything_in_it() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"overlay\"\nopacity = 0.5\nbackground = \"#0000ff\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"overlay\"\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\ncolor = \"#ff0000\"\n\
         width = 10\nheight = 10\n"
    );
    let mut h = Harness::new(&src);
    let fills: Vec<Color32> = filled(&h.draw(vec2(100.0, 100.0))).into_iter().map(|(_, c)| c).collect();
    assert_eq!(fills, [Color32::BLUE.gamma_multiply(0.5), Color32::RED.gamma_multiply(0.5)]);
}

/// A down stack of `kids` (`child` texts), 4 apart.
fn stacked(table: &str, kids: &str) -> String {
    format!("[[desktop.views.{table}.elements]]\ntype = \"box\"\ngap = 4\nvalign = \"top\"\n{kids}")
}

#[test]
fn what_doesnt_show_takes_no_space_but_a_faded_out_element_does() {
    let kid = |id: &str, keys: &str| {
        format!("[[desktop.views.page.elements.children]]\nid = \"{id}\"\n{keys}\nheight = 20\n")
    };
    let src = stacked(
        "page",
        &[
            kid("first", "type = \"rect\""),
            kid("off", "type = \"rect\"\nvisible = false"),
            kid("unless", "type = \"rect\"\nvisible_if = \"{game.favorite}\""),
            kid("hidden", "type = \"rect\"\nhidden_if = \"{game.name}\""),
            kid("empty", "type = \"text\"\ntext = \"{game.developer}\""),
            kid("no-date", "type = \"datetime\"\nvalue = \"{game.lastplayedlabel}\""),
            kid("no-art", "type = \"image\"\npath = \"{art.logo}\""),
            kid("faded", "type = \"rect\"\nopacity = 0"),
            kid("reserved", "type = \"text\"\ntext = \"{game.developer}\"\nwidth = 50\nhalign = \"left\""),
            kid("last", "type = \"rect\""),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(300.0, 400.0));
    for gone in ["off", "unless", "hidden", "empty", "no-date", "no-art"] {
        assert!(collapsed(gone), "{gone}");
    }
    assert_eq!(rect_of("faded").min.y, 24.0, "right after the first: nothing between took space or a gap");
    assert_eq!(rect_of("reserved"), r(0.0, 48.0, 50.0, 20.0), "a reserved box keeps its space with nothing to show");
    assert_eq!(rect_of("last").min.y, 72.0);
    assert!(texts_drawn(&out).is_empty(), "the reserved box draws nothing");
}

#[test]
fn a_picture_with_a_stand_in_keeps_its_place_without_a_file() {
    let kid = |id: &str, keys: &str| {
        format!(
            "[[desktop.views.page.elements.children]]\nid = \"{id}\"\n{keys}\nheight = 20\n\
             type = \"image\"\npath = \"{{art.logo}}\"\n"
        )
    };
    let src = stacked(
        "page",
        &[
            kid("placeholder", "placeholder = true"),
            kid("fallback", "fallback_text = \"{game.name}\""),
            kid("blank", "fallback_text = \" \""),
            kid("unknown", "fallback_text = \"{game.developer}\""),
            child("last", ""),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert_eq!(rect_of("placeholder").min.y, 0.0);
    assert_eq!(rect_of("fallback").min.y, 24.0, "a fallback text shows in its place");
    assert!(collapsed("blank"), "a fallback text with nothing in it shows nothing");
    assert!(collapsed("unknown"), "nor does one that comes out empty for this game");
    assert_eq!(rect_of("last").min.y, 48.0);

    h.game.meta.developer = Some("A Studio".into());
    assert_eq!(layouts_in(|| drop(h.draw(vec2(300.0, 400.0)))), 1, "the text it comes out as is part of the key");
    assert_eq!(rect_of("unknown").min.y, 48.0);
    assert_eq!(rect_of("last").min.y, 72.0);
}

#[test]
fn a_placeholder_keeps_its_place_only_when_there_is_a_game_to_draw_it_for() {
    let src = stacked(
        "page",
        &[
            "[[desktop.views.page.elements.children]]\nid = \"art\"\nplaceholder = true\nheight = 20\n\
             type = \"image\"\npath = \"{art.logo}\"\n",
            &child("last", ""),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    let with_game = lay_out_page(&mut h, true);
    assert!(!collapsed("art"));
    let without = lay_out_page(&mut h, false);
    assert!(collapsed("art"), "with no game the placeholder draws nothing");
    assert_ne!(with_game, without, "whether it stands in is part of the key");
}

/// Lays the page out at 300 x 400 with the harness's game or with none, and gives its
/// arrangement key.
fn lay_out_page(h: &mut Harness, game: bool) -> u64 {
    let prepared = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    let size = vec2(300.0, 400.0);
    h.with_frame(1.0, &mut |r, f| {
        if !game {
            f.base.game = None;
        }
        r.arrange_part(f, &prepared.view, size, Build { part: DeskPart::Page, pointer: true, left: NODES });
        r.arrangement_key(f, &prepared.view, DeskPart::Page, size, true, &mut None).hash
    })
}

#[test]
fn a_stand_in_with_no_room_to_show_in_takes_no_space() {
    let art = |id: &str, keys: &str| {
        format!(
            "[[desktop.views.page.elements.children]]\nid = \"{id}\"\n{keys}\n\
             type = \"image\"\npath = \"{{art.logo}}\"\n"
        )
    };
    let src = stacked(
        "page",
        &[
            child("a", "height = 10"),
            art("placeholder", "placeholder = true"),
            art("fallback", "fallback_text = \"{game.name}\""),
            art("short", "fallback_text = \"{game.name}\"\nheight = 5"),
            art("both", "placeholder = true\nfallback_text = \"{game.name}\"\nheight = 5"),
            child("b", "height = 10"),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert!(collapsed("placeholder"), "with no size of its own a stack gives it no room");
    assert!(collapsed("fallback"));
    assert!(collapsed("short"), "a fallback text needs 8 points");
    assert_eq!(rect_of("both"), r(0.0, 14.0, 300.0, 5.0), "a placeholder shows in 5");
    assert_eq!(rect_of("b").min.y, 23.0, "the gaps close up with them");

    // The rest of a dock is room enough.
    let mut h = Harness::new(&format!(
        "{PAGE}type = \"box\"\nlayout = \"dock\"\n{}{}",
        child("a", "dock = \"top\"\nheight = 10"),
        art("fallback", "fallback_text = \"{game.name}\"")
    ));
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert_eq!(rect_of("fallback"), r(0.0, 10.0, 300.0, 390.0));

    // In a canvas its `size` is its room, and the whole part is when it sits in the part itself.
    let mut h = Harness::new(&format!(
        "{PAGE}type = \"box\"\nlayout = \"canvas\"\n{}{}",
        art("thin", "fallback_text = \"{game.name}\"\nsize = [5, 30]"),
        art("fallback", "fallback_text = \"{game.name}\"\npos = [0, 40]\nsize = [50, 30]")
    ));
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert!(collapsed("thin"));
    assert_eq!(rect_of("fallback"), r(0.0, 40.0, 50.0, 30.0));
    let own = "[[desktop.views.page.elements]]\nid = \"own\"\ntype = \"image\"\npath = \"{art.logo}\"\n\
               fallback_text = \"{game.name}\"\n";
    let mut h = Harness::new(own);
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert_eq!(rect_of("own"), r(0.0, 0.0, 300.0, 400.0));
    h.draw(vec2(300.0, 5.0));
    assert!(collapsed("own"));

    // A stack that runs across gives it no width, whatever its height.
    let mut h = Harness::new(&format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\ndirection = \"horizontal\"\n{}",
        art("fallback", "fallback_text = \"{game.name}\"\nheight = 20")
    ));
    h.settle_fonts();
    h.draw(vec2(300.0, 400.0));
    assert!(collapsed("fallback"));

    // Without a game only the fallback text stands in, and it needs more room.
    let mut h =
        Harness::new(&stacked("page", &art("both", "placeholder = true\nfallback_text = \"No logo\"\nheight = 5")));
    h.settle_fonts();
    let with_game = lay_out_page(&mut h, true);
    assert!(!collapsed("both"));
    let without = lay_out_page(&mut h, false);
    assert!(collapsed("both"));
    assert_ne!(with_game, without, "the room it needs is part of the key");
}

#[test]
fn a_stand_in_is_drawn_wherever_it_sits_with_its_room_and_nowhere_without() {
    // A rect keeps two corners, and at many of these places the side between them comes out a
    // rounding step off the size the picture was laid out at.
    let viewbox = format!("{PAGE}type = \"box\"\nlayout = \"viewbox\"\nhalign = \"left\"\nvalign = \"top\"\n");
    let cases = [
        ("fallback_text = \"{game.name}\"", 8.0, ["7.9999995", "8", "8.000001"]),
        ("placeholder = true", 2.0, ["1.9999999", "2", "2.0000002"]),
    ];
    for (stand_in, room, sizes) in cases {
        let art =
            |depth, keys: &str| at(depth, "image", "pic", &format!("path = \"{{art.logo}}\"\n{stand_in}\n{keys}"));
        let mut shapes = vec![];
        for size in sizes {
            shapes.push((size, art(0, &format!("height = {size}\nvalign = \"top\""))));
            shapes.push((size, art(0, &format!("width = {size}\nhalign = \"left\""))));
            let corner = "halign = \"left\"\nvalign = \"top\"";
            shapes.push((size, art(0, &format!("width = {size}\nheight = {size}\n{corner}"))));
        }
        // Scaled to twice its size, which is the room it then has.
        let half = art(1, &format!("width = {0}\nheight = {0}", room / 2.0));
        shapes.push((sizes[1], format!("{viewbox}width = {room}\nheight = {room}\n{half}")));
        for (size, src) in shapes {
            let size: f32 = size.parse().unwrap();
            let mut h = Harness::new(&src);
            h.settle_fonts();
            let made = layouts_in(|| {
                for i in 0..1300 {
                    let at = i as f32 * 0.1;
                    h.corner = vec2(at, at);
                    let out = h.draw(vec2(600.0, 600.0));
                    let pic = arranged("pic");
                    assert!(collapsed("pic") || pic.w.min(pic.h) == size, "{pic:?}: {src}");
                    let drawn = out.shapes.iter().any(|s| !matches!(s.shape, egui::Shape::Noop));
                    assert_eq!(drawn, size >= room, "at {at}: {src}");
                }
            });
            assert_eq!(made, 1, "where a part is drawn is no part of its arrangement");
        }
    }
}

/// An element of `kind`, `depth` boxes down in the page.
fn at(depth: usize, kind: &str, id: &str, keys: &str) -> String {
    format!("[[desktop.views.page.elements{}]]\ntype = \"{kind}\"\nid = \"{id}\"\n{keys}\n", ".children".repeat(depth))
}

/// A picture with no file and a fallback text, `depth` boxes down in the page.
fn stand_in(depth: usize, id: &str, keys: &str) -> String {
    at(depth, "image", id, &format!("path = \"{{art.logo}}\"\nfallback_text = \"{{game.name}}\"\n{keys}"))
}

/// A page of `kids` and a text in a down stack.
fn down(kids: &str) -> Harness {
    let text = at(1, "text", "counted", "text = \"Counted\"");
    let mut h = Harness::new(&format!("{PAGE}type = \"box\"\nvalign = \"top\"\n{kids}{text}"));
    h.settle_fonts();
    h
}

/// Draws the page at 300 x 400: the frame, and how many times it was laid out to draw it (the
/// text of `down` is measured once each time).
fn draw_counted(h: &mut Harness) -> (egui::FullOutput, usize) {
    take_measured();
    let out = h.draw(vec2(300.0, 400.0));
    (out, take_measured().len())
}

#[test]
fn stand_ins_close_up_until_each_one_left_has_room() {
    // `tall` has no width in a row, so it closes up; the row was as tall as it, and `wide`,
    // stretched to that height, is then left with the 5 of `c`.
    let tall = |depth| stand_in(depth, "tall", "height = 20");
    let wide = stand_in(2, "wide", "width = 100");
    let c = at(2, "rect", "c", "width = 10\nheight = 5");
    let across = "direction = \"horizontal\"";
    let rows = [
        ("a row", [at(1, "box", "row", across), tall(2), wide.clone(), c.clone()].concat(), 3),
        (
            "a wrap",
            [at(1, "box", "row", &format!("layout = \"wrap\"\n{across}")), tall(2), wide.clone(), c.clone()].concat(),
            2,
        ),
        (
            "a picture in a box of its own",
            [at(1, "box", "row", across), at(2, "box", "own", ""), tall(3), wide.clone(), c.clone()].concat(),
            3,
        ),
        (
            "a hidden neighbour",
            [at(1, "box", "row", across), at(2, "rect", "tall", "height = 20\nvisible = false"), wide, c].concat(),
            2,
        ),
    ];
    for (what, row, layouts) in rows {
        let mut h = down(&[row, at(1, "rect", "below", "height = 10")].concat());
        let (out, counted) = draw_counted(&mut h);
        assert!(collapsed("tall") && collapsed("wide"), "{what}");
        assert_eq!(rect_of("c").min.x, 0.0, "{what}: no hole where they were");
        assert_eq!(rect_of("below").min.y, 5.0, "{what}: the row is as tall as what is left in it");
        assert_eq!(texts_drawn(&out), ["Counted"], "{what}");
        assert_eq!(counted, layouts, "{what}: laid out once more for each round that took a picture out");
        assert_eq!(draw_counted(&mut h).1, 0, "{what}: a still frame lays nothing out");
    }

    // The same in a scroll box, and in every copy of a repeated row.
    let row = |keys: &str| [at(2, "box", "row", keys), stand_in(3, "tall", "height = 20")].concat();
    let rest = [stand_in(3, "wide", "width = 100"), at(3, "rect", "c", "width = 10\nheight = 5")].concat();
    draw_counted(&mut down(&[at(1, "scroll", "scroll", ""), row(across), rest.clone()].concat()));
    assert!(collapsed("tall") && collapsed("wide"));
    assert_eq!(rect_of("scroll").height(), 5.0);
    force_copies(3);
    let repeated = row(&format!("{across}\nrepeat = \"{{game.name}}\""));
    draw_counted(&mut down(&[at(1, "box", "outer", ""), repeated, rest].concat()));
    assert_eq!((count_of("tall"), count_of("wide")), (0, 0));
    assert_eq!(all_of("c").iter().map(|r| r.x).collect::<Vec<_>>(), [0.0, 10.0, 20.0]);
}

/// A grid of `n` pictures that each get their room from the one before: the odd ones have a
/// height and the column of the one before, the even ones a width and the row of the one
/// before, and the first has no width at all.
fn chained(n: usize) -> String {
    let auto = |tracks: usize| vec!["\"auto\""; tracks].join(", ");
    let keys = format!("layout = \"grid\"\nrow_sizes = [{}]\ncolumn_sizes = [{}]", auto(n / 2 + 1), auto(n / 2 + 2));
    let link = |i: usize| {
        let (side, column) = if i.is_multiple_of(2) { ("height", i / 2) } else { ("width", i / 2 + 1) };
        stand_in(2, &format!("p{}", i + 1), &format!("{side} = 20\ncell = [{}, {column}]", i / 2))
    };
    [at(1, "box", "grid", &keys), (0..n).map(link).collect()].concat()
}

#[test]
fn a_chain_of_stand_ins_closes_up_a_round_each_and_at_most_eight() {
    let (out, counted) = draw_counted(&mut down(&chained(3)));
    assert!((1..=3).all(|i| collapsed(&format!("p{i}"))));
    assert_eq!(rect_of("grid").height(), 0.0);
    assert_eq!((texts_drawn(&out), counted), (vec!["Counted".to_string()], 4));

    let mut h = down(&chained(CLOSE_UPS + 4));
    let (out, counted) = draw_counted(&mut h);
    assert_eq!(counted, 1 + CLOSE_UPS, "a longer chain is left as it is after eight rounds");
    assert!((1..=CLOSE_UPS).all(|i| collapsed(&format!("p{i}"))));
    assert_eq!(
        arranged(&format!("p{}", CLOSE_UPS + 1)),
        engine::Rect::new(0.0, 0.0, 0.0, 20.0),
        "still in, and still short"
    );
    assert_eq!(texts_drawn(&out).len(), 4, "the three after it have their room and show");
    assert_eq!(draw_counted(&mut h).1, 0);
}

#[test]
fn a_stand_in_taken_out_stays_out_though_the_others_going_leaves_it_room() {
    // The top row is 395 tall while `tall` is in it, which leaves `rest` 5; `tall` has no width.
    // Both are short of room in the same round and both go.
    let mut h = Harness::new(
        &[
            format!("{PAGE}type = \"box\"\nlayout = \"dock\"\n"),
            at(1, "box", "row", "direction = \"horizontal\"\ndock = \"top\""),
            stand_in(2, "tall", "height = 395"),
            at(2, "rect", "c", "width = 10\nheight = 5"),
            stand_in(1, "rest", "dock = \"fill\""),
        ]
        .concat(),
    );
    h.settle_fonts();
    let out = h.draw(vec2(300.0, 400.0));
    assert!(collapsed("tall") && collapsed("rest"));
    assert_eq!(rect_of("row"), r(0.0, 0.0, 300.0, 5.0));
    assert!(texts_drawn(&out).is_empty());
}

/// The texts a frame drew.
fn texts_drawn(out: &egui::FullOutput) -> Vec<String> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn in_a_tile_hidden_and_empty_elements_keep_their_space() {
    let kid = |id: &str, keys: &str| format!("[[desktop.views.tile.elements.children]]\nid = \"{id}\"\n{keys}\n");
    let src = stacked(
        "tile",
        &[
            kid("star", "type = \"rect\"\nheight = 20\nvisible_if = \"{game.favorite}\"\ncolor = \"#ffff00\""),
            kid("off", "type = \"rect\"\nheight = 20\nvisible = false"),
            kid("dev", "type = \"text\"\ntext = \"{game.developer}\"\nstyle = { font_size = 20 }"),
            kid("logo", "type = \"image\"\npath = \"{art.logo}\""),
            kid("last", "type = \"rect\"\nheight = 20"),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    h.part = DeskPart::Tile;
    let out = h.draw(vec2(200.0, 300.0));
    assert!(collapsed("off"), "`visible = false` isn't data: it still takes the element out");
    assert_eq!(rect_of("star"), r(0.0, 0.0, 200.0, 20.0), "kept, though the game isn't a favourite");
    assert!(!filled(&out).iter().any(|(_, c)| *c == Color32::from_rgb(255, 255, 0)), "and not drawn");
    let line = line_height(20.0, TextStyle::default().line_spacing.get()) + 1.0 / 64.0;
    assert_eq!(arranged("dev").h, line, "as tall as one line, though the game has no developer");
    assert_eq!(rect_of("logo").height(), 0.0, "a picture takes only the room it is given");
    assert_eq!(arranged("last").y, 24.0 + line + 4.0 + 4.0);
}

/// A grid box of a label (`w` wide) and a value, its first column `first`.
fn fact(id: &str, first: &str, w: u32) -> String {
    format!(
        "[[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"grid\"\nheight = 20\n\
         column_sizes = [{first}, \"*\"]\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nwidth = {w}\ncell = [0, 0]\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nid = \"{id}\"\ncell = [0, 1]\n"
    )
}

/// Where the value of each fact starts.
fn values_at(src: &str, ids: &[&str]) -> Vec<f32> {
    let mut h = Harness::new(src);
    h.draw(vec2(400.0, 300.0));
    ids.iter().map(|id| rect_of(id).min.x).collect()
}

#[test]
fn grid_tracks_that_share_a_name_line_up() {
    let label = "{ size = \"auto\", share = \"label\" }";
    let facts = [fact("a", label, 40), fact("b", label, 80), fact("c", label, 60)].concat();
    let src = format!("{PAGE}type = \"box\"\n{facts}");
    assert_eq!(values_at(&src, &["a", "b", "c"]), [80.0, 80.0, 80.0], "every label column as wide as the widest");
    let unshared = [fact("a", "\"auto\"", 40), fact("b", "\"auto\"", 80)].concat();
    assert_eq!(values_at(&format!("{PAGE}type = \"box\"\n{unshared}"), &["a", "b"]), [40.0, 80.0]);
    let alone = fact("a", label, 40);
    assert_eq!(
        values_at(&format!("{PAGE}type = \"box\"\n{alone}"), &["a"]),
        [40.0],
        "a share in one grid changes nothing"
    );
}

#[test]
fn a_shared_track_may_be_a_share_of_the_room_or_held_by_a_max() {
    // A "*" column of half the width and an automatic one line up at the wider: half.
    let facts = [
        fact("a", "{ size = \"*\", share = \"s\" }", 10),
        fact("b", "{ size = \"auto\", share = \"s\" }", 40),
        fact("c", "{ size = \"auto\", share = \"s\", max = 50 }", 40),
    ]
    .concat();
    let src = format!("{PAGE}type = \"box\"\n{facts}");
    assert_eq!(values_at(&src, &["a", "b", "c"]), [200.0, 200.0, 200.0], "a `max` below the shared width gives way");
}

#[test]
fn a_picture_that_closes_up_no_longer_widens_a_shared_track() {
    let label = "{ size = \"auto\", share = \"label\" }";
    let grid = |id: &str, kids: [String; 2]| {
        let keys = format!("layout = \"grid\"\nrow_sizes = [\"auto\"]\ncolumn_sizes = [{label}, \"*\"]");
        [at(1, "box", id, &keys), kids.concat()].concat()
    };
    let name = |w: u32| at(2, "rect", "name", &format!("width = {w}\nheight = 5"));
    let value = |id: &str| at(2, "rect", id, "height = 5\ncell = [0, 1]");
    let values = || [rect_of("va").min.x, rect_of("vb").min.x];

    // In a row 5 tall `art` has no room, and the 40 of the other grid's label is the widest left.
    let pair = [grid("a", [stand_in(2, "art", "width = 200"), value("va")]), grid("b", [name(40), value("vb")])];
    let (_, counted) = draw_counted(&mut down(&pair.concat()));
    assert!(collapsed("art"));
    assert_eq!(values(), [40.0, 40.0]);
    assert_eq!(counted, 4, "two layouts with a share, and two more after the picture went");

    // A share gives a picture room that its own grid doesn't: the other label's 40.
    let pair = [grid("a", [stand_in(2, "art", "height = 20"), value("va")]), grid("b", [name(40), value("vb")])];
    let (out, _) = draw_counted(&mut down(&pair.concat()));
    assert_eq!(rect_of("art"), r(0.0, 0.0, 40.0, 20.0));
    assert_eq!((values(), texts_drawn(&out).len()), ([40.0, 40.0], 2));

    // Unless that room came from a picture that closes up: then both go, a round apart.
    let pair = [
        grid("a", [stand_in(2, "wide", "width = 200"), value("va")]),
        grid("b", [stand_in(2, "art", "height = 20"), value("vb")]),
    ];
    let (_, counted) = draw_counted(&mut down(&pair.concat()));
    assert!(collapsed("wide") && collapsed("art"));
    assert_eq!((values(), counted), ([0.0, 0.0], 6));

    // Lining up can take a picture's room away: the other label leaves this value column 5.
    let art = stand_in(2, "art", "height = 20\ncell = [0, 1]");
    let pair = [grid("a", [name(10), art]), grid("b", [name(295), value("vb")])];
    draw_counted(&mut down(&pair.concat()));
    assert!(collapsed("art"));
    assert_eq!((rect_of("a").height(), rect_of("vb").min.x), (5.0, 295.0));

    // Rows share as columns do.
    let grid = |id: &str, kid: String| {
        let keys = "layout = \"grid\"\nrow_sizes = [{ size = \"auto\", share = \"row\" }]\ncolumn_sizes = [\"auto\"]";
        [at(1, "box", id, keys), kid].concat()
    };
    let pair =
        [grid("a", stand_in(2, "art", "height = 200")), grid("b", at(2, "rect", "low", "width = 10\nheight = 10"))];
    draw_counted(&mut down(&pair.concat()));
    assert!(collapsed("art"), "an automatic column gives it no width");
    assert_eq!([rect_of("a").height(), rect_of("b").height()], [10.0, 10.0]);
}

/// Every arranged node with `id`, in tree order.
fn all_of(id: &str) -> Vec<engine::Rect> {
    ARRANGED.with(|a| a.borrow().iter().filter(|(i, ..)| i == id).map(|(_, r, _)| *r).collect())
}

#[test]
fn a_repeated_wrap_box_wraps_its_copies() {
    force_copies(12);
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"wrap\"\ndirection = \"horizontal\"\nrepeat = \"{{game.genres}}\"\n{}",
        child("chip", "width = 50\nheight = 20")
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    let chips = all_of("chip");
    assert_eq!(chips.len(), 12);
    assert_eq!((chips[5].x, chips[5].y, chips[6].x, chips[6].y), (250.0, 0.0, 0.0, 20.0), "six to a line");
    h.draw(vec2(220.0, 200.0));
    let chips = all_of("chip");
    assert_eq!((chips[4].y, chips[3].x), (20.0, 150.0), "four to a line");
}

#[test]
fn each_copy_keeps_its_own_state() {
    force_copies(2);
    let src = PICTURES.replace("id = \"b\"\nlayout = \"overlay\"", "id = \"b\"\nlayout = \"overlay\"\nrepeat = \"x\"");
    let mut h = Harness::with_files(&src, &[("a.png", 40, 20), ("b.png", 20, 40)]);
    let b = child_key(part_key(DeskPart::Page), 0);
    let keys = [child_key(child_key(b, 0), 0), child_key(child_key(b, 1), 0)];
    let ready = |h: &Harness, k: usize| h.r.states.get(&(ViewKind::Games, k)).and_then(|s| s.fade.ready_at);
    h.draw_until(vec2(800.0, 400.0), 100_000, &|h| keys.iter().all(|&k| ready(h, k).is_some()));
    assert_eq!(h.r.states.len(), 4, "two pictures in each of two copies");
}

#[test]
fn a_repeated_box_lays_out_at_most_500_copies_and_a_part_5000_elements() {
    force_copies(600);
    let src = format!("{PAGE}type = \"box\"\nrepeat = \"x\"\n{}", child("k", "height = 1"));
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    assert_eq!(count_of("k"), 500);
    // A repeat in a repeat: 500 copies of a box of 500 copies stop at 5,000 elements.
    let src = format!(
        "{PAGE}type = \"box\"\nrepeat = \"x\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"inner\"\nrepeat = \"x\"\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nid = \"k\"\n"
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    let laid_out = ARRANGED.with(|a| a.borrow().len());
    assert_eq!((count_of("inner"), count_of("k")), (10, 4_989), "{laid_out}");
}

#[test]
fn an_empty_repeat_value_lays_out_no_copies() {
    let src = format!("{PAGE}type = \"box\"\nrepeat = \"{{game.developer}}\"\n{}", child("k", "height = 10"));
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    assert_eq!(count_of("k"), 0);
    h.game.meta.developer = Some("Maddy".into());
    h.draw(vec2(300.0, 200.0));
    assert_eq!(count_of("k"), 1, "a text value is one item");
}

#[test]
fn order_lays_the_children_it_names_out_first() {
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\norder = \"{{game.name}}\"\n{}{}{}",
        child("a", "height = 10\ncolor = \"#010000\""),
        child("b", "height = 10\ncolor = \"#020000\""),
        child("Celeste", "height = 10\ncolor = \"#030000\""),
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(300.0, 200.0));
    assert_eq!([rect_of("Celeste").min.y, rect_of("a").min.y, rect_of("b").min.y], [0.0, 10.0, 20.0]);
    let reds: Vec<u8> = filled(&out).iter().map(|(_, c)| c.r()).collect();
    assert_eq!(reds, [1, 2, 3], "painted in file order still");
}

#[test]
fn in_a_tile_repeat_and_order_follow_no_data() {
    force_copies(3);
    let src = concat!(
        "[[desktop.views.tile.elements]]\ntype = \"box\"\nid = \"list\"\nrepeat = \"x\"\nheight = 40\n",
        "order = \"b\"\n[[desktop.views.tile.elements.children]]\ntype = \"rect\"\nid = \"k\"\n",
        "[[desktop.views.tile.elements]]\ntype = \"box\"\nvalign = \"bottom\"\norder = \"b\"\n",
        "[[desktop.views.tile.elements.children]]\ntype = \"rect\"\nid = \"a\"\nheight = 10\n",
        "[[desktop.views.tile.elements.children]]\ntype = \"rect\"\nid = \"b\"\nheight = 10\n"
    );
    let mut h = Harness::new(src);
    h.part = DeskPart::Tile;
    h.draw(vec2(300.0, 200.0));
    assert_eq!((count_of("k"), rect_of("list").height()), (0, 40.0), "no copies, its own rect kept");
    assert!(rect_of("a").min.y < rect_of("b").min.y, "file order");
}

#[test]
fn a_scroll_box_lays_its_content_out_at_full_length_and_cuts_it_to_its_rect() {
    let rows: String = (0..20).map(|i| child(&format!("row{i}"), "height = 30\ncolor = \"#ff0000\"")).collect();
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"dock\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"side\"\ndock = \"right\"\nwidth = 50\n\
         color = \"#00ff00\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"scroll\"\nid = \"list\"\ngap = 2\n{}",
        rows.replace("elements.children]]", "elements.children.children]]")
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(300.0, 200.0));
    assert_eq!(rect_of("list"), r(0.0, 0.0, 250.0, 200.0));
    assert_eq!(rect_of("row19"), r(0.0, 19.0 * 32.0, 250.0, 30.0), "laid out at its full length");
    assert_eq!(rect_of("side"), r(250.0, 0.0, 50.0, 200.0), "its neighbour is unaffected");
    let clips: Vec<Rect> = out
        .shapes
        .iter()
        .filter(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == Color32::RED))
        .map(|s| s.clip_rect)
        .collect();
    assert_eq!(clips.len(), 20);
    assert!(clips.iter().all(|c| *c == r(0.0, 0.0, 250.0, 200.0)), "cut to the scroll box");
}

#[test]
fn a_horizontal_scroll_box_lays_its_content_out_at_full_width() {
    let cols: String = (0..20).map(|i| child(&format!("col{i}"), "width = 30")).collect();
    let src = format!(
        "{PAGE}type = \"scroll\"\nid = \"strip\"\ndirection = \"horizontal\"\n\
         gap = 2\nheight = 100\nvalign = \"top\"\n{cols}"
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(300.0, 200.0));
    assert_eq!(rect_of("strip"), r(0.0, 0.0, 300.0, 100.0));
    assert_eq!(rect_of("col19"), r(19.0 * 32.0, 0.0, 30.0, 100.0), "laid out at its full width");
}

#[test]
fn a_scroll_box_ends_where_its_content_does_along_its_direction() {
    // An overlay's part pinned to the far end sits at the end of the content, not of the box.
    let overlay = |scroll: &str, long: &str, end: &str| {
        let src = format!(
            "{PAGE}type = \"scroll\"\nlayout = \"overlay\"\n{scroll}\n{}{}",
            child("long", long),
            child("end", end)
        );
        Harness::new(&src).draw(vec2(300.0, 200.0));
        rect_of("end")
    };
    let across = overlay(
        "direction = \"horizontal\"\nheight = 50\nvalign = \"bottom\"",
        "width = 600\nhalign = \"left\"",
        "width = 30\nhalign = \"right\"",
    );
    assert_eq!(across, r(570.0, 150.0, 30.0, 50.0));
    let down =
        overlay("width = 50\nhalign = \"right\"", "height = 600\nvalign = \"top\"", "height = 30\nvalign = \"bottom\"");
    assert_eq!(down, r(250.0, 570.0, 50.0, 30.0));
}

#[test]
fn a_part_is_drawn_with_the_desktops_options_not_the_controllers() {
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{{game.name}}\"\n\
         style = {{ font_size = 20 }}\n\
         [[desktop.views.page.elements.children]]\ntype = \"datetime\"\nclock = true\nstyle = {{ font_size = 20 }}\n\
         [[desktop.views.page.elements.children]]\ntype = \"image\"\npath = [\"video:clip.mp4\", \"a.png\"]\n\
         width = 40\nheight = 20\n\
         [[games.elements]]\ntype = \"text\"\ntext = \"{{game.name}}\"\nstyle = {{ font_size = 0.05 }}\n"
    );
    let mut h = Harness::with_files(&src, &[("a.png", 40, 20), ("clip.mp4", 1, 1)]);
    let size = vec2(400.0, 300.0);
    let picture =
        |out: &egui::FullOutput| out.shapes.iter().any(|s| s.shape.texture_id() != egui::TextureId::default());
    h.draw_until(size, 100_000, &|h| h.images.waiting() == 0 && h.r.states.values().any(|s| s.fade.ready_at.is_some()));
    let plain = h.draw(size);
    assert!(picture(&plain), "the still picture is drawn");
    // The theme as designed, motion as the desktop asks, no theme video.
    let desktop = ViewOpts { videos: false, reduce_motion: desktop_reduces_motion(), ..ViewOpts::default() };
    assert_eq!(DRAWN_WITH.with(std::cell::Cell::get), Some(desktop));
    h.r.opts = ViewOpts {
        text_scale: 2.0,
        show_titles: false,
        show_clock: false,
        videos: true,
        reduce_motion: !desktop_reduces_motion(),
        ..ViewOpts::default()
    };
    let switched = h.draw(size);
    assert_eq!(DRAWN_WITH.with(std::cell::Cell::get), Some(desktop));
    // Texts by place and size (the clock's digits may turn over between two frames).
    let looks = |out: &egui::FullOutput| -> Vec<String> {
        out.shapes
            .iter()
            .map(|s| match &s.shape {
                egui::Shape::Text(t) => format!("text at {:?} in {:?}", t.pos, t.galley.job.sections[0].format.font_id),
                other => format!("{other:?}"),
            })
            .collect()
    };
    assert_eq!(looks(&switched), looks(&plain), "the controller's switches don't reach it");
    assert_eq!(switched.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Text(_))).count(), 2, "the clock too");
    assert_eq!(h.r.opts.text_scale, 2.0, "and the controller keeps them");
    // A controller view still follows them.
    let games = h.r.prepare(&h.theme, ViewKind::Games, None, None).unwrap();
    let font = |out: &egui::FullOutput| {
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.font_id.size),
            _ => None,
        })
    };
    let big = h.draw_view(size, &games, None, ViewKind::Games);
    h.r.opts = ViewOpts::default();
    let normal = h.draw_view(size, &games, None, ViewKind::Games);
    assert_eq!(font(&big), font(&normal).map(|s| s * 2.0));
}

/// Layouts made while `f` runs.
fn layouts_in(f: impl FnOnce()) -> usize {
    let before = layouts();
    f();
    layouts() - before
}

#[test]
fn a_part_is_laid_out_again_only_when_what_it_depends_on_changes() {
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{{game.name}}\"\nhalign = \"left\"\n\
         style = {{ font_size = 20 }}\n{}\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nrepeat = \"{{game.developer}}\"\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nheight = 10\n",
        // Nothing of its own goes into the key but whether it shows.
        child("star", "height = 10\nvisible_if = \"{game.favorite}\""),
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    let size = vec2(400.0, 300.0);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0, "a repaint with nothing changed");
    // The pointer resting on it (a hover repaint) changes nothing it depends on.
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 1, "a new size");
    h.game.playtime_secs = 99;
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 0, "data the layout doesn't read");
    h.game.name = "Celeste Classic".into();
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 1, "the shown game's name");
    h.game.favorite = true;
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 1, "a condition that turned");
    assert!(!collapsed("star"));
    h.game.meta.developer = Some("Maddy".into());
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 1, "a repeat value that gained an item");
    // egui settles a new scale over its next frames.
    h.ctx.set_pixels_per_point(1.5);
    let n = layouts_in(|| (0..3).for_each(|_| drop(h.draw(vec2(500.0, 300.0)))));
    assert!(n >= 1, "a new scale");
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 0);
}

#[test]
fn the_ui_scale_is_part_of_what_an_arrangement_depends_on() {
    // Text is laid out on whole pixels, so its measured size depends on the scale.
    let mut h = Harness::new(&format!("{PAGE}type = \"text\"\ntext = \"Hello\"\n"));
    let prepared = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    let mut key = |ppp| {
        h.with_frame(ppp, &mut |r, f| {
            r.arrangement_key(f, &prepared.view, DeskPart::Page, vec2(400.0, 300.0), true, &mut None).hash
        })
    };
    assert_eq!(key(1.0), key(1.0));
    assert_ne!(key(1.0), key(1.25));
}

#[test]
fn a_theme_font_arriving_lays_the_part_out_once_more() {
    let src = format!(
        "[fonts]\nregular = \"builtin:titillium-web\"\n{PAGE}type = \"text\"\ntext = \"Hello\"\nhalign = \"left\"\n"
    );
    let mut h = Harness::new(&src);
    let size = vec2(400.0, 300.0);
    let n = layouts_in(|| h.draw_until(size, 100_000, &theme_font_in_use));
    let made = n + layouts_in(|| drop(h.draw(size)));
    assert!(made >= 2, "once in the default font, again in the theme's: {made}");
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
}

#[test]
fn a_self_sizing_picture_arriving_lays_the_part_out_once_more() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"canvas\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"image\"\nid = \"logo\"\npath = \"logo.png\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"image\"\npath = \"cover.png\"\nwidth = 50\nheight = 70\n"
    );
    let mut h = Harness::with_files(&src, &[("logo.png", 2000, 500), ("cover.png", 300, 420)]);
    h.settle_fonts();
    let size = vec2(1400.0, 900.0);
    let n = layouts_in(|| h.draw_until(size, 100_000, &|_| rect_of("logo").width() > 0.0));
    assert_eq!(n, 2, "before and after the logo, none for the cover in its reserved box");
    assert_eq!(rect_of("logo").size(), vec2(1024.0, 256.0), "at its medium size class");
    for _ in 0..30 {
        h.draw(size);
    }
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
}

#[test]
fn a_self_sizing_picture_is_laid_out_in_points() {
    // In a canvas, where nothing scales it to the room it is given.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"canvas\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"image\"\nid = \"logo\"\npath = \"logo.png\"\n"
    );
    let mut h = Harness::with_files(&src, &[("logo.png", 2000, 500)]);
    h.ctx.set_pixels_per_point(1.25);
    h.draw_until(vec2(1400.0, 900.0), 100_000, &|_| rect_of("logo").width() > 0.0);
    // egui settles a new scale over its next frames.
    for _ in 0..3 {
        h.draw(vec2(1400.0, 900.0));
    }
    assert_eq!(rect_of("logo").size(), vec2(1024.0, 256.0) / 1.25, "its medium texture's pixels, as points");
}

#[test]
fn the_33rd_arrangement_drops_the_oldest() {
    let mut h = Harness::new(&format!("{PAGE}type = \"rect\"\n"));
    h.settle_fonts();
    let size = |i: usize| vec2(100.0 + i as f32, 100.0);
    for i in 0..33 {
        h.draw(size(i));
    }
    assert_eq!(layouts_in(|| drop(h.draw(size(32)))), 0);
    assert_eq!(layouts_in(|| drop(h.draw(size(1)))), 0, "the second is kept");
    assert_eq!(layouts_in(|| drop(h.draw(size(0)))), 1, "the first went");
}

#[test]
fn big_parts_keep_fewer_arrangements() {
    // Three arrangements of this part fit in what is kept, four don't.
    let mut h = page_of((0..PIECES / 3).map(|_| rect_el(Common::default())).collect());
    h.settle_fonts();
    let size = |i: usize| vec2(100.0 + i as f32, 100.0);
    for i in 0..4 {
        h.draw(size(i));
    }
    assert_eq!(layouts_in(|| drop(h.draw(size(1)))), 0, "the second is kept");
    assert_eq!(layouts_in(|| drop(h.draw(size(0)))), 1, "the first went to make room");
    assert_eq!(layouts_in(|| drop(h.draw(size(0)))), 0);
    assert!(h.r.arranged.iter().map(|(.., p)| p.len()).sum::<usize>() <= PIECES, "past the bound only for a frame");
}

#[test]
fn parts_drawn_together_keep_their_arrangements_however_much_they_hold() {
    // Three parts of half the kept pieces each, drawn every frame: more than the bound between
    // them, yet none may push out another that the same frame draws.
    let parts = [DeskPart::Topbar, DeskPart::Strip, DeskPart::Panel];
    let src: String =
        parts.iter().map(|p| format!("[[desktop.views.{}.elements]]\ntype = \"rect\"\n", p.key())).collect();
    let mut file = ThemeFile::parse(&src).unwrap();
    for p in parts {
        file.desktop.views.get_mut(p).unwrap().elements = (0..PIECES / 2).map(|_| rect_el(Common::default())).collect();
    }
    let mut h = Harness::from_file(file, &[]);
    h.settle_fonts();
    let size = vec2(1400.0, 900.0);
    assert_eq!(layouts_in(|| h.draw_parts(size, &parts)), 3);
    assert_eq!(layouts_in(|| h.draw_parts(size, &parts)), 0, "a still frame lays nothing out");
    let resized = vec2(1200.0, 900.0);
    h.draw_parts(resized, &parts);
    assert_eq!(layouts_in(|| h.draw_parts(resized, &parts)), 0);
    assert_eq!(h.r.arranged.len(), 3, "the arrangements no frame draws any more are let go");
}

#[test]
fn a_part_at_rest_asks_for_no_frames() {
    let src = format!("{PAGE}type = \"box\"\nbackground = \"#202020\"\n{}", child("r", "width = 10\nheight = 10"));
    let mut h = Harness::new(&src);
    h.settle_fonts();
    for _ in 0..3 {
        h.draw(vec2(300.0, 200.0));
    }
    let out = h.draw(vec2(300.0, 200.0));
    assert!(!h.last_output.animating);
    assert!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay > std::time::Duration::from_secs(1));
}

/// A page of about 300 elements: rows of label / value facts, a wrap of chips and a few
/// pictures.
fn big_page() -> String {
    let mut src = format!("{PAGE}type = \"box\"\nlayout = \"stack\"\ngap = 4\n");
    for i in 0..60 {
        src += &format!(
            "[[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"grid\"\n\
             column_sizes = [{{ size = \"auto\", share = \"label\" }}, \"*\", \"auto\"]\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"Label {i}\"\ncell = [0, 0]\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"{{game.name}} {i}\"\n\
             cell = [0, 1]\n\
             overflow = \"wrap\"\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"rating\"\nheight = 12\ncell = [0, 2]\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nheight = 1\ncell = [0, 0, 1, 3]\n\
             valign = \"bottom\"\n"
        );
    }
    src
}

#[test]
fn a_big_page_is_laid_out_once_and_measures_each_text_once_a_layout() {
    let mut h = Harness::new(&big_page());
    h.settle_fonts();
    let size = vec2(1200.0, 900.0);
    take_measured();
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    // The work a layout does is counted, not timed (`big_page_timings` prints the times).
    assert_eq!(take_measured().len(), 2 * 120, "its 120 texts, in the two layouts its share takes");
    assert_eq!(ARRANGED.with(|a| a.borrow().len()), 0, "nothing in it has an id");
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
}

#[test]
#[ignore = "prints timings; run on a quiet machine with --ignored --nocapture"]
fn big_page_timings() {
    let mut h = Harness::new(&big_page());
    let size = vec2(1200.0, 900.0);
    h.draw(size);
    let runs = 50;
    let t = std::time::Instant::now();
    for i in 0..runs {
        h.draw(vec2(1200.0 + i as f32, 900.0));
    }
    let laid_out = t.elapsed() / runs;
    let t = std::time::Instant::now();
    for _ in 0..runs {
        h.draw(size);
    }
    let cached = t.elapsed() / runs;
    // The key alone: what every frame pays on a part that is already laid out.
    let prepared = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    let key = h.with_frame(1.0, &mut |r, f| {
        let t = std::time::Instant::now();
        for _ in 0..runs {
            std::hint::black_box(r.arrangement_key(f, &prepared.view, DeskPart::Page, size, true, &mut None));
        }
        t.elapsed() / runs
    });
    println!("300-element page: frame with a new layout {laid_out:?}, cached frame {cached:?}, its key {key:?}");
}

#[test]
fn gradients_drawn_early_in_a_frame_are_kept_however_many_parts_follow() {
    // The page's gradient is drawn first; three draws of a panel of 100 other gradients follow
    // in the same frame. The page's mesh must still be there for the next frame.
    let grad = "background = { angle = 90, stops = [[\"#000000\", 0], [\"#ff0000\", 0.5], [\"#ffffff\", 1]] }";
    let mut src =
        format!("{PAGE}type = \"box\"\n{grad}\n[[desktop.views.panel.elements]]\ntype = \"box\"\nlayout = \"wrap\"\n");
    for _ in 0..100 {
        src += &format!("[[desktop.views.panel.elements.children]]\ntype = \"box\"\nwidth = 30\nheight = 30\n{grad}\n");
    }
    let mut h = Harness::new(&src);
    let page = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    let panel = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Panel), None, None).unwrap();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 600.0));
    let mut first_mesh = vec![];
    for _ in 0..2 {
        let scene = |desk| Scene {
            kind: ViewKind::Games,
            game: None,
            collection: None,
            items: Items::Games { games: &[], indices: &[] },
            selected: 0,
            list_id: 1,
            hints: &[],
            prompts: Default::default(),
            opacity: 1.0,
            interactive: false,
            extra: SceneExtra { desk: Some(DeskScene::new(desk)), ..Default::default() },
        };
        let (r, theme, fonts, images) = (&mut h.r, &h.theme, &h.fonts, &mut h.images);
        let mut out = h.ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            r.draw(ui, screen, theme, &page, fonts, images, &scene(DeskPart::Page));
            for _ in 0..3 {
                r.draw(ui, screen, theme, &panel, fonts, images, &scene(DeskPart::Panel));
            }
        });
        out.textures_delta.clear();
        first_mesh.push(out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Mesh(m) => Some(Arc::as_ptr(m) as usize),
            _ => None,
        }));
    }
    assert!(first_mesh[0].is_some());
    assert_eq!(first_mesh[0], first_mesh[1], "the page's mesh was kept, not made again");
}

mod actions;
mod each;
mod fixture;
mod letters;
mod limits;
mod slots;
mod states;
mod text_size;
mod tiles;
mod ui;
mod vars;

/// A part made in code: `els` in the page.
fn page_of(els: Vec<Element>) -> Harness {
    let mut file = ThemeFile::parse(&format!("{PAGE}type = \"rect\"\n")).unwrap();
    file.desktop.views.get_mut(DeskPart::Page).unwrap().elements = els;
    Harness::from_file(file, &[])
}

fn rect_el(common: Common) -> Element {
    Element::Rect {
        common,
        color: Brush::Solid(Ref::new(Color::WHITE)),
        border_color: None,
        border_width: Sides::default(),
        fill: None,
        track: None,
        shadow: None,
    }
}

#[test]
fn hostile_sizes_neither_break_nor_stall_a_layout() {
    // Not-finite and huge sizes everywhere a size goes.
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -5.0, 3e38, f32::MAX];
    let mut kids = vec![];
    for (i, v) in odd.iter().enumerate() {
        let side = Sides::new([*v; 4]);
        let common = Common {
            id: format!("odd{i}"),
            width: Some(Length::Fixed(*v)),
            height: Some(Length::Fixed(*v)),
            min: Some(Box::new([Ref::new(*v), Ref::new(*v)])),
            max: Some(Box::new([Ref::new(*v), Ref::new(*v)])),
            margin: Some(Box::new(side.clone())),
            padding: Some(Box::new(side)),
            ..Common::default()
        };
        kids.push(rect_el(common));
    }
    let keys = BoxKeys { layout: BoxLayout::Stack, gap: Some(Ref::new(f32::NAN)), ..BoxKeys::default() };
    let stack = Element::Box { keys, common: Common::default(), children: kids };
    let huge = Common {
        id: "far".into(),
        pos: [f32::MAX; 2],
        size: [3e38; 2],
        margin: Some(Box::new(Sides::all(3e38))),
        ..Common::default()
    };
    let keys = BoxKeys { layout: BoxLayout::Canvas, gap: Some(Ref::new(3e38)), ..BoxKeys::default() };
    let padded = Common { padding: Some(Box::new(Sides::all(3e38))), ..Common::default() };
    let canvas = Element::Box { keys, common: padded, children: vec![rect_el(huge)] };
    let share = Track::Size(Length::Word("3e38*".into()));
    let keys = BoxKeys { layout: BoxLayout::Grid, column_sizes: vec![share.clone(), share], ..BoxKeys::default() };
    let cell = |id: &str, col: u32| Common { id: id.into(), cell: Some(vec![0, col]), ..Common::default() };
    let grid = Element::Box {
        keys,
        common: Common::default(),
        children: vec![rect_el(cell("left", 0)), rect_el(cell("right", 1))],
    };
    let mut h = page_of(vec![stack, canvas, grid]);
    let out = h.draw(vec2(400.0, 300.0));
    let ids = (0..odd.len()).map(|i| format!("odd{i}")).chain(["far", "left", "right"].map(String::from));
    for id in ids {
        let r = arranged(&id);
        assert!([r.x, r.y, r.w, r.h].iter().all(|v| !v.is_nan()), "{id}: {r:?}");
    }
    assert_eq!(arranged("right").x, 200.0, "huge shares still split the room evenly");
    assert_eq!([arranged("far").w, arranged("far").h], [LONGEST; 2], "a huge size is held to the longest");
    assert!(out.shapes.iter().all(|s| !s.shape.visual_bounding_rect().any_nan()));
    assert_eq!(layouts_in(|| drop(h.draw(vec2(400.0, 0.0)))), 1, "a part with no height lays out too");
}

#[test]
fn a_share_used_by_500_grids_lines_them_up_in_one_more_layout() {
    let grid = |w: f32| {
        let label = Common { width: Some(Length::Fixed(w)), ..Common::default() };
        let track = Track::Limited(LimitedTrack {
            size: Length::Word("auto".into()),
            min: None,
            max: None,
            share: Some("label".into()),
        });
        let keys = BoxKeys {
            layout: BoxLayout::Grid,
            column_sizes: vec![track, Track::Size(Length::Word("*".into()))],
            ..BoxKeys::default()
        };
        let value = Common { id: "value".into(), cell: Some(vec![0, 1]), ..Common::default() };
        Element::Box { keys, common: Common::default(), children: vec![rect_el(label), rect_el(value)] }
    };
    // A text beside them is measured once in each layout.
    let counted = at(1, "text", "counted", "text = \"Counted\"");
    let mut file = ThemeFile::parse(&format!("{PAGE}type = \"box\"\n{counted}")).unwrap();
    let Element::Box { children, .. } = &mut file.desktop.views.get_mut(DeskPart::Page).unwrap().elements[0] else {
        panic!("the page's element is a box");
    };
    children.extend((0..500).map(|i| grid(i as f32)));
    let mut h = Harness::from_file(file, &[]);
    h.settle_fonts();
    take_measured();
    assert_eq!(layouts_in(|| drop(h.draw(vec2(800.0, 600.0)))), 1);
    assert_eq!(take_measured().len(), 2, "one layout finds the widest label and one more lines them up");
    let all = all_of("value");
    assert_eq!(all.len(), 500);
    assert!(all.iter().all(|r| r.x == 499.0), "every value column starts after the widest label");
}

#[test]
fn a_64_kb_text_in_an_automatic_box_is_measured_once() {
    let text = "word ".repeat(13_000);
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\nid = \"long\"\ntext = \"{text}\"\n\
         overflow = \"wrap\"\n"
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    take_measured();
    assert_eq!(layouts_in(|| drop(h.draw(vec2(800.0, 600.0)))), 1);
    assert_eq!(take_measured().len(), 1);
    assert!(arranged("long").h > 600.0, "laid out at its full length: {:?}", arranged("long"));
    assert_eq!(layouts_in(|| drop(h.draw(vec2(800.0, 600.0)))), 0);
    assert!(take_measured().is_empty(), "and not again on a still frame");
}
