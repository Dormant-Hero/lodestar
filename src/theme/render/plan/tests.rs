use super::*;
use crate::theme::render::boxes::tests::{Harness, filled};

const PAGE: &str = "[[desktop.views.page.elements]]\n";

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// A part with a play button: a rect behind it, one over it (`z = 2`) and one beside it.
const BUTTON: &str = "[[desktop.views.page.elements]]\ntype = \"box\"\nlayout = \"overlay\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#010000\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nwidth = 120\nheight = 40\n\
    [[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#020000\"\nz = 2\nwidth = 10\nheight = 10\n\
    [[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#030000\"\nwidth = 5\nheight = 5\n";

#[test]
fn a_slot_splits_the_paint_so_what_is_above_it_paints_after_it() {
    let mut h = Harness::new(BUTTON);
    let out = h.draw(vec2(400.0, 300.0));
    // The box, the rect behind, the one beside (file order), the slot, then the rect over it.
    let shape: Vec<String> =
        h.r.steps
            .iter()
            .map(|s| match s {
                Step::Paint(r) => format!("paint {r:?}"),
                Step::Slot { piece, .. } => format!("slot {piece}"),
            })
            .collect();
    assert_eq!(shape, ["paint 0..2", "slot 2", "paint 3..5"]);
    let reds: Vec<u8> = filled(&out).iter().map(|(_, c)| c.r()).collect();
    assert_eq!(reds, [1, 3, 2]);
    assert_eq!(out_slots(&mut h, vec2(400.0, 300.0)), [("play".to_string(), r(140.0, 130.0, 120.0, 40.0))]);
    assert_eq!(out_slots(&mut h, vec2(800.0, 200.0)), [("play".to_string(), r(340.0, 80.0, 120.0, 40.0))]);
}

/// The slots a frame reports (name, rect).
fn out_slots(h: &mut Harness, size: Vec2) -> Vec<(String, Rect)> {
    h.draw(size);
    h.last_output.slots.iter().map(|s| (s.slot.clone(), s.rect)).collect()
}

#[test]
fn a_part_reports_each_slot_with_its_clip() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nclip = true\nheight = 50\nvalign = \"top\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"search\"\nheight = 30\n\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nheight = 30\n\
         {PAGE}type = \"slot\"\nslot = \"hidden\"\nvisible_if = \"{{game.favorite}}\"\n"
    );
    let mut h = Harness::new(&src);
    h.draw(vec2(400.0, 300.0));
    let slots = &h.last_output.slots;
    assert_eq!(slots.len(), 2, "a slot that doesn't show isn't reported: {slots:?}");
    assert_eq!(
        (slots[0].slot.as_str(), slots[0].rect, slots[0].clip),
        ("search", r(0.0, 0.0, 400.0, 30.0), r(0.0, 0.0, 400.0, 50.0))
    );
    assert_eq!(
        (slots[1].slot.as_str(), slots[1].rect, slots[1].clip),
        ("play", r(0.0, 30.0, 400.0, 30.0), r(0.0, 0.0, 400.0, 50.0))
    );
}

#[test]
fn a_box_that_doesnt_show_leaves_out_its_slots_and_paint() {
    // Faded out, it keeps its place in the layout, so it is the paint that leaves it out; in a
    // tile, so is one its condition hides.
    let faded = BUTTON.replace("layout = \"overlay\"\n", "layout = \"overlay\"\nopacity = 0\n");
    let hidden = BUTTON
        .replace("layout = \"overlay\"\n", "layout = \"overlay\"\nvisible_if = \"{game.favorite}\"\n")
        .replace("desktop.views.page", "desktop.views.tile");
    for (src, part) in [(faded, DeskPart::Page), (hidden, DeskPart::Tile)] {
        let mut h = Harness::new(&src);
        h.part = part;
        let out = h.draw(vec2(400.0, 300.0));
        assert!(h.r.steps.is_empty(), "{part:?}");
        assert!(h.last_output.slots.is_empty() && filled(&out).is_empty(), "{part:?}");
    }
}
