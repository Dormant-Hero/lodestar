//! Element states: drawn from copies made ahead, so the pointer moving merges nothing; states
//! that place an element lay its part out again, the pointer finding it where it is without them.

use super::*;
use crate::theme::VarValue;
use crate::theme::render::prepare::MERGES;
use crate::theme::render::states::AHEAD;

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

/// A 100 by 20 rect at the top left with `keys`.
fn one(keys: &str) -> Harness {
    let mut h = Harness::new(&format!(
        "[desktop.views.page]\nvars = {{ on = false }}\n\
         {PAGE}type = \"rect\"\nwidth = 100\nheight = 20\nhalign = \"left\"\nvalign = \"top\"\n{keys}\n"
    ));
    h.settle_fonts();
    h
}

/// Draw with the pointer at `at`, a button going down or up there (`press`), and give how many
/// rects the frame draws.
fn drawn_at(h: &mut Harness, at: Pos2, press: Option<(egui::PointerButton, bool)>) -> usize {
    if let Some((button, pressed)) = press {
        h.events.push(egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE });
    }
    filled(&hover(h, at)).len()
}

#[test]
fn an_element_hidden_while_the_pointer_is_off_it_stays_hidden_and_shows_on_it() {
    let mut h = one("states = [{ when = \"!{self.hovered}\", set = { visible = false } }]");
    let off: Vec<usize> = (0..10).map(|_| drawn_at(&mut h, pos2(300.0, 200.0), None)).collect();
    assert!(off[1..].iter().all(|n| *n == 0), "{off:?}");
    let out = (0..5).map(|_| h.draw(SIZE)).last().unwrap();
    assert!(!out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero(), "it rests");
    let on: Vec<usize> = (0..10).map(|_| drawn_at(&mut h, pos2(50.0, 10.0), None)).collect();
    assert!(on[1..].iter().all(|n| *n == 1), "{on:?}");
    let off: Vec<usize> = (0..10).map(|_| drawn_at(&mut h, pos2(300.0, 200.0), None)).collect();
    assert!(off[1..].iter().all(|n| *n == 0), "{off:?}");
}

/// Draw `n` frames with the pointer resting at `at`: how many rects each draws and whether it
/// asks for another frame.
fn resting(h: &mut Harness, at: Pos2, n: usize) -> Vec<(usize, bool)> {
    hover(h, at);
    let frames = (0..n).map(|_| h.draw(SIZE));
    frames
        .map(|out| (filled(&out).len(), out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero()))
        .collect()
}

#[test]
fn an_element_at_no_opacity_under_the_pointer_rests_whatever_its_state_places() {
    for (keys, drawn) in [
        ("states = [{ when = \"{self.hovered}\", set = { opacity = 0, width = 120 } }]", 0),
        ("opacity = 0\nstates = [{ when = \"{self.hovered}\", set = { width = 120 } }]", 0),
        ("opacity = 0\nstates = [{ when = \"{self.hovered}\", set = { opacity = 1, width = 120 } }]", 1),
        (
            "states = [{ when = \"!{var.on}\", set = { opacity = 0 } }, \
             { when = \"{self.hovered}\", set = { width = 120 } }]",
            0,
        ),
    ] {
        let mut h = one(keys);
        h.draw(SIZE);
        let frames = resting(&mut h, pos2(50.0, 10.0), 20);
        assert!(frames[5..].iter().all(|f| *f == (drawn, false)), "{keys}: {frames:?}");
        // Off it, it comes to rest as it was.
        let at_first = filled(&one(keys).draw(SIZE)).len();
        let frames = resting(&mut h, pos2(300.0, 200.0), 20);
        assert!(frames[5..].iter().all(|f| *f == (at_first, false)), "{keys}, off it: {frames:?}");
    }
}

#[test]
fn an_element_hidden_while_held_down_is_clicked_and_comes_back() {
    let mut h = one("action = \"play\"\nstates = [{ when = \"{self.pressed}\", set = { visible = false } }]");
    let at = pos2(50.0, 10.0);
    let main = egui::PointerButton::Primary;
    assert_eq!((drawn_at(&mut h, at, None), drawn_at(&mut h, at, None)), (1, 1));
    drawn_at(&mut h, at, Some((main, true)));
    assert_eq!((drawn_at(&mut h, at, None), drawn_at(&mut h, at, None)), (0, 0), "hidden while held");
    drawn_at(&mut h, at, Some((main, false)));
    assert_eq!(h.last_output.acted.len(), 1, "letting go clicks it");
    assert_eq!((drawn_at(&mut h, at, None), drawn_at(&mut h, at, None)), (1, 1));
}

#[test]
fn only_the_main_button_holds_an_element_down() {
    let mut h = one(
        "action = \"play\"\ncolor = \"#010000\"\nstates = [{ when = \"{self.pressed}\", set = { color = \"#020000\" } }]",
    );
    let at = pos2(50.0, 10.0);
    let button =
        |button, pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
    hover(&mut h, at);
    hover(&mut h, at);
    for (which, red) in [(egui::PointerButton::Secondary, 1), (egui::PointerButton::Primary, 2)] {
        h.events.push(button(which, true));
        assert_eq!(colours(&h.draw(SIZE)), [Color32::from_rgb(red, 0, 0)], "{which:?}");
        h.events.push(button(which, false));
        assert_eq!(colours(&h.draw(SIZE)), [Color32::from_rgb(1, 0, 0)]);
    }
}

#[test]
fn a_states_opacity_fades_a_box_with_what_is_in_it_and_shows_what_starts_at_none() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ faded = true, shown = false }}\n\
         {PAGE}type = \"box\"\nlayout = \"stack\"\nbackground = \"#ffffff\"\n\
         states = [{{ when = \"{{var.faded}}\", set = {{ opacity = 0.5 }} }}]\n{}\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nheight = 20\n\
         {PAGE}type = \"box\"\nid = \"over\"\nlayout = \"stack\"\nopacity = 0\n\
         states = [{{ when = \"{{var.shown}}\", set = {{ opacity = 1 }} }}]\n{}\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"more\"\nheight = 20\n",
        child("in", "height = 20\ncolor = \"#ffffff\""),
        child("button", "height = 20\ncolor = \"#ffffff\"\naction = \"play\""),
    );
    let mut h = Harness::new(&src);
    let alphas = |out: &egui::FullOutput| -> Vec<u8> { filled(out).iter().map(|(_, c)| c.a()).collect() };
    let slots = |h: &Harness| h.last_output.slots.len();
    assert_eq!(alphas(&h.draw(SIZE)), [128, 128], "the box and the rect in it");
    assert_eq!((slots(&h), h.last_output.action_rects.len()), (1, 0), "nothing of a box at no opacity");
    let set = |h: &mut Harness, name: &str, on| {
        h.r.vars.get_mut(&DeskPart::Page).unwrap().insert(name.into(), VarValue::Bool(on))
    };
    set(&mut h, "faded", false);
    set(&mut h, "shown", true);
    assert_eq!(alphas(&h.draw(SIZE)), [255, 255, 255]);
    assert_eq!((slots(&h), h.last_output.action_rects.len()), (2, 1));
}

#[test]
fn a_tiles_overlay_shows_on_the_hovered_tile_alone() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\ncolor = \"#ffffff\"\nopacity = 0\n\
        states = [{ when = \"{item.hovered}\", set = { opacity = 1 } }]\n";
    let mut h = Harness::new(src);
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..5).map(|i| Game { id: i + 1, ..Game::blank("G") }).collect();
    let out = h.draw_items(vec2(100.0, 100.0), &games);
    assert_eq!(filled(&out).iter().map(|(r, _)| r.left()).collect::<Vec<_>>(), [100.0]);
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

#[test]
fn a_state_that_shows_an_element_draws_it_and_what_is_in_it() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ more = false }}\n\
         {PAGE}type = \"box\"\nlayout = \"stack\"\nvisible = false\nbackground = \"#000001\"\n\
         states = [{{ when = \"{{var.more}}\", set = {{ visible = true }} }}]\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{{game.name}}\"\n"
    );
    let mut h = Harness::new(&src);
    let out = h.draw(SIZE);
    assert!(filled(&out).is_empty() && texts_drawn(&out).is_empty());
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("more".into(), VarValue::Bool(true));
    let out = h.draw(SIZE);
    assert_eq!((filled(&out).len(), texts_drawn(&out)), (1, vec!["Celeste".to_string()]));
    // What is in it counts for the layout while it shows.
    h.settle_fonts();
    h.game = Game { id: 7, ..Game::blank("Celeste, the mountain") };
    assert_eq!(layouts_in(|| drop(h.draw(SIZE))), 1);
}

#[test]
fn a_state_keeps_the_colours_and_sizes_named_in_the_palette() {
    let src = "[palette]\nink = \"#010203\"\nwide = 80\n\n[desktop.views.page]\nvars = { on = false }\n\
        [[desktop.views.page.elements]]\ntype = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n\
        background = \"@ink\"\npadding = \"@wide\"\n\
        states = [{ when = \"{var.on}\", set = { margin = \"@wide\", corner_radius = 3 } }]\n\
        [[desktop.views.page.elements.children]]\ntype = \"rect\"\nwidth = 10\nheight = 10\ncolor = \"@ink\"\n\
        states = [{ when = \"{var.on}\", set = { opacity = 0.5 } }, { when = \"!{var.on}\", set = { color = \"@ink/80\" } }]\n";
    let mut h = Harness::new(src);
    let ink = Color32::from_rgb(1, 2, 3);
    let faded = Color32::from_rgba_unmultiplied(1, 2, 3, 0x80);
    let out = filled(&h.draw(SIZE));
    assert_eq!(out, [(r(0.0, 0.0, 170.0, 170.0), ink), (r(80.0, 80.0, 10.0, 10.0), faded)]);
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("on".into(), VarValue::Bool(true));
    let out = filled(&h.draw(SIZE));
    assert_eq!(out[0], (r(80.0, 80.0, 170.0, 170.0), ink), "both lengths and the colour");
    assert_eq!(out[1].0, r(160.0, 160.0, 10.0, 10.0));
    assert_eq!(out[1].1.a(), 0x80, "the colour, at half its opacity");
}

#[test]
fn a_state_that_changes_a_texts_words_or_font_makes_room_for_them() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ long = false, big = false }}\n\
         {PAGE}type = \"text\"\nid = \"t\"\ntext = \"Short\"\nhalign = \"left\"\nvalign = \"top\"\n\
         padding = [4, 2]\nstyle = {{ font_size = 14.0 }}\n\
         states = [{{ when = \"{{var.long}}\", set = {{ text = \"Much longer than that, {{game.name}}\" }} }}, \
         {{ when = \"{{var.big}}\", set = {{ padding = [30, 20, 30, 20], style = {{ font_size = 30.0 }} }} }}, \
         {{ when = \"{{self.hovered}}\", set = {{ style = {{ color = \"#ff0000\" }} }} }}]\n"
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    let galley = |out: &egui::FullOutput| {
        let text = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.pos, t.galley.clone())),
            _ => None,
        });
        text.unwrap()
    };
    let set = |h: &mut Harness, name: &str| {
        h.r.vars.get_mut(&DeskPart::Page).unwrap().insert(name.into(), VarValue::Bool(true))
    };
    h.draw(SIZE);
    let short = rect_of("t");
    set(&mut h, "long");
    let (_, g) = galley(&h.draw(SIZE));
    assert_eq!(g.text(), "Much longer than that, Celeste");
    assert!(rect_of("t").width() > short.width() * 2.0 && g.rows.len() == 1);
    let long = rect_of("t");
    set(&mut h, "big");
    let (at, g) = galley(&h.draw(SIZE));
    assert!(rect_of("t").height() > long.height() + 36.0, "{:?} {long:?}", rect_of("t"));
    assert_eq!((g.text(), g.rows.len()), ("Much longer than that, Celeste", 1));
    assert!(at.x >= 30.0 && at.y >= 20.0, "drawn inside its new padding: {at:?}");
    // Another colour takes no other room.
    assert_eq!(layouts_in(|| drop(hover(&mut h, pos2(50.0, 30.0)))), 0);
    assert_eq!(layouts_in(|| drop(h.draw(SIZE))), 0);
}

#[test]
fn a_state_is_laid_over_an_element_once_for_all_its_copies_and_sizes() {
    // A box of 60 rects with a look for the pointer, and a chip per tag with one too.
    let rects: String = (0..60).map(|_| child("in", "width = 5\nheight = 5\ncolor = \"#010000\"")).collect();
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"wrap\"\nbackground = \"#000001\"\n\
         states = [{{ when = \"{{self.hovered}}\", set = {{ background = \"#000002\" }} }}]\n{rects}\
         {PAGE}type = \"box\"\nlayout = \"wrap\"\nrepeat = \"{{game.tags}}\"\n{}",
        child("chip", "width = 5\nheight = 5\nstates = [{ when = \"{self.hovered}\", set = { color = \"#020000\" } }]")
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.game.tags = (0..200).map(|i| format!("t{i}")).collect();
    let before = merges();
    h.draw(SIZE);
    assert_eq!(merges() - before, 2, "the box's look and the chips'");
    for w in 0..10 {
        h.draw(vec2(300.0 + w as f32, 300.0));
    }
    assert_eq!(merges() - before, 2, "at any size");
}

#[test]
fn states_that_push_each_others_elements_out_come_to_rest() {
    // The first rect fills the part until the pointer is on it. That makes room for the second,
    // whose state takes it out again while the pointer isn't on it.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"dock\"\n{}{}",
        child(
            "first",
            "dock = \"left\"\nwidth = 400\ncolor = \"#010000\"\n\
             states = [{ when = \"{self.hovered}\", set = { width = 100 } }]"
        ),
        child("second", "color = \"#020000\"\nstates = [{ when = \"!{self.hovered}\", set = { visible = false } }]"),
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.draw(SIZE);
    let frames = resting(&mut h, pos2(50.0, 10.0), 20);
    let last = frames[19];
    assert!(!last.1 && frames[10..].iter().all(|f| *f == last), "{frames:?}");
    // The pointer off the first, it fills the part again, and on it once more it makes room.
    resting(&mut h, pos2(50.0, 400.0), 5);
    assert_eq!(filled(&h.draw(SIZE))[0].0.width(), 400.0);
    resting(&mut h, pos2(60.0, 10.0), 5);
    assert_eq!(filled(&h.draw(SIZE))[0].0.width(), 100.0);
}

#[test]
fn a_part_with_many_looks_makes_the_last_ones_as_the_pointer_comes_to_them() {
    // 300 rects with 15 mixes of pointer states each: 4,500.
    let states: Vec<String> = ["hovered", "pressed", "hovered", "pressed"]
        .iter()
        .enumerate()
        .map(|(i, on)| format!("{{ when = \"{{self.{on}}}\", set = {{ color = \"#0{}0000\" }} }}", i + 2))
        .collect();
    let rects = child("k", &format!("height = 1\ncolor = \"#010000\"\nstates = [{}]", states.join(", "))).repeat(300);
    let mut h = Harness::new(&format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{rects}"));
    h.settle_fonts();
    let before = merges();
    h.draw(SIZE);
    let ahead = merges() - before;
    assert!(ahead > AHEAD - 15 && ahead <= AHEAD, "{ahead}");
    let said: Vec<(Limit, &str)> = h.last_output.cuts.iter().map(|c| (c.limit, c.id.as_str())).collect();
    assert_eq!(said, [(Limit::Ahead, "k")]);
    for (y, more) in [(0.5, 0), (299.5, 1)] {
        let before = merges();
        hover(&mut h, pos2(50.0, y));
        let out = hover(&mut h, pos2(51.0, y));
        assert_eq!(filled(&out)[y as usize].1, Color32::from_rgb(4, 0, 0), "{y}");
        assert_eq!(merges() - before, more, "{y}");
    }
}

#[test]
fn a_state_without_a_condition_never_holds() {
    let mut h = one(
        "states = [{ set = { color = \"#020000\", height = 40 } }, { when = \"\", set = { color = \"#030000\" } }]",
    );
    let drawn = filled(&h.draw(SIZE));
    let mut plain = one("");
    assert_eq!(drawn, filled(&plain.draw(SIZE)));
}

#[test]
fn finding_the_pointer_takes_nothing_from_what_a_part_may_draw() {
    // Laying the part out and finding what is under the pointer read more together than a pass
    // may, and drawing it takes over half the looks a part draws.
    let long = "{game.tags} contains zz";
    let long = format!("hidden_if = \"{long}\"\nstates = [{{ when = \"{long}\", set = {{ color = \"#040000\" }} }}]");
    let look = "states = [{ when = \"{game.name}\", set = { color = \"#020000\" } }]";
    let moves = "color = \"#030000\"\nstates = [{ when = \"{self.hovered}\", set = { valign = \"top\" } }]";
    let text = format!("text = \"{}\"\nmax_lines = 1\nwidth = 100\nheight = 20", "x".repeat(120_000));
    let kids = child("w", &text).replace("\"rect\"", "\"text\"")
        + &child("t", &format!("height = 1\n{long}")).repeat(30)
        + &child("k", &format!("height = 1\n{look}")).repeat(3_100)
        + &child("last", &format!("valign = \"bottom\"\nheight = 20\n{moves}"));
    let mut h = Harness::new(&format!("{PAGE}type = \"box\"\nlayout = \"overlay\"\n{kids}"));
    h.settle_fonts();
    h.game.tags = (0..1_000).map(|i| format!("tag-{i}")).collect();
    h.draw(SIZE);
    let at = filled(&h.draw(SIZE)).last().unwrap().0.center();
    hover(&mut h, at);
    for _ in 0..3 {
        // The pointer finds it where it is without the state, and nowhere else.
        let last = *filled(&hover(&mut h, at)).last().unwrap();
        assert_eq!((last.0.top(), last.1), (0.0, Color32::from_rgb(3, 0, 0)));
    }
    assert_eq!(h.last_output.cuts, []);
}

#[test]
fn an_active_element_is_placed_by_its_active_state() {
    let mut h = one("active_if = \"{var.on}\"\nstates = [{ when = \"{self.active}\", set = { height = 40 } }]");
    let height = |h: &mut Harness| filled(&h.draw(SIZE))[0].0.height();
    assert_eq!(height(&mut h), 20.0);
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("on".into(), VarValue::Bool(true));
    assert_eq!(height(&mut h), 40.0);
}

#[test]
fn another_theme_starts_without_the_last_ones_hover_sizes() {
    let mut h = one("states = [{ when = \"{self.hovered}\", set = { width = 200 } }]");
    hover(&mut h, pos2(50.0, 10.0));
    let width = |out: egui::FullOutput| filled(&out)[0].0.width();
    assert_eq!(width(h.draw(SIZE)), 200.0);
    h.theme.key = "another".into();
    assert_eq!(width(hover(&mut h, pos2(300.0, 200.0))), 100.0);
}
