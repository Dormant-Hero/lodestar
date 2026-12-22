use super::*;
use crate::library::Library;
use crate::model::Game;
use crate::ui::desktop::theme_creator::preview::Preview;

/// The preview's lines about `parts` for a library of `games` whose first game has `tags` tags.
fn lines(parts: &str, games: usize, tags: usize) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    // The names hold every mix of the letters x, y and z.
    let name = |i: usize| {
        let letters: String =
            ["x", "y", "z"].into_iter().enumerate().filter(|(b, _)| i & (1 << b) != 0).map(|l| l.1).collect();
        format!("Game {i:03}{letters}")
    };
    let game = |i: usize| Game { id: i as i64 + 1, source_id: i.to_string(), ..Game::blank(&name(i)) };
    let mut list: Vec<Game> = (0..games).map(game).collect();
    list[0].tags = (0..tags).map(|i| format!("tag {i}")).collect();
    st.library = Library::new(list);
    let doc = Doc::new("t".into(), dir.path().join("t"), parts).unwrap();
    let mut shown = Preview::default();
    let mut look = |st: &mut AppState, events: Vec<egui::Event>| {
        let mut found = vec![];
        let input = egui::RawInput { events, ..Default::default() };
        let ctx = st.ctx().clone();
        let mut out = ctx.run_ui(input, |ui| found = shown.cuts(ui, st, &doc).to_vec());
        let painted = out.shapes.iter().filter(|s| !matches!(s.shape, egui::Shape::Noop)).count();
        assert_eq!(painted, 0, "nothing of it is seen");
        out.textures_delta.clear();
        found
    };
    let found = look(&mut st, vec![]);
    let level = |f: &Finding| if f.text.contains("Nothing is left out") { Level::Note } else { Level::Warning };
    assert!(found.iter().all(|f| f.level == level(f)));
    assert_eq!(look(&mut st, vec![]), found, "the same lines while nothing changes");
    found.into_iter().map(|f| f.text).collect()
}

fn part(name: &str, elements: &str) -> String {
    format!("[theme]\nname = \"T\"\n[desktop.views.{name}]\nelements = [{elements}]\n")
}

/// A box called `id` repeated over the game's tags.
fn repeated(id: &str, children: &str) -> String {
    format!("{{ type = \"box\", id = \"{id}\", repeat = \"{{game.tags}}\", children = [{children}] }},")
}

const RECT: &str = "{ type = \"rect\", width = 4, height = 4 },";

#[test]
fn a_part_that_fits_has_no_lines() {
    assert_eq!(lines(&part("page", &repeated("tags", RECT)), 3, 500), Vec::<String>::new());
    assert_eq!(lines(&part("tile", &RECT.repeat(30)), 300, 0), Vec::<String>::new());
}

#[test]
fn a_part_the_shown_game_makes_too_big_says_where_it_is_cut_off_and_by_what() {
    assert_eq!(
        lines(&part("page", &repeated("tags", RECT)), 1, 501),
        ["[desktop.views.page] With “Game 000” shown, the list that “tags” repeats over has more than 500 items. \
          Lodestar lays out the first 500 only."]
    );
    assert_eq!(
        lines(&part("panel", &repeated("outer", &repeated("inner", RECT))), 1, 80),
        ["[desktop.views.panel] With “Game 000” shown, this part has more than 5,000 elements, counting every copy \
          a repeat makes. It is cut off at a rect without an id, and nothing after it is drawn. Use fewer elements in \
          the boxes that repeat, or put fewer repeats inside each other."]
    );
    let long = "x".repeat(2_000);
    let text = format!("{{ type = \"text\", id = \"long\", text = \"{{each}} {long}\" }},");
    assert_eq!(
        lines(&part("page", &repeated("tags", &text)), 1, 400),
        ["[desktop.views.page] With “Game 000” shown, this part has more to read and draw than \
          Lodestar does for one part: texts, lists and conditions, gradients and tiled pictures, once for every copy. \
          It is cut off at “long”, and nothing after it is drawn. Shorten its texts and conditions, or repeat fewer \
          elements."]
    );
}

/// A rect called `id` with one look for the pointer.
fn hovered(id: &str) -> String {
    let state = "{ when = \"{self.hovered}\", set = { color = \"#ffffff\" } }";
    format!("{{ type = \"rect\", id = \"{id}\", width = 4, height = 4, states = [{state}] }},")
}

#[test]
fn a_part_with_more_looks_for_the_pointer_than_are_made_ahead_has_a_note() {
    let copies = repeated("tags", &hovered("k").repeat(2));
    assert_eq!(lines(&part("page", &copies), 1, 500), Vec::<String>::new());
    assert_eq!(
        lines(&part("page", &(copies + &hovered("last"))), 1, 500),
        ["[desktop.views.page] With “Game 000” shown, this part has more looks for the pointer (hover and press), \
          counting every copy a repeat makes, than Lodestar makes ahead: 1,000 at most, fewer when their texts or \
          lists are very long. From “last” on, a look may be made only when the pointer first needs it. Nothing is \
          left out. To have them all made ahead, repeat fewer elements, or give fewer of them such states."]
    );
}

#[test]
fn a_window_full_of_tiles_has_limits_of_its_own() {
    let states = ["x", "y", "z"]
        .map(|letter| format!("{{ when = \"{{game.name}} contains {letter}\", set = {{ color = \"#010000\" }} }}"));
    let star = format!("{{ type = \"rect\", id = \"star\", states = [{}] }},", states.join(", "));
    let full = "With “Game 000” shown, a window full of these holds more than Lodestar draws at once, so the last ones \
                are cut off or stay empty. Use fewer elements, or shorter texts and conditions.";
    assert_eq!(
        lines(&part("tile", &star.repeat(900)), 300, 0),
        [
            "[desktop.views.tile] With “Game 000” shown, states give its elements more than 6,000 different looks \
          at once. From “star” on, elements that need another look are drawn without their states. Give fewer \
          elements states."
                .to_string(),
            format!("[desktop.views.tile] {full}")
        ]
    );
    assert_eq!(lines(&part("row", &RECT.repeat(2_000)), 300, 0), [format!("[desktop.views.row] {full}")]);
}

#[test]
fn what_the_file_makes_certain_is_said_once() {
    let text = format!("{{ type = \"text\", text = \"{}\" }},", "word ".repeat(12_000));
    let parts = part("page", &text.repeat(5));
    assert_eq!(lines(&parts, 1, 0), Vec::<String>::new());
    let file = crate::theme::ThemeFile::parse(&parts).unwrap();
    assert!(fixed_texts_too_long(&file, DeskPart::Page));
    let parts = part("page", &hovered("k").repeat(1_001));
    assert_eq!(lines(&parts, 1, 0), Vec::<String>::new());
    let file = crate::theme::ThemeFile::parse(&parts).unwrap();
    assert!(fixed_looks_past_ahead(&file, DeskPart::Page));
}

#[test]
fn a_drag_waits_for_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut game = Game::blank("Celeste");
    game.tags = (0..501).map(|i| format!("tag {i}")).collect();
    st.library = Library::new(vec![game]);
    let doc = Doc::new("t".into(), dir.path().join("t"), &part("page", &repeated("tags", RECT))).unwrap();
    let mut shown = Preview::default();
    let mut count = |pressed: bool| {
        let pos = egui::pos2(5.0, 5.0);
        let event = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput { events: vec![egui::Event::PointerMoved(pos), event], ..Default::default() };
        let mut n = 0;
        let ctx = st.ctx().clone();
        ctx.run_ui(input, |ui| n = shown.cuts(ui, &mut st, &doc).len()).textures_delta.clear();
        n
    };
    assert_eq!([count(true), count(false)], [0, 1]);
}
