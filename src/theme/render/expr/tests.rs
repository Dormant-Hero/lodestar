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
