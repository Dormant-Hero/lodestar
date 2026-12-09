use super::lex::{Piece, pieces};
use crate::model::Game;
use crate::theme::render::Binder;
use std::borrow::Cow;

#[test]
fn templates_split_into_text_and_bindings() {
    use Piece::{Bind, Text};
    let cases: &[(&str, &[Piece])] = &[
        ("", &[]),
        ("plain", &[Text("plain")]),
        ("{game.name}", &[Bind("game.name")]),
        ("{game.name} ({game.year})", &[Bind("game.name"), Text(" ("), Bind("game.year"), Text(")")]),
        ("{ game.name }", &[Bind(" game.name ")]),
        // An unclosed brace is text to the end, later bindings included.
        ("a {game.name", &[Text("a "), Text("{game.name")]),
        ("{a {b}", &[Bind("a {b")]),
        ("{}", &[Bind("")]),
        ("{{a}}", &[Bind("{a"), Text("}")]),
        ("}{", &[Text("}"), Text("{")]),
        ("x{}y", &[Text("x"), Bind(""), Text("y")]),
        // Outside braces `|` is text.
        ("{list.index} | {list.count}", &[Bind("list.index"), Text(" | "), Bind("list.count")]),
        ("Pokémon ★ {game.name} é", &[Text("Pokémon ★ "), Bind("game.name"), Text(" é")]),
        ("{é}{★", &[Bind("é"), Text("{★")]),
    ];
    for (text, want) in cases {
        assert_eq!(pieces(text).collect::<Vec<_>>(), *want, "{text:?}");
    }
}

#[test]
fn text_without_braces_is_borrowed() {
    let g = Game::blank("Portal 2");
    let b = Binder::default().with_game(Some(&g));
    assert!(matches!(b.resolve("plain | text", false), Cow::Borrowed("plain | text")));
    assert!(matches!(b.resolve("{game.name}", false), Cow::Owned(s) if s == "Portal 2"));
}

#[test]
fn a_template_compiled_once_writes_each_time() {
    let mut g = Game::blank("Portal 2");
    let t = super::template("{game.name} ({game.playcount})");
    let write = |g: &Game| {
        let mut s = String::new();
        t.write(&Binder::default().with_game(Some(g)), crate::theme::render::bind::Form::Text, &mut s);
        s
    };
    assert_eq!(write(&g), "Portal 2 (0)");
    g.play_count = 3;
    assert_eq!(write(&g), "Portal 2 (3)");
}

/// A game for condition tests: favourite, installed, played twice, no logo.
fn cond_game() -> Game {
    Game { favorite: true, play_count: 2, ..Game::blank("Portal 2") }
}

fn holds(text: &str) -> bool {
    let g = cond_game();
    Binder::default().with_game(Some(&g)).condition(text)
}

#[test]
fn and_binds_tighter_than_or() {
    // {art.logo} is empty, the others hold.
    assert!(holds("{game.favorite} || {art.logo} && {art.logo}"));
    assert!(!holds("{art.logo} || {game.favorite} && {art.logo}"));
    assert!(holds("{art.logo} && {art.logo} || {game.favorite}"));
    assert!(!holds("{game.favorite} && {art.logo} || {art.logo}"));
}

#[test]
fn conditions_read_as_before() {
    let cases = [
        ("{game.favorite}", true),
        ("!{game.favorite}", false),
        ("!{art.logo}", true),
        // `!` turns around one bare term; `!!x` tests the text "!x", which is never empty.
        ("!!{art.logo}", false),
        ("{game.playcount} == 2", true),
        ("{game.playcount} == 2.0", true),
        ("{game.playcount} >= 3", false),
        ("{game.playcount} => 1", false),
        ("{game.name} == portal 2", true),
        ("{game.name} == 'Portal 2'", true),
        ("{game.favorite} == TRUE", true),
        ("{art.logo} == false", true),
        ("{game.name} > 1", false),
        // `!` before a comparison is part of the text: "!Portal 2".
        ("!{game.name} == Portal 2", false),
        ("!{game.name} != Portal 2", true),
        // `&&` and `||` split inside braces and inside quotes too.
        ("{game.name && x}", true),
        ("{game.name} == 'Portal && 2'", false),
        ("{game.favorite} ||| {art.logo}", true),
        ("", false),
        ("{game.favorite} &&", false),
        // An unclosed quote is text.
        ("{game.name} == \"Portal 2", false),
        // A bare quoted term tests what is inside the quotes.
        ("'{art.logo}'", false),
        ("!'{art.logo}'", true),
        ("{game.name} == Baldur's Gate", false),
    ];
    for (text, want) in cases {
        assert_eq!(holds(text), want, "{text:?}");
    }
}

#[test]
fn accented_letters_and_symbols_never_break_a_condition() {
    let cases = [
        ("é", true),
        ("!★", false),
        ("Pokémon == {game.name}", false),
        ("Portal 2 == {game.name}", true),
        ("{game.name} != Pokémon", true),
        ("★ && {game.favorite}", true),
        ("{game.favorite} && Ō", true),
        ("é == É", false),
        ("★ > 1", false),
        ("{★} == {é}", true),
    ];
    for (text, want) in cases {
        assert_eq!(holds(text), want, "{text:?}");
    }
}

#[test]
fn lists_give_an_item_by_index_and_their_first_in_a_path() {
    let g = Game {
        meta: crate::model::Metadata { genres: vec!["Puzzle".into(), "FPS".into()], ..Default::default() },
        tags: vec!["RPG".into()],
        ..Game::blank("Portal 2")
    };
    let b = Binder::default().with_game(Some(&g));
    let text = |t: &str| b.resolve(t, false).into_owned();
    assert_eq!(text("{game.genres}"), "Puzzle, FPS");
    assert_eq!(text("{game.genre}"), "Puzzle, FPS");
    assert_eq!(text("{game.genres[0]}|{game.genres[1]}|{game.genres[2]}"), "Puzzle|FPS|");
    assert_eq!(text("{game.tags[0]} {game.tags[1]}"), "RPG ");
    assert_eq!(text("{game.genres[18446744073709551616]}"), "", "past what an index can count: past the end");
    // Anything else is one item.
    assert_eq!(text("{game.name[0]}|{game.name[1]}"), "Portal 2|");
    // Not an index: an unknown key, as before.
    assert_eq!(text("{game.genres[x]}{game.genres[]}{game.genres[-1]}"), "");
    let mut paths = vec![];
    b.path_candidates("covers/{game.genres}.png", &mut paths);
    b.path_candidates("{game.tags}", &mut paths);
    b.path_candidates("{game.genres[1]}", &mut paths);
    assert_eq!(paths, ["covers/Puzzle.png", "RPG", "FPS"]);
    let none = Game::blank("x");
    let b = Binder::default().with_game(Some(&none));
    assert_eq!(b.resolve("{game.genres}{game.genres[0]}", false), "");
}

fn genre_game() -> Game {
    Game {
        meta: crate::model::Metadata { genres: vec!["Puzzle".into(), "FPS".into()], ..Default::default() },
        tags: vec!["RPG".into()],
        play_count: 2,
        favorite: true,
        source: crate::model::Source::Steam,
        ..Game::blank("Baldur's Gate")
    }
}

fn holds_for(g: &Game, text: &str) -> bool {
    Binder::default().with_game(Some(g)).condition(text)
}

#[test]
fn brackets_group_and_turn_around() {
    let g = genre_game();
    let cases = [
        ("({game.favorite} || {art.logo}) && {art.logo}", false),
        ("{game.favorite} || {art.logo} && {art.logo}", true),
        ("({art.logo})", false),
        ("!({art.logo} || {game.installed})", false),
        ("! ({art.logo} && {game.installed})", true),
        ("!(({game.favorite}))", false),
        ("(({game.playcount} > 1) && ({game.name} == \"Baldur's Gate\"))", true),
        ("()", false),
        ("!()", true),
        // Outside a group `)` is text.
        ("{game.name} == Gate)", false),
        ("{art.logo})", true),
    ];
    for (text, want) in cases {
        assert_eq!(holds_for(&g, text), want, "{text:?}");
    }
}

#[test]
fn lists_are_tested_with_contains_and_in() {
    let g = genre_game();
    let cases = [
        // A list holds an item equal to the side (as `==` compares: ignoring case).
        ("{game.genres} contains Puzzle", true),
        ("{game.genres} contains puzzle", true),
        ("{game.genres} contains Puz", false),
        ("{game.genre} contains FPS", true),
        ("{game.tags} contains 'RPG'", true),
        ("{game.tags} contains RPG && {game.favorite}", true),
        // Text holds the side somewhere, ignoring case.
        ("{game.name} contains GATE", true),
        ("{game.name} contains Portal", false),
        ("{game.genres[1]} contains p", true),
        // `in` compares the value with each item as `==` does: text, numbers, truth values.
        ("{game.sourcekey} in [steam, gog]", true),
        ("{game.sourcekey} in [gog, 'epic']", false),
        ("{game.playcount} in [1, 2.0]", true),
        ("{game.favorite} in [true]", true),
        ("{art.logo} in [false]", true),
        ("{game.sourcekey} in [' steam ', x]", true),
        ("{game.name} in [\"Baldur's Gate\"]", true),
        // Otherwise the term reads as text, as it always did: these are non-empty, so they hold.
        ("{game.genres} CONTAINS Nothing", true),
        ("{game.genres} containsx Nothing", true),
        ("{game.genres}contains Nothing", true),
        ("!{game.genres} contains Puzzle", false),
        ("{game.sourcekey} in gog", true),
        ("{game.sourcekey} in []", true),
        ("{game.sourcekey} in [gog] x", true),
        ("{game.sourcekey} in [gog", true),
        ("{game.genres} contains", true),
        ("x{game.genres} contains Nothing", true),
        ("{game.genres||x} contains Nothing", true),
    ];
    for (text, want) in cases {
        assert_eq!(holds_for(&g, text), want, "{text:?}");
    }
}

#[test]
fn quoted_text_may_hold_operators_and_apostrophes_stay_text() {
    let mut g = genre_game();
    let cases = [
        ("{game.name} == Baldur's Gate", true),
        ("'Baldur's Gate' == {game.name}", true),
        ("{game.name} != Tom Clancy's", true),
        ("{game.name} == '{game.name}'", true),
        ("{game.sourcekey} in ['a, b', steam]", true),
    ];
    for (text, want) in cases {
        assert_eq!(holds_for(&g, text), want, "{text:?}");
    }
    g.name = "a||b".into();
    assert!(holds_for(&g, "{game.name} == \"a||b\""));
    assert!(holds_for(&g, "({game.name} == 'a||b')"));
    g.name = "x)".into();
    assert!(holds_for(&g, "({game.name} == \"x)\")"));
    g.name = "1 == 2".into();
    assert!(holds_for(&g, "{game.name} == '1 == 2'"));
    assert!(holds_for(&g, "\"{game.name}\" == '1 == 2'"));
    g.name = "a, b".into();
    assert!(holds_for(&g, "{game.name} in ['a, b']"));
    // A quote that doesn't close where the side ends is text, as before.
    g.name = "\"x".into();
    assert!(holds_for(&g, "{game.name} == \"x"));
}

#[test]
fn a_bracket_problem_makes_the_condition_false() {
    let g = genre_game();
    let deep = |n: usize| format!("{}{{game.favorite}}{}", "(".repeat(n), ")".repeat(n));
    let negated = |n: usize| format!("{}{{art.logo}}{}", "!(".repeat(n), ")".repeat(n));
    assert!(holds_for(&g, &deep(32)));
    assert!(!holds_for(&g, &deep(33)));
    assert!(holds_for(&g, &negated(31)), "31 turns: not empty");
    assert!(!holds_for(&g, &negated(33)));
    for text in [
        "({game.favorite}",
        "(({game.favorite})",
        "({game.favorite}) x",
        "({game.favorite}) == true",
        "!({game.favorite}",
    ] {
        assert!(!holds_for(&g, text), "{text:?}");
    }
}

/// Brackets are counted as they are read and never deeper than the limit, so even a
/// condition the model would refuse can't overflow a small stack.
#[test]
fn deep_brackets_never_overflow_the_stack() {
    let result = std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(|| {
            let g = genre_game();
            let b = Binder::default().with_game(Some(&g));
            let deep = format!("{}{{game.favorite}}{}", "(".repeat(5000), ")".repeat(5000));
            let negated = format!("{}{{game.favorite}}{}", "!(".repeat(5000), ")".repeat(5000));
            let problems =
                (super::cond::Cond::compile(&deep).problem(), super::cond::Cond::compile(&negated).problem());
            // Several `!` before a bracket read the rest as text, however many follow, and the
            // Check page reads it without going deeper either (both just under 4 KB).
            let marked = ["!!(".repeat(1365), "!!!(".repeat(1023)]
                .map(|c| (b.condition(&c), super::cond::Cond::compile(&c).problem(), super::cond::check(&c).len()));
            (b.condition(&deep), b.condition(&negated), problems, marked)
        })
        .unwrap()
        .join()
        .unwrap();
    let too_deep = Some(super::cond::Problem::TooDeep);
    assert_eq!(result, (false, false, (too_deep, too_deep), [(false, None, 0), (false, None, 0)]));
}

#[test]
fn a_condition_compiled_for_drawing_is_not_read_for_the_check_page() {
    use super::cond::{BANG_READS, Cond, check};
    let marked = "!{game.name} == Portal && !!({game.favorite}) || !!{game.installed}";
    let before = BANG_READS.get();
    assert_eq!(Cond::compile(marked).problem(), None);
    assert_eq!(BANG_READS.get(), before, "what a `!` was meant to do is the Check page's question");
    assert_eq!(check(marked).len(), 3);
    assert_eq!(BANG_READS.get() - before, 3, "each marked term once");
}

#[test]
fn filters_follow_a_single_bar_inside_braces() {
    use super::lex::{filters, key_and_filters};
    let read = |binding: &str| {
        let (key, f) = key_and_filters(binding);
        (key.to_string(), f.map(|f| filters(f).map(|(n, a)| (n.to_string(), a.into_owned())).collect::<Vec<_>>()))
    };
    let one = |n: &str, a: &str| Some(vec![(n.to_string(), a.to_string())]);
    assert_eq!(read("game.name"), ("game.name".into(), None));
    assert_eq!(read("game.name|upper"), ("game.name".into(), one("upper", "")));
    assert_eq!(read(" game.name | upper "), ("game.name".into(), one("upper", "")));
    assert_eq!(read("a|default:x\\|y"), ("a".into(), one("default", "x|y")));
    assert_eq!(read("a|default:\\}\\\\"), ("a".into(), one("default", "}\\")));
    let two = Some(vec![("upper".to_string(), String::new()), ("cut".to_string(), "3".to_string())]);
    assert_eq!(read("a|upper|cut:3"), ("a".into(), two));
    // The binding ends at the first `}` a filter doesn't escape.
    use Piece::{Bind, Text};
    assert_eq!(pieces("{a|default:x\\}y}z").collect::<Vec<_>>(), [Bind("a|default:x\\}y"), Text("z")]);
    assert_eq!(pieces("{a\\}b").collect::<Vec<_>>(), [Bind("a\\"), Text("b")], "no escapes in a key");
    assert_eq!(pieces("{a|x\\}").collect::<Vec<_>>(), [Text("{a|x\\}")]);
    // A filter that doesn't exist yet gives nothing.
    let g = Game::blank("Portal 2");
    let b = Binder::default().with_game(Some(&g));
    assert_eq!(b.resolve("[{game.name|upper}] {game.name}", false), "[] Portal 2");
}

#[test]
fn a_bar_is_text_in_text_fields_a_split_in_chips_and_or_doubled() {
    let g = Game {
        meta: crate::model::Metadata { genres: vec!["Puzzle".into(), "FPS".into()], ..Default::default() },
        favorite: true,
        ..Game::blank("Portal 2")
    };
    let b = Binder::default().with_game(Some(&g));
    assert_eq!(b.resolve("{game.name} | {game.name}", false), "Portal 2 | Portal 2");
    assert!(b.condition("{art.logo} || {game.favorite}"));
    assert!(!b.condition("{art.logo} || {art.logo}"));
    assert!(b.condition("{art.logo} | {art.logo}"), "one | is text: \" | \" isn't empty");
    let chips =
        |t: &str| crate::theme::render::stack::chip_parts(&b, t).into_iter().map(|(t, _)| t).collect::<Vec<_>>();
    assert_eq!(chips("{game.name} | {game.favoritelabel}"), ["Portal 2", "★ Favourite"]);
    assert_eq!(chips("{game.genrelist}"), ["Puzzle", "FPS"]);
    assert_eq!(chips("a || b"), ["a", "b"]);
    assert!(chips("{a|b}").is_empty());
    assert_eq!(chips("{game.name|upper} | x"), ["x"]);
    assert_eq!(chips("a {b | c"), ["a {b", "c"], "an unclosed brace is text, split as before");
}

#[test]
fn a_chips_text_is_split_in_one_reading() {
    use super::lex::{UNCLOSED_READS, chip_parts};
    // The split read the slow way: from every `{` to its `}`, or one character on when none
    // closes it.
    fn slow(text: &str) -> Vec<&str> {
        let mut parts = vec![];
        let (mut start, mut i) = (0, 0);
        while let Some(c) = text[i..].chars().next() {
            match c {
                '|' => {
                    parts.push(&text[start..i]);
                    start = i + 1;
                    i += 1;
                }
                '{' => {
                    let mut filters = false;
                    let mut chars = text[i..].char_indices().skip(1);
                    let mut len = 1;
                    while let Some((at, c)) = chars.next() {
                        match c {
                            '}' => {
                                len = at + 1;
                                break;
                            }
                            '|' => filters = true,
                            '\\' if filters => {
                                chars.next();
                            }
                            _ => {}
                        }
                    }
                    i += len;
                }
                c => i += c.len_utf8(),
            }
        }
        parts.push(&text[start..]);
        parts
    }
    // Every text of 1 to 7 of these characters splits the same either way.
    let alphabet = ['{', '}', '|', '\\', 'é'];
    let mut texts = vec![String::new()];
    for _ in 0..7 {
        texts = texts.iter().flat_map(|t| alphabet.map(|c| format!("{t}{c}"))).collect();
        for t in &texts {
            assert_eq!(chip_parts(t).collect::<Vec<_>>(), slow(t), "{t:?}");
        }
    }
    // A text full of `{` that nothing closes is read to its end once, not once per `{`.
    for text in ["{".repeat(65_000), "{|".repeat(32_000), "{a|\\}".repeat(10_000)] {
        let before = UNCLOSED_READS.get();
        let parts = chip_parts(&text).count();
        assert_eq!(parts, text.matches('|').count() + 1);
        assert_eq!(UNCLOSED_READS.get() - before, 1, "{}", &text[..8]);
    }
}

#[test]
fn chips_take_their_icon_from_the_part_and_its_look_from_the_game() {
    use crate::model::{ControllerSupport, DeckRating};
    use crate::theme::render::elements::ChipIcon;
    let mut g = Game {
        id: 912_345,
        meta: crate::model::Metadata {
            controller: Some(ControllerSupport::Full),
            deck: Some(DeckRating::Playable),
            protondb: Some("gold".into()),
            ..Default::default()
        },
        ..Game::blank("Portal 2")
    };
    let text =
        "{game.controllershort} | {game.deckshort} | {game.protondbshort} | {game.achievements} | game.controller";
    let chips = |g: &Game, page: bool| {
        crate::theme::render::stack::chip_parts(&Binder { game: Some(g), page, ..Default::default() }, text)
    };
    let gold = crate::metadata::protondb::tier_rgb("gold").map(ChipIcon::ProtonDb);
    assert_eq!(
        chips(&g, true),
        [
            ("Full support".to_string(), Some(ChipIcon::Gamepad)),
            ("Playable".to_string(), Some(ChipIcon::Deck(DeckRating::Playable))),
            ("Gold".to_string(), gold),
            ("game.controller".to_string(), None),
        ]
    );
    // Achievements: the page's own answer on a game's page; lists show only the library's count.
    crate::theme::render::bind::set_achievements(g.id, Some((3, 12)));
    assert_eq!(chips(&g, true)[3], ("3 / 12".to_string(), Some(ChipIcon::Progress(0.25))));
    assert_eq!(chips(&g, false).len(), 4, "not in the library's counts: no chip");
    crate::theme::render::bind::set_achievements(g.id, None);
    g.meta.deck = None;
    assert_eq!(chips(&g, true).len(), 3, "no rating: its chip is left out");
}
