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
