use crate::model::Game;
use crate::theme::render::boxes::tests::{Harness, filled};
use crate::theme::{DeskPart, VarValue};
use egui::{Color32, Pos2, Rect, pos2, vec2};

const SIZE: egui::Vec2 = vec2(400.0, 300.0);

/// A scroll box of ten 50-point rects (the third a slot), and after it a Play slot 30 points
/// tall pinned to the bottom, the box filling the rest.
fn page() -> String {
    let mut items = String::new();
    for i in 0..10 {
        let keys = if i == 2 {
            "type = \"slot\"\nslot = \"description\"".to_string()
        } else {
            format!("type = \"rect\"\ncolor = \"#0000{i:02x}\"")
        };
        items += &format!("[[desktop.views.page.elements.children.children]]\n{keys}\nheight = 50\n");
    }
    format!(
        "[[desktop.views.page.elements]]\ntype = \"box\"\nlayout = \"dock\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"scroll\"\nid = \"list\"\ndock = \"fill\"\n{items}\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nheight = 30\ndock = \"bottom\"\n"
    )
}

fn wheel(h: &mut Harness, at: Pos2, dy: f32) -> egui::FullOutput {
    h.events.push(egui::Event::PointerMoved(at));
    h.events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    h.draw(SIZE)
}

/// Draw until egui has passed on all of the wheel's turns.
fn settle(h: &mut Harness) -> egui::FullOutput {
    for _ in 0..300 {
        let out = h.draw(SIZE);
        if !out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero() {
            return out;
        }
    }
    panic!("still scrolling");
}

fn slot(h: &Harness, name: &str) -> (Rect, Rect) {
    let (_, rect, clip) = h.last_output.slots.iter().find(|(s, ..)| s == name).unwrap();
    (*rect, *clip)
}

/// The top of the rect drawn in `colour`.
fn top_of(out: &egui::FullOutput, blue: u8) -> Option<f32> {
    // The wheel's turns come in smoothed steps, so to the nearest hundredth.
    let top = filled(out).iter().find(|(_, c)| *c == Color32::from_rgb(0, 0, blue)).map(|(r, _)| r.top());
    top.map(|t| (t * 100.0).round() / 100.0)
}

#[test]
fn the_wheel_moves_the_content_and_leaves_a_pinned_sibling_where_it_is() {
    let mut h = Harness::new(&page());
    let out = h.draw(SIZE);
    assert_eq!(top_of(&out, 1), Some(50.0));
    let play = slot(&h, "play");
    assert_eq!(play.0, Rect::from_min_size(pos2(0.0, 270.0), vec2(400.0, 30.0)));
    let (inside, inside_clip) = slot(&h, "description");
    assert_eq!(inside.top(), 100.0);
    wheel(&mut h, pos2(200.0, 100.0), -60.0);
    let out = settle(&mut h);
    assert_eq!(top_of(&out, 1), Some(-10.0), "moved up by the wheel's 60 points");
    assert_eq!(slot(&h, "play"), play, "the pinned slot is where it was");
    let (moved, clip) = slot(&h, "description");
    assert!((moved.top() - 40.0).abs() < 0.01, "a slot inside is moved: {moved:?}");
    assert_eq!(clip, inside_clip, "and cut to the box, which stays");
    // Past the end: as far as the content reaches (500 points in a 270-point box).
    wheel(&mut h, pos2(200.0, 100.0), -1000.0);
    let out = settle(&mut h);
    assert_eq!(top_of(&out, 9), Some(270.0 - 50.0));
    assert_eq!(slot(&h, "play"), play);
}

#[test]
fn the_wheel_off_the_box_scrolls_nothing() {
    let mut h = Harness::new(&page());
    h.draw(SIZE);
    wheel(&mut h, pos2(200.0, 285.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(50.0));
}

#[test]
fn another_game_starts_at_the_top() {
    let mut h = Harness::new(&page());
    h.draw(SIZE);
    wheel(&mut h, pos2(200.0, 100.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(-10.0));
    let first = std::mem::replace(&mut h.game, Game { id: 77, ..Game::blank("Another") });
    assert_eq!(top_of(&h.draw(SIZE), 1), Some(50.0));
    h.game = first;
    assert_eq!(top_of(&h.draw(SIZE), 1), Some(-10.0), "going back finds it where it was");
}

#[test]
fn a_part_at_rest_after_scrolling_asks_for_no_more_frames() {
    let mut h = Harness::new(&page());
    h.draw(SIZE);
    wheel(&mut h, pos2(200.0, 100.0), -60.0);
    settle(&mut h);
    let out = h.draw(SIZE);
    assert!(!out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero());
}

#[test]
fn the_wheel_scrolls_the_innermost_box_under_the_pointer() {
    // A strip of five 100-point rects that scrolls along, 50 points tall, at the top of a
    // scroll box of ten 50-point rects.
    let strip: String = (0..5)
        .map(|i| {
            format!(
                "[[desktop.views.page.elements.children.children]]\ntype = \"rect\"\ncolor = \"#00{:02x}00\"\nwidth = 100\n",
                i + 1
            )
        })
        .collect();
    let rows: String = (0..10)
        .map(|i| {
            format!(
                "[[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#0000{i:02x}\"\nheight = 50\n"
            )
        })
        .collect();
    let src = format!(
        "[[desktop.views.page.elements]]\ntype = \"scroll\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"scroll\"\ndirection = \"horizontal\"\nheight = 50\n\
         {strip}{rows}"
    );
    let mut h = Harness::new(&src);
    let left_of = |out: &egui::FullOutput, green: u8| {
        let r = filled(out).iter().find(|(_, c)| *c == Color32::from_rgb(0, green, 0)).map(|(r, _)| r.left());
        r.map(|l| l.round())
    };
    h.draw(SIZE);
    wheel(&mut h, pos2(50.0, 25.0), -60.0);
    let out = settle(&mut h);
    assert_eq!(left_of(&out, 1), Some(-60.0), "the strip moves along");
    assert_eq!(top_of(&out, 1), Some(100.0), "and the box it is in stays");
    wheel(&mut h, pos2(50.0, 200.0), -60.0);
    let out = settle(&mut h);
    assert_eq!(top_of(&out, 1), Some(40.0));
    assert_eq!(left_of(&out, 1), Some(-60.0));
    assert_eq!(filled(&out).iter().find(|(_, c)| c.g() == 1).unwrap().0.top().round(), -60.0, "the strip with it");
}

#[test]
fn a_box_whose_content_fits_leaves_the_wheel_to_the_box_around_it() {
    // A scroll box of one 50-point rect in a box 80 points tall, at the top of a scroll box of
    // ten 50-point rects.
    let rows: String = (1..11)
        .map(|i| {
            format!(
                "[[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#0000{i:02x}\"\nheight = 50\n"
            )
        })
        .collect();
    let src = format!(
        "[[desktop.views.page.elements]]\ntype = \"scroll\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"scroll\"\nheight = 80\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\ncolor = \"#000100\"\nheight = 50\n{rows}"
    );
    let mut h = Harness::new(&src);
    assert_eq!(top_of(&h.draw(SIZE), 1), Some(80.0));
    wheel(&mut h, pos2(50.0, 25.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(20.0));
}

#[test]
fn content_that_gets_shorter_shows_from_its_end_and_the_wheel_goes_on_from_there() {
    // Ten 50-point rows, the last six shown while "more" is on, in a 300-point box.
    let rows: String = (1..11)
        .map(|i| {
            let keys = if i > 4 { "visible_if = \"{var.more}\"\n" } else { "" };
            format!(
                "[[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#0000{i:02x}\"\nheight = 50\n{keys}"
            )
        })
        .collect();
    let src = format!(
        "[desktop.views.page]\nvars = {{ more = true }}\n[[desktop.views.page.elements]]\ntype = \"scroll\"\n{rows}"
    );
    let mut h = Harness::new(&src);
    let more =
        |h: &mut Harness, on| h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("more".into(), VarValue::Bool(on));
    h.draw(SIZE);
    wheel(&mut h, pos2(50.0, 100.0), -1000.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(-200.0));
    more(&mut h, false);
    assert_eq!(top_of(&h.draw(SIZE), 1), Some(0.0), "four rows fit");
    // In a lower window they don't: the box shows their end, and the wheel turns back from it.
    let low = vec2(400.0, 120.0);
    assert_eq!(top_of(&h.draw(low), 4), Some(70.0));
    h.events.push(egui::Event::PointerMoved(pos2(50.0, 60.0)));
    h.events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, 30.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    for _ in 0..60 {
        h.draw(low);
    }
    assert_eq!(top_of(&h.draw(low), 4), Some(100.0));
}

#[test]
fn a_popup_over_a_scroll_box_keeps_the_wheel_from_it() {
    let mut h = Harness::new(&page());
    h.host = Some(Box::new(|ui, _| {
        egui::Area::new(egui::Id::unique("popup")).order(egui::Order::Foreground).fixed_pos(pos2(0.0, 0.0)).show(
            ui.ctx(),
            |ui| {
                ui.allocate_exact_size(vec2(200.0, 150.0), egui::Sense::click());
            },
        );
    }));
    h.draw(SIZE);
    h.draw(SIZE);
    wheel(&mut h, pos2(100.0, 100.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(50.0));
    wheel(&mut h, pos2(300.0, 100.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 1), Some(-10.0), "beside it, the box scrolls");
}

#[test]
fn a_padded_box_that_scrolls_along_takes_the_wheels_turns() {
    let columns: String = (1..9)
        .map(|i| {
            format!(
                "[[desktop.views.page.elements.children]]\ntype = \"rect\"\ncolor = \"#0000{i:02x}\"\nwidth = 100.3\n"
            )
        })
        .collect();
    let src = format!(
        "[[desktop.views.page.elements]]\ntype = \"scroll\"\ndirection = \"horizontal\"\npadding = [3.3, 7.7, 1.1, 0.3]\n\
         border_width = 0.7\n{columns}"
    );
    let mut h = Harness::new(&src);
    h.corner = vec2(0.3, 0.7);
    let left = |out: &egui::FullOutput| filled(out).iter().find(|(_, c)| c.b() == 1).map(|(r, _)| r.left());
    let before = left(&h.draw(SIZE)).unwrap();
    wheel(&mut h, pos2(100.0, 100.0), -60.0);
    assert!((left(&settle(&mut h)).unwrap() - before + 60.0).abs() < 0.01);
}

#[test]
fn the_wheel_scrolls_over_a_button_painted_after_a_slot_in_the_box() {
    // The box's third row is a slot; the fifth takes clicks.
    let src = page().replacen("color = \"#000004\"", "color = \"#000004\"\naction = \"more\"", 1);
    let mut h = Harness::new(&src);
    h.draw(SIZE);
    assert_eq!(h.last_output.action_rects.len(), 1);
    wheel(&mut h, pos2(200.0, 225.0), -60.0);
    assert_eq!(top_of(&settle(&mut h), 4), Some(140.0));
}
