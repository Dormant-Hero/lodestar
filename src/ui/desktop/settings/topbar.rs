//! Settings → Appearance → Top bar: which controls the desktop top bar shows. Everything shows
//! by default; what is taken off stays in the bar's More menu.

use super::rows;
use super::*;
use crate::config::{TopBarChoice, TopBarItem};
use crate::ui::desktop::emulation_ui::row_separator;

pub(super) fn block(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    rows::note(
        ui,
        pal,
        "Click a control to take it off the top bar. You can still reach it from the bar's More menu \
         (the three dots), or, with that switched off, from the bar's right-click menu and ☰ → Top bar; \
         the cover size is under Grid above.",
    );
    let mut ch = false;
    let card = crate::ui::gamer_card::shown(&st.config.gamer_card, &st.config.achievements);
    let tb = &mut st.config.desktop.topbar;
    rows::pills(ui, None, |ui| {
        for item in TopBarItem::ALL {
            let on = tb.shows(item);
            let mut r = rows::pill(ui, pal, item.label(), on, true);
            match item {
                TopBarItem::Name => r = r.on_hover_text("LODESTAR at the left of the bar, in a wide window"),
                TopBarItem::CoverSize => {
                    r = r.on_hover_text("The Grid view's slider. Ctrl + mouse wheel over the covers changes it too")
                }
                TopBarItem::Search => {
                    r = r.on_hover_text("Ctrl+F still opens it, and it stays on the bar while you search")
                }
                _ => {}
            }
            if r.clicked() {
                tb.set(item, !on);
                ch = true;
            }
        }
        // An extra, off until it is asked for: not one of the bar's own controls.
        if card {
            let g = &mut st.config.gamer_card;
            let r = rows::pill(ui, pal, "Gamer card level", g.bar_chip, true)
                .on_hover_text("Your level after the view buttons, in a window wide enough; click it to open the card");
            if r.clicked() {
                g.bar_chip = !g.bar_chip;
                ch = true;
                // On an arranged bar without it, it goes back to its place.
                if g.bar_chip {
                    tb.set(TopBarItem::Card, true);
                }
            }
        }
    });
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Show the More button (•••)",
        "Off: right-click the bar, or ☰ → Top bar, for what you took off",
        Some("On a bar too short for everything, it comes back by itself."),
        &mut st.config.desktop.topbar.more,
    );
    let tb = &mut st.config.desktop.topbar;
    let level_off = st.config.gamer_card.bar_chip && !tb.shows(TopBarItem::Card);
    if any_hidden(tb) || level_off {
        row_separator(ui, pal);
        let mut all = false;
        rows::row(ui, pal, "Everything back on the bar", "", None, |ui| all = ui.button("Show them all").clicked());
        if all {
            show_all(tb);
            if level_off {
                tb.set(TopBarItem::Card, true);
            }
            ch = true;
        }
    }
    ch
}

/// Is one of this version's controls off the bar? (An id a newer Lodestar wrote doesn't count.)
fn any_hidden(tb: &TopBarChoice) -> bool {
    TopBarItem::ALL.iter().any(|&i| !tb.shows(i))
}

/// Every control of this version back on the bar; ids a newer Lodestar wrote stay as they are.
fn show_all(tb: &mut TopBarChoice) {
    TopBarItem::ALL.iter().for_each(|&i| tb.set(i, true));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Show them all" is offered only when one of this version's controls is off, and leaves
    /// a newer version's choices alone.
    #[test]
    fn show_them_all_keeps_a_newer_versions_choices() {
        let mut tb = TopBarChoice { hidden: vec!["badges".into()], ..Default::default() };
        assert!(!any_hidden(&tb), "nothing this version knows is hidden");
        tb.set(TopBarItem::Group, false);
        tb.set(TopBarItem::Search, false);
        assert!(any_hidden(&tb));
        show_all(&mut tb);
        assert!(!any_hidden(&tb));
        assert_eq!(tb.hidden, ["badges"]);
    }
}
