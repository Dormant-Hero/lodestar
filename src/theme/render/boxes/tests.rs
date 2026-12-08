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

/// A theme with desktop parts, drawn headless one frame at a time.
pub(crate) struct Harness {
    pub theme: Theme,
    pub ctx: egui::Context,
    pub images: ImageCache,
    pub fonts: FontRegistry,
    pub r: Renderer,
    pub part: DeskPart,
    pub game: Game,
    /// The time of the next frame, seconds.
    pub time: f64,
    /// What the renderer said of the last frame.
    pub last_output: Output,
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
            game,
            time: 0.0,
            last_output: Output::default(),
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
            interactive: false,
            extra: SceneExtra { desk, ..Default::default() },
        };
        let (r, theme, fonts, images) = (&mut self.r, &self.theme, &self.fonts, &mut self.images);
        let mut said = Output::default();
        let mut out = self.ctx.run_ui(input, |ui| {
            let screen = ui.max_rect();
            said = r.draw(ui, screen, theme, prepared, fonts, images, &scene);
        });
        self.last_output = said;
        out.textures_delta.clear();
        out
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
            std::thread::yield_now();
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
            std::thread::yield_now();
        }
        panic!("not done after {frames} frames");
    }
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
fn point_lengths_become_fractions_that_give_the_points_back() {
    let mut misses = 0;
    for height in (0..1000).map(|i| 1.0 + i as f32 * 1.37) {
        let s = points::unit(height);
        assert!(s >= height / 1.5 && s <= height * 1.5, "{height}: {s}");
        for pt in (4..=1600).map(|q| q as f32 * 0.25) {
            if pt / s * s != pt || height / s * s != height {
                misses += 1;
            }
        }
    }
    assert_eq!(misses, 0);
}

#[test]
fn a_placed_copy_fills_its_rect_with_its_lengths_as_fractions() {
    let src = format!(
        "{PAGE}type = \"text\"\nid = \"t\"\ntext = \"x\"\npos = [5, 6]\nsize = [7, 8]\norigin = [0.5, 0.5]\n\
         padding = [3, 4, 5, 6]\ncorner_radius = 9\nstyle = {{ font_size = 18 }}\n"
    );
    let file = ThemeFile::parse(&src).unwrap();
    let el = &file.desktop.views.get(DeskPart::Page).unwrap().elements[0];
    let placed = points::place(el, [300.3, 37.3], 1.0);
    let Element::Text { common, style, .. } = &placed else { panic!() };
    assert_eq!(common.origin, [0.0, 0.0]);
    assert_eq!([common.size[0] * 32.0, common.size[1] * 32.0], [300.3, 37.3]);
    assert_eq!(style.font_size.get() * 32.0, 18.0);
    assert_eq!(common.padding.as_ref().unwrap().to_array().map(|v| v * 32.0), [3.0, 4.0, 5.0, 6.0]);
    assert_eq!(common.radius().unwrap() * 32.0, 9.0);
    // Wherever the copy goes, its frame's side is exact and `pos` puts it at its place.
    for min in [pos2(10.0, 20.0), pos2(1234.567, 987.654_3), pos2(-3.3, 0.1), pos2(4095.9, 2047.99)] {
        for s in [1.0, 32.0, 256.0] {
            let (frame, pos) = points::frame(min, s);
            assert_eq!((frame.width(), frame.height()), (s, s), "{min:?} {s}");
            assert_eq!(frame.min + vec2(pos[0] * s, pos[1] * s), min, "{min:?} {s}");
        }
    }
}

#[test]
fn a_leaf_with_no_room_is_not_drawn() {
    let src = format!(
        "{PAGE}type = \"rect\"\nid = \"r\"\ncolor = \"#ff0000\"\n\
         {PAGE}type = \"rating\"\nid = \"stars\"\n\
         {PAGE}type = \"image\"\nid = \"i\"\npath = \"a.png\"\nwidth = 50\n"
    );
    let mut h = Harness::with_files(&src, &[("a.png", 10, 10)]);
    for height in [0.0, 0.5] {
        let out = h.draw(vec2(800.0, height));
        assert_eq!(rect_of("r").height(), height);
        assert!(out.shapes.iter().all(|s| !s.shape.visual_bounding_rect().any_nan()));
        assert!(filled(&out).is_empty(), "nothing is drawn in less than a point");
        assert!(h.r.states.is_empty(), "the picture wasn't drawn either");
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
    let src = format!(
        "{PICTURES}[[games.elements]]\ntype = \"image\"\npath = \"a.png\"\nsize = [0.5, 0.5]\n\
         [[desktop.views.panel.elements]]\ntype = \"image\"\npath = \"b.png\"\n"
    );
    let mut h = Harness::with_files(&src, &[("a.png", 40, 20), ("b.png", 20, 40)]);
    let size = vec2(800.0, 400.0);
    let games = h.r.prepare(&h.theme, ViewKind::Games, None, None).unwrap();
    let panel = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Panel), None, None).unwrap();
    for _ in 0..3 {
        h.draw(size);
        h.draw_view(size, &games, None, ViewKind::Games);
        h.draw_view(size, &panel, Some(DeskPart::Panel), ViewKind::Games);
    }
    let mut keys: Vec<usize> = h.r.states.keys().map(|(_, k)| *k).collect();
    keys.sort();
    let mut want = vec![0, picture_keys(DeskPart::Page)[0], picture_keys(DeskPart::Page)[1]];
    want.push(child_key(part_key(DeskPart::Panel), 0));
    want.sort();
    assert_eq!(keys, want, "one state each: the view's element 0, and the parts' pictures");
}

#[test]
fn boxes_32_deep_lay_out_on_a_small_stack() {
    // A file nests boxes at most 31 deep; the creator's model can go one further.
    let src = format!("{PAGE}type = \"rect\"\nid = \"leaf\"\ncolor = \"#ff0000\"\n");
    let mut file = ThemeFile::parse(&src).unwrap();
    let view = file.desktop.views.get_mut(DeskPart::Page).unwrap();
    let mut el = view.elements.remove(0);
    for _ in 0..32 {
        let common = Common { padding: Some(Sides::all(1.0)), ..Common::default() };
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
            "[[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"{id}\"\nwidth = {w}\nheight = {h}\n{more}\n"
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
        "[palette]\nside = 120\n{PAGE}type = \"box\"\nlayout = \"grid\"\ncolumn_sizes = [\"@side\", \"@nope\", \"*\"]\n{}{}{}",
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

/// Keys every element has, each number set and distinct.
const MAXIMAL_COMMON: &str = "id = \"m\"\nname = \"n\"\npos = [1, 2]\nsize = [3, 4]\norigin = [0.1, 0.2]\nz = 5\n\
    opacity = 0.6\nrotation = 7\nrotation_origin = [0.3, 0.4]\nblur = 9\npadding = [10, 11, 12, 13]\nfade_ms = 14\n\
    mask = [0.11, 0.12, 0.13, 0.14]\ncorner_radius = [15, 16, 17, 18]\nmargin = [19, 20, 21, 22]\n\
    selected_border_width = 23\nselected_radius = 24\nselected_glow = { color = \"#ffffff\", blur = 25 }\n\
    brightness = 0.5\nsaturation = 0.7\nwidth = 26\nheight = 27\nmin = [28, 29]\nmax = [30, 31]\n\
    cell = [1, 2, 3, 4]\n\
    transitions = { appear = { scale = 0.9, opacity = 0.5, translate = [0.15, 0.25], duration_ms = 300, delay_ms = 40 } }\n";

const MAXIMAL_STYLE: &str = "{ font_size = 32, line_spacing = 1.5, letter_spacing = 0.1, \
    shadow = { color = \"#000000\", blur = 33, offset = [34, 35] } }";

/// Every key of each kind a desktop part takes, each number set and distinct.
fn maximal_elements() -> Vec<(&'static str, String)> {
    let shadow = "shadow = { color = \"#000000\", blur = 38, offset = [39, 40], spread = 41 }";
    [
        ("text", format!("text = \"x\"\nmax_lines = 3\nstyle = {MAXIMAL_STYLE}")),
        ("datetime", format!("value = \"1\"\nstyle = {MAXIMAL_STYLE}")),
        (
            "image",
            format!(
                "path = \"a.png\"\ntile = {{ size = [36, 37], anchor = [0.45, 0.55] }}\n{shadow}\n\
                 fallback_style = {{ font_size = 42, line_spacing = 1.2, letter_spacing = 0.2, \
                 shadow = {{ blur = 43, offset = [44, 45] }} }}"
            ),
        ),
        ("rect", format!("border_width = [46, 47, 48, 49]\n{shadow}")),
        ("rating", String::new()),
        ("badges", "badge_gap = [50, 51]\nlines = 2\nper_line = 3".to_string()),
        ("slot", "slot = \"play\"".to_string()),
    ]
    .into_iter()
    // A current file, so no older key's rule applies (a badges' `margin` was its `badge_gap`).
    .map(|(kind, keys)| {
        (kind, format!("[theme]\nformat = {}\n{PAGE}type = \"{kind}\"\n{MAXIMAL_COMMON}{keys}\n", crate::theme::FORMAT))
    })
    .collect()
}

/// Every number in `v` by its path, list indices left out (`padding`, `style.shadow.offset`).
fn numbers(v: &toml::Value, path: &str, out: &mut Vec<(String, f64)>) {
    match v {
        toml::Value::Integer(i) => out.push((path.to_string(), *i as f64)),
        toml::Value::Float(f) => out.push((path.to_string(), *f)),
        toml::Value::Array(a) => a.iter().for_each(|x| numbers(x, path, out)),
        toml::Value::Table(t) => {
            for (k, x) in t {
                numbers(x, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out);
            }
        }
        _ => {}
    }
}

#[test]
fn every_point_length_of_a_placed_leaf_is_converted() {
    // Lengths in points: they become fractions of the frame.
    const LENGTHS: &[&str] = &[
        "corner_radius",
        "blur",
        "padding",
        "margin",
        "selected_border_width",
        "selected_radius",
        "selected_glow.blur",
        "style.font_size",
        "style.shadow.blur",
        "style.shadow.offset",
        "fallback_style.font_size",
        "fallback_style.shadow.blur",
        "fallback_style.shadow.offset",
        "shadow.blur",
        "shadow.offset",
        "shadow.spread",
        "tile.size",
        "border_width",
        "badge_gap",
    ];
    // Numbers that aren't lengths in points, and why.
    const NOT_LENGTHS: &[&str] = &[
        "z",                             // paint order
        "opacity",                       // 0..1
        "brightness",                    // a colour shift
        "saturation",                    // a colour factor
        "rotation",                      // degrees
        "rotation_origin",               // a fraction of the element
        "mask",                          // fractions of the element
        "tile.anchor",                   // a fraction of the picture
        "fade_ms",                       // a time
        "max_lines",                     // a count
        "lines",                         // a count
        "per_line",                      // a count
        "cell",                          // track numbers
        "width",                         // read by the layout, which made the rect
        "height",                        // read by the layout
        "min",                           // read by the layout
        "max",                           // read by the layout
        "style.line_spacing",            // a multiplier
        "style.letter_spacing",          // a fraction of the font size
        "fallback_style.line_spacing",   // a multiplier
        "fallback_style.letter_spacing", // a fraction of the font size
        "transitions.appear.scale",      // desktop parts don't run transitions yet
        "transitions.appear.opacity",
        "transitions.appear.translate",
        "transitions.appear.duration_ms",
        "transitions.appear.delay_ms",
    ];
    // Set by the placing itself (`pos` where the copy is drawn).
    const PLACED: &[&str] = &["pos", "size", "origin"];
    let rect = r(0.0, 0.0, 200.0, 32.0);
    let k = 1.0 / points::unit(rect.height());
    let mut seen = std::collections::BTreeSet::new();
    for (kind, src) in maximal_elements() {
        let (file, notes) = ThemeFile::load(&src).unwrap();
        let later =
            |n: &crate::theme::Note| matches!(n.kind, crate::theme::model::notes::NoteKind::LaterVersion { .. });
        assert!(notes.iter().all(later), "{kind}: every key reads: {notes:?}");
        let el = &file.desktop.views.get(DeskPart::Page).expect(kind).elements[0];
        let placed = points::place(el, [rect.width(), rect.height()], 1.0);
        let (mut before, mut after) = (vec![], vec![]);
        numbers(&toml::Value::Table(el.to_table().unwrap()), "", &mut before);
        numbers(&toml::Value::Table(placed.to_table().unwrap()), "", &mut after);
        assert_eq!(before.len(), after.len(), "{kind}");
        for ((path, b), (path2, a)) in before.iter().zip(&after) {
            assert_eq!(path, path2);
            seen.insert(path.clone());
            if PLACED.contains(&path.as_str()) {
                continue;
            }
            if *a == f64::from(*b as f32 * k) && *a != *b {
                assert!(LENGTHS.contains(&path.as_str()), "{kind}: {path} was converted but isn't listed as a length");
            } else if a == b {
                assert!(NOT_LENGTHS.contains(&path.as_str()), "{kind}: {path} kept its points: list it, or convert it");
            } else {
                panic!("{kind}: {path} became {a} from {b}");
            }
        }
    }
    for listed in LENGTHS.iter().chain(NOT_LENGTHS).chain(PLACED) {
        assert!(seen.contains(*listed), "the maximal elements don't set {listed}");
    }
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
    h.draw_until(size, 100_000, &|h| h.fonts.family(&h.theme, None) != egui::FontFamily::Proportional);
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
         {PAGE}type = \"box\"\nbackground = {{ angle = 90, stops = [[\"#000000\", 0], [\"#ff0000\", 0.5], [\"#ffffff\", 1]] }}\n"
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
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\ncolor = \"#ff0000\"\nwidth = 10\nheight = 10\n"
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
            kid("no-art", "type = \"image\"\npath = \"{art.logo}\""),
            kid("faded", "type = \"rect\"\nopacity = 0"),
            kid("reserved", "type = \"text\"\ntext = \"{game.developer}\"\nwidth = 50\nhalign = \"left\""),
            kid("last", "type = \"rect\""),
        ]
        .concat(),
    );
    let mut h = Harness::new(&src);
    let out = h.draw(vec2(300.0, 400.0));
    for gone in ["off", "unless", "hidden", "empty", "no-art"] {
        assert!(collapsed(gone), "{gone}");
    }
    assert_eq!(rect_of("faded").min.y, 24.0, "right after the first: nothing between took space or a gap");
    assert_eq!(rect_of("reserved"), r(0.0, 48.0, 50.0, 20.0), "a reserved box keeps its space with nothing to show");
    assert_eq!(rect_of("last").min.y, 72.0);
    assert!(texts_drawn(&out).is_empty(), "the reserved box draws nothing");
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
fn a_part_is_drawn_with_the_desktops_options_not_the_controllers() {
    let src = format!(
        "{PAGE}type = \"box\"\nvalign = \"top\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{{game.name}}\"\nstyle = {{ font_size = 20 }}\n\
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
    assert_eq!(DRAWN_WITH.with(std::cell::Cell::get), Some(ViewOpts::desktop()));
    assert!(!ViewOpts::desktop().videos, "no theme video in desktop parts");
    h.r.opts = ViewOpts { text_scale: 2.0, show_titles: false, show_clock: false, videos: true, ..ViewOpts::default() };
    let switched = h.draw(size);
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
         style = {{ font_size = 20 }}\n"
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
    // egui settles a new scale over its next frames.
    h.ctx.set_pixels_per_point(1.5);
    let n = layouts_in(|| (0..3).for_each(|_| drop(h.draw(vec2(500.0, 300.0)))));
    assert!(n >= 1, "a new scale");
    assert_eq!(layouts_in(|| drop(h.draw(vec2(500.0, 300.0)))), 0);
}

#[test]
fn a_theme_font_arriving_lays_the_part_out_once_more() {
    let src = format!(
        "[fonts]\nregular = \"builtin:titillium-web\"\n{PAGE}type = \"text\"\ntext = \"Hello\"\nhalign = \"left\"\n"
    );
    let mut h = Harness::new(&src);
    let size = vec2(400.0, 300.0);
    let n = layouts_in(|| {
        h.draw_until(size, 100_000, &|h| h.fonts.family(&h.theme, None) != egui::FontFamily::Proportional)
    });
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
fn a_part_at_rest_asks_for_no_frames() {
    let src = format!("{PAGE}type = \"box\"\nbackground = \"#202020\"\n{}", child("r", "width = 10\nheight = 10"));
    let mut h = Harness::new(&src);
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
             [[desktop.views.page.elements.children.children]]\ntype = \"text\"\ntext = \"{{game.name}} {i}\"\ncell = [0, 1]\n\
             overflow = \"wrap\"\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"rating\"\nheight = 12\ncell = [0, 2]\n\
             [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nheight = 1\ncell = [0, 0, 1, 3]\n\
             valign = \"bottom\"\n"
        );
    }
    src
}

#[test]
fn a_big_page_lays_out_quickly_and_once() {
    let mut h = Harness::new(&big_page());
    h.settle_fonts();
    let size = vec2(1200.0, 900.0);
    let start = std::time::Instant::now();
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    let first = start.elapsed();
    assert_eq!(ARRANGED.with(|a| a.borrow().len()), 0, "nothing in it has an id");
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
    // A generous bound, only to catch a layout gone quadratic; the numbers are measured by
    // `big_page_timings`.
    assert!(first < std::time::Duration::from_secs(5), "{first:?}");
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
    let scene = Scene {
        kind: ViewKind::Games,
        game: Some(&h.game),
        collection: None,
        items: Items::Games { games: &[], indices: &[] },
        selected: 0,
        list_id: 1,
        hints: &[],
        prompts: Default::default(),
        opacity: 1.0,
        interactive: false,
        extra: SceneExtra { desk: Some(DeskPart::Page), ..Default::default() },
    };
    let (r, theme, fonts, images) = (&mut h.r, &h.theme, &h.fonts, &mut h.images);
    let mut key = std::time::Duration::ZERO;
    h.ctx
        .run_ui(egui::RawInput::default(), |ui| {
            let mut f = Frame {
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
                ppp: 1.0,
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
            let t = std::time::Instant::now();
            for _ in 0..runs {
                std::hint::black_box(r.arrangement_key(&mut f, &prepared.view, DeskPart::Page, size));
            }
            key = t.elapsed() / runs;
        })
        .textures_delta
        .clear();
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
            extra: SceneExtra { desk: Some(desk), ..Default::default() },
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
