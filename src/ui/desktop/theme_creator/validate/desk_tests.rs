use super::{Finding, Level, check, check_doc};
use crate::theme::ThemeFile;
use crate::theme::model::FORMAT;
use crate::ui::desktop::theme_creator::doc::Doc;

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

/// The lines about one element, a rect or what `kind` says, with `keys`.
fn about(kind: &str, keys: &str) -> Vec<(Level, String)> {
    let mut found =
        lines("on = false, tab = 0", &format!("elements = [{{ type = \"{kind}\", id = \"b\", {keys} }}]\n"));
    found.sort();
    found
}

#[test]
fn what_a_state_sets_that_changes_nothing_is_named() {
    let set = |set: &str| about("rect", &format!("states = [{{ when = \"{{self.hovered}}\", {set} }}]"));
    assert_eq!(set("set = { color = \"#ffffff\", opacity = 0.5 }"), vec![]);
    let nothing = |text: &str| line(Level::Warning, &format!("State 1: {text}, so it changes nothing."));
    assert_eq!(set("set = { colour = \"#ffffff\" }"), nothing("this element has no “colour”"));
    assert_eq!(set("set = {}, color = \"#ffffff\""), nothing("“color” is outside set"));
    let unread = set("set = { color = 5 }");
    assert_eq!(unread.len(), 1, "{unread:?}");
    assert!(unread[0].1.contains("State 1: “color” can't be read ("), "{unread:?}");
    let yet = about("box", "states = [{ when = \"{self.hovered}\", set = { gap = 5 } }]");
    assert_eq!(yet, line(Level::Note, "A state doesn't change “gap” yet; it stays as the element has it."));
}

#[test]
fn a_condition_that_never_holds_is_named_wherever_it_is() {
    for (keys, starts) in [
        ("visible_if = \"({var.on}\"", "visible_if: Lodestar can't read this condition, so it never shows: "),
        ("hidden_if = \"({var.on}\"", "hidden_if: Lodestar can't read this condition, so it never hides: "),
        ("active_if = \"({var.on}\"", "active_if: Lodestar can't read this condition, so it never counts as active: "),
        ("states = [{ when = \"({var.on}\" }]", "State 1: Lodestar can't read this condition, so it never applies: "),
    ] {
        let found = about("rect", keys);
        assert_eq!(found.len(), 1, "{keys} {found:?}");
        assert!(found[0].1.starts_with(&format!("[desktop.views.page] b: {starts}")), "{found:?}");
    }
    assert_eq!(
        about("rect", "visible_if = \"{self.hovered}\""),
        line(Level::Warning, "visible_if: {self.…} is always empty here; set “visible” in a state instead.")
    );
}

#[test]
fn a_value_lodestar_doesnt_know_is_named_with_its_setting_in_states_too() {
    let typo = |setting: &str, k: &str| {
        line(Level::Warning, &format!("“{setting}” uses {{{k}}}, a value Lodestar doesn't know. A typo?"))
    };
    assert_eq!(about("text", "text = \"{game.nmae}\""), typo("text", "game.nmae"));
    assert_eq!(
        about("rect", "states = [{ when = \"{self.hoverd}\", set = { opacity = 1 } }]"),
        typo("states", "self.hoverd")
    );
    assert_eq!(
        about("text", "text = \"\", states = [{ when = \"{var.on}\", set = { text = \"{game.nmae}\" } }]"),
        typo("states", "game.nmae")
    );
    let twice = "text = \"{game.nmae}\", states = [{ when = \"{var.on}\", set = { text = \"{game.nmae}!\" } }]";
    assert_eq!(about("text", twice), [typo("states", "game.nmae"), typo("text", "game.nmae")].concat());
    let every = "repeat = \"{game.genrs}\", order = \"{game.genrs}\", tooltip = \"{game.genrs}, {game.genrs}\", \
                 action = \"set:var.tab={game.genrs}\"";
    let want = ["action", "order", "repeat", "tooltip"].map(|setting| typo(setting, "game.genrs")).concat();
    assert_eq!(about("box", every), want);
    assert_eq!(
        about("text", "text = \"\", states = [{ when = \"{var.on}\", set = { text = \"{var.nope}\" } }]"),
        line(Level::Warning, "“nope” isn't one of the part's variables (vars), so it starts empty.")
    );
}

#[test]
fn a_slot_with_an_action_or_a_tip_is_a_warning() {
    let mut want = vec![];
    for key in ["action", "tooltip"] {
        want.extend(line(Level::Warning, &format!("“{key}” does nothing on a slot: Lodestar's control has its own.")));
    }
    assert_eq!(about("slot", "slot = \"play\", action = \"play\", tooltip = \"Play\""), want);
}

#[test]
fn a_fixed_value_of_another_kind_than_the_variables_is_a_problem() {
    assert_eq!(
        one("\"set:var.more=yes\""),
        line(Level::Problem, "set:var.more=yes changes nothing: the part gives “more” another kind of value.")
    );
    for fits in ["set:var.more=true", "set:var.more=", "set:var.tab=1.5", "set:var.tab={game.players}"] {
        assert_eq!(one(&format!("\"{fits}\"")), vec![], "{fits}");
    }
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

#[test]
fn a_part_whose_fixed_texts_are_past_what_it_may_show_has_a_line() {
    let long = "x".repeat(60_000);
    let texts = |keys: &str, n: usize| {
        format!("elements = [{}]\n", format!("{{ type = \"text\", text = \"{long}\"{keys} }},").repeat(n))
    };
    let said = "[desktop.views.page] the fixed texts of this part are longer than Lodestar shows in one part (250 KB). \
                It is cut off there, and nothing after it is drawn. Shorten them.";
    assert_eq!(lines("", &texts("", 5)), [(Level::Warning, said.to_string())]);
    assert_eq!(lines("", &texts("", 4)), []);
    assert_eq!(lines("", &texts(", visible_if = \"{game.favorite}\"", 5)), [], "not certain");
}

#[test]
fn a_part_whose_file_holds_more_looks_for_the_pointer_than_are_made_ahead_has_a_note() {
    let state = "{ when = \"{self.hovered}\", set = { color = \"#ffffff\" } }";
    let rects = |keys: &str, n: usize| {
        let rect = format!("{{ type = \"rect\", states = [{state}]{keys} }},");
        format!("elements = [{{ type = \"box\", children = [{}] }}]\n", rect.repeat(n))
    };
    let said = "[desktop.views.page] the states of this part give it more than 1,000 looks for the pointer (hover and \
                press). Lodestar makes 1,000 at most ahead, and the others when the pointer first needs them. Nothing \
                is left out. To have them all made ahead, give fewer elements such states.";
    assert_eq!(lines("", &rects("", 1_001)), [(Level::Note, said.to_string())]);
    assert_eq!(lines("", &rects("", 1_000)), []);
    assert_eq!(lines("", &rects(", visible_if = \"{game.favorite}\"", 1_001)), [], "not certain");
}

#[test]
fn a_part_with_more_elements_than_it_may_hold_says_how_many_are_used() {
    let rects = "{ type = \"rect\" },".repeat(5_001);
    let src = format!("[theme]\nname = \"D\"\nformat = {FORMAT}\n[desktop.views.page]\nelements = [{rects}]\n");
    let doc = Doc::new("d".into(), "/tmp/nowhere".into(), &src).unwrap();
    let found: Vec<String> =
        check_doc(&doc).into_iter().map(|f| f.text).filter(|t| t.starts_with("[desktop.views")).collect();
    assert_eq!(found, ["[desktop.views.page] elements lists 5001: Lodestar uses the first 5000, and saves those."]);
}
