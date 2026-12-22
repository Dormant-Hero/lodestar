//! A repeated box lays its children out once per item of a list value, each copy reading its
//! own item.

use super::*;

/// A page with a box repeated over `repeat`, holding a text of `text` with id `t`.
fn repeated(repeat: &str, text: &str) -> Harness {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nvalign = \"top\"\nrepeat = \"{repeat}\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\nid = \"t\"\ntext = \"{text}\"\n"
    );
    Harness::new(&src)
}

#[test]
fn three_genres_lay_out_three_copies_each_with_its_own_item() {
    let mut h = repeated("{game.genres}", "{each.index}: {each}");
    h.game.meta.genres = vec!["Puzzle".into(), "Platformer".into(), " ".into(), "Indie".into()];
    let out = h.draw(vec2(400.0, 300.0));
    assert_eq!(count_of("t"), 3, "a blank item lays nothing out");
    assert_eq!(texts_drawn(&out), ["0: Puzzle", "1: Platformer", "2: Indie"]);
    let ys: Vec<f32> = all_of("t").iter().map(|r| r.y).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "stacked: {ys:?}");
}

#[test]
fn a_list_is_kept_no_further_than_it_is_asked_for() {
    let mut h = repeated("{game.tags}", "{each}");
    h.game.tags = (0..100).map(|i| format!("tag-{i}")).collect();
    let items = h.with_frame(1.0, &mut |_, f| f.base.list_items("{game.tags}", 3));
    assert_eq!(items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["tag-0", "tag-1", "tag-2"]);
}

#[test]
fn a_text_value_is_one_item_and_an_empty_one_none() {
    let mut h = repeated("{game.developer}", "{each}");
    assert!(texts_drawn(&h.draw(vec2(400.0, 300.0))).is_empty());
    assert_eq!(count_of("t"), 0);
    h.game.meta.developer = Some("Maddy Makes Games".into());
    assert_eq!(texts_drawn(&h.draw(vec2(400.0, 300.0))), ["Maddy Makes Games"]);
}

#[test]
fn a_link_gives_its_name_and_address() {
    let mut h = repeated("{game.links}", "{each.name} at {each.url}");
    h.game.meta.links = vec![
        crate::model::GameLink { name: "Wiki".into(), url: "https://wiki.example/celeste".into() },
        crate::model::GameLink { name: "Forum".into(), url: "https://forum.example/celeste".into() },
    ];
    let out = h.draw(vec2(600.0, 300.0));
    assert_eq!(texts_drawn(&out), ["Wiki at https://wiki.example/celeste", "Forum at https://forum.example/celeste"]);
}

#[test]
fn a_repeat_inside_a_repeat_reads_the_innermost_item() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nvalign = \"top\"\nrepeat = \"{{game.genres}}\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nlayout = \"stack\"\nrepeat = \"{{game.tags}}\"\n\
         [[desktop.views.page.elements.children.children]]\ntype = \"text\"\nid = \"t\"\ntext = \"{{each}}\"\n"
    );
    let mut h = Harness::new(&src);
    h.game.meta.genres = vec!["Puzzle".into(), "Indie".into()];
    h.game.tags = vec!["Done".into(), "Short".into()];
    let out = h.draw(vec2(400.0, 300.0));
    assert_eq!(texts_drawn(&out), ["Done", "Short", "Done", "Short"]);
}

#[test]
fn six_hundred_items_lay_out_five_hundred_copies() {
    let mut h = repeated("{game.tags}", "{each}");
    h.game.tags = (0..600).map(|i| format!("t{i}")).collect();
    h.draw(vec2(400.0, 300.0));
    assert_eq!(count_of("t"), 500);
}

#[test]
fn an_item_that_changes_lays_the_part_out_again_and_the_same_items_do_not() {
    let mut h = repeated("{game.genres}", "{each}");
    h.settle_fonts();
    h.game.meta.genres = vec!["Puzzle".into(), "Indie".into()];
    let size = vec2(400.0, 300.0);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
    h.game.meta.genres[1] = "Platformer".into();
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1, "as many items, one of them new");
}

/// A box repeated over the game's tags in a box repeated over them, `deep` times over, around a
/// text of the tag.
fn nested(deep: usize) -> Harness {
    let mut src = String::new();
    let mut path = "desktop.views.page.elements".to_string();
    for _ in 0..deep {
        src += &format!("[[{path}]]\ntype = \"box\"\nlayout = \"wrap\"\nrepeat = \"{{game.tags}}\"\n");
        path += ".children";
    }
    Harness::new(&format!("{src}[[{path}]]\ntype = \"text\"\ntext = \"{{each}}\"\n"))
}

#[test]
fn a_still_frame_reads_no_more_of_nested_lists_than_is_laid_out() {
    let size = vec2(400.0, 300.0);
    // Both lay out their first 5,000 elements, of 8,420 and 65,640.
    let still = |tags: usize| {
        let mut h = nested(3);
        h.settle_fonts();
        h.game.tags = (0..tags).map(|i| format!("t{i}")).collect();
        h.draw(size);
        h.draw(size);
        crate::test_support::allocations(|| h.draw(size)).1
    };
    let (few, many) = (still(20), still(40));
    assert!(many < few * 3 / 2, "{few} then {many}");
}

#[test]
fn what_order_lays_out_first_is_followed_in_a_part_with_too_many_elements() {
    // The list alone passes 5,000 elements, but the name is laid out before it.
    let rects = "[[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nheight = 1\n".repeat(12);
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\norder = \"name\"\n\
         [[desktop.views.page.elements.children]]\ntype = \"box\"\nrepeat = \"{{game.tags}}\"\n{rects}\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\nid = \"name\"\ntext = \"{{game.name}}\"\n"
    );
    let size = vec2(400.0, 300.0);
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.game.tags = (0..500).map(|i| format!("t{i}")).collect();
    h.draw(size);
    assert_eq!(rect_of("name").top(), 0.0);
    h.game = Game { name: "Celeste, the mountain".into(), ..h.game.clone() };
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
}
