//! Tiles, list rows and group headers: one arrangement for every item, a state per item.

use super::*;

/// `n` games, every third a favourite, with names of growing length.
fn games(n: usize) -> Vec<Game> {
    (0..n)
        .map(|i| Game {
            id: i as i64 + 1,
            favorite: i % 3 == 0,
            ..Game::blank(&format!("Game {}", "x".repeat(i % 40)))
        })
        .collect()
}

const TILE: &str = "[[desktop.views.tile.elements]]\ntype = \"box\"\nlayout = \"stack\"\n\
    [[desktop.views.tile.elements.children]]\ntype = \"image\"\nid = \"cover\"\npath = \"{art.cover}\"\nheight = 100\n\
    [[desktop.views.tile.elements.children]]\ntype = \"rect\"\nid = \"star\"\nheight = 10\ncolor = \"#ffff00\"\n\
    visible_if = \"{game.favorite}\"\n\
    [[desktop.views.tile.elements.children]]\ntype = \"text\"\nid = \"name\"\ntext = \"{game.name}\"\n\
    style = { font_size = 14 }\n";

#[test]
fn every_tile_of_a_size_shares_one_arrangement() {
    let mut h = Harness::new(TILE);
    h.part = DeskPart::Tile;
    h.settle_fonts();
    let all = games(1000);
    assert_eq!(layouts_in(|| drop(h.draw_items(vec2(120.0, 160.0), &all))), 1);
    assert_eq!(layouts_in(|| drop(h.draw_items(vec2(150.0, 200.0), &all[..10]))), 1, "a second size");
    assert_eq!(layouts_in(|| drop(h.draw_items(vec2(120.0, 160.0), &all))), 0);
}

/// A grid's tiles as a desktop window places them: `cover` wide covers in a window `width` by
/// `height` points beside a `side` panel, scrolled down `scroll` points.
fn grid_rects(width: f32, side: f32, height: f32, cover: f32, scroll: f32) -> Vec<Rect> {
    let gap = (cover * 0.1).clamp(10.0, 22.0);
    let cols = ((width - gap) / (cover + gap)).floor().max(1.0);
    let item_w = (width - gap * (cols + 1.0)) / cols;
    let tile = vec2(item_w, (item_w * 1.5).round() + 24.0);
    let origin = vec2(side, 96.0 - scroll);
    let rows = (height / (tile.y + gap)).ceil() + 1.0;
    let mut out = vec![];
    for row in 0..rows as usize {
        for col in 0..cols as usize {
            let at = pos2(gap + col as f32 * (item_w + gap), gap + row as f32 * (tile.y + gap));
            out.push(Rect::from_min_size(at, tile).translate(origin));
        }
    }
    out
}

#[test]
fn equal_tiles_at_fractional_places_share_one_arrangement() {
    let all = games(40);
    for (width, side, height, cover, scroll) in
        [(1640.0, 280.0, 1080.0, 150.0, 137.3), (1816.7, 333.3, 2160.0, 109.0, 137.3), (3840.0, 0.0, 2160.0, 90.0, 0.0)]
    {
        let rects = grid_rects(width, side, height, cover, scroll);
        let sizes: std::collections::HashSet<_> =
            rects.iter().map(|r| (r.width().to_bits(), r.height().to_bits())).collect();
        let mut h = Harness::new(TILE);
        h.part = DeskPart::Tile;
        h.settle_fonts();
        let n = layouts_in(|| drop(h.draw_tiles(&rects, &all)));
        assert_eq!(
            n,
            1,
            "{} tiles of {} sizes between their corners, in a window {width} wide",
            rects.len(),
            sizes.len()
        );
        assert_eq!(layouts_in(|| drop(h.draw_tiles(&rects, &all))), 0);
    }
}

#[test]
fn a_frame_with_more_tile_sizes_than_are_kept_finds_them_all_in_the_next() {
    let mut h = Harness::new(TILE);
    h.part = DeskPart::Tile;
    h.settle_fonts();
    let sizes = KEPT + 8;
    let rects: Vec<Rect> = (0..sizes).map(|i| r(0.0, 0.0, 100.0 + i as f32, 160.0)).collect();
    let all = games(sizes);
    assert_eq!(layouts_in(|| drop(h.draw_tiles(&rects, &all))), sizes);
    assert_eq!(layouts_in(|| drop(h.draw_tiles(&rects, &all))), 0, "none pushed out by another of its frame");
    // A frame that draws one of them lets the others go in the next, down to the ones kept.
    h.draw_tiles(&rects[..1], &all);
    h.draw_tiles(&rects[..1], &all);
    assert_eq!(h.r.arranged.len(), KEPT);
}

#[test]
fn two_tiles_with_different_data_are_drawn_in_the_same_boxes() {
    let mut h = Harness::new(TILE);
    h.part = DeskPart::Tile;
    let mut fav = Game { id: 1, favorite: true, ..Game::blank("Celeste") };
    fav.art.cover = None;
    let other = Game { id: 2, ..Game::blank(&"A very long name that goes on ".repeat(4)) };
    let out = h.draw_items(vec2(120.0, 160.0), &[fav, other]);
    // Both drawn from one arrangement: the star kept its place on the second tile too.
    assert_eq!((rect_of("star"), rect_of("name").min.y), (r(0.0, 100.0, 120.0, 10.0), 110.0));
    let yellow: Vec<Rect> =
        filled(&out).into_iter().filter(|(_, c)| *c == Color32::from_rgb(255, 255, 0)).map(|(r, _)| r).collect();
    assert_eq!(yellow, [r(0.0, 100.0, 120.0, 10.0)], "the star on the favourite only");
    let names: Vec<(Pos2, Arc<egui::Galley>)> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.pos, t.galley.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[1].0.y, names[0].0.y, "the same line on both tiles");
    assert!(!cut(&names[0].1) && cut(&names[1].1), "the long name is cut at its one line, the short one isn't");
}

#[test]
fn pictures_on_tiles_fade_on_their_own() {
    let mut h = Harness::with_files(TILE, &[("a.png", 30, 40), ("b.png", 40, 30)]);
    h.part = DeskPart::Tile;
    let dir = h.theme.dir().unwrap().to_path_buf();
    let mut two = games(2);
    two[0].art.cover = Some(dir.join("a.png"));
    two[1].art.cover = Some(dir.join("b.png"));
    let cover = child_key(child_key(part_key(DeskPart::Tile), 0), 0);
    let keys = [child_key(cover, 1), child_key(cover, 2)];
    let ready = |h: &Harness, k: usize| h.r.states.get(&(ViewKind::Games, k)).and_then(|s| s.fade.ready_at);
    for _ in 0..100_000 {
        h.draw_items(vec2(120.0, 160.0), &two);
        if keys.iter().all(|&k| ready(&h, k).is_some()) {
            break;
        }
        give_way();
    }
    let started = keys.map(|k| ready(&h, k).unwrap());
    let shown = |h: &Harness, k: usize| h.r.states[&(ViewKind::Games, k)].fade.cur.clone().unwrap();
    assert!(shown(&h, keys[0]).ends_with("a.png") && shown(&h, keys[1]).ends_with("b.png"));
    for _ in 0..40 {
        h.draw_items(vec2(120.0, 160.0), &two);
    }
    assert_eq!(keys.map(|k| ready(&h, k).unwrap()), started, "neither fade started again");
}

#[test]
fn thousands_of_tiles_keep_their_pictures_states_and_rest() {
    let src = TILE.replace(
        "[[desktop.views.tile.elements.children]]\ntype = \"rect\"",
        "[[desktop.views.tile.elements.children]]\ntype = \"image\"\npath = \"b.png\"\nheight = 20\n\
         [[desktop.views.tile.elements.children]]\ntype = \"image\"\npath = \"c.png\"\nheight = 20\n\
         [[desktop.views.tile.elements.children]]\ntype = \"rect\"",
    );
    let mut h = Harness::with_files(&src, &[("a.png", 30, 40), ("b.png", 40, 30), ("c.png", 20, 20)]);
    h.part = DeskPart::Tile;
    let dir = h.theme.dir().unwrap().to_path_buf();
    let mut all = games(5000);
    for g in &mut all {
        g.art.cover = Some(dir.join("a.png"));
    }
    let tile = vec2(120.0, 200.0);
    let settled = |h: &Harness| h.images.waiting() == 0 && h.r.states.len() == 15_000;
    for _ in 0..1000 {
        h.draw_items(tile, &all);
        if settled(&h) {
            break;
        }
        give_way();
    }
    assert!(settled(&h), "{} states", h.r.states.len());
    let started: Vec<Option<f64>> = h.r.states.values().map(|s| s.fade.ready_at).collect();
    for _ in 0..30 {
        h.draw_items(tile, &all);
    }
    let out = h.draw_items(tile, &all);
    assert_eq!(h.r.states.values().map(|s| s.fade.ready_at).collect::<Vec<_>>(), started, "no fade restarted");
    assert!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay > std::time::Duration::from_secs(1), "at rest");
}

#[test]
fn a_state_unused_for_300_frames_is_forgotten_once_there_are_many() {
    let mut h = Harness::with_files(TILE, &[("a.png", 30, 40)]);
    h.part = DeskPart::Tile;
    let cover = h.theme.dir().unwrap().join("a.png");
    let mut all = games(5000);
    all[..10].iter_mut().for_each(|g| g.art.cover = Some(cover.clone()));
    let tile = vec2(120.0, 160.0);
    let ready = |h: &Harness| -> Vec<Option<f64>> {
        let mut r: Vec<Option<f64>> =
            h.r.states.values().filter(|s| s.fade.cur.is_some()).map(|s| s.fade.ready_at).collect();
        r.sort_by(|a, b| a.partial_cmp(b).unwrap());
        r
    };
    for _ in 0..100_000 {
        h.draw_items(tile, &all[..10]);
        if ready(&h).len() == 10 && ready(&h).iter().all(Option::is_some) {
            break;
        }
        give_way();
    }
    let started = ready(&h);
    h.draw_items(tile, &all);
    assert_eq!(h.r.states.len(), 5000, "one state per tile's cover");
    for _ in 0..299 {
        h.draw_items(tile, &all[..10]);
    }
    assert_eq!(h.r.states.len(), 5000, "kept for 300 frames");
    for _ in 0..100 {
        h.draw_items(tile, &all[..10]);
    }
    assert_eq!(h.r.states.len(), 10, "then only the ones in use are kept");
    assert_eq!(ready(&h), started, "and those kept their fades all along");
}

#[test]
fn controller_views_stay_far_below_the_state_sweep() {
    let all = games(300);
    let indices: Vec<usize> = (0..all.len()).collect();
    let mut most = 0;
    for (key, file) in crate::theme::builtin::all() {
        let mut h = Harness::from_file(file, &[]);
        h.theme.key = key.to_string();
        for kind in [ViewKind::Collections, ViewKind::Games, ViewKind::Details, ViewKind::Home] {
            let Some(p) = h.r.prepare(&h.theme, kind, None, None) else { continue };
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0))),
                    ..Default::default()
                };
                let scene = Scene {
                    kind,
                    game: all.first(),
                    collection: None,
                    items: Items::Games { games: &all, indices: &indices },
                    selected: 0,
                    list_id: 1,
                    hints: &[],
                    prompts: Default::default(),
                    opacity: 1.0,
                    interactive: false,
                    extra: SceneExtra { games: &all, ..Default::default() },
                };
                let (r, theme, fonts, images) = (&mut h.r, &h.theme, &h.fonts, &mut h.images);
                h.ctx
                    .run_ui(input, |ui| drop(r.draw(ui, ui.max_rect(), theme, &p, fonts, images, &scene)))
                    .textures_delta
                    .clear();
            }
        }
        most = most.max(h.r.states.len());
    }
    assert!(most > 0 && most < 400, "{most} states at most: the sweep (past 4,096) never reaches a controller view");
}

#[test]
fn a_tile_that_reads_its_place_in_the_list_still_shares_one_arrangement() {
    let src = format!(
        "{TILE}[[desktop.views.tile.elements]]\ntype = \"rect\"\nheight = 4\ncolor = \"#00ff01\"\n\
         visible_if = \"{{item.hovered}}\"\n\
         [[desktop.views.tile.elements]]\ntype = \"rect\"\nheight = 4\ncolor = \"#00ff02\"\nvisible_if = \"{{item.alt}}\"\n"
    );
    let mut h = Harness::new(&src);
    h.part = DeskPart::Tile;
    h.settle_fonts();
    let all = games(100);
    let mut out = None;
    assert_eq!(layouts_in(|| out = Some(h.draw_items(vec2(120.0, 160.0), &all))), 1);
    let colours: Vec<Color32> = filled(&out.unwrap()).iter().map(|(_, c)| *c).collect();
    assert_eq!(colours.iter().filter(|c| **c == Color32::from_rgb(0, 255, 1)).count(), 1, "the tile under the pointer");
    assert_eq!(colours.iter().filter(|c| **c == Color32::from_rgb(0, 255, 2)).count(), 50, "every other tile");
}

#[test]
fn a_click_on_a_tile_is_that_tiles_and_gives_only_it_the_pointers_looks() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"box\"\nlayout = \"stack\"\naction = [\"select\", \"play\"]\n\
        [[desktop.views.tile.elements.children]]\ntype = \"slot\"\nslot = \"cover\"\nheight = 60\n\
        [[desktop.views.tile.elements.children]]\ntype = \"rect\"\nid = \"star\"\nheight = 20\ncolor = \"#010000\"\n\
        action = \"favorite\"\nstates = [{ when = \"{self.hovered}\", set = { color = \"#020000\" } }, \
        { when = \"{self.pressed}\", set = { color = \"#030000\" } }]\n";
    let mut h = Harness::new(src);
    h.part = DeskPart::Tile;
    let (tile, all) = (vec2(100.0, 80.0), games(3));
    let reds = |out: &egui::FullOutput| filled(out).iter().map(|(_, c)| c.r()).collect::<Vec<_>>();
    assert_eq!(reds(&h.draw_items(tile, &all)), [1, 1, 1]);
    assert_eq!(h.last_output.action_rects.len(), 6, "each tile and its star");
    let mut click = |at: Pos2| {
        h.events.push(egui::Event::PointerMoved(at));
        let hovered = reds(&h.draw_items(tile, &all));
        let mut button = |pressed| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            h.events.push(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
            reds(&h.draw_items(tile, &all))
        };
        let held = button(true);
        button(false);
        let acted: Vec<_> = h.last_output.acted.iter().map(|a| (a.item, a.acts.clone())).collect();
        (hovered, held, acted)
    };
    assert_eq!(click(pos2(150.0, 70.0)), (vec![1, 2, 1], vec![1, 3, 1], vec![(Some(2), vec![Act::Favorite])]));
    // On the cover, which the test draws no control for, the tile itself.
    assert_eq!(click(pos2(250.0, 30.0)), (vec![1; 3], vec![1; 3], vec![(Some(3), vec![Act::Select, Act::Play])]));
}
