use super::{Finding, Level, check};
use crate::theme::ThemeFile;
use crate::theme::model::FORMAT;

/// The Check page's lines about a page part with these variables and elements (the theme has
/// no controller screens, which have lines of their own).
fn lines(vars: &str, elements: &str) -> Vec<(Level, String)> {
    let src =
        format!("[theme]\nname = \"D\"\nformat = {FORMAT}\n\n[desktop.views.page]\nvars = {{ {vars} }}\n{elements}");
    let file = ThemeFile::parse(&src).unwrap();
    assert!(file.desktop.views.get(crate::theme::DeskPart::Page).is_some(), "the part reads: {src}");
    check(&file, None)
        .into_iter()
        .filter(|f| f.text.starts_with("[desktop.views"))
        .map(|Finding { level, text, .. }| (level, text))
        .collect()
}

fn one(action: &str) -> Vec<(Level, String)> {
    lines("more = false, tab = 0", &format!("elements = [{{ type = \"rect\", id = \"b\", action = {action} }}]\n"))
}

fn line(level: Level, text: &str) -> Vec<(Level, String)> {
    vec![(level, format!("[desktop.views.page] b: {text}"))]
}

#[test]
fn a_part_the_desktop_can_use_has_no_lines() {
    let ok = r##"elements = [
    { type = "box", id = "tabs", children = [
        { type = "rect", action = "set:var.tab=1", active_if = "{var.tab} == 1",
          states = [{ when = "{self.hovered}", set = { color = "#ffffff" } }] },
        { type = "rect", action = ["select", "play"] },
        { type = "slot", slot = "play" },
    ] },
    { type = "box", id = "links", repeat = "{game.links}", children = [
        { type = "text", text = "{each.name}", action = "link:{each.url}" },
    ] },
]
"##;
    assert_eq!(lines("tab = 0", ok), vec![]);
}

#[test]
fn an_action_the_desktop_cant_run_is_a_problem() {
    assert_eq!(
        one("\"launch\""),
        line(Level::Problem, "“launch” isn't an action Lodestar has; clicking it does nothing.")
    );
    assert_eq!(
        one("\"back\""),
        line(Level::Problem, "“back” works only in controller mode; clicking it does nothing in the desktop window.")
    );
    assert_eq!(
        one("\"sound:click\""),
        line(Level::Warning, "“sound:click” needs a newer Lodestar; clicking it does nothing in this one.")
    );
    assert_eq!(
        one("\"toggle:var.tab\""),
        line(Level::Problem, "toggle:var.tab flips true and false, but the part gives “tab” another kind of value.")
    );
    assert_eq!(
        one("\"set:var.a b=1\""),
        line(Level::Problem, "“a b” can't be a variable's name: use letters, digits, _ and - only.")
    );
}

#[test]
fn each_link_rule_has_its_line() {
    assert_eq!(
        one("[\"play\", \"link:https://example.org\"]"),
        line(Level::Problem, "A link: has to be the element's only action.")
    );
    assert_eq!(
        one("\"link:ftp://example.org\""),
        line(Level::Problem, "A link: opens only an http:// or https:// address of at most 2,048 characters.")
    );
    assert_eq!(
        one("\"link:https://x.example/?n={game.name}\""),
        line(
            Level::Problem,
            "A link: can't hold values such as {game.name}; only {each.url}, in a box repeated over {game.links}, can."
        )
    );
    assert_eq!(
        one("\"link:{each.url}\""),
        line(Level::Problem, "link:{each.url} works only inside a box repeated over {game.links}.")
    );
    let scroll = r##"elements = [{ type = "scroll", repeat = "{game.links}", children = [
    { type = "text", text = "{each.name}", action = "link:{each.url}" },
] }]
"##;
    assert_eq!(lines("", scroll), vec![], "a scroll box repeats too");
    // The innermost repeat is the one {each} reads.
    let nested = r##"elements = [{ type = "box", repeat = "{game.links}", children = [
    { type = "box", repeat = "{game.genres}", children = [{ type = "text", id = "b", text = "x", action = "link:{each.url}" }] },
] }]
"##;
    let found = lines("", nested);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.ends_with("link:{each.url} works only inside a box repeated over {game.links}."), "{found:?}");
}

#[test]
fn a_slot_lodestar_has_no_control_for_is_a_problem() {
    let found = lines("", "elements = [{ type = \"slot\", id = \"b\", slot = \"buy\" }]\n");
    assert_eq!(found, line(Level::Problem, "Lodestar has no control called “buy” to draw in a slot."));
    for slot in crate::theme::SLOTS {
        assert_eq!(lines("", &format!("elements = [{{ type = \"slot\", slot = \"{slot}\" }}]\n")), vec![], "{slot}");
    }
}

#[test]
fn a_state_that_sets_a_key_it_cant_change_or_has_no_condition_is_named() {
    let found = lines(
        "",
        "elements = [{ type = \"rect\", id = \"b\", states = [\n\
         { when = \"{self.hovered}\", set = { action = \"play\", color = \"#ffffff\" } },\n\
         { set = { color = \"#000000\" } },\n] }]\n",
    );
    let mut want = line(Level::Warning, "A state can't change “action”; it stays as the element has it.");
    want.extend(line(Level::Warning, "State 2 has no condition (when), so it never applies."));
    let mut found = found;
    found.sort();
    want.sort();
    assert_eq!(found, want);
}

#[test]
fn a_variable_the_part_doesnt_list_is_a_warning_and_still_works() {
    let found = lines(
        "tab = 0",
        "elements = [{ type = \"text\", id = \"b\", text = \"{var.page|default:none} {var.tab|default:0}\", visible_if = \"{var.open}\", \
         tooltip = \"{var.tip}\", action = [\"set:var.tab={var.next}\", \"toggle:var.open\"] }]\n",
    );
    let want: Vec<_> = ["next", "open", "page", "tip"]
        .iter()
        .flat_map(|n| {
            line(Level::Warning, &format!("“{n}” isn't one of the part's variables (vars), so it starts empty."))
        })
        .collect();
    let mut found = found;
    found.sort();
    found.dedup();
    assert_eq!(found, want, "one line per name for each element");
}

#[test]
fn the_desktop_fixture_has_no_lines() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/desk-views/theme.toml");
    let file = ThemeFile::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lines: Vec<String> = check(&file, None).into_iter().map(|f| f.text).collect();
    assert_eq!(lines, Vec::<String>::new());
}
