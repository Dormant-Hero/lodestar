//! Slots sized by Lodestar's controls (`"auto"`): laid out again for a new size, held at the
//! largest once the size keeps changing, let go when the part is drawn for something else.

use super::*;

const SLOT: &str = "[[desktop.views.page.elements]]\ntype = \"slot\"\nslot = \"description\"\n\
    width = \"auto\"\nheight = \"auto\"\nhalign = \"left\"\nvalign = \"top\"\n";

const SIZE: Vec2 = vec2(400.0, 300.0);

/// Draw a frame, then report the size the control comes out at in the slot's rect as `host`
/// says, as a window would. Returns whether that asks for another frame, and the layouts the
/// frame did.
fn frame(h: &mut Harness, size: Vec2, host: &dyn Fn(Rect) -> Vec2) -> (bool, usize) {
    let laid = layouts_in(|| {
        h.draw(size);
    });
    let rect = h.last_output.slots[0].rect;
    (h.r.slot_size(DeskPart::Page, "description", host(rect)), laid)
}

fn slot_rect(h: &Harness) -> Rect {
    h.last_output.slots[0].rect
}

#[test]
fn a_control_shows_once_however_often_a_part_has_its_slot() {
    let slot =
        |name: &str, keys: &str| child("s", &format!("slot = \"{name}\"\nheight = 20\n{keys}")).replace("rect", "slot");
    let kids = slot("play", "visible_if = \"{each.index} > 0\"") + &slot("more", "") + &slot("play", "");
    let src = format!("{PAGE}type = \"box\"\nlayout = \"stack\"\nrepeat = \"{{game.tags}}\"\n{kids}");
    let mut h = Harness::new(&src);
    h.game.tags = (0..500).map(|i| format!("tag {i}")).collect();
    h.draw(vec2(400.0, 800.0));
    let slots: Vec<(&str, f32)> = h.last_output.slots.iter().map(|s| (s.slot.as_str(), s.rect.top())).collect();
    assert_eq!(slots, [("more", 0.0), ("play", 20.0)], "the first of each in view");
    let cuts: Vec<(Limit, &str)> = h.last_output.cuts.iter().map(|c| (c.limit, c.id.as_str())).collect();
    assert_eq!(cuts, [(Limit::Control("play"), "s"), (Limit::Control("more"), "s")]);
    // Every tile has its own.
    let mut h = Harness::new("[[desktop.views.tile.elements]]\ntype = \"slot\"\nslot = \"cover\"\n");
    h.part = DeskPart::Tile;
    h.draw_items(vec2(100.0, 150.0), &[Game::blank("A"), Game { id: 2, ..Game::blank("B") }]);
    assert_eq!((h.last_output.slots.len(), &h.last_output.cuts), (2, &vec![]));
}

#[test]
fn a_slot_nobody_can_see_leaves_its_control_to_the_next_one() {
    let slot =
        |keys: &str| format!("{PAGE}type = \"slot\"\nslot = \"play\"\n{keys}\nhalign = \"left\"\nvalign = \"top\"\n");
    let fixed = "width = 100\nheight = 40";
    for (first, holds) in [
        (fixed.to_string(), 0.0),
        (format!("{fixed}\nmargin = [-900, 0, 0, 0]"), 50.0),
        ("width = 0\nheight = 0".into(), 50.0),
    ] {
        let mut h = Harness::new(&(slot(&first) + &slot(&format!("{fixed}\nmargin = [0, 50, 0, 0]"))));
        h.settle_fonts();
        h.draw(SIZE);
        let slots: Vec<f32> = h.last_output.slots.iter().map(|s| s.rect.top()).collect();
        assert_eq!(slots, [holds], "{first}");
    }
}

#[test]
fn a_slot_as_large_as_its_control_shows_until_that_size_is_known() {
    // For each: the slot that has the control in the frames after its control says `size`.
    let holds = |margin: &str, size: Vec2| {
        let slot = |keys: &str| {
            format!("{PAGE}type = \"slot\"\nslot = \"play\"\n{keys}\nhalign = \"left\"\nvalign = \"top\"\n")
        };
        let own_size = slot(&format!("width = \"auto\"\nheight = \"auto\"\nmargin = {margin}"));
        let mut h = Harness::new(&(own_size + &slot("width = 100\nheight = 40\nmargin = [0, 50, 0, 0]")));
        h.settle_fonts();
        [(); 3].map(|_| {
            h.draw(SIZE);
            h.r.slot_size(DeskPart::Page, "play", size);
            h.last_output.slots.iter().map(|s| s.rect.top()).collect::<Vec<_>>()
        })
    };
    // One that has nothing to show now may have something later.
    assert_eq!(holds("[0, 0, 0, 0]", Vec2::ZERO), [[0.0], [0.0], [0.0]]);
    assert_eq!(holds("[0, 0, 0, 0]", vec2(80.0, 30.0)), [[0.0], [0.0], [0.0]]);
    let outside = holds("[-900, 0, 0, 0]", vec2(80.0, 30.0));
    assert_eq!(outside, [[0.0], [50.0], [50.0]], "asked for its size, then out of sight");
}

#[test]
fn a_steady_size_lays_the_part_out_once_more() {
    let mut h = Harness::new(SLOT);
    h.settle_fonts();
    let host = |_: Rect| vec2(120.0, 40.0);
    let (asked, laid) = frame(&mut h, SIZE, &host);
    assert!(asked && laid == 1);
    assert_eq!(slot_rect(&h).size(), Vec2::ZERO, "nothing reported yet");
    let (asked, laid) = frame(&mut h, SIZE, &host);
    assert!(!asked && laid == 1, "laid out for the size, which stays");
    assert_eq!(slot_rect(&h), Rect::from_min_size(Pos2::ZERO, vec2(120.0, 40.0)));
    for _ in 0..10 {
        assert_eq!(frame(&mut h, SIZE, &host), (false, 0), "at rest");
    }
}

/// A control whose text wraps to the room it is given: narrow, it is tall; wide, short.
fn wraps(rect: Rect) -> Vec2 {
    if rect.width() < 150.0 { vec2(150.0, 20.0) } else { vec2(80.0, 60.0) }
}

#[test]
fn a_size_that_keeps_changing_is_held_at_the_largest() {
    let mut h = Harness::new(SLOT);
    h.settle_fonts();
    let mut layouts = 0;
    for _ in 0..20 {
        layouts += frame(&mut h, SIZE, &wraps).1;
    }
    // The first frame's, the first size's and at most two changes'.
    assert!(layouts <= 4, "{layouts}");
    assert_eq!(slot_rect(&h).size(), vec2(150.0, 60.0), "the largest each way");
    assert_eq!(frame(&mut h, SIZE, &wraps), (false, 0));
}

#[test]
fn a_held_size_is_let_go_for_a_new_part_size_or_game() {
    let mut h = Harness::new(SLOT);
    h.settle_fonts();
    for _ in 0..10 {
        frame(&mut h, SIZE, &wraps);
    }
    let steady = |_: Rect| vec2(50.0, 10.0);
    frame(&mut h, SIZE, &steady);
    assert_eq!(slot_rect(&h).size(), vec2(150.0, 60.0), "still held");
    let (asked, _) = frame(&mut h, vec2(500.0, 300.0), &steady);
    assert!(asked);
    frame(&mut h, vec2(500.0, 300.0), &steady);
    assert_eq!(slot_rect(&h).size(), vec2(50.0, 10.0), "a new part size takes it");
    for _ in 0..10 {
        frame(&mut h, vec2(500.0, 300.0), &wraps);
    }
    h.game = Game { id: 9, ..Game::blank("Another") };
    frame(&mut h, vec2(500.0, 300.0), &steady);
    frame(&mut h, vec2(500.0, 300.0), &steady);
    assert_eq!(slot_rect(&h).size(), vec2(50.0, 10.0), "and so does another game");
}

#[test]
fn a_held_size_still_grows_for_a_wider_control_but_not_for_ever() {
    let mut h = Harness::new(SLOT);
    h.settle_fonts();
    for width in [40.0, 60.0, 50.0, 120.0, 70.0, 160.0] {
        frame(&mut h, SIZE, &|_| vec2(width, 20.0));
        frame(&mut h, SIZE, &|_| vec2(width, 20.0));
    }
    assert_eq!(slot_rect(&h).width(), 160.0, "nothing is cut");
    // One that always asks for more than it is given settles too.
    let more = |r: Rect| vec2(r.width() + 1.0, 20.0);
    let asked = (0..50).filter(|_| frame(&mut h, SIZE, &more).0).count();
    assert!(asked <= usize::from(GROWS), "{asked}");
}

#[test]
fn tiles_hold_one_size_whatever_game_each_shows() {
    let mut h = Harness::new(
        "[[desktop.views.tile.elements]]\ntype = \"slot\"\nslot = \"badges\"\nwidth = \"auto\"\nheight = 20\n",
    );
    h.part = DeskPart::Tile;
    let mut asked = 0;
    for i in 0..20 {
        h.game.id = i;
        h.draw(SIZE);
        let width = if i % 2 == 0 { 40.0 } else { 60.0 };
        asked += usize::from(h.r.slot_size(DeskPart::Tile, "badges", vec2(width, 20.0)));
    }
    assert!(asked <= 3, "{asked}");
}

#[test]
fn another_theme_starts_without_the_last_ones_sizes() {
    let mut h = Harness::new(SLOT);
    let host = |_: Rect| vec2(120.0, 40.0);
    frame(&mut h, SIZE, &host);
    h.draw(SIZE);
    assert_eq!(slot_rect(&h).size(), vec2(120.0, 40.0));
    h.theme.key = "another".into();
    h.draw(SIZE);
    assert_eq!(slot_rect(&h).size(), Vec2::ZERO);
}
