use super::*;
use crate::library::Library;
use crate::model::Game;
use crate::ui::desktop::Pal;
use crate::ui::desktop::theme_creator::preview::Preview;
use crate::ui::desktop::theme_creator::{CreatorDlg, Page, editor, top_bar};

thread_local! {
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The parts are laid out to find their cuts.
pub(super) fn looked() {
    LOOKED.with(|n| n.set(n.get() + 1));
}

/// A library of `games` whose first game has `tags` tags, kept in `dir`.
fn library(dir: &std::path::Path, games: usize, tags: usize) -> AppState {
    let mut st = AppState::for_test(dir);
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
    st
}

/// The preview's lines about `parts` for a library of `games` whose first game has `tags` tags.
fn lines(parts: &str, games: usize, tags: usize) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let mut st = library(dir.path(), games, tags);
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
    let looks = LOOKED.get();
    assert_eq!((look(&mut st, vec![]), LOOKED.get()), (found.clone(), looks), "not looked for again");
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

#[test]
fn a_control_with_more_than_one_slot_is_named() {
    let slot = |id: &str| format!("{{ type = \"slot\", id = \"{id}\", slot = \"play\", width = 4, height = 4 }},");
    assert_eq!(lines(&part("page", &slot("one")), 1, 0), Vec::<String>::new());
    assert_eq!(
        lines(&part("page", &(slot("one") + &slot("two") + &slot("three"))), 1, 0),
        ["[desktop.views.page] With “Game 000” shown, this part has more than one slot for “play”. Lodestar draws \
          each of its controls once in a part, a tile, a row or a header, in the first slot in view. The others stay \
          empty, from “two” on. Remove them, or let only one show at a time."]
    );
    assert_eq!(lines(&part("tile", &slot("one")), 300, 0), Vec::<String>::new());
    // The second only shows in a window larger than most.
    let far = slot("far").replace("width = 4,", "halign = \"left\", margin = [3000, 0, 0, 0], width = 4,");
    assert_eq!(lines(&part("page", &(slot("one") + &far)), 1, 0).len(), 1);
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
fn the_checks_tab_counts_the_cuts_that_leave_something_out() {
    let page = part("page", &(repeated("tags", &hovered("k").repeat(3))));
    let label = |tags: usize| {
        let dir = tempfile::tempdir().unwrap();
        let mut st = library(dir.path(), 1, tags);
        let mut d = CreatorDlg::new();
        d.doc = Some(Doc::new("t".into(), dir.path().join("t"), &page).unwrap());
        let ctx = st.ctx().clone();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            top_bar(ui, &mut st, &mut d, &Pal::default(), &egui::FontFamily::Proportional);
        });
        out.textures_delta.clear();
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        });
        texts.into_iter().find(|t| t.starts_with("Check")).unwrap()
    };
    // The page misses two controls. The looks not made ahead are only noted, and a list cut short counts.
    assert_eq!([label(400), label(501)], ["Check (2)", "Check (3)"]);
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
fn a_window_is_as_large_as_they_come_whatever_the_library() {
    // 200 tiles, or as many as there are games, would fit.
    let found = lines(&part("tile", &RECT.repeat(400)), 3, 0);
    assert!(found.len() == 1 && found[0].contains("a window full of these holds more"), "{found:?}");
}

#[test]
fn the_parts_share_the_letters_of_a_frame() {
    let texts = |sizes: std::ops::Range<usize>| -> String {
        let text = "Some of the words the game says";
        sizes.map(|i| format!("{{ type = \"text\", text = \"{text}\", style = {{ font_size = {i} }} }},")).collect()
    };
    let stack = |sizes| format!("{{ type = \"box\", layout = \"stack\", children = [{}] }},", texts(sizes));
    let (page, panel) = (part("page", &stack(40..60)), stack(61..75));
    assert_eq!(lines(&page, 1, 0), Vec::<String>::new());
    assert_eq!(lines(&part("panel", &panel), 1, 0), Vec::<String>::new());
    let found = lines(&format!("{page}[desktop.views.panel]\nelements = [{panel}]\n"), 1, 0);
    assert!(found.len() == 1 && found[0].starts_with("[desktop.views.panel]"), "{found:?}");
    assert!(found[0].contains("take more letters than Lodestar draws in one frame"));
}

#[test]
fn pictures_still_loading_are_looked_at_again_until_they_are_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.library = Library::new(vec![Game::blank("Celeste")]);
    let folder = dir.path().join("t");
    std::fs::create_dir_all(&folder).unwrap();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])).save(folder.join("t.png")).unwrap();
    let tiled = "{ type = \"image\", id = \"t\", path = \"t.png\", tile = true },";
    let doc = Doc::new("t".into(), folder, &part("page", &tiled.repeat(40))).unwrap();
    let mut shown = Preview::default();
    let mut look = || {
        st.images.begin_frame();
        let mut found = vec![];
        let ctx = st.ctx().clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            found = shown.cuts(ui, &mut st, &doc).to_vec();
            assert_eq!(shown.cuts(ui, &mut st, &doc).len(), found.len());
        });
        out.textures_delta.clear();
        found
    };
    let before = LOOKED.get();
    assert_eq!(look().len(), 0);
    assert_eq!(LOOKED.get() - before, 1, "once a frame");
    let found = (0..LOOKS).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        Some(look()).filter(|f| !f.is_empty())
    });
    assert!(found.unwrap()[0].text.contains("It is cut off at “t”"));
    look();
    let looks = LOOKED.get();
    look();
    assert_eq!(LOOKED.get(), looks, "all there");
}

#[test]
fn a_picture_that_never_comes_isnt_waited_for_for_ever() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = library(dir.path(), 1, 0);
    let folder = dir.path().join("t");
    std::fs::create_dir_all(&folder).unwrap();
    image::RgbaImage::new(4, 4).save(folder.join("t.png")).unwrap();
    let doc = Doc::new("t".into(), folder, &part("page", "{ type = \"image\", path = \"t.png\" },")).unwrap();
    let mut shown = Preview::default();
    let before = LOOKED.get();
    // No picture arrives without `ImageCache::begin_frame`.
    for _ in 0..2 * LOOKS {
        let ctx = st.ctx().clone();
        ctx.run_ui(egui::RawInput::default(), |ui| drop(shown.cuts(ui, &mut st, &doc).to_vec())).textures_delta.clear();
    }
    assert_eq!(LOOKED.get() - before, 1 + usize::from(LOOKS));
}

#[test]
fn a_themes_font_is_looked_at_once_it_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = library(dir.path(), 1, 0);
    let folder = dir.path().join("t");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("own.ttf"), crate::theme::fonts::font_of_squares(7_900)).unwrap();
    let text = |size: usize| {
        format!("{{ type = \"text\", text = \"abc\", style = {{ font = \"own.ttf\", font_size = {size} }} }},")
    };
    let texts: String = (20..80).map(text).collect();
    let stack = format!("{{ type = \"box\", layout = \"stack\", children = [{texts}] }},");
    let doc = Doc::new("t".into(), folder, &part("page", &stack)).unwrap();
    let mut d = CreatorDlg::new();
    (d.doc, d.page) = (Some(doc), Page::Check);
    let mut look = || {
        let ctx = st.ctx().clone();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1480.0, 900.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            // The window has the fonts of the themes in use loaded, before anything is drawn.
            let (desktop, controller) = (st.desktop_theme.clone(), st.controller_theme.clone());
            st.fonts.ensure(&ctx, &[&desktop, &controller]);
            editor(ui, &mut st, &mut d, &Pal::default(), &egui::FontFamily::Proportional, 900.0);
        });
        out.textures_delta.clear();
        d.pv.cuts.found.len()
    };
    assert_eq!(look(), 0, "drawn in Lodestar's own font");
    let found = (0..500).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Its letters are too large for the part, and too heavy for the controller screens.
        look() == 2
    });
    assert!(found);
}

#[test]
fn a_font_too_slow_to_draw_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = library(dir.path(), 1, 0);
    st.fonts = crate::theme::fonts::FontRegistry::slowed(2_000);
    let folder = dir.path().join("t");
    std::fs::create_dir_all(folder.join("fonts")).unwrap();
    std::fs::write(folder.join("fonts/own.ttf"), crate::theme::fonts::font_of_squares(700)).unwrap();
    let text = "{ type = \"text\", text = \"abc\", style = { font = \"fonts/own.ttf\" } },";
    let doc = Doc::new("t".into(), folder, &part("page", text)).unwrap();
    let mut shown = Preview::default();
    let mut look = || {
        let ctx = st.ctx().clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let theme = shown.ensure_theme(&doc);
            st.fonts.ensure(&ctx, &[&theme]);
            shown.cuts(ui, &mut st, &doc);
        });
        out.textures_delta.clear();
        shown.cuts.found.clone()
    };
    let found = (0..500).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        look().pop()
    });
    let found = found.unwrap();
    let said = "The font “fonts/own.ttf” takes too long to draw. The parts of the desktop use Lodestar's own font in \
                its place, until the theme's fonts are loaded again.";
    assert!(found.text.starts_with(said) && found.level == Level::Warning, "{}", found.text);
    assert_eq!([look(), look()], [[found.clone()], [found]], "still, with the text in Lodestar's font");
}

#[test]
fn a_font_too_heavy_for_the_controller_screens_is_named_if_the_theme_has_them() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("t");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("own.ttf"), crate::theme::fonts::font_of_squares(2_500)).unwrap();
    for controller_mode in [true, false] {
        let mut st = library(dir.path(), 1, 0);
        let file =
            format!("[theme]\nname = \"T\"\ncontroller_mode = {controller_mode}\n[fonts]\nregular = \"own.ttf\"\n");
        let doc = Doc::new("t".into(), folder.clone(), &file).unwrap();
        let mut shown = Preview::default();
        let mut found = vec![];
        while found.is_empty() && !st.fonts.settled() || shown.cuts.found_for.is_none() {
            let ctx = st.ctx().clone();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let theme = shown.ensure_theme(&doc);
                st.fonts.ensure(&ctx, &[&theme]);
                found = shown.cuts(ui, &mut st, &doc).to_vec();
            });
            out.textures_delta.clear();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let texts: Vec<&str> = found.iter().map(|f| f.text.as_str()).collect();
        let said = "The font “own.ttf” takes too long to draw. The controller screens use Lodestar's own font in its place. \
                    Use another font, or a simpler version of this one.";
        assert_eq!(texts, if controller_mode { vec![said] } else { vec![] });
    }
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
