//! Which LIBRARY entries and sections the sidebar shows (`config::SidebarChoice`, set in
//! Settings → Appearance → Sidebar and from a section header's right-click menu). Taking
//! something out never hides a game: All games always shows.

use super::super::{Counts, DesktopUi, Facet, LibSel};
use crate::config::{DesktopConfig, SidebarChoice};

/// The LIBRARY entries in sidebar order, with their names. Not installed, Not in your Steam
/// library and Hidden show only while they have games.
pub(crate) const LIB_ENTRIES: [(LibSel, &str); 7] = [
    (LibSel::All, "All games"),
    (LibSel::Installed, "Installed"),
    (LibSel::NotInstalled, "Not installed"),
    (LibSel::NotInSteamLibrary, "Not in your Steam library"),
    (LibSel::Favorites, "Favourites"),
    (LibSel::Recent, "Recently played"),
    (LibSel::Hidden, "Hidden"),
];

/// The sections below LIBRARY that can be hidden, in sidebar order: (id, header title).
pub(crate) fn sections() -> impl Iterator<Item = (&'static str, &'static str)> {
    let fixed = [
        ("collections", "COLLECTIONS"),
        ("sources", "SOURCES"),
        (Facet::Platform.key(), Facet::Platform.title()),
        ("tags", "TAGS"),
    ];
    let fields =
        Facet::ALL.into_iter().filter(|f| f.in_explorer() && *f != Facet::Platform).map(|f| (f.key(), f.title()));
    fixed.into_iter().chain(fields)
}

/// A header title as running text: "PLAY TIME" → "Play time".
pub(crate) fn sentence_case(title: &str) -> String {
    let lower = title.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Does the sidebar show LIBRARY entry `sel`?
pub(crate) fn shows_entry(c: &SidebarChoice, sel: LibSel) -> bool {
    c.shows_entry(sel.key())
}

/// A LIBRARY entry's games, and whether it shows without any (Not installed, Not in your
/// Steam library and Hidden come and go with their games).
pub(crate) fn lib_count(c: &Counts, sel: LibSel) -> (usize, bool) {
    match sel {
        LibSel::All => (c.all, true),
        LibSel::Installed => (c.installed, true),
        LibSel::NotInstalled => (c.not_installed, false),
        LibSel::NotInSteamLibrary => (c.not_in_steam_library, false),
        LibSel::Favorites => (c.favorites, true),
        LibSel::Recent => (c.recent, true),
        LibSel::Hidden => (c.hidden, false),
    }
}

/// The LIBRARY rows the sidebar draws, in order: (entry, name, games).
pub(crate) fn lib_rows(c: &Counts, choice: &SidebarChoice) -> Vec<(LibSel, &'static str, usize)> {
    LIB_ENTRIES
        .iter()
        .filter_map(|&(sel, label)| {
            let (n, always) = lib_count(c, sel);
            ((always || n > 0) && shows_entry(choice, sel)).then_some((sel, label, n))
        })
        .collect()
}

/// Is the Hidden entry taken out while hidden games are left out of All games (Settings →
/// Libraries → Show hidden games in the library is off)? Settings then says where they still
/// are, so they are never out of reach.
pub(crate) fn hidden_games_out_of_reach(d: &DesktopConfig, hidden: usize) -> bool {
    hidden > 0 && !d.show_hidden && !shows_entry(&d.sidebar, LibSel::Hidden)
}

impl DesktopUi {
    /// Drop the LIBRARY entry and the picks of sections `c` hides, so nothing the sidebar
    /// no longer shows keeps narrowing the games. Called when the choice changes.
    pub(crate) fn forget_hidden_picks(&mut self, c: &SidebarChoice) {
        self.forget_hidden_entry(c);
        if !c.shows_section("sources") {
            self.src_sel.clear();
        }
        if !c.shows_section("tags") {
            self.filter.tags.clear();
        }
        for f in Facet::ALL {
            if f.in_explorer() && !c.shows_section(f.key()) {
                self.facet_sel[f.index()].clear();
            }
        }
    }

    /// Back to All games when the LIBRARY entry is one `c` hides, and out of the open
    /// collection when `c` hides COLLECTIONS. At start this is all that goes from the
    /// remembered selection: neither has a chip above the games, so either would narrow them
    /// invisibly, while the other sections' picks (perhaps set from a game page) show as chips
    /// and can be taken off there.
    pub(crate) fn forget_hidden_entry(&mut self, c: &SidebarChoice) {
        if !shows_entry(c, self.lib_sel) {
            self.lib_sel = LibSel::All;
        }
        if !c.shows_section("collections") {
            self.coll_sel = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppState;
    use crate::ui::desktop::{Action, SrcKey};

    /// A library with something in every section, so the sidebar draws them all.
    fn full_state(dir: &std::path::Path) -> AppState {
        use crate::model::{CompletionStatus, Source};
        let mut st = AppState::for_test(dir);
        let mut g = crate::ui::desktop::tests::fake_game(1, "Game 1", Source::Steam);
        g.hidden = false;
        g.platform = Some("Sony PlayStation 2".into());
        g.tags = vec!["Co-op".into()];
        g.meta.genres = vec!["RPG".into()];
        g.meta.features = vec!["Single player".into()];
        g.meta.developer = Some("Studio".into());
        g.meta.publisher = Some("Label".into());
        g.edits.completion = Some(CompletionStatus::Playing);
        g.user_rating = Some(4);
        g.size_bytes = Some(3 << 30);
        g.meta.time_to_beat = Some(crate::model::TimeToBeat { main: Some(3600), ..Default::default() });
        st.library = crate::library::Library::new(vec![g]);
        st
    }

    /// What the sidebar draws in one frame, in drawing order: (text, is a section header).
    fn drawn(ui: &mut DesktopUi, st: &mut AppState) -> Vec<(String, bool)> {
        fn walk(s: &egui::Shape, out: &mut Vec<(String, bool)>) {
            match s {
                egui::Shape::Text(t) => {
                    // Headers are the only text drawn with letter spacing.
                    let header = t.galley.job.sections.iter().any(|s| s.format.extra_letter_spacing > 0.0);
                    out.push((t.galley.text().to_string(), header));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        ui.counts = Counts::compute(&st.library);
        let ctx = st.ctx().clone();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(280.0, 6000.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut full = ctx.run_ui(input, |eui| ui.explorer(eui, st));
        // Nothing renders here: unapplied texture changes would trip epaint's debug check.
        full.textures_delta.clear();
        let mut out = vec![];
        full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    fn headers(text: &[(String, bool)]) -> Vec<String> {
        text.iter().filter(|(_, h)| *h).map(|(t, _)| t.clone()).collect()
    }

    /// Settings lists every section the sidebar draws, in the sidebar's order, LIBRARY aside;
    /// taking one out leaves out exactly that header.
    #[test]
    fn every_drawn_section_is_listed_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = full_state(dir.path());
        let mut ui = DesktopUi::new();
        let titles: Vec<String> = sections().map(|(_, t)| t.to_string()).collect();
        let all = headers(&drawn(&mut ui, &mut st));
        assert_eq!(all[0], "LIBRARY");
        assert_eq!(all[1..], titles);
        for (key, title) in sections() {
            st.config.desktop.sidebar = SidebarChoice::default();
            st.config.desktop.sidebar.set_section(key, false);
            let left: Vec<String> = titles.iter().filter(|t| *t != title).cloned().collect();
            assert_eq!(headers(&drawn(&mut ui, &mut st))[1..], left, "{key} hidden");
        }
        assert_eq!(sentence_case("PLAY TIME"), "Play time");
        assert_eq!(sentence_case("COLLECTIONS"), "Collections");
    }

    /// Hiding PLATFORMS while a platform is picked, or Favourites while it is the entry,
    /// drops just those picks; the rest of the selection stays.
    #[test]
    fn hiding_drops_only_the_hidden_picks() {
        let mut ui = DesktopUi::new();
        let plat = Facet::Platform.index();
        let genre = Facet::Genre.index();
        ui.lib_sel = LibSel::Favorites;
        ui.facet_sel[plat] = vec!["sony playstation 2".into()];
        ui.facet_sel[genre] = vec!["rpg".into()];
        ui.src_sel = vec![SrcKey::source(crate::model::Source::Steam)];
        ui.filter.tags = vec!["Co-op".into()];
        ui.coll_sel = Some(7);

        let mut c = SidebarChoice::default();
        ui.forget_hidden_picks(&c);
        assert_eq!(ui.lib_sel, LibSel::Favorites);
        assert_eq!(ui.facet_sel[plat].len(), 1);

        c.set_section("platform", false);
        c.set_section("tags", false);
        ui.forget_hidden_picks(&c);
        assert!(ui.facet_sel[plat].is_empty() && ui.filter.tags.is_empty());
        assert_eq!(ui.facet_sel[genre], ["rpg"]);
        assert_eq!(ui.src_sel.len(), 1);
        assert_eq!((ui.coll_sel, ui.lib_sel), (Some(7), LibSel::Favorites));

        c.set_entry("favorites", false);
        c.set_section("collections", false);
        c.set_section("sources", false);
        ui.forget_hidden_picks(&c);
        assert_eq!((ui.coll_sel, ui.lib_sel), (None, LibSel::All));
        assert!(ui.src_sel.is_empty());
        assert_eq!(ui.facet_sel[genre], ["rpg"]);
    }

    /// A platform is picked, then PLATFORMS is hidden: the games come back (nothing invisible
    /// keeps filtering), and no chip is left above them.
    #[test]
    fn hiding_a_picked_section_shows_its_games_again() {
        use crate::model::{Game, Source};
        let games: Vec<Game> = (1..=6)
            .map(|i| Game {
                platform: Some(if i % 2 == 0 { "Sony PlayStation 2" } else { "Nintendo 64" }.into()),
                ..crate::ui::desktop::tests::fake_game(i, &format!("Game {i}"), Source::Desktop)
            })
            .collect();
        let lib = crate::library::Library::new(games);
        let mut ui = DesktopUi::new();
        ui.counts = Counts::compute(&lib);
        let all = ui.filtered_indices(&lib, false).len();
        let plat = Facet::Platform.index();
        ui.facet_sel[plat] = vec![ui.counts.facets[plat][0].0.clone()];
        assert!(ui.filtered_indices(&lib, false).len() < all);
        assert_eq!(ui.active_filters().len(), 1);

        let mut c = SidebarChoice::default();
        c.set_section("platform", false);
        ui.forget_hidden_picks(&c);
        assert_eq!(ui.filtered_indices(&lib, false).len(), all);
        assert!(ui.active_filters().is_empty() && ui.no_extra_filters());
    }

    /// Right-click → Hide this section drops that section's picks and nothing else, and
    /// saves the choice.
    #[test]
    fn hide_this_section_drops_its_picks() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = full_state(dir.path());
        let ctx = st.ctx().clone();
        let mut ui = DesktopUi::new();
        let (plat, genre) = (Facet::Platform.index(), Facet::Genre.index());
        ui.facet_sel[plat] = vec!["sony playstation 2".into()];
        ui.facet_sel[genre] = vec!["rpg".into()];
        ui.push(Action::HideSidebarSection("platform"));
        ui.apply_actions(&ctx, &mut st);
        assert!(!st.config.desktop.sidebar.shows_section("platform"));
        assert!(ui.config_dirty.is_some(), "saved");
        assert!(ui.facet_sel[plat].is_empty());
        assert_eq!(ui.facet_sel[genre], ["rpg"]);
        // Same for a LIBRARY entry from its own menu.
        ui.lib_sel = LibSel::Favorites;
        ui.push(Action::HideSidebarEntry(LibSel::Favorites));
        ui.apply_actions(&ctx, &mut st);
        assert!(!st.config.desktop.sidebar.shows_entry("favorites"));
        assert_eq!(ui.lib_sel, LibSel::All);
    }

    /// "Ctrl+click to pick several" shows only while a section that can pick several is
    /// there: not under All games alone, nor under COLLECTIONS (one collection at a time).
    #[test]
    fn the_multi_pick_hint_needs_a_section_to_pick_in() {
        const HINT: &str = "Ctrl+click to pick several";
        let dir = tempfile::tempdir().unwrap();
        let mut st = full_state(dir.path());
        let mut ui = DesktopUi::new();
        let has_hint = |ui: &mut DesktopUi, st: &mut AppState| drawn(ui, st).iter().any(|(t, _)| t == HINT);
        assert!(has_hint(&mut ui, &mut st));
        for (key, _) in sections() {
            st.config.desktop.sidebar.set_section(key, false);
        }
        assert!(!has_hint(&mut ui, &mut st), "LIBRARY alone");
        st.config.desktop.sidebar.set_section("collections", true);
        assert!(!has_hint(&mut ui, &mut st), "COLLECTIONS picks one");
        for (key, _) in sections().filter(|(k, _)| *k != "collections") {
            st.config.desktop.sidebar = SidebarChoice::default();
            for (other, _) in sections().filter(|(k, _)| k != &key) {
                st.config.desktop.sidebar.set_section(other, false);
            }
            assert!(has_hint(&mut ui, &mut st), "{key} alone");
        }
    }

    /// Hidden games are left out of All games unless Settings → Libraries shows them, so
    /// taking the Hidden entry out has Settings say where they still are.
    #[test]
    fn hidden_games_stay_within_reach() {
        let mut d = DesktopConfig::default();
        assert!(!hidden_games_out_of_reach(&d, 3), "the Hidden entry shows");
        d.sidebar.set_entry("hidden", false);
        assert!(hidden_games_out_of_reach(&d, 3));
        assert!(!hidden_games_out_of_reach(&d, 0), "no hidden games");
        d.show_hidden = true;
        assert!(!hidden_games_out_of_reach(&d, 3), "in All games");
    }
}
