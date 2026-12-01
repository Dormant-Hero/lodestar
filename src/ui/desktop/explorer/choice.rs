//! Which LIBRARY entries and sections the sidebar shows (`config::SidebarChoice`, set in
//! Settings → Appearance → Sidebar and from a section header's right-click menu). Hiding
//! something never hides its games: they stay in All games, which always shows.

use super::super::{Counts, DesktopUi, Facet, LibSel};
use crate::config::SidebarChoice;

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

impl DesktopUi {
    /// Drop the LIBRARY entry and the picks of sections `c` hides, so nothing the sidebar
    /// no longer shows keeps narrowing the games. Called when the choice changes.
    pub(crate) fn forget_hidden_picks(&mut self, c: &SidebarChoice) {
        self.forget_hidden_entry(c);
        if !c.shows_section("collections") {
            self.coll_sel = None;
        }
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

    /// Back to All games when the LIBRARY entry is one `c` hides. At start this is all that
    /// goes from the remembered selection: an entry has no chip above the games, so it would
    /// narrow them invisibly, while a section's picks (perhaps set from a game page) show as
    /// chips and can be taken off there.
    pub(crate) fn forget_hidden_entry(&mut self, c: &SidebarChoice) {
        if !shows_entry(c, self.lib_sel) {
            self.lib_sel = LibSel::All;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::desktop::SrcKey;

    /// Every section the sidebar draws can be hidden, each once; LIBRARY is not one of them.
    #[test]
    fn every_section_is_listed_once() {
        let ids: Vec<&str> = sections().map(|(k, _)| k).collect();
        assert_eq!(
            ids,
            [
                "collections",
                "sources",
                "platform",
                "tags",
                "genre",
                "feature",
                "completion",
                "playtime",
                "score",
                "size",
                "developer",
                "publisher"
            ]
        );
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
}
