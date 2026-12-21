//! Element states: drawn from copies made ahead, so the pointer moving merges nothing; states
//! that place an element lay its part out again, the pointer finding it where it is without them.

use super::*;
use crate::theme::VarValue;
use crate::theme::render::prepare::MERGES;

const SIZE: Vec2 = vec2(400.0, 300.0);

fn merges() -> usize {
    MERGES.with(|m| m.get())
}

fn colours(out: &egui::FullOutput) -> Vec<Color32> {
    filled(out).iter().map(|(_, c)| *c).collect()
}

fn text_colours(out: &egui::FullOutput) -> Vec<Color32> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.sections[0].format.color),
            _ => None,
        })
        .collect()
}

fn hover(h: &mut Harness, at: Pos2) -> egui::FullOutput {
    h.events.push(egui::Event::PointerMoved(at));
    h.draw(SIZE)
}

/// A card box with a look for the pointer on anything in it, holding a button that looks
/// pressed while held, a rect for the pointer and a label for a variable.
const CARD: &str = "[desktop.views.page]\nvars = { on = false }\n\
    [[desktop.views.page.elements]]\ntype = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n\
    background = \"#000001\"\nstates = [{ when = \"{self.hovered}\", set = { background = \"#000002\" } }]\n\
    [[desktop.views.page.elements.children]]\ntype = \"text\"\nwidth = 100\nheight = 20\ntext = \"Play\"\n\
    action = \"play\"\nstyle = { color = \"#ffffff\" }\n\
    states = [{ when = \"{self.pressed}\", set = { style = { color = \"#ff0000\" } } }]\n\
    [[desktop.views.page.elements.children]]\ntype = \"rect\"\nwidth = 100\nheight = 20\ncolor = \"#010000\"\n\
    states = [{ when = \"{self.hovered}\", set = { color = \"#020000\" } }]\n\
    [[desktop.views.page.elements.children]]\ntype = \"rect\"\nwidth = 100\nheight = 20\ncolor = \"#030000\"\n\
    active_if = \"{var.on}\"\nstates = [{ when = \"{self.active}\", set = { color = \"#040000\" } }]\n";

#[test]
fn hover_press_and_active_looks_apply() {
    let mut h = Harness::new(CARD);
    let (box_off, box_on) = (Color32::from_rgb(0, 0, 1), Color32::from_rgb(0, 0, 2));
    let rgb = |r| Color32::from_rgb(r, 0, 0);
    assert_eq!(colours(&h.draw(SIZE)), [box_off, rgb(1), rgb(3)]);
    assert_eq!(
        colours(&hover(&mut h, pos2(50.0, 30.0))),
        [box_on, rgb(2), rgb(3)],
        "the box, hovered through its child"
    );
    assert_eq!(colours(&hover(&mut h, pos2(50.0, 10.0))), [box_on, rgb(1), rgb(3)]);
    assert_eq!(text_colours(&h.draw(SIZE)), [Color32::WHITE]);
    let button = |pressed| egui::Event::PointerButton {
        pos: pos2(50.0, 10.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.events.push(button(true));
    assert_eq!(text_colours(&h.draw(SIZE)), [Color32::RED]);
    h.events.push(button(false));
    assert_eq!(text_colours(&h.draw(SIZE)), [Color32::WHITE]);
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("on".into(), VarValue::Bool(true));
    assert_eq!(colours(&hover(&mut h, pos2(300.0, 200.0))), [box_off, rgb(1), rgb(4)], "active");
}

#[test]
fn the_pointer_moving_merges_nothing_and_allocates_no_more_than_a_still_frame() {
    let mut h = Harness::new(CARD);
    h.settle_fonts();
    h.draw(SIZE);
    let before = merges();
    for _ in 0..3 {
        hover(&mut h, pos2(50.0, 30.0));
        hover(&mut h, pos2(300.0, 200.0));
    }
    assert_eq!(merges(), before, "every look the pointer gives was made before it came");
    // The frame the look changes in does no more than the next, where nothing changes (egui
    // itself does more work while the pointer is on something it tracks).
    let mut allocations = |at| crate::test_support::allocations(|| hover(&mut h, at)).1;
    let (onto, resting_on) = (allocations(pos2(50.0, 30.0)), allocations(pos2(52.0, 30.0)));
    let (off, resting_off) = (allocations(pos2(300.0, 200.0)), allocations(pos2(302.0, 200.0)));
    assert!(onto <= resting_on && off <= resting_off, "onto {onto} then {resting_on}, off {off} then {resting_off}");
}

#[test]
fn a_state_that_moves_an_element_lays_out_once_and_keeps_its_hit_area() {
    let src = format!(
        "{PAGE}type = \"rect\"\nid = \"grow\"\nwidth = 100\nheight = 20\nhalign = \"left\"\nvalign = \"top\"\n\
         action = \"play\"\nstates = [{{ when = \"{{self.hovered}}\", set = {{ width = 200 }} }}]\n"
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.draw(SIZE);
    // Beside it, where only the moved element would be: never hovered.
    for _ in 0..10 {
        let out = hover(&mut h, pos2(150.0, 10.0));
        assert_eq!(filled(&out)[0].0.width(), 100.0);
    }
    // On it: laid out once with the state, then steady.
    let mut laid = 0;
    let mut widths = vec![];
    for _ in 0..10 {
        laid += layouts_in(|| widths.push(filled(&hover(&mut h, pos2(50.0, 10.0)))[0].0.width()));
    }
    assert_eq!(laid, 1, "{widths:?}");
    assert!(widths[1..].iter().all(|w| *w == 200.0), "{widths:?}");
    assert_eq!(h.last_output.action_rects, [r(0.0, 0.0, 100.0, 20.0)], "hit where it is without the state");
    // Off it, onto where it grew to: it shrinks, and the arrangement without the state is kept.
    let mut laid = 0;
    let mut widths = vec![];
    for _ in 0..10 {
        laid += layouts_in(|| widths.push(filled(&hover(&mut h, pos2(150.0, 10.0)))[0].0.width()));
    }
    assert_eq!(laid, 0, "{widths:?}");
    assert!(widths[1..].iter().all(|w| *w == 100.0), "{widths:?}");
}

#[test]
fn an_element_hidden_under_the_pointer_comes_back_without_its_hover_size() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ on = true }}\n{PAGE}type = \"rect\"\nwidth = 100\nheight = 20\n\
         halign = \"left\"\nvalign = \"top\"\nvisible_if = \"{{var.on}}\"\n\
         states = [{{ when = \"{{self.hovered}}\", set = {{ width = 200 }} }}]\n"
    );
    let mut h = Harness::new(&src);
    let width = |out: &egui::FullOutput| filled(out).first().map(|(r, _)| r.width());
    hover(&mut h, pos2(50.0, 10.0));
    hover(&mut h, pos2(50.0, 10.0));
    assert_eq!(width(&hover(&mut h, pos2(50.0, 10.0))), Some(200.0));
    let show = |h: &mut Harness, on| h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("on".into(), VarValue::Bool(on));
    show(&mut h, false);
    assert_eq!(width(&hover(&mut h, pos2(300.0, 200.0))), None);
    show(&mut h, true);
    assert_eq!(width(&h.draw(SIZE)), Some(100.0));
}

#[test]
fn an_element_its_hover_state_hides_stays_hidden_while_the_pointer_is_on_it() {
    let src = format!(
        "{PAGE}type = \"rect\"\nwidth = 100\nheight = 20\nhalign = \"left\"\nvalign = \"top\"\n\
         states = [{{ when = \"{{self.hovered}}\", set = {{ visible = false }} }}]\n"
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    assert_eq!(filled(&hover(&mut h, pos2(300.0, 200.0))).len(), 1);
    let shown: Vec<usize> = (0..10).map(|_| filled(&hover(&mut h, pos2(50.0, 10.0))).len()).collect();
    assert!(shown[1..].iter().all(|n| *n == 0), "{shown:?}");
    let shown: Vec<usize> = (0..10).map(|_| filled(&hover(&mut h, pos2(300.0, 200.0))).len()).collect();
    assert!(shown[1..].iter().all(|n| *n == 1), "{shown:?}");
}

#[test]
fn a_thousand_tiles_share_one_set_of_copies() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\ncolor = \"#010000\"\n\
        states = [{ when = \"{item.hovered}\", set = { color = \"#020000\" } }, \
        { when = \"{game.favorite}\", set = { opacity = 0.5 } }]\n";
    let mut h = Harness::new(src);
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> =
        (0..1000).map(|i| Game { id: i + 1, favorite: i % 3 == 0, ..Game::blank(&format!("Game {i}")) }).collect();
    let before = merges();
    let mut out = None;
    let laid = layouts_in(|| out = Some(h.draw_items(vec2(16.0, 10.0), &games)));
    assert_eq!(laid, 1);
    let out = out.unwrap();
    assert!(merges() - before <= 4, "a copy per mix, not per tile: {}", merges() - before);
    let hovered = colours(&out).iter().filter(|c| c.r() == 2).count();
    assert_eq!(hovered, 1, "the second tile is under the pointer");
}

#[test]
fn a_hover_state_can_show_another_picture() {
    let src = format!(
        "{PAGE}type = \"image\"\npath = \"a.png\"\nwidth = 100\nheight = 50\nhalign = \"left\"\nvalign = \"top\"\n\
         states = [{{ when = \"{{self.hovered}}\", set = {{ path = \"b.png\" }} }}]\n"
    );
    let mut h = Harness::with_files(&src, &[("a.png", 40, 20), ("b.png", 20, 40)]);
    let shown = |h: &Harness| {
        let cur = h.r.states.values().find_map(|s| s.fade.cur.clone()).unwrap_or_default();
        cur.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    };
    h.draw_until(SIZE, 100_000, &|h| shown(h) == "a.png");
    h.events.push(egui::Event::PointerMoved(pos2(20.0, 20.0)));
    h.draw_until(SIZE, 100_000, &|h| shown(h) == "b.png");
    h.events.push(egui::Event::PointerMoved(pos2(300.0, 200.0)));
    h.draw_until(SIZE, 100_000, &|h| shown(h) == "a.png");
}

/// The top of each clickable element of the last frame.
fn clickable(h: &Harness) -> Vec<f32> {
    h.last_output.action_rects.iter().map(|r| r.top()).collect()
}

#[test]
fn a_button_after_an_element_a_variable_resizes_or_hides_is_clicked_where_it_is_drawn() {
    // A body cut short until "more" is on, and a header that a variable hides, over a button.
    let src = format!(
        "[desktop.views.page]\nvars = {{ more = false, header = true }}\n\
         {PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n{}{}{}",
        child("header", "width = 50\nheight = 30\nstates = [{ when = \"!{var.header}\", set = { visible = false } }]"),
        child("body", "width = 50\nheight = 200\nstates = [{ when = \"!{var.more}\", set = { max = [9999, 60] } }]"),
        child("button", "width = 50\nheight = 20\naction = \"toggle:var.more\""),
    );
    let mut h = Harness::new(&src);
    h.draw(SIZE);
    assert_eq!(clickable(&h), [90.0]);
    h.click(SIZE, pos2(25.0, 100.0));
    h.draw(SIZE);
    assert_eq!(h.r.vars[&DeskPart::Page]["more"], VarValue::Bool(true));
    assert_eq!(clickable(&h), [230.0], "the body is its full height");
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("header".into(), VarValue::Bool(false));
    h.draw(SIZE);
    assert_eq!(clickable(&h), [200.0], "without the header");
}

#[test]
fn a_pointer_state_is_left_out_of_hit_areas_that_the_datas_states_move() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ wide = true }}\n\
         {PAGE}type = \"rect\"\nwidth = 50\nheight = 20\nhalign = \"left\"\nvalign = \"top\"\naction = \"play\"\n\
         states = [{{ when = \"{{var.wide}}\", set = {{ width = 100 }} }}, \
         {{ when = \"{{self.hovered}}\", set = {{ width = 200 }} }}]\n"
    );
    let mut h = Harness::new(&src);
    h.draw(SIZE);
    for _ in 0..3 {
        hover(&mut h, pos2(80.0, 10.0));
    }
    assert_eq!(filled(&h.draw(SIZE))[0].0.width(), 200.0);
    assert_eq!(h.last_output.action_rects, [r(0.0, 0.0, 100.0, 20.0)]);
}
