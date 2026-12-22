//! Settings → Appearance → Top bar: which controls the desktop top bar shows. Everything shows
//! by default; what is taken off stays in the bar's More menu.

use super::*;
use crate::config::{TopBarChoice, TopBarItem};

pub(super) fn block(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    ui.add_space(8.0);
    // "Customise top bar…" in the top bar's right-click menu opens Settings here.
    if std::mem::take(&mut d.to_topbar) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
    heading(ui, "Top bar", pal);
    hint_text(
        ui,
        "Untick a control to take it off the top bar. You can still reach it from the bar's More menu \
         (the three dots), or, with that switched off, from the bar's right-click menu and ☰ → Top bar; \
         the cover size is under Grid above.",
        pal,
    );
    let mut ch = false;
    let card = crate::ui::gamer_card::shown(&st.config.gamer_card, &st.config.achievements);
    let tb = &mut st.config.desktop.topbar;
    ui.horizontal_wrapped(|ui| {
        for item in TopBarItem::ALL {
            let mut on = tb.shows(item);
            let mut r = ui.checkbox(&mut on, item.label());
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
            if r.changed() {
                tb.set(item, on);
                ch = true;
            }
        }
        // An extra, off until it is asked for: not one of the bar's own controls, so "Show them
        // all" leaves it as it is.
        if card
            && ui
                .checkbox(&mut st.config.gamer_card.bar_chip, "Gamer card level")
                .on_hover_text("Your level after the view buttons, in a window wide enough; click it to open the card")
                .changed()
        {
            ch = true;
            // On an arranged bar without it, it goes back to its place.
            if st.config.gamer_card.bar_chip {
                tb.set(TopBarItem::Card, true);
            }
        }
    });
    ch |= ui
        .checkbox(&mut st.config.desktop.topbar.more, "Show the More button (•••)")
        .on_hover_text(
            "Off: right-click the bar, or ☰ → Top bar, for what you took off. On a bar too short for \
             everything it comes back by itself.",
        )
        .changed();
    let tb = &mut st.config.desktop.topbar;
    let level_off = st.config.gamer_card.bar_chip && !tb.shows(TopBarItem::Card);
    if (any_hidden(tb) || level_off) && ui.button("Show them all").clicked() {
        show_all(tb);
        if level_off {
            tb.set(TopBarItem::Card, true);
        }
        ch = true;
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
