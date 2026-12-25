use super::*;

fn vars() -> Vars {
    Vars::from([("more".to_string(), VarValue::Bool(false)), ("tab".to_string(), VarValue::Integer(0))])
}

fn read(text: &str, in_links: bool) -> Result<Vec<Act>, Problem> {
    parse(&Action::One(text.to_string()), Context { vars: &vars(), in_links })
}

fn act(text: &str) -> Act {
    read(text, false).unwrap_or_else(|p| panic!("{text}: {p:?}")).remove(0)
}

fn refused(text: &str) -> Problem {
    read(text, false).expect_err(text)
}

#[test]
fn every_desktop_action_reads() {
    let plain = [
        ("play", Act::Play),
        ("more", Act::More),
        ("edit", Act::Edit),
        ("select", Act::Select),
        ("menu", Act::Menu),
        ("search", Act::Search),
        ("filters", Act::Filters),
        ("random", Act::Random),
        ("favorite", Act::Favorite),
        ("install_folder", Act::InstallFolder),
        ("open:library", Act::Open(Section::Library)),
        ("open:stats", Act::Open(Section::Stats)),
        ("open:addons", Act::Open(Section::Addons)),
        ("open:settings", Act::Open(Section::Settings)),
        ("view:grid", Act::View(Layout::Grid)),
        ("view:list", Act::View(Layout::List)),
        ("view:details", Act::View(Layout::Details)),
        ("set:var.tab=2", Act::Set("tab".into(), "2".into())),
        ("set:var.tab={each.index}", Act::Set("tab".into(), "{each.index}".into())),
        ("set:var.mode=", Act::Set("mode".into(), String::new())),
        ("toggle:var.more", Act::Toggle("more".into())),
        ("toggle:var.undeclared", Act::Toggle("undeclared".into())),
        ("link:https://example.org/a?b=c", Act::Link("https://example.org/a?b=c".into())),
        ("link:HTTP://example.org", Act::Link("HTTP://example.org".into())),
    ];
    for (text, want) in plain {
        assert_eq!(act(text), want, "{text}");
    }
}

#[test]
fn filter_reads_every_field_with_a_value_or_without() {
    let fields = [
        ("genre", FilterField::Genre),
        ("platform", FilterField::Platform),
        ("developer", FilterField::Developer),
        ("publisher", FilterField::Publisher),
        ("tag", FilterField::Tag),
        ("source", FilterField::Source),
        ("year", FilterField::Year),
        ("completion", FilterField::Completion),
        ("score", FilterField::Score),
        ("playtime", FilterField::Playtime),
        ("size", FilterField::Size),
        ("feature", FilterField::Feature),
        ("timetobeat", FilterField::TimeToBeat),
    ];
    for (word, field) in fields {
        assert_eq!(act(&format!("filter:{word}")), Act::Filter(field, None), "{word}");
        assert_eq!(refused(&format!("filter:{word}:")), Problem::Unknown(format!("filter:{word}:")), "{word}");
        assert_eq!(act(&format!("filter:{word}:{{each}}")), Act::Filter(field, Some("{each}".into())), "{word}");
    }
    assert_eq!(act("filter:developer:Id: Software"), Act::Filter(FilterField::Developer, Some("Id: Software".into())));
    assert_eq!(refused("filter:mood"), Problem::Unknown("filter:mood".into()));
    assert_eq!(refused("filter"), Problem::Unknown("filter".into()));
}

#[test]
fn what_the_desktop_cant_run_is_refused_with_its_reason() {
    for text in ["details", "back", "next_collection", "previous_collection", "letter_jump", "open:home", "open:games"]
    {
        assert_eq!(refused(text), Problem::ControllerOnly(text.into()), "{text}");
    }
    assert_eq!(refused("open:collections"), Problem::ControllerOnly("open:collections".into()));
    for text in ["cycle:var.tab", "sound:click"] {
        assert_eq!(refused(text), Problem::Later(text.into()), "{text}");
    }
    for text in
        ["", "launch", "play:now", "Play", "open:details", "view:shelf", "set:tab=1", "set:var.tab", "toggle:tab"]
    {
        assert_eq!(refused(text), Problem::Unknown(text.into()), "{text:?}");
    }
    assert_eq!(refused("set:var.a b=1"), Problem::BadName("a b".into()));
    assert_eq!(refused("toggle:var."), Problem::BadName(String::new()));
    assert_eq!(refused("toggle:var.tab"), Problem::NotOnOff("tab".into()), "a number can't be flipped");
}

#[test]
fn a_link_carries_no_player_data() {
    assert_eq!(refused("link:https://x.example/?n={game.name}"), Problem::LinkBound);
    assert_eq!(refused("link:{game.installdir}"), Problem::LinkBound);
    assert_eq!(refused("link:{each.url}"), Problem::LinkOutsideLinks);
    assert_eq!(read("link:{each.url}", true), Ok(vec![Act::Link("{each.url}".into())]));
    assert_eq!(read("link:{each.name}", true), Err(Problem::LinkBound));
    for text in ["link:file:///etc/passwd", "link:javascript:alert(1)", "link:https://", "link:https://a b", "link:x"] {
        assert_eq!(refused(text), Problem::LinkNotWeb, "{text}");
    }
    let long = format!("link:https://example.org/{}", "a".repeat(LINK_CHARS));
    assert_eq!(refused(&long), Problem::LinkNotWeb);
    let many = |list: &[&str], in_links| {
        let list = Action::Many(list.iter().map(|s| s.to_string()).collect());
        parse(&list, Context { vars: &vars(), in_links })
    };
    assert_eq!(many(&["select", "link:https://example.org"], false), Err(Problem::LinkNotAlone));
    assert_eq!(many(&["link:{each.url}", "play"], true), Err(Problem::LinkNotAlone));
    assert_eq!(many(&["link:https://example.org"], false), Ok(vec![Act::Link("https://example.org".into())]));
}

#[test]
fn a_list_runs_in_order_and_one_bad_entry_costs_the_whole_action() {
    let list = |l: &[&str]| {
        parse(&Action::Many(l.iter().map(|s| s.to_string()).collect()), Context { vars: &vars(), in_links: false })
    };
    assert_eq!(list(&["select", "play"]), Ok(vec![Act::Select, Act::Play]));
    assert_eq!(list(&["select", "details"]), Err(Problem::ControllerOnly("details".into())));
    assert_eq!(list(&[]), Ok(vec![]));
}

#[test]
fn bindings_are_written_when_clicked_and_a_link_is_checked_again() {
    let mut write = |t: &str| t.replace("{each}", "Puzzle").replace("{each.url}", "javascript:alert(1)");
    assert_eq!(
        act("filter:genre:{each}").bound(&mut write),
        Some(Act::Filter(FilterField::Genre, Some("Puzzle".into())))
    );
    assert_eq!(act("set:var.tab={each}").bound(&mut write), Some(Act::Set("tab".into(), "Puzzle".into())));
    assert_eq!(act("play").bound(&mut write), Some(Act::Play));
    let link = read("link:{each.url}", true).unwrap().remove(0);
    assert_eq!(link.bound(&mut write), None, "a stored address that isn't a web one opens nothing");
    let mut good = |_: &str| "https://store.example/game".to_string();
    assert_eq!(link.bound(&mut good), Some(Act::Link("https://store.example/game".into())));
    let mut blank = |_: &str| String::new();
    let empty = act("filter:genre:{each}").bound(&mut blank).unwrap();
    assert!(empty.filters_by_nothing(), "not the game's own value: {empty:?}");
    assert!(!act("filter:genre").filters_by_nothing() && !act("play").filters_by_nothing());
}
