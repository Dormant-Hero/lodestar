//! The limits that keep a theme from freezing the window: what a hostile part makes Lodestar
//! read and make is counted, in its first frame and in later ones.

use super::*;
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
