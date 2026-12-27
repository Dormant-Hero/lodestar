use super::*;
use crate::ui::desktop::theme_creator::fields::Group;

#[test]
fn a_theme_saved_untouched_gets_no_needs_line_and_saves_as_the_writer_writes_it() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    for f in std::fs::read_dir(dir).expect("the built-ins").flatten() {
        let text = std::fs::read_to_string(f.path()).expect("a theme");
        let doc = Doc::new("t".into(), "/nonexistent/doc".into(), &text).expect("a theme");
        let saved = doc.text().expect("saves");
        assert!(!saved.lines().any(|l| l.starts_with("needs")), "{:?}", f.path());
        assert_eq!(saved, doc.file.to_theme_toml(Some(&doc.raw)).expect("writes"), "{:?}", f.path());
    }
}

#[test]
fn a_key_newer_than_the_format_names_the_lodestar_it_needs_and_a_newer_one_typed_is_kept() {
    let rows = [
        Row { since: "9.9.9", ..Row::new("probe", "Probe", Group::Own, Widget::Bool, "A key a later Lodestar adds.") },
        Row::new("old", "Old", Group::Own, Widget::Bool, "A key the format always had."),
    ];
    let of = |text: &str| newest(&rows, &toml::from_str(text).expect("a table"));
    assert_eq!(needs(of("probe = true\nold = true"), None, ""), Some("9.9.9".into()));
    assert_eq!(needs(of("probe = true"), None, "0.18"), Some("9.9.9".into()));
    assert_eq!(needs(of("probe = true"), None, "10.0"), None, "the author's newer one stays");
    assert_eq!(needs(of("old = true"), None, ""), None, "no key newer than the format");
    let lists = Some(fields::LISTS_RELEASE);
    assert_eq!(needs(of("probe = true"), lists, ""), Some("9.9.9".into()), "the later of the two");
    assert_eq!(needs(of("old = true"), lists, ""), Some(fields::LISTS_RELEASE.into()));
    assert!(later("0.19.1", "0.18") && later("0.18.2", "") && !later("0.18.2", "0.18.2"));
}

#[test]
fn a_text_written_in_a_newer_way_names_the_lodestar_it_needs() {
    let saved = |typed: &str, rest: &str| {
        let theme = format!(
            "[theme]\nname = \"T\"\nneeds = \"{typed}\"\n\n[[games.elements]]\ntype = \"image\"\nid = \"e\"\n{rest}\n"
        );
        let text = Doc::new("t".into(), "/nonexistent/doc".into(), &theme).expect("a theme").text().expect("saves");
        Some(ThemeFile::parse(&text).expect("a theme").theme.needs).filter(|needs| !needs.is_empty())
    };
    let when = |cond: &str| saved("", &format!("visible_if = \"{cond}\""));
    for newer in [
        "({game.favorite} || {art.logo}) && {game.year}",
        "!({art.logo})",
        "({art.logo}",
        "{game.genres} contains RPG",
        "{game.sourcekey} in [steam, gog]",
        "{game.name} == 'Mario && Luigi'",
        "{game.genres[0]} == RPG",
    ] {
        assert_eq!(when(newer).as_deref(), Some("0.18.11"), "{newer}");
    }
    for old in [
        "{art.logo}",
        "!{art.logo} && {game.playcount} > 3 || {game.year} == 'x'",
        "{game.name} == Portal (2007)",
        "{game.name} contains",
    ] {
        assert_eq!(when(old), None, "{old}");
    }
    let text = |keys: &str| saved("", keys);
    assert_eq!(text("path = \"covers/{game.genres[0]}.png\"").as_deref(), Some("0.18.11"));
    assert_eq!(text("path = \"covers/{game.genres}[0].png\""), None);
    assert_eq!(text("path = \"covers/{game.name}.png\"\nfallback_text = \"(a) in [b]\""), None, "no condition");
    let layer = "[variants.v.games.e]\nvisible_if = \"!({art.logo})\"";
    assert_eq!(text(layer).as_deref(), Some("0.18.11"), "a layer's change");
    assert_eq!(saved("0.19", "visible_if = \"!({art.logo})\"").as_deref(), Some("0.19"), "a newer one typed");
}

#[test]
fn an_older_theme_says_once_that_saving_writes_it_in_the_new_format() {
    let open = |text: &str| Doc::new("t".into(), "/nonexistent/doc".into(), text).expect("a theme");
    assert!(open("[theme]\nformat = 2\nname = \"Old\"\n").older, "format 2");
    assert!(open("[theme]\nname = \"Older\"\n").older, "no format at all");
    let today = format!("[theme]\nformat = {}\nname = \"New\"\n", crate::theme::model::FORMAT);
    assert!(!open(&today).older);
    let mut old = open("[theme]\nname = \"Older\"\n");
    let file = old.file.clone();
    old.mark_saved(file);
    assert!(!old.older, "gone once saved");
}
