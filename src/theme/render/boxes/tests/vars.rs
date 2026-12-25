//! A part's variables: their first values, kept while the theme shows.

use super::*;
use crate::theme::VarValue;

const SHOWN: &str = "[desktop.views.page]\nvars = { tab = 1, more = true, mode = \"about\", ratio = 0.5, off = false }\n\
    [[desktop.views.page.elements]]\ntype = \"text\"\ntext = \"{var.tab}|{var.more}|{var.mode}|{var.ratio}|{var.off}|{var.none}\"\n";

#[test]
fn a_part_starts_with_its_variables_values_and_keeps_them_across_games() {
    let mut h = Harness::new(SHOWN);
    assert_eq!(texts_drawn(&h.draw(vec2(400.0, 100.0))), ["1|true|about|0.5||"]);
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("tab".into(), VarValue::Integer(2));
    assert_eq!(texts_drawn(&h.draw(vec2(400.0, 100.0))), ["2|true|about|0.5||"]);
    h.game = Game { id: 8, ..Game::blank("Hollow Knight") };
    assert_eq!(texts_drawn(&h.draw(vec2(400.0, 100.0))), ["2|true|about|0.5||"], "another game keeps them");
}

#[test]
fn another_theme_starts_its_variables_again() {
    let mut h = Harness::new(SHOWN);
    h.draw(vec2(400.0, 100.0));
    h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("tab".into(), VarValue::Integer(2));
    h.theme = Theme::new("other", h.theme.file.clone(), None);
    assert_eq!(texts_drawn(&h.draw(vec2(400.0, 100.0))), ["1|true|about|0.5||"]);
}

/// Three tabs over three pages, then an expander's header and what it opens, stacked from the
/// top: tabs at 0, 20 and 40, the shown page at 60, the header at 100 and what it opens at 120.
fn tabs() -> String {
    let tab = |n: u8| {
        child(
            &format!("tab{n}"),
            &format!(
                "width = 50\nheight = 20\ncolor = \"#010000\"\naction = \"set:var.tab={n}\"\n\
                 active_if = \"{{var.tab}} == {n}\"\nstates = [{{ when = \"{{self.active}}\", set = {{ color = \"#0a0000\" }} }}]"
            ),
        )
    };
    let page = |n: u8, more: &str| {
        child(
            &format!("page{n}"),
            &format!("width = 50\nheight = 40\ncolor = \"#00000{n}\"\nvisible_if = \"{{var.tab}} == {n}\"\n{more}"),
        )
    };
    format!(
        "[desktop.views.page]\nvars = {{ tab = 1, more = false }}\n\
         {PAGE}type = \"box\"\nlayout = \"stack\"\nhalign = \"left\"\nvalign = \"top\"\n{}{}{}{}{}{}{}{}",
        tab(1),
        tab(2),
        tab(3),
        page(1, "action = \"play\""),
        page(2, ""),
        page(3, ""),
        child("header", "width = 50\nheight = 20\ncolor = \"#000100\"\naction = \"toggle:var.more\""),
        child("more", "width = 50\nheight = 30\ncolor = \"#000200\"\nvisible_if = \"{var.more}\""),
    )
}

const TABS_SIZE: Vec2 = vec2(400.0, 300.0);

/// The rects drawn, as (top, colour).
fn drawn(out: &egui::FullOutput) -> Vec<(f32, Color32)> {
    filled(out).iter().map(|(r, c)| (r.top(), *c)).collect()
}

#[test]
fn a_tab_shows_its_page_in_the_place_of_the_last_and_is_marked_active() {
    let mut h = Harness::new(&tabs());
    let (tab, on) = (Color32::from_rgb(1, 0, 0), Color32::from_rgb(10, 0, 0));
    let page = |n| Color32::from_rgb(0, 0, n);
    let header = Color32::from_rgb(0, 1, 0);
    assert_eq!(drawn(&h.draw(TABS_SIZE)), [(0.0, on), (20.0, tab), (40.0, tab), (60.0, page(1)), (100.0, header)]);
    h.click(TABS_SIZE, pos2(25.0, 30.0));
    assert_eq!(drawn(&h.draw(TABS_SIZE)), [(0.0, tab), (20.0, on), (40.0, tab), (60.0, page(2)), (100.0, header)]);
    h.click(TABS_SIZE, pos2(25.0, 50.0));
    assert_eq!(drawn(&h.draw(TABS_SIZE)), [(0.0, tab), (20.0, tab), (40.0, on), (60.0, page(3)), (100.0, header)]);
}

#[test]
fn an_expander_opens_and_closes() {
    let mut h = Harness::new(&tabs());
    let more = (120.0, Color32::from_rgb(0, 2, 0));
    assert!(!drawn(&h.draw(TABS_SIZE)).contains(&more));
    h.click(TABS_SIZE, pos2(25.0, 110.0));
    assert!(drawn(&h.draw(TABS_SIZE)).contains(&more));
    h.click(TABS_SIZE, pos2(25.0, 110.0));
    assert!(!drawn(&h.draw(TABS_SIZE)).contains(&more));
}

#[test]
fn a_hidden_pages_actions_cant_be_clicked() {
    let mut h = Harness::new(&tabs());
    let page_one = Rect::from_min_size(pos2(0.0, 60.0), vec2(50.0, 40.0));
    assert_eq!(h.click(TABS_SIZE, pos2(25.0, 80.0)).acted.len(), 1, "shown, it plays");
    h.click(TABS_SIZE, pos2(25.0, 30.0));
    let out = h.click(TABS_SIZE, pos2(25.0, 80.0));
    assert!(out.acted.is_empty(), "{:?}", out.acted);
    assert!(!out.action_rects.contains(&page_one));
}
