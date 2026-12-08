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
