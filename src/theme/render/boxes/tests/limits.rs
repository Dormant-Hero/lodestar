//! The limits that keep a theme from freezing the window: what a hostile part makes Lodestar
//! read and make is counted, in its first frame and in later ones.

use super::*;

const SIZE: Vec2 = vec2(400.0, 300.0);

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
