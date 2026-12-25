use super::{Level, check};
use crate::theme::ThemeFile;

/// The Check page's lines about conditions for a games-view text with `key = cond`.
fn lines(key: &str, cond: &str) -> Vec<(Level, String)> {
    let src = format!(
        "[[games.elements]]\ntype = \"grid\"\nname = \"list\"\n\
         [[games.elements]]\ntype = \"text\"\nname = \"Title\"\ntext = \"x\"\n{key} = {}\n",
        toml::Value::String(cond.into())
    );
    let file = ThemeFile::parse(&src).unwrap();
    check(&file, None)
        .into_iter()
        .filter(|f| f.text.contains("condition") || f.text.contains("“!”"))
        .map(|f| {
            assert!(f.at.is_some(), "Show goes to the element: {f:?}");
            assert_eq!(f.key.as_deref(), Some(key), "and to the condition in it");
            (f.level, f.text)
        })
        .collect()
}

#[test]
fn a_condition_lodestar_cant_read_is_a_warning() {
    let deep = format!("{}{{game.name}}{}", "(".repeat(33), ")".repeat(33));
    for (cond, why) in [
        (deep.as_str(), "brackets nest more than 32 deep"),
        ("({game.favorite} && {art.logo}", "a bracket isn't closed"),
        ("({game.favorite}) {art.logo}", "something other than && or || follows a closing bracket"),
    ] {
        assert_eq!(
            lines("visible_if", cond),
            [(
                Level::Warning,
                format!("“Title” (Games) has a condition Lodestar can't read, so it never shows: {why}.")
            )]
        );
        assert_eq!(
            lines("hidden_if", cond),
            [(
                Level::Warning,
                format!("“Title” (Games) has a condition Lodestar can't read, so it never hides: {why}.")
            )]
        );
    }
}

#[test]
fn a_not_read_as_text_is_a_warning_with_the_fix() {
    let line = |term: &str, fix: &str| {
        vec![(
            Level::Warning,
            format!(
                "“Title” (Games): in “{term}”, the “!” is read as text, not as “not”. To turn the test around, write “{fix}”."
            ),
        )]
    };
    assert_eq!(lines("visible_if", "!{game.name} == Portal"), line("!{game.name} == Portal", "{game.name} != Portal"));
    assert_eq!(lines("hidden_if", "!{game.name} != Portal"), line("!{game.name} != Portal", "{game.name} == Portal"));
    assert_eq!(
        lines("visible_if", "{art.logo} && !{game.playcount} > 3"),
        line("!{game.playcount} > 3", "!({game.playcount} > 3)")
    );
    // Each such term has its own line.
    assert_eq!(
        lines("visible_if", "!{game.name} == Portal || !{game.year} == 2011"),
        [line("!{game.name} == Portal", "{game.name} != Portal"), line("!{game.year} == 2011", "{game.year} != 2011")]
            .concat()
    );
    // An operator after `contains` still makes a comparison.
    assert_eq!(
        lines("visible_if", "!{game.genres} contains RPG == x"),
        line("!{game.genres} contains RPG == x", "!({game.genres} contains RPG == x)")
    );
    // The comparison's own operator is swapped, not the same one inside a quoted side.
    assert_eq!(lines("visible_if", "!'a==b' == {game.name}"), line("!'a==b' == {game.name}", "'a==b' != {game.name}"));
    // A `!` or `=` that ends the left side stays apart from the new `==`.
    assert_eq!(lines("visible_if", "!{game.name}!!=Portal"), line("!{game.name}!!=Portal", "{game.name}! ==Portal"));
    // Each `!` turns the test around once: the fix holds no `!` read as text.
    assert_eq!(
        lines("visible_if", "!! !{game.name} == Portal"),
        vec![(
            Level::Warning,
            "“Title” (Games): in “!! !{game.name} == Portal”, the “!” marks are read as text, not as “not”. To turn the test around, write “{game.name} != Portal”.".to_string()
        )]
    );
    assert_eq!(
        lines("visible_if", "!!{game.name} == Portal"),
        vec![(
            Level::Warning,
            "“Title” (Games): in “!!{game.name} == Portal”, the “!” marks are read as text, not as “not”. As the “!” marks cancel out, write “{game.name} == Portal”.".to_string()
        )]
    );
    assert_eq!(
        lines("visible_if", "!!{game.genres} contains RPG"),
        vec![(
            Level::Warning,
            "“Title” (Games): in “!!{game.genres} contains RPG”, “contains” is read as plain text because of the “!” marks in front, so the test never holds. As the “!” marks cancel out, write “{game.genres} contains RPG”.".to_string()
        )]
    );
}

#[test]
fn every_fix_reads_as_the_marks_mean() {
    use crate::theme::render::Binder;
    use crate::theme::render::expr::{ConditionCheck, condition_problems};
    let game = |name: &str, genre: &str, plays: u32| crate::model::Game {
        meta: crate::model::Metadata { genres: vec![genre.into()], ..Default::default() },
        play_count: plays,
        ..crate::model::Game::blank(name)
    };
    let games = [game("Portal", "RPG", 5), game("a==b", "Puzzle", 0), game("x != y", "", 3), game("=Portal", "", 0)];
    // Each condition with a `!` that doesn't do what it seems to, and what its `!` marks
    // mean when read as "not".
    for (cond, means) in [
        ("!{game.name} == Portal", "!({game.name} == Portal)"),
        ("!{game.name} != Portal", "!({game.name} != Portal)"),
        ("!'a==b' == {game.name}", "!('a==b' == {game.name})"),
        ("!\"x != y\" != {game.name}", "!(\"x != y\" != {game.name})"),
        ("!{game.name} == 'a==b'", "!({game.name} == 'a==b')"),
        ("!{game.playcount} > 3", "!({game.playcount} > 3)"),
        ("!{game.genres} contains RPG", "!({game.genres} contains RPG)"),
        ("!{game.name} in [Portal, 'a==b']", "!({game.name} in [Portal, 'a==b'])"),
        ("!{game.name}!!=Portal", "!({game.name}!!=Portal)"),
        ("!{game.name}=!=Portal", "!({game.name}=!=Portal)"),
        ("!!{game.name} == Portal", "!(!({game.name} == Portal))"),
        ("!! !{game.name} != Portal", "!(!(!({game.name} != Portal)))"),
        ("!!{game.playcount} > 3", "!(!({game.playcount} > 3))"),
        ("!!{game.genres} contains RPG", "!(!({game.genres} contains RPG))"),
        ("!!{game.genres}", "!(!({game.genres}))"),
        ("!! !{game.genres}", "!(!(!({game.genres})))"),
        ("!!'{game.genres}'", "!(!('{game.genres}'))"),
        ("!!({game.genres} contains RPG)", "!(!({game.genres} contains RPG))"),
        ("!! !({game.genres} contains RPG)", "!(!(!({game.genres} contains RPG)))"),
        ("!!({game.playcount} > 3)", "!(!({game.playcount} > 3))"),
        ("!!!({game.name} == Portal)", "!(!(!({game.name} == Portal)))"),
    ] {
        let fix = match &condition_problems(cond)[..] {
            [
                ConditionCheck::TextBang { fix, .. }
                | ConditionCheck::BangList { fix, .. }
                | ConditionCheck::NeverHolds { fix, .. },
            ] => fix.clone(),
            _ => panic!("one line for {cond}"),
        };
        assert!(condition_problems(&fix).is_empty(), "{cond}: {fix}");
        for g in &games {
            let b = Binder::default().with_game(Some(g));
            assert_eq!(b.condition(&fix), b.condition(means), "{cond}: {fix} for {}", g.name);
        }
    }
}

#[test]
fn a_list_test_after_a_not_is_a_warning_with_the_fix() {
    let line = |term: &str, word: &str, fix: &str| {
        vec![(
            Level::Warning,
            format!(
                "“Title” (Games): in “{term}”, “{word}” is read as plain text because of the “!” in front, so the test never holds. To turn it around, write “{fix}”."
            ),
        )]
    };
    assert_eq!(
        lines("visible_if", "!{game.genres} contains RPG"),
        line("!{game.genres} contains RPG", "contains", "!({game.genres} contains RPG)")
    );
    assert_eq!(
        lines("visible_if", "!{game.sourcekey} in [steam, gog]"),
        line("!{game.sourcekey} in [steam, gog]", "in", "!({game.sourcekey} in [steam, gog])")
    );
    // What the line says: the term never holds, whatever the game.
    let g = crate::model::Game {
        meta: crate::model::Metadata { genres: vec!["Puzzle".into()], ..Default::default() },
        ..crate::model::Game::blank("Portal 2")
    };
    let b = crate::theme::render::Binder::default().with_game(Some(&g));
    for cond in ["!{game.genres} contains RPG", "!{game.genres} contains Puzzle", "!{game.name} in [Portal 2]"] {
        assert!(!b.condition(cond), "{cond}");
    }
}

#[test]
fn several_marks_before_a_value_or_a_group_are_a_warning() {
    let line = |term: &str, how: &str, fix: &str| {
        vec![(
            Level::Warning,
            format!(
                "“Title” (Games): in “{term}”, only the first “!” is read as “not”, and what follows it as plain text, so the test never holds. {how}, write “{fix}”."
            ),
        )]
    };
    let cancel = "As the “!” marks cancel out";
    assert_eq!(lines("visible_if", "!!{game.favorite}"), line("!!{game.favorite}", cancel, "{game.favorite}"));
    assert_eq!(lines("visible_if", "!!({game.favorite})"), line("!!({game.favorite})", cancel, "({game.favorite})"));
    assert_eq!(
        lines("hidden_if", "!! !({game.favorite})"),
        line("!! !({game.favorite})", "To turn it around", "!({game.favorite})")
    );
    // `&&` cuts the group, so no fix of it could be read.
    assert_eq!(lines("visible_if", "!!({game.favorite} && {art.logo})"), []);
    // A single `!` before a quote turns around everything after it, read as one quoted text.
    assert_eq!(
        lines("visible_if", "!\"{game.name}\" == \"Portal\""),
        vec![(
            Level::Warning,
            "“Title” (Games): in “!\"{game.name}\" == \"Portal\"”, the “!” is read as “not”, and what follows it as plain text, so the test never holds. To turn it around, write “\"{game.name}\" != \"Portal\"”.".to_string()
        )]
    );
    // What the line says: the term never holds, whatever the game.
    let g = crate::model::Game { favorite: true, ..crate::model::Game::blank("Portal") };
    let b = crate::theme::render::Binder::default().with_game(Some(&g));
    for (cond, fix) in [("!!{game.favorite}", "{game.favorite}"), ("!!({game.name})", "({game.name})")] {
        assert!(!b.condition(cond), "{cond}");
        assert!(b.condition(fix), "{fix}");
    }
}

#[test]
fn marks_with_nothing_to_turn_around_say_nothing() {
    // The `!` of `!=` is the operator's, and a lone `!` is the value compared.
    for cond in ["! != x", "!!=Portal", "!!== x", "!! == x", "!!", "! !"] {
        assert_eq!(lines("visible_if", cond), [], "{cond}");
    }
}

#[test]
fn conditions_that_read_well_say_nothing() {
    for cond in [
        "{game.name} == Baldur's Gate",
        "{game.name} == \"x",
        "!{game.favorite}",
        "!({game.favorite} && {art.logo})",
        "{game.genres} contains RPG || ({game.year} > 2000)",
        "!{game.favorite} && {art.logo}",
    ] {
        assert_eq!(lines("visible_if", cond), [], "{cond}");
    }
    for (key, file) in crate::theme::builtin::all() {
        let found = check(&file, None);
        assert!(
            !found.iter().any(|f| f.text.contains("can't read, so it never") || f.text.contains("“!”")),
            "{key}: {found:?}"
        );
    }
}
