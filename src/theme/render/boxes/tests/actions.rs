//! Clicking a desktop part's elements: egui finds what is under the pointer, so a popup above
//! the part blocks it and Lodestar's own controls take the clicks the theme leaves them.

use super::*;
use crate::theme::VarValue;
use crate::theme::render::actions::{Act, Acted, FilterField};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SIZE: Vec2 = vec2(400.0, 300.0);

/// Three chips side by side, one per genre, each filtering by its own.
fn chips() -> Harness {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\ndirection = \"horizontal\"\nhalign = \"left\"\nvalign = \"top\"\n\
         repeat = \"{{game.genres}}\"\n{}",
        child("chip", "width = 50\nheight = 20\naction = \"filter:genre:{each}\"")
    );
    let mut h = Harness::new(&src);
    h.game.meta.genres = vec!["Puzzle".into(), "Platformer".into(), "Indie".into()];
    h
}

fn centre(r: engine::Rect) -> Pos2 {
    pos2(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn each_repeated_copy_takes_its_own_click() {
    let mut h = chips();
    h.draw(SIZE);
    assert_eq!(
        h.last_output.action_rects,
        [r(0.0, 0.0, 50.0, 20.0), r(50.0, 0.0, 50.0, 20.0), r(100.0, 0.0, 50.0, 20.0)]
    );
    let out = h.click(SIZE, centre(all_of("chip")[1]));
    let filter = Act::Filter(FilterField::Genre, Some("Platformer".into()));
    assert_eq!(out.acted, [Acted { acts: vec![filter], item: None, id: "chip".into(), copy: Some(1) }]);
    h.draw(SIZE);
    assert!(h.last_output.acted.is_empty(), "a click reports once");
}

#[test]
fn a_part_that_takes_no_clicks_reports_none() {
    let mut h = chips();
    h.interactive = false;
    h.draw(SIZE);
    let out = h.click(SIZE, centre(all_of("chip")[0]));
    assert!(out.acted.is_empty() && out.action_rects.is_empty());
}

#[test]
fn a_popup_over_an_element_blocks_its_click_and_its_pointer() {
    let mut h = chips();
    h.draw(SIZE);
    let at = centre(all_of("chip")[0]);
    let hover = |h: &mut Harness| {
        h.events.push(egui::Event::PointerMoved(at));
        h.draw(SIZE).platform_output.cursor_icon
    };
    assert_eq!(hover(&mut h), egui::CursorIcon::PointingHand);
    h.host = Some(Box::new(|ui, _| {
        egui::Area::new(egui::Id::unique("popup")).order(egui::Order::Foreground).fixed_pos(pos2(0.0, 0.0)).show(
            ui.ctx(),
            |ui| {
                ui.allocate_exact_size(vec2(120.0, 60.0), egui::Sense::click());
            },
        );
    }));
    // An area shows from its second frame.
    h.draw(SIZE);
    h.draw(SIZE);
    assert_eq!(hover(&mut h), egui::CursorIcon::Default);
    assert!(h.click(SIZE, at).acted.is_empty());
}

/// A control as the host draws one: in the layer the part says, a grey rect that takes clicks.
fn control(ui: &mut egui::Ui, spot: &SlotSpot) -> egui::Response {
    let ui = ui.new_child(egui::UiBuilder::new().layer_id(spot.layer));
    ui.painter().rect_filled(spot.rect, 0.0, Color32::from_rgb(9, 9, 9));
    ui.interact(spot.rect, egui::Id::unique(&spot.slot), egui::Sense::click())
}

/// A part with Lodestar's Play button in it and a rect painted over the button, with `keys`.
fn over_play(keys: &str) -> (Harness, Rc<Cell<usize>>) {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"overlay\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"under\"\naction = \"menu\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nwidth = 120\nheight = 40\n\
         [[desktop.views.page.elements.children]]\ntype = \"rect\"\nid = \"over\"\nwidth = 120\nheight = 40\n\
         color = \"#ffffff40\"\n{keys}\n"
    );
    let mut h = Harness::new(&src);
    let played = Rc::new(Cell::new(0));
    let count = played.clone();
    // The host draws its button where the part says, after the part.
    h.host = Some(Box::new(move |ui, said| {
        for spot in said.slots.iter().filter(|s| s.slot == "play") {
            if control(ui, spot).clicked() {
                count.set(count.get() + 1);
            }
        }
    }));
    (h, played)
}

#[test]
fn a_click_on_decoration_over_a_control_reaches_the_control() {
    let (mut h, played) = over_play("");
    let out = h.click(SIZE, pos2(200.0, 150.0));
    assert_eq!(played.get(), 1);
    assert!(out.acted.is_empty(), "neither the decoration nor the rect under the button: {:?}", out.acted);
    // Beside the button, the rect under it takes the click.
    let out = h.click(SIZE, pos2(20.0, 20.0));
    assert_eq!(out.acted.iter().map(|a| a.acts.clone()).collect::<Vec<_>>(), [vec![Act::Menu]]);
    assert_eq!(played.get(), 1);
}

#[test]
fn an_element_with_an_action_over_a_control_takes_its_click() {
    let (mut h, played) = over_play("action = \"more\"");
    let out = h.click(SIZE, pos2(200.0, 150.0));
    assert_eq!(
        out.acted.iter().map(|a| (a.id.as_str(), a.acts.clone())).collect::<Vec<_>>(),
        [("over", vec![Act::More])]
    );
    assert_eq!(played.get(), 0);
}

#[test]
fn between_two_controls_what_is_painted_on_top_gets_the_click() {
    // Paint order: Play over the left half, a button over the middle, More over the right half.
    let part = |kind: &str, keys: &str| {
        format!("[[desktop.views.page.elements.children]]\ntype = \"{kind}\"\nvalign = \"top\"\nheight = 40\n{keys}\n")
    };
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"overlay\"\n{}{}{}",
        part("slot", "slot = \"play\"\nhalign = \"left\"\nwidth = 200"),
        part("rect", "action = \"menu\"\nhalign = \"center\"\nwidth = 200\ncolor = \"#010101\""),
        part("slot", "slot = \"more\"\nhalign = \"right\"\nwidth = 200"),
    );
    let mut h = Harness::new(&src);
    let clicked: Rc<RefCell<Vec<String>>> = Rc::default();
    let said_so = clicked.clone();
    h.host = Some(Box::new(move |ui, said| {
        for spot in &said.slots {
            if control(ui, spot).clicked() {
                said_so.borrow_mut().push(spot.slot.clone());
            }
        }
    }));
    let out = h.draw(SIZE);
    let grey = Color32::from_rgb(9, 9, 9);
    let order: Vec<_> = filled(&out).iter().map(|(r, c)| (r.left(), *c)).collect();
    assert_eq!(order, [(0.0, grey), (100.0, Color32::from_rgb(1, 1, 1)), (200.0, grey)]);
    // Only Play, Play under the button, the button under More, only More.
    let mut acted = vec![];
    for x in [50.0, 150.0, 250.0, 350.0] {
        let out = h.click(SIZE, pos2(x, 20.0));
        acted.push((out.acted.len(), clicked.take()));
    }
    let on = |name: &str| (0, vec![name.to_string()]);
    assert_eq!(acted, [on("play"), (1, vec![]), on("more"), on("more")]);
}

#[test]
fn set_and_toggle_change_the_parts_variables_themselves() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ tab = 0, more = false }}\n\
         {PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n{}{}{}",
        child("tab", "width = 50\nheight = 20\naction = [\"set:var.tab=2\", \"search\"]"),
        child("more", "width = 50\nheight = 20\naction = \"toggle:var.more\""),
        "[[desktop.views.page.elements.children]]\ntype = \"text\"\ntext = \"{var.tab}|{var.more}\"\n",
    );
    let mut h = Harness::new(&src);
    let out = h.click(SIZE, pos2(25.0, 10.0));
    assert_eq!(
        out.acted.iter().map(|a| a.acts.clone()).collect::<Vec<_>>(),
        [vec![Act::Search]],
        "the host runs the rest"
    );
    assert_eq!(h.r.vars[&DeskPart::Page]["tab"], VarValue::Integer(2));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["2|"]);
    assert!(h.click(SIZE, pos2(25.0, 30.0)).acted.is_empty());
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["2|true"]);
    h.click(SIZE, pos2(25.0, 30.0));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["2|"]);
}

#[test]
fn a_list_of_actions_reads_the_variables_the_ones_before_it_set() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ tab = 1, last = 0 }}\n\
         {PAGE}type = \"rect\"\naction = [\"set:var.tab=2\", \"set:var.last={{var.tab}}\", \"filter:tag:{{var.last}}\"]\n"
    );
    let mut h = Harness::new(&src);
    let out = h.click(SIZE, pos2(20.0, 20.0));
    assert_eq!(out.acted[0].acts, [Act::Filter(FilterField::Tag, Some("2".into()))]);
    assert_eq!(h.r.vars[&DeskPart::Page]["last"], VarValue::Integer(2));
}

#[test]
fn a_filter_whose_value_comes_out_empty_is_left_out() {
    let clicked = |action: &str, publisher: Option<&str>| {
        let mut h = Harness::new(&format!("{PAGE}type = \"rect\"\naction = {action}\n"));
        h.game.meta.publisher = publisher.map(String::from);
        let acted = h.click(SIZE, pos2(20.0, 20.0)).acted;
        acted.into_iter().map(|a| a.acts).collect::<Vec<_>>()
    };
    let filter = |v: &str| Act::Filter(FilterField::Developer, Some(v.into()));
    let one = "\"filter:developer:{game.publisher}\"";
    assert_eq!(clicked(one, Some("Maddy")), [vec![filter("Maddy")]]);
    assert!(clicked(one, None).is_empty(), "not the game's own developer");
    let list = "[\"select\", \"filter:developer:{game.publisher}\", \"play\"]";
    assert_eq!(clicked(list, None), [vec![Act::Select, Act::Play]], "the rest still runs");
}

#[test]
fn a_variable_takes_any_number_and_copies_a_false_value() {
    let src = format!(
        "[desktop.views.page]\nvars = {{ zoom = 1, on = true, name = \"a\", copy = 0.5 }}\n\
         {PAGE}type = \"rect\"\naction = [\"set:var.zoom=1.5\", \"set:var.on={{ui.show_names}}\", \
         \"set:var.name={{game.series}}\", \"set:var.copy={{var.zoom}}\", \"set:var.copy=wide\"]\n"
    );
    let mut h = Harness::new(&src);
    h.ui.show_names = false;
    h.click(SIZE, pos2(20.0, 20.0));
    let vars = &h.r.vars[&DeskPart::Page];
    assert_eq!((&vars["zoom"], &vars["copy"]), (&VarValue::Float(1.5), &VarValue::Float(1.5)));
    assert_eq!((&vars["on"], &vars["name"]), (&VarValue::Bool(false), &VarValue::Text(String::new())));
}

fn key(h: &mut Harness, key: egui::Key) -> egui::FullOutput {
    let modifiers = egui::Modifiers::NONE;
    h.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
    h.draw(SIZE)
}

#[test]
fn tab_outlines_each_clickable_element_in_turn_and_enter_clicks_it() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n{}{}{}",
        child("first", "width = 50\nheight = 20\naction = \"play\""),
        child("tip", "width = 50\nheight = 20\ntooltip = \"Only a tip\""),
        child("last", "width = 50\nheight = 20\naction = \"menu\""),
    );
    let mut h = Harness::new(&src);
    let outlined = |out: &egui::FullOutput| -> Vec<Rect> {
        let strokes = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.stroke.width > 0.0 => Some(r.rect),
            _ => None,
        });
        strokes.collect()
    };
    assert!(outlined(&h.draw(SIZE)).is_empty());
    key(&mut h, egui::Key::Tab);
    assert_eq!(outlined(&h.draw(SIZE)), [r(0.0, 0.0, 50.0, 20.0)]);
    key(&mut h, egui::Key::Tab);
    assert_eq!(outlined(&h.draw(SIZE)), [r(0.0, 40.0, 50.0, 20.0)], "a tip takes no focus");
    key(&mut h, egui::Key::Enter);
    assert_eq!(h.last_output.acted.iter().map(|a| a.acts.clone()).collect::<Vec<_>>(), [vec![Act::Menu]]);
}

#[test]
fn an_action_the_desktop_cant_run_leaves_the_element_unclickable() {
    let src = format!("{PAGE}type = \"rect\"\naction = \"next_collection\"\n");
    let mut h = Harness::new(&src);
    let out = h.click(SIZE, pos2(20.0, 20.0));
    assert!(out.acted.is_empty() && out.action_rects.is_empty());
}

/// Rest the pointer on `at` for a few frames, tips showing at once, and return the texts the
/// last frame drew.
fn rest(h: &mut Harness, at: Pos2) -> Vec<String> {
    h.ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    h.draw(SIZE);
    h.events.push(egui::Event::PointerMoved(at));
    h.draw(SIZE);
    h.draw(SIZE);
    texts_drawn(&h.draw(SIZE))
}

#[test]
fn resting_on_an_element_shows_its_tip_with_its_bindings() {
    let src = format!(
        "{PAGE}type = \"rect\"\nwidth = 50\nheight = 20\nhalign = \"left\"\nvalign = \"top\"\ntooltip = \"Play {{game.name}}\"\n"
    );
    let mut h = Harness::new(&src);
    assert_eq!(rest(&mut h, pos2(10.0, 10.0)), ["Play Celeste"]);
    assert!(h.last_output.action_rects.is_empty(), "a tip alone isn't clickable");
    assert!(rest(&mut h, pos2(100.0, 100.0)).is_empty(), "off the element");
}

/// A row per link of the game, each opening its link, with `keys` on the row.
fn links(keys: &str, urls: &[&str]) -> Harness {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\nrepeat = \"{{game.links}}\"\n{}",
        child("link", &format!("width = 50\nheight = 20\naction = \"link:{{each.url}}\"\n{keys}"))
    );
    let mut h = Harness::new(&src);
    h.game.meta.links = urls
        .iter()
        .enumerate()
        .map(|(i, url)| crate::model::GameLink { name: format!("Link {i}"), url: url.to_string() })
        .collect();
    h
}

#[test]
fn a_link_shows_where_it_goes_beside_the_themes_tip() {
    let mut h = links("", &["https://wiki.example/celeste"]);
    assert_eq!(rest(&mut h, pos2(10.0, 10.0)), ["https://wiki.example/celeste"]);
    let mut h = links("tooltip = \"Open {each.name}\"", &["https://wiki.example/celeste"]);
    assert_eq!(rest(&mut h, pos2(10.0, 10.0)), ["Open Link 0\nhttps://wiki.example/celeste"]);
    let out = h.click(SIZE, pos2(10.0, 10.0));
    assert_eq!(out.acted[0].acts, [Act::Link("https://wiki.example/celeste".into())]);
}

#[test]
fn a_stored_address_that_isnt_a_web_one_opens_nothing_and_shows_nothing() {
    let long = format!("https://example.org/{}", "a".repeat(2_048));
    let mut h = links("tooltip = \"Open\"", &["javascript:alert(1)", "file:///etc/passwd", &long]);
    for y in [10.0, 30.0, 50.0] {
        assert_eq!(rest(&mut h, pos2(10.0, y)), ["Open"], "only the theme's tip at {y}");
    }
    for y in [10.0, 30.0, 50.0] {
        assert!(h.click(SIZE, pos2(10.0, y)).acted.is_empty(), "{y}");
    }
}

#[test]
fn a_tip_over_a_control_leaves_it_the_click() {
    let (mut h, played) = over_play("tooltip = \"Starts the game\"");
    assert!(h.click(SIZE, pos2(200.0, 150.0)).acted.is_empty());
    assert_eq!(played.get(), 1);
}

/// A button reading its own state, and a label with a look for the pointer reading its own.
const STATES: &str = "[desktop.views.page]\nvars = { on = true }\n\
    [[desktop.views.page.elements]]\ntype = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"text\"\nwidth = 200\nheight = 20\naction = \"search\"\n\
    active_if = \"{var.on}\"\ntext = \"button {self.hovered}|{self.pressed}|{self.active}\"\n\
    [[desktop.views.page.elements.children]]\ntype = \"text\"\nwidth = 200\nheight = 20\n\
    states = [{ when = \"{self.hovered}\", set = { color = \"#ff0000\" } }]\n\
    text = \"label {self.hovered}|{self.pressed}|{self.active}\"\n";

fn press(h: &mut Harness, at: Pos2, pressed: bool) -> Vec<String> {
    let modifiers = egui::Modifiers::NONE;
    h.events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers });
    texts_drawn(&h.draw(SIZE))
}

#[test]
fn an_element_reads_whether_the_pointer_is_on_it_and_holds_it_down() {
    let mut h = Harness::new(STATES);
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["button ||true", "label ||"]);
    h.events.push(egui::Event::PointerMoved(pos2(10.0, 10.0)));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["button true||true", "label ||"]);
    assert_eq!(press(&mut h, pos2(10.0, 10.0), true), ["button true|true|true", "label ||"]);
    assert_eq!(press(&mut h, pos2(10.0, 10.0), false), ["button true||true", "label ||"]);
    h.events.push(egui::Event::PointerMoved(pos2(10.0, 30.0)));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["button ||true", "label true||"]);
    assert_eq!(press(&mut h, pos2(10.0, 30.0), true), ["button ||true", "label true||"], "only an action is pressed");
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("on".into(), VarValue::Bool(false));
    assert_eq!(press(&mut h, pos2(10.0, 30.0), false), ["button ||", "label true||"], "active follows active_if");
}

#[test]
fn a_popup_takes_the_pointer_from_an_element() {
    let mut h = Harness::new(STATES);
    h.host = Some(Box::new(|ui, _| {
        egui::Area::new(egui::Id::unique("popup")).order(egui::Order::Foreground).fixed_pos(pos2(0.0, 0.0)).show(
            ui.ctx(),
            |ui| {
                ui.allocate_exact_size(vec2(300.0, 60.0), egui::Sense::click());
            },
        );
    }));
    h.draw(SIZE);
    h.draw(SIZE);
    h.events.push(egui::Event::PointerMoved(pos2(10.0, 10.0)));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["button ||true", "label ||"]);
    h.events.push(egui::Event::PointerMoved(pos2(10.0, 30.0)));
    assert_eq!(texts_drawn(&h.draw(SIZE)), ["button ||true", "label ||"]);
}

#[test]
fn a_box_stays_hovered_over_a_button_painted_after_a_slot_in_it() {
    // A card with a control, then a button of its own, with a look for the pointer.
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\nbackground = \"#000001\"\n\
         states = [{{ when = \"{{self.hovered}}\", set = {{ background = \"#000002\" }} }}]\n\
         [[desktop.views.page.elements.children]]\ntype = \"slot\"\nslot = \"play\"\nwidth = 100\nheight = 40\n{}",
        child("button", "width = 100\nheight = 40\ncolor = \"#010000\"\naction = \"more\"")
    );
    let mut h = Harness::new(&src);
    h.draw(SIZE);
    for (y, on) in [(20.0, true), (60.0, true), (120.0, false)] {
        h.events.push(egui::Event::PointerMoved(pos2(50.0, y)));
        h.draw(SIZE);
        let card = filled(&h.draw(SIZE))[0].1;
        assert_eq!(card, Color32::from_rgb(0, 0, if on { 2 } else { 1 }), "{y}");
    }
}
