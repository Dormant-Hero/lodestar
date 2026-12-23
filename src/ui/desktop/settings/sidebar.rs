//! Settings → Appearance → Sidebar: which LIBRARY entries and sections the desktop sidebar
//! shows, a checklist like controller mode's categories.

use super::rows;
use super::*;
use crate::ui::desktop::LibSel;
use crate::ui::desktop::emulation_ui::row_separator;
use crate::ui::desktop::explorer::choice;

/// What the Sidebar section says while closed: how many entries and sections it leaves out.
/// Counts only what the block offers: not All games (always shown), nor an entry it leaves out
/// because it has no games.
pub(super) fn summary(st: &AppState, desk: &DesktopUi) -> String {
    let shown = &st.config.desktop.sidebar;
    let entries = choice::LIB_ENTRIES
        .iter()
        .filter(|(sel, _)| offered(desk, *sel) && *sel != LibSel::All && !choice::shows_entry(shown, *sel))
        .count();
    let sections = choice::sections().filter(|(key, _)| !shown.shows_section(key)).count();
    match entries + sections {
        0 => "everything shown".to_string(),
        1 => "1 left out".to_string(),
        n => format!("{n} left out"),
    }
}

/// Is `sel` in the block? "Not in your Steam library" only while it has games.
fn offered(desk: &DesktopUi, sel: LibSel) -> bool {
    sel != LibSel::NotInSteamLibrary || choice::lib_count(&desk.counts, sel).0 > 0
}

pub(super) fn block(ui: &mut Ui, st: &mut AppState, pal: &Pal, desk: &mut DesktopUi) -> bool {
    rows::note(ui, pal, "Only the sidebar changes: no game gets hidden by this.");
    let mut ch = false;
    let shown = &mut st.config.desktop.sidebar;
    rows::pills(ui, Some("Library"), |ui| {
        for (sel, name) in choice::LIB_ENTRIES {
            if !offered(desk, sel) {
                continue;
            }
            let n = choice::lib_count(&desk.counts, sel).0;
            let label = format!("{name} ({n})");
            if sel == LibSel::All {
                rows::pill(ui, pal, &label, true, false).on_hover_text(
                    "Always shown: it lists every game that isn't hidden, and hidden ones too \
                     while \"Show hidden games in the library\" is on in Settings → Libraries. \
                     Like every entry, it is narrowed by the top bar's Show: choice (Installed, \
                     Favourites …)",
                );
                continue;
            }
            let on = choice::shows_entry(shown, sel);
            let mut r = rows::pill(ui, pal, &label, on, true);
            if sel == LibSel::Hidden {
                r = r.on_hover_text(
                    "Hidden games aren't in All games unless \"Show hidden games in the library\" \
                     is on in Settings → Libraries",
                );
            }
            if r.clicked() {
                shown.set_entry(sel.key(), !on);
                ch = true;
            }
        }
    });
    if choice::hidden_games_out_of_reach(&st.config.desktop, desk.counts.hidden) {
        rows::note(ui, pal, "Hidden games are still listed in Settings → Libraries, under Hidden & excluded.");
    }
    row_separator(ui, pal);
    let shown = &mut st.config.desktop.sidebar;
    rows::pills(ui, Some("Sections"), |ui| {
        for (key, title) in choice::sections() {
            let on = shown.shows_section(key);
            if rows::pill(ui, pal, &choice::sentence_case(title), on, true).clicked() {
                shown.set_section(key, !on);
                ch = true;
            }
        }
    });
    if ch {
        desk.forget_hidden_picks(&st.config.desktop.sidebar);
    }
    ch
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::desktop::{Counts, Facet};

    const STILL_LISTED: &str = "Hidden games are still listed in Settings → Libraries, under Hidden & excluded.";

    /// The Sidebar block on its own, over three PlayStation 2 games, one of them hidden.
    struct Page {
        st: AppState,
        desk: DesktopUi,
        _dir: tempfile::TempDir,
    }

    impl Page {
        fn new() -> Page {
            use crate::model::Source;
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            let games = (1..=3).map(|i| {
                let mut g = crate::ui::desktop::tests::fake_game(i, &format!("Game {i}"), Source::Desktop);
                g.hidden = i == 2;
                g.platform = Some("Sony PlayStation 2".into());
                g
            });
            st.library = crate::library::Library::new(games.collect());
            Page { st, desk: DesktopUi::new(), _dir: dir }
        }

        /// Draw the block with `events`: each text drawn, and where its middle is.
        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
            fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
                match s {
                    egui::Shape::Text(t) => {
                        out.push((t.galley.text().to_string(), t.pos + t.galley.rect.center().to_vec2()))
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let Page { st, desk, .. } = self;
            desk.counts = Counts::compute(&st.library);
            let ctx = st.ctx().clone();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let pal = desk.pal;
            let mut full = ctx.run_ui(input, |ui| {
                block(ui, st, &pal, desk);
            });
            // Nothing renders here: unapplied texture changes would trip epaint's debug check.
            full.textures_delta.clear();
            let mut out = vec![];
            full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
            out
        }

        fn shows(&mut self, text: &str) -> bool {
            self.frame(vec![]).iter().any(|(t, _)| t == text)
        }

        /// Click the tick-box whose label starts with `label`.
        fn tick(&mut self, label: &str) {
            self.frame(vec![]);
            let drawn = self.frame(vec![]);
            let pos = drawn.iter().find(|(t, _)| t.starts_with(label)).map(|&(_, p)| p);
            let pos = pos.unwrap_or_else(|| panic!("no {label} tick-box"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    /// The line saying where hidden games are shows only while nothing else in the sidebar
    /// leads to them: the Hidden entry is out and All games leaves them out.
    #[test]
    fn the_hidden_games_line_shows_while_they_are_out_of_the_sidebar() {
        let mut p = Page::new();
        assert!(!p.shows(STILL_LISTED), "the Hidden entry shows");
        p.st.config.desktop.sidebar.set_entry("hidden", false);
        assert!(p.shows(STILL_LISTED));
        p.st.config.desktop.show_hidden = true;
        assert!(!p.shows(STILL_LISTED), "All games has them");
        p.st.config.desktop.show_hidden = false;
        p.st.library.games.iter_mut().for_each(|g| g.hidden = false);
        assert!(!p.shows(STILL_LISTED), "no hidden games");
    }

    /// The closed section's summary counts only the pills the block shows: not "Not in your
    /// Steam library" while no game is in it.
    #[test]
    fn the_summary_counts_only_what_the_block_offers() {
        let mut p = Page::new();
        p.desk.counts = Counts::compute(&p.st.library);
        assert_eq!(choice::lib_count(&p.desk.counts, LibSel::NotInSteamLibrary).0, 0);
        p.st.config.desktop.sidebar.set_entry(LibSel::NotInSteamLibrary.key(), false);
        assert_eq!(summary(&p.st, &p.desk), "everything shown");
        p.st.config.desktop.sidebar.set_entry("hidden", false);
        assert_eq!(summary(&p.st, &p.desk), "1 left out");
    }

    /// Unticking a section or an entry here drops its picks, like Hide this section does,
    /// so nothing the sidebar no longer shows keeps narrowing the games.
    #[test]
    fn unticking_drops_the_picks_it_hides() {
        let mut p = Page::new();
        let (plat, genre) = (Facet::Platform.index(), Facet::Genre.index());
        p.desk.facet_sel[plat] = vec!["sony playstation 2".into()];
        p.desk.facet_sel[genre] = vec!["rpg".into()];
        p.tick("Platforms");
        assert!(!p.st.config.desktop.sidebar.shows_section("platform"));
        assert!(p.desk.facet_sel[plat].is_empty());
        assert_eq!(p.desk.facet_sel[genre], ["rpg"]);
        p.desk.lib_sel = LibSel::Favorites;
        p.tick("Favourites (");
        assert!(!p.st.config.desktop.sidebar.shows_entry("favorites"));
        assert_eq!(p.desk.lib_sel, LibSel::All);
    }
}
