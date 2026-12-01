//! Settings → Appearance → Sidebar: which LIBRARY entries and sections the desktop sidebar
//! shows, a checklist like controller mode's categories.

use super::*;
use crate::ui::desktop::LibSel;
use crate::ui::desktop::explorer::choice;

pub(super) fn block(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal, desk: &mut DesktopUi) -> bool {
    ui.add_space(8.0);
    // "Sidebar sections…" in the sidebar's right-click menus opens Settings here.
    if std::mem::take(&mut d.to_sidebar) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
    heading(ui, "Sidebar", pal);
    hint_text(ui, "Only the sidebar changes: no game gets hidden by this.", pal);
    let mut ch = false;
    let shown = &mut st.config.desktop.sidebar;
    ui.label(RichText::new("Library").color(pal.dim));
    ui.horizontal_wrapped(|ui| {
        for (sel, name) in choice::LIB_ENTRIES {
            let n = choice::lib_count(&desk.counts, sel).0;
            if sel == LibSel::NotInSteamLibrary && n == 0 {
                continue;
            }
            let label = format!("{name} ({n})");
            if sel == LibSel::All {
                ui.add_enabled(false, egui::Checkbox::new(&mut true, label))
                    .on_disabled_hover_text("Always shown: every game stays one click away");
                continue;
            }
            let mut on = choice::shows_entry(shown, sel);
            let mut r = ui.checkbox(&mut on, label);
            if sel == LibSel::Hidden {
                r = r.on_hover_text(
                    "Hidden games aren't in All games unless \"Show hidden games in the library\" \
                     is on in Settings → Libraries",
                );
            }
            if r.changed() {
                shown.set_entry(sel.key(), on);
                ch = true;
            }
        }
    });
    if choice::hidden_games_out_of_reach(&st.config.desktop, desk.counts.hidden) {
        hint_text(ui, "Hidden games are still listed in Settings → Libraries, under Hidden & excluded.", pal);
    }
    let shown = &mut st.config.desktop.sidebar;
    ui.label(RichText::new("Sections").color(pal.dim));
    ui.horizontal_wrapped(|ui| {
        for (key, title) in choice::sections() {
            let mut on = shown.shows_section(key);
            if ui.checkbox(&mut on, choice::sentence_case(title)).changed() {
                shown.set_section(key, on);
                ch = true;
            }
        }
    });
    if ch {
        desk.forget_hidden_picks(&st.config.desktop.sidebar);
    }
    ch
}
