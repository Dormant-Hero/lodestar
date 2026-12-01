use super::*;
use crate::ui::desktop::theme_creator::fields::Group;

#[test]
fn a_theme_saved_untouched_gets_no_needs_line_and_saves_as_the_writer_writes_it() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    for f in std::fs::read_dir(dir).expect("the built-ins").flatten() {
        let text = std::fs::read_to_string(f.path()).expect("a theme");
        let doc = Doc::new("t".into(), "/nonexistent/c0-doc".into(), &text).expect("a theme");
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
    let written = |text: &str| toml::from_str::<toml::Table>(text).expect("a table");
    assert_eq!(needs(&rows, &written("probe = true\nold = true"), ""), Some("9.9.9".into()));
    assert_eq!(needs(&rows, &written("probe = true"), "0.18"), Some("9.9.9".into()));
    assert_eq!(needs(&rows, &written("probe = true"), "10.0"), None, "the author's newer one stays");
    assert_eq!(needs(&rows, &written("old = true"), ""), None, "no key newer than the format");
    assert!(later("0.19.1", "0.18") && later("0.18.2", "") && !later("0.18.2", "0.18.2"));
}

#[test]
fn an_older_theme_says_once_that_saving_writes_it_in_the_new_format() {
    let open = |text: &str| Doc::new("t".into(), "/nonexistent/c0-doc".into(), text).expect("a theme");
    assert!(open("[theme]\nformat = 2\nname = \"Old\"\n").older, "format 2");
    assert!(open("[theme]\nname = \"Older\"\n").older, "no format at all");
    let today = format!("[theme]\nformat = {}\nname = \"New\"\n", crate::theme::model::FORMAT);
    assert!(!open(&today).older);
    let mut old = open("[theme]\nname = \"Older\"\n");
    let file = old.file.clone();
    old.mark_saved(file);
    assert!(!old.older, "gone once saved");
}
