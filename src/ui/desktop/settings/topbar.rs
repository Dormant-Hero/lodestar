//! Settings → Appearance → Top bar: which controls the desktop top bar shows. Everything shows
//! by default; what is taken off stays in the bar's More menu.

use super::*;
use crate::config::TopBarItem;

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
         (the three dots); the cover size is under Grid above.",
        pal,
    );
    let mut ch = false;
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
    });
    if !tb.is_empty() && ui.button("Show them all").clicked() {
        tb.hidden.clear();
        ch = true;
    }
    ch
}
