//! The limits that keep a theme from freezing the window: what a hostile part makes Lodestar
//! read and make is counted, in its first frame and in later ones.

use super::*;
use crate::theme::render::prepare::MERGES;
use crate::theme::render::states::LOOKS;
use crate::theme::render::states::tests::READS;

const SIZE: Vec2 = vec2(400.0, 300.0);

/// What `f` returns and how much `counter` grew.
fn counted<T>(counter: &'static std::thread::LocalKey<std::cell::Cell<usize>>, f: impl FnOnce() -> T) -> (T, usize) {
    let before = counter.get();
    let out = f();
    (out, counter.get() - before)
}

/// `n` tags that no two parts of a test share.
fn tags(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("tag-{i}")).collect()
}

/// A box of `kids` repeated over the game's tags.
fn repeated(kids: &str) -> String {
    format!("{PAGE}type = \"box\"\nid = \"tags\"\nlayout = \"wrap\"\nrepeat = \"{{game.tags}}\"\n{kids}")
}

/// A stack of 2,000 rects 1 point tall, `tag-0` first, with these keys of its own.
fn ordered(keys: &str) -> String {
    let kids: String = (0..2_000).map(|i| child(&format!("tag-{i}"), "height = 1")).collect();
    format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{keys}{kids}")
}

const BY_TAGS: &str = "order = \"{game.tags}\"\n";

#[test]
fn order_puts_the_ids_it_names_first_once_each() {
    let mut h = Harness::new(&ordered(BY_TAGS));
    h.game.tags = ["tag-7", "none", "tag-3", "tag-7"].map(String::from).into();
    h.draw(SIZE);
    let top = |id: &str| rect_of(id).top();
    assert_eq!([top("tag-7"), top("tag-3"), top("tag-0"), top("tag-8")], [0.0, 1.0, 2.0, 8.0]);
}

#[test]
fn an_element_is_read_once_for_all_its_copies() {
    let keys = "width = 5\nheight = 5\naction = [\"set:var.a=1\", \"play\"]\nunknown = \"kept in the file\"\n\
                states = [{ when = \"{self.hovered}\", set = { color = \"#020000\", nothing = 1 } }]";
    let mut h = Harness::new(&repeated(&child("k", keys)));
    h.settle_fonts();
    h.game.tags = tags(500);
    let (_, read) = counted(&READS, || {
        h.draw(SIZE);
        h.draw(vec2(500.0, 300.0));
    });
    assert_eq!(read, 2, "the box and the rect");
}

/// A tile of `n` rects, each with `looks` states that hold by what is in the game's name.
fn tiles_of_looks(n: usize, looks: usize) -> String {
    let states: Vec<String> = (0..looks)
        .map(|i| format!("{{ when = \"{{game.name}} contains x{i}\", set = {{ color = \"#0{}0000\" }} }}", i + 1))
        .collect();
    format!(
        "[[desktop.views.tile.elements]]\ntype = \"rect\"\nid = \"k\"\ncolor = \"#ffffff\"\nstates = [{}]\n",
        states.join(", ")
    )
    .repeat(n)
}

/// Game `i`, whose name gives the looks of `tiles_of_looks` the mix `i`.
fn mixed(i: usize) -> Game {
    let name: String = (0..9).filter(|b| i & (1 << b) != 0).map(|b| format!("x{b}")).collect();
    Game { id: i as i64 + 1, ..Game::blank(&format!("Game {name}")) }
}

#[test]
fn tiles_draw_a_set_number_of_looks_and_make_none_again() {
    // 7 mixes of 900 elements' looks: 6,300.
    let mut h = Harness::new(&tiles_of_looks(900, 3));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..8).map(mixed).collect();
    let mut looks = vec![];
    for made in [LOOKS, 0, 0] {
        let (out, merged) = counted(&MERGES, || h.draw_items(vec2(16.0, 10.0), &games));
        assert_eq!(merged, made);
        looks.push(filled(&out).iter().filter(|(_, c)| *c != Color32::WHITE).count());
    }
    assert_eq!(looks, [LOOKS; 3]);
}

#[test]
fn looks_no_longer_drawn_are_let_go() {
    let page = tiles_of_looks(60, 9).replace("views.tile", "views.page");
    let mut h = Harness::new(&page);
    h.settle_fonts();
    for i in 0..300 {
        h.game = mixed(i);
        h.draw(SIZE);
    }
    let copies: usize =
        h.r.arranged.iter().flat_map(|(.., p)| p).filter_map(|p| p.looks.as_ref()).map(|l| l.kept()).sum();
    let merged: usize = h.r.once.values().filter_map(|o| o.states.as_ref()).map(|s| s.kept()).sum();
    // 17,940 were drawn, 60 a frame.
    assert!(copies <= LOOKS + 60 && merged <= LOOKS + 60, "{copies} and {merged}");
}
