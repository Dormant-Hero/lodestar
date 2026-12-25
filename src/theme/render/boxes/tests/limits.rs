//! The limits that keep a theme from freezing the window: what a hostile part makes Lodestar
//! read and make is counted, in its first frame and in later ones.

use super::*;
use crate::model::GameLink;
use crate::theme::VarValue;
use crate::theme::render::prepare::MERGES;
use crate::theme::render::reading::{CHARGED, ITEM, LINK, PILL, READING, SHOWN, TILES, VERTEX};
use crate::theme::render::states::tests::READS;
use crate::theme::render::states::{AHEAD, LOOKS};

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

fn cuts(h: &Harness) -> Vec<(DeskPart, Limit, &str, &str)> {
    h.last_output.cuts.iter().map(|c| (c.part, c.limit, c.kind, c.id.as_str())).collect()
}

/// Draw the page of `src` for a game with `tags` tags three times: what each frame painted and
/// how much it read.
fn frames(src: &str, tag_count: usize) -> (Harness, Vec<(usize, usize)>) {
    let mut h = Harness::new(src);
    h.settle_fonts();
    h.game.tags = tags(tag_count);
    h.game.meta.description = Some("word ".repeat(4_000));
    let shown = (0..3).map(|_| {
        let (out, read) = counted(&CHARGED, || h.draw(SIZE));
        (out.shapes.len(), read)
    });
    let shown = shown.collect();
    (h, shown)
}

/// The first frame and later ones paint the same and read no more than their passes may, and
/// the last thing each pass read.
fn stays_within(frames: &[(usize, usize)], most: usize) {
    assert!(frames.iter().all(|(painted, _)| *painted == frames[0].0), "{frames:?}");
    assert!(frames.iter().all(|(_, read)| *read <= most), "{frames:?}");
}

#[test]
fn conditions_over_long_lists_stop_at_what_a_part_may_read() {
    let cond = vec!["{game.tags} contains zz"; 100].join(" || ");
    let src = repeated(&child("k", &format!("width = 5\nheight = 5\nhidden_if = \"{cond}\"")).repeat(9));
    let (h, drawn) = frames(&src, 10_000);
    // A list is read to its end once started: 170,000 at most here.
    stays_within(&drawn, 3 * READING + 1_000_000);
    assert!(drawn[0].0 < 4_500);
    assert_eq!(cuts(&h)[0], (DeskPart::Page, Limit::Copies, "box", "tags"));
    assert_eq!(cuts(&h)[1], (DeskPart::Page, Limit::Reading, "rect", "k"));
}

#[test]
fn a_part_shows_the_texts_before_the_one_that_is_too_long() {
    let long = "{game.description}".repeat(3_000);
    let kid = |id: &str, words: &str| {
        format!("[[desktop.views.page.elements.children]]\ntype = \"text\"\nid = \"{id}\"\ntext = \"{words}\"\n")
    };
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\n{}{}{}",
        kid("name", "{game.name}"),
        kid("long", &long),
        kid("after", "After")
    );
    let (h, drawn) = frames(&src, 0);
    stays_within(&drawn, 2 * READING + 1_000_000);
    assert_eq!(drawn[0].0, 1, "the name alone");
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "text", "long")]);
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
fn a_list_is_read_once_for_order_however_many_elements_it_orders() {
    let read = |keys: &str| frames(&ordered(keys), 3_000).1[1].1;
    let (without, with) = (read(""), read(BY_TAGS));
    assert!(with - without < 100_000, "{without} then {with}");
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
    assert_eq!(cuts(&h)[0], (DeskPart::Tile, Limit::Looks, "rect", "k"));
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
    // 17,940 were drawn, 60 a frame.
    let [(copies, _), (merged, _)] = kept(&h);
    assert!(copies <= LOOKS + 60 && merged <= LOOKS + 60, "{copies} and {merged}");
}

/// The copies placed and those of the elements that are kept: how many, and how large together.
fn kept(h: &Harness) -> [(usize, usize); 2] {
    let sum = |kept: Vec<[usize; 2]>| kept.iter().fold((0, 0), |(n, size), k| (n + k[0], size + k[1]));
    let placed = h.r.arranged.iter().flat_map(|(.., p)| p).filter_map(|p| p.looks.as_ref());
    let merged = h.r.once.values().filter_map(|o| o.states.as_ref());
    [sum(placed.map(|l| l.kept()).collect()), sum(merged.map(|s| s.kept()).collect())]
}

/// Four states for the pointer that each set a text of `len` letters.
fn long_looks(len: usize) -> String {
    let state = |(i, on): (usize, &str)| {
        format!("{{ when = \"{{self.{on}}}\", set = {{ text = \"{i}{}\" }} }}", "x".repeat(len))
    };
    ["hovered", "pressed", "hovered", "pressed"].into_iter().enumerate().map(state).collect::<Vec<_>>().join(", ")
}

#[test]
fn long_looks_for_the_pointer_are_made_when_they_are_needed() {
    let keys = |len| format!("width = 5\nheight = 5\ntext = \"a\"\nstates = [{}]", long_looks(len));
    let page = |len| repeated(&child("k", &keys(len)).replace("rect", "text"));
    let mut h = Harness::new(&page(20_000));
    h.settle_fonts();
    h.game.tags = tags(60);
    let (_, merged) = counted(&MERGES, || h.draw(SIZE));
    let [(_, placed), (_, own)] = kept(&h);
    assert!(merged == 15 && placed < 2_000_000 && own < 2_000_000, "{merged} looks, {placed} and {own} bytes");
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Ahead, "text", "k")]);
    let mut h = Harness::new(&page(100));
    h.settle_fonts();
    h.game.tags = tags(60);
    h.draw(SIZE);
    assert_eq!((kept(&h)[0].0, cuts(&h)), (900, vec![]), "looks as themes have them");
}

#[test]
fn long_looks_made_for_the_mixes_of_tiles_stop_at_the_same_size() {
    let mixes: String = (0..6)
        .map(|i| format!("{{ when = \"{{game.name}} contains x{i}\", set = {{ color = \"#0{i}0000\" }} }}, "))
        .collect();
    let keys = format!("text = \"a\"\nstates = [{mixes}{}]", long_looks(4_000));
    let mut h = Harness::new(&format!("[[desktop.views.tile.elements]]\ntype = \"text\"\n{keys}\n"));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..64).map(mixed).collect();
    h.draw_items(vec2(16.0, 10.0), &games);
    // 1,000 looks of 16,000 letters otherwise.
    let [(looks, size), _] = kept(&h);
    assert!(looks > 100 && size < 4_000_000, "{looks} looks, {size} bytes");
}

#[test]
fn copies_count_as_long_as_they_are() {
    let long = "x".repeat(20_000);
    let font = format!("style = {{ font = \"{long}\" }}");
    let state = |set: &str| format!("states = [{{ when = \"{{game.name}}\", set = {{ {set} }} }}]");
    for (kind, keys) in [
        ("text", format!("text = \"a\"\nwidth = 5\nheight = 5\n{font}")),
        ("text", format!("text = \"a\"\nwidth = 5\nheight = 5\n{}", state(&font))),
        // Placed by its state.
        ("text", format!("text = \"a\"\n{}", state(&font))),
        (
            "box",
            format!("width = 5\nheight = 5\nbackground = \"#010000\"\n{}", state(&format!("tooltip = \"{long}\""))),
        ),
    ] {
        let (h, drawn) = frames(&repeated(&child("k", &keys).replace("\"rect\"", &format!("\"{kind}\""))), 500);
        assert!(drawn.iter().all(|(painted, _)| *painted == drawn[0].0 && (100..=210).contains(painted)), "{drawn:?}");
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, kind, "k")]);
    }
}

#[test]
fn long_looks_no_longer_drawn_are_let_go() {
    let long = "x".repeat(5_000);
    let states: Vec<String> = (0..9)
        .map(|i| format!("{{ when = \"{{game.name}} contains x{i}\", set = {{ tooltip = \"{i}{long}\" }} }}"))
        .collect();
    let page = format!("{PAGE}type = \"rect\"\nheight = 5\nstates = [{}]\n", states.join(", ")).repeat(10);
    let mut h = Harness::new(&page);
    h.settle_fonts();
    for i in 0..300 {
        h.game = mixed(i);
        h.draw(SIZE);
    }
    // 3,000 looks of 45,000 letters were drawn.
    let [(_, copies), (_, merged)] = kept(&h);
    assert!(copies < 34_000_000 && merged < 34_000_000, "{copies} and {merged} bytes");
}

#[test]
fn tiles_share_what_they_may_read() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\nid = \"k\"\nheight = 1\n".repeat(2_000);
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..300).map(mixed).collect();
    let mut painted = vec![];
    for _ in 0..3 {
        let (out, read) = counted(&CHARGED, || h.draw_items(vec2(16.0, 10.0), &games));
        assert!(read <= TILES + READING, "{read}");
        painted.push(out.shapes.len());
    }
    assert!(painted[0] > 20_000 && painted.iter().all(|n| *n == painted[0]), "{painted:?}");
    // Every tile that isn't whole says so, those that stay empty too.
    let whole = painted[0] / 2_000;
    assert_eq!(cuts(&h).len(), 300 - whole);
    assert!(cuts(&h).iter().all(|(part, limit, ..)| (*part, *limit) == (DeskPart::Tile, Limit::Tiles)));
    // As many games as fit are drawn whole, and nothing is said of them.
    h.draw_items(vec2(16.0, 10.0), &games[..20]);
    assert_eq!(cuts(&h), []);
}

/// A tile of 31 elements, as a rich one has: pictures, gradients, looks for the pointer, and
/// lines about the game with conditions of their own.
fn rich_tile() -> String {
    let shade = "{ angle = 90, stops = [[\"#000000c0\", 0.0], [\"#00000060\", 0.5], [\"#00000000\", 1.0]] }";
    let hovered = |set: &str| format!("{{ when = \"{{item.hovered}} || {{item.selected}}\", set = {{ {set} }} }}");
    let mut kids = vec!["type = \"slot\"\nslot = \"cover\"".to_string()];
    for valign in ["top", "bottom"] {
        kids.push(format!(
            "type = \"rect\"\nheight = 40\nvalign = \"{valign}\"\ncorner_radius = 8\ncolor = {shade}\nstates = [{}]",
            hovered("opacity = 0.8")
        ));
    }
    kids.push("type = \"rating\"\nvalue = \"{game.score}\"\nheight = 8".into());
    for icon in ["sourceicon", "platformicon"] {
        kids.push(format!("type = \"image\"\npath = \"{{art.{icon}}}\"\nwidth = 14\nheight = 14\nhalign = \"left\""));
    }
    for act in ["play", "more", "favorite", "details"] {
        kids.push(format!(
            "type = \"rect\"\nwidth = 16\nheight = 16\nopacity = 0\naction = \"{act}\"\ntooltip = \"{{game.name}}\"\n\
             states = [{}, {{ when = \"{{self.hovered}}\", set = {{ color = \"#ffffff\" }} }}]",
            hovered("opacity = 0.7")
        ));
    }
    let facts = ["name", "genres", "developer", "publisher", "platform", "series", "playtime", "lastplayed", "size"];
    for fact in facts.iter().cycle().take(20) {
        kids.push(format!(
            "type = \"text\"\ntext = \"{{game.{fact}}}\"\nvisible_if = \"{{game.playcount}} > 0\"\nstates = [{}, \
             {{ when = \"{{game.favorite}} && {{game.installed}}\", set = {{ style = {{ color = \"#fc0\" }} }} }}]",
            hovered("style = { color = \"#6cf\" }")
        ));
    }
    let kids: String = kids.iter().map(|k| format!("[[desktop.views.tile.elements.children]]\n{k}\n")).collect();
    format!("[[desktop.views.tile.elements]]\ntype = \"box\"\nbackground = {shade}\naction = \"select\"\n{kids}")
}

#[test]
fn a_large_window_full_of_small_covers_is_drawn_whole() {
    let mut h = Harness::new(&rich_tile());
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let game = |i: usize| {
        let mut g = Game { id: i as i64 + 1, ..Game::blank(&format!("A Game With a Longer Name: Part {i}")) };
        (g.play_count, g.playtime_secs, g.last_played) = (3, 7_200, Some(1_700_000_000));
        (g.favorite, g.installed, g.size_bytes) = (i.is_multiple_of(5), i.is_multiple_of(2), Some(12_345_678_901));
        g.platform = Some("Super Nintendo Entertainment System".into());
        g.meta.genres = ["Action", "Role-playing (RPG)", "Adventure"].map(String::from).into();
        g.meta.developer = Some("Some Developer Studios".into());
        g.meta.publisher = Some("Another Publisher Inc.".into());
        g.meta.community_score = Some(80);
        g
    };
    // A 4K window at interface size 0.75 shows 34 columns of covers 100 points wide, 23 rows.
    let games: Vec<Game> = (0..34 * 23).map(game).collect();
    let (_, read) = counted(&CHARGED, || h.draw_items(vec2(140.0, 210.0), &games));
    assert_eq!(cuts(&h), []);
    assert!(read > TILES / 2, "{read}: a tile as rich as they come");
}

#[test]
fn the_last_tile_drawn_reads_only_what_is_left() {
    // A tile reads close to what one part may, and the third one more than is left.
    let text = format!("text = \"{}\"", "x".repeat(4_000));
    let mut h = Harness::new(&alone("text", &text).replace("page", "tile").repeat(60));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..4).map(mixed).collect();
    h.draw_items(vec2(100.0, 100.0), &games);
    let (_, read) = counted(&CHARGED, || h.draw_items(vec2(100.0, 100.0), &games));
    assert!(read.abs_diff(TILES) < 200_000, "{read}");
}

#[test]
fn no_looks_are_made_ahead_past_what_a_part_draws_or_makes() {
    // Tiles whose looks are used up at the last of 8 mixes, and one element more with looks for
    // the pointer in each mix.
    let pointer = "{ when = \"{self.hovered}\", set = { color = \"#010203\" } }";
    let last = tiles_of_looks(1, 3).replace("states = [", &format!("states = [{pointer}, "));
    let mut h = Harness::new(&(tiles_of_looks(900, 3) + &last));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..8).map(mixed).collect();
    let (_, merged) = counted(&MERGES, || h.draw_items(vec2(16.0, 10.0), &games));
    // Each of the first 7 tiles made its one with the pointer on it.
    assert_eq!(merged, LOOKS + 7);
    // One element with 512 mixes of its own, each with one for the pointer.
    let one = tiles_of_looks(1, 9).replace("states = [", &format!("states = [{pointer}, "));
    let mut h = Harness::new(&one.replace("x8", "x7").repeat(4));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..256).map(mixed).collect();
    let (_, merged) = counted(&MERGES, || h.draw_items(vec2(16.0, 10.0), &games));
    // 1,020 were drawn, half of those made ahead among them.
    assert!(merged.abs_diff(1_020 + AHEAD / 2) <= 10, "{merged}");
}

#[test]
fn the_tiles_of_a_frame_work_out_how_they_are_laid_out_once() {
    // A text the same on every tile is read to lay the tile out, and to paint it.
    let src = "[[desktop.views.tile.elements]]\ntype = \"text\"\ntext = \"The same words\"\n".repeat(50);
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.part = DeskPart::Tile;
    let games: Vec<Game> = (0..11).map(mixed).collect();
    let mut read = |n: usize| counted(&CHARGED, || h.draw_items(vec2(160.0, 100.0), &games[..n])).1;
    // The first frame lays it out as well.
    let [_, one, two, eleven] = [1, 1, 2, 11].map(&mut read);
    assert_eq!(eleven - one, 10 * (two - one));
    assert!(two - one < one * 2 / 3, "{one} for the first tile, {two} for two");
}

#[test]
fn a_part_that_can_be_clicked_reads_its_conditions_no_more_often() {
    let hides = "hidden_if = \"{game.tags} contains zz\"";
    let src = |action: &str| child("k", &format!("height = 1\n{hides}\n{action}")).repeat(100);
    let page = |action: &str| format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{}", src(action));
    let read = |action: &str| frames(&page(action), 1_000).1[1].1;
    assert_eq!(read("action = \"play\""), read(""));
}

/// A page of one element of `kind` with these keys.
fn alone(kind: &str, keys: &str) -> String {
    format!("{PAGE}type = \"{kind}\"\nid = \"k\"\n{keys}\n")
}

#[test]
fn everything_a_part_reads_counts() {
    let x = |n: usize| "x".repeat(n);
    // Each is read when the part's layout is looked up and again when it is painted.
    let twice = |cost: usize| 2 * cost;
    for (what, src, at_least) in [
        ("an item of a list passed over", alone("text", "text = \"{game.tags[2999]}\""), twice(3_000 * ITEM)),
        ("an item of a list", alone("box", "order = \"{game.tags}\""), 3_000 * ITEM),
        ("a pill", alone("text", &format!("chips = true\ntext = \"{}\"", "a|".repeat(1_000))), twice(1_000 * PILL)),
        ("a link", alone("text", "text = \"{game.links[99]}\""), twice(100 * LINK)),
        ("a text to show", alone("text", &format!("text = \"{}\"", x(10_000))), twice(10_000 * SHOWN)),
        // Read as a date, then as the words it is, which are shown.
        ("a date to show", alone("datetime", &format!("value = \"{}\"", x(10_000))), twice(20_000 * SHOWN)),
        // Read with the element, and laid over it to place it.
        (
            "a state that places its element",
            alone(
                "text",
                &format!(
                    "text = \"a\"\nstates = [{{ when = \"{{game.name}}\", set = {{ style = {{ font = \"{}\" }} }} }}]",
                    x(20_000)
                ),
            ),
            twice(20_000),
        ),
        ("an element's own texts", alone("rect", &format!("tooltip = \"{}\"", x(50_000))), 50_000),
    ] {
        let mut h = Harness::new(&src);
        h.settle_fonts();
        h.game.tags = tags(3_000);
        h.game.edits.links =
            (0..100).map(|i| GameLink { name: i.to_string(), url: format!("https://a.example/{i}") }).collect();
        h.draw(SIZE);
        let (_, read) = counted(&CHARGED, || h.draw(SIZE));
        assert!(read >= at_least, "{what}: {read}");
    }
}

#[test]
fn a_text_the_same_on_every_tile_counts_when_it_is_measured() {
    let mut h = Harness::new(&alone("text", &format!("text = \"{}\"", "x".repeat(10_000))).replace("page", "tile"));
    h.settle_fonts();
    h.part = DeskPart::Tile;
    h.draw(SIZE);
    let (_, read) = counted(&CHARGED, || h.draw(SIZE));
    assert!(read > 2 * 10_000 * SHOWN, "{read}");
}

#[test]
fn gradients_count_the_corners_they_are_drawn_with() {
    let radial =
        "{ radial = [0.5, 0.5, 0.5, 0.5], stops = [[\"#000000\", 0.0], [\"#ff0000\", 0.5], [\"#ffffff\", 1.0]] }";
    let kinds = [("rect", "color"), ("box", "background"), ("image", "path = \"t.png\"\noverlay")];
    for (kind, key) in kinds {
        let mut h = Harness::with_files(&alone(kind, &format!("{key} = {radial}")), &[("t.png", 4, 4)]);
        h.settle_fonts();
        h.draw_until(SIZE, 10_000, &|h| h.images.stats().pending == 0);
        let mut drawn = 0;
        let (_, read) = counted(&CHARGED, || drawn = vertices(&h.draw(SIZE)));
        assert!(drawn > 100 && read >= drawn * VERTEX, "{kind}: {read} for {drawn} corners");
    }
}

#[test]
fn a_tip_longer_than_one_may_be_doesnt_show() {
    let tip = |times: usize| alone("rect", &format!("tooltip = \"{}\"", "{game.description}".repeat(times)));
    for (times, shown) in [(1, 1), (100, 0)] {
        let mut h = Harness::new(&tip(times));
        h.game.meta.description = Some("word ".repeat(100));
        h.ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
        h.events.push(egui::Event::PointerMoved(pos2(10.0, 10.0)));
        let out = [(); 4].map(|_| h.draw(SIZE));
        let texts = out[3].shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Text(_))).count();
        assert_eq!(texts, shown, "{times}");
    }
}

/// The corners of the meshes a frame painted.
fn vertices(out: &egui::FullOutput) -> usize {
    let meshes = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Mesh(m) => Some(m.vertices.len()),
        _ => None,
    });
    meshes.sum()
}

#[test]
fn tiled_pictures_stop_at_what_a_part_may_draw() {
    let tiled = "type = \"image\"\nid = \"t\"\npath = \"t.png\"\ntile = true\n";
    let mut h = Harness::with_files(&format!("{PAGE}{tiled}").repeat(20), &[("t.png", 4, 4)]);
    h.settle_fonts();
    h.draw_until(vec2(1200.0, 900.0), 10_000, &|h| !h.last_output.cuts.is_empty());
    let drawn = vertices(&h.draw(vec2(1200.0, 900.0)));
    assert!(drawn > 300_000 && drawn < READING / 8 + 4 * 16_384, "{drawn}");
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "image", "t")]);
}

#[test]
fn gradients_badges_and_stars_stop_at_what_a_part_may_draw() {
    let stops = (0..64).map(|i| format!("[\"#0000{i:02x}\", {:.2}]", i as f32 / 63.0)).collect::<Vec<_>>().join(", ");
    let gradient = format!("background = {{ radial = [0.5, 0.5, 0.5, 0.5], stops = [{stops}] }}");
    let boxed = child("g", &format!("width = 40\nheight = 30\n{gradient}")).replace("rect", "box");
    let mut h = Harness::new(&repeated(&boxed.repeat(9)));
    h.settle_fonts();
    h.game.tags = tags(500);
    let drawn = [(); 2].map(|_| vertices(&h.draw(SIZE)));
    assert!(drawn[0] > 100_000 && drawn[0] < READING / 8 + 10_000 && drawn[1] == drawn[0], "{drawn:?}");
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "box", "g")]);
    let slots = "\"favorite\", ".repeat(32);
    let badges = child("b", &format!("width = 200\nheight = 200\nlines = 6\nper_line = 6\nslots = [{slots}]"));
    for (kind, el) in [("badges", badges), ("rating", child("b", "value = \"4\"\nwidth = 50\nheight = 10"))] {
        let mut h = Harness::new(&repeated(&el.replace("rect", kind).repeat(9)));
        h.game.tags = tags(500);
        h.game.favorite = true;
        h.draw(SIZE);
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, kind, "b")]);
    }
}

#[test]
fn a_part_with_too_many_elements_names_the_first_left_out() {
    let inner = "[[desktop.views.page.elements.children]]\ntype = \"box\"\nid = \"inner\"\nrepeat = \"{game.tags}\"\n\
                 [[desktop.views.page.elements.children.children]]\ntype = \"rect\"\nid = \"k\"\n";
    let (h, drawn) = frames(&repeated(inner), 80);
    stays_within(&drawn, 3 * READING);
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Elements, "rect", "k")]);
    let (h, _) = frames(&repeated(inner), 60);
    assert_eq!(cuts(&h), [], "3,661 elements");
}

/// A page of 140 boxes to click whose gradients are more than a part may draw, each with the
/// element `after` behind it.
fn clickable_gradients(after: &str) -> String {
    let stops = (0..64).map(|i| format!("[\"#0000{i:02x}\", {:.2}]", i as f32 / 63.0)).collect::<Vec<_>>().join(", ");
    let gradient = format!("background = {{ radial = [0.5, 0.5, 0.5, 0.5], stops = [{stops}] }}");
    let boxed = child("g", &format!("height = 2\n{gradient}\naction = \"play\"\n")).replace("rect", "box");
    format!("{PAGE}type = \"box\"\nlayout = \"stack\"\n{}", (boxed + after).repeat(140))
}

#[test]
fn what_a_part_is_cut_off_before_takes_no_clicks() {
    let slot = format!("{PAGE}type = \"slot\"\nslot = \"play\"\nheight = 20\nvalign = \"bottom\"\n");
    let between = child("s", "slot = \"more\"\nheight = 0").replace("rect", "slot");
    let hidden = child("h", "height = 0\nopacity = 0");
    for after in ["", &between, &hidden] {
        let mut h = Harness::new(&(clickable_gradients(after) + &slot));
        h.settle_fonts();
        h.draw(SIZE);
        let out = h.draw(SIZE);
        let meshes = out.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Mesh(_))).count();
        assert!(meshes > 5 && meshes < 100, "{meshes} drawn");
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "box", "g")]);
        assert_eq!(h.last_output.action_rects.len(), meshes, "those drawn, with {after:?} after each");
        assert_eq!(h.last_output.slots.len(), 0);
        let mut acted = |y: f32| h.click(SIZE, pos2(50.0, y)).acted.len();
        assert_eq!([acted(1.0), acted(meshes as f32 * 2.0 + 21.0)], [1, 0]);
    }
}

#[test]
fn a_click_that_would_write_too_much_does_nothing() {
    let doubled = vec!["\"set:var.a={var.a}{var.a}\""; 60].join(", ");
    let button = |acts: &str| format!("{PAGE}type = \"rect\"\nheight = 20\nvalign = \"top\"\naction = [{acts}]\n");
    let vars = "[desktop.views.page]\nvars = { a = \"word\" }\n";
    let after = |acts: &str| {
        let mut h = Harness::new(&format!("{vars}{}", button(acts)));
        h.click(SIZE, pos2(5.0, 5.0));
        h.r.vars[&DeskPart::Page]["a"].clone()
    };
    assert_eq!(after(&doubled), VarValue::Text("word".into()));
    assert_eq!(after("\"set:var.a={var.a}{var.a}\""), VarValue::Text("wordword".into()));
}

#[test]
fn a_part_that_takes_clicks_tells_the_same_limits() {
    // Each copy's words are read as it is found out how it looks.
    let state = format!("{{ when = \"{{game.name}}\", set = {{ tooltip = \"{}\" }} }}", "x".repeat(20_000));
    let page = repeated(&child("k", &format!("width = 5\nheight = 5\naction = \"play\"\nstates = [{state}]")));
    for interactive in [true, false] {
        let mut h = Harness::new(&page);
        (h.interactive, h.game.tags) = (interactive, tags(500));
        h.settle_fonts();
        h.draw(SIZE);
        assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "rect", "k")], "{interactive}");
    }
}

#[test]
fn a_long_word_counts_for_each_item_it_is_looked_for_in() {
    let hides = format!("height = 1\nhidden_if = \"{{game.tags}} contains {}\"", "x".repeat(3_000));
    let (h, _) = frames(&format!("{PAGE}type = \"rect\"\nid = \"k\"\n{hides}\n").repeat(5), 500);
    assert_eq!(cuts(&h), [(DeskPart::Page, Limit::Reading, "rect", "k")]);
}

#[test]
fn what_a_part_left_out_is_forgotten_with_it() {
    let src = clickable_gradients("") + "[[desktop.views.panel.elements]]\ntype = \"rect\"\n";
    let mut h = Harness::new(&src);
    h.settle_fonts();
    let left_out = |h: &mut Harness, part: DeskPart| {
        h.part = part;
        h.draw(SIZE);
        h.r.undrawn.len()
    };
    assert_eq!(left_out(&mut h, DeskPart::Page), 1);
    // A frame keeps what the last one left out.
    assert_eq!([(); 2].map(|_| left_out(&mut h, DeskPart::Panel)), [1, 0], "no longer drawn");
    assert_eq!(left_out(&mut h, DeskPart::Page), 1);
    let other = Harness::new(&src);
    h.r.prepare(&other.theme, ViewRef::Desktop(DeskPart::Page), None, None);
    assert_eq!(h.r.undrawn.len(), 0, "another theme");
}

#[test]
fn tiles_drawn_for_other_settings_have_their_own_layout() {
    let src = "[[desktop.views.tile.elements]]\ntype = \"rect\"\nwidth = \"{ui.cover_width}\"\ncolor = \"#010203\"\n";
    let mut h = Harness::new(src);
    h.part = DeskPart::Tile;
    h.settle_fonts();
    let prepared = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Tile), None, None).unwrap();
    let (r, theme, fonts, images, game) = (&mut h.r, &h.theme, &h.fonts, &mut h.images, &h.game);
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), ..Default::default() };
    let out = h.ctx.run_ui(input, |ui| {
        for cover_width in [40.0, 70.0] {
            let desk = DeskScene { ui: DeskUi { cover_width, ..DeskUi::default() }, ..DeskScene::new(DeskPart::Tile) };
            let scene = Scene {
                kind: ViewKind::Games,
                game: Some(game),
                collection: None,
                items: Items::Games { games: &[], indices: &[] },
                selected: 0,
                list_id: 1,
                hints: &[],
                prompts: Default::default(),
                opacity: 1.0,
                interactive: false,
                extra: SceneExtra { desk: Some(desk), ..SceneExtra::default() },
            };
            r.draw(ui, Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0)), theme, &prepared, fonts, images, &scene);
        }
    });
    let widths: Vec<f32> = filled(&out).iter().map(|(rect, _)| rect.width()).collect();
    assert_eq!(widths, [40.0, 70.0]);
}
