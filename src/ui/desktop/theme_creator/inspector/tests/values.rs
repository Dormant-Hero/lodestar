//! Values and conditions in the settings panel: what their fields show and offer, and where the
//! Check page's Show goes.

use super::*;

/// Shows `key` of the first element of `theme`, as the Check page's Show does, and returns the
/// panel a few frames later.
fn gone_to(theme: &str, key: &str) -> CreatorDlg {
    let mut d = creator(theme, Layer::Base);
    let mut frames = Frames::new();
    d.insp.reveal = Some(key.to_string());
    for _ in 0..4 {
        frames.frame(&mut d, vec![]);
    }
    d
}

#[test]
fn show_for_a_setting_with_no_row_on_this_screen_lets_go_of_it() {
    let theme = "[[games.elements]]\ntype = \"text\"\ntext = \"x\"\ntooltip = \"{game.nmae}\"\n";
    let d = gone_to(theme, "tooltip");
    assert_eq!(d.insp.reveal, None, "a tooltip is a desktop part's: nothing waits to be shown");
}
