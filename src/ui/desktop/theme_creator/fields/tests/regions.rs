//! `open` in the regions of the desktop window's frame.

use super::*;
use crate::ui::desktop::theme_creator::doc::Doc;
use crate::ui::desktop::theme_creator::validate::check;

fn row_of(rows: &[Row], path: &str) -> Row {
    *rows.iter().find(|r| r.path == path).unwrap_or_else(|| panic!("no row for {path}"))
}

#[test]
fn only_the_regions_the_player_can_close_offer_open() {
    let frame = row_of(sections::DESKTOP, "frame");
    assert!(matches!(frame.applies, Applies::NotDrawn(_)), "said under every row of the frame");
    let regions = frame.widget.table().expect("a table");
    for (region, closes) in
        [("strip", false), ("topbar", false), ("explorer", true), ("filters", true), ("list", false), ("panel", true)]
    {
        let rows = row_of(regions, region).widget.table().expect("a table");
        let open = rows.iter().find(|r| r.path == "open");
        assert_eq!(open.is_some(), closes, "{region}");
        assert!(open.is_none_or(|r| matches!(r.widget, Widget::Bool) && r.since == "0.19.0"), "{region}");
    }
}

fn frame(regions: &str) -> String {
    format!("[theme]\nformat = {}\nname = \"Probe\"\n\n[desktop.frame]\n{regions}\n", crate::theme::model::FORMAT)
}

#[test]
fn a_theme_with_a_region_that_starts_closed_names_the_lodestar_it_needs() {
    let saved = |regions: &str| {
        let doc = Doc::new("t".into(), "/nonexistent/doc".into(), &frame(regions)).expect("a theme");
        doc.text().expect("saves")
    };
    assert!(saved("panel = { open = false }").contains("\nneeds = \"0.19.0\"\n"));
    assert!(!saved("panel = { width = 350 }").contains("needs"));
}

/// `open` on a region that never closes gets no line on the Check page, like a top bar's side.
#[test]
fn the_check_page_says_nothing_of_open_where_it_means_nothing() {
    let lines = |regions: &str| check(&ThemeFile::parse(&frame(regions)).expect("a theme"), None);
    let plain = lines("topbar = { height = 50 }");
    assert_eq!(lines("topbar = { height = 50, side = \"left\" }"), plain);
    assert_eq!(lines("topbar = { height = 50, open = false }"), plain);
}
