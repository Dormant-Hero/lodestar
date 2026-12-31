//! The games shown: the filter made from the sidebar, the top bar and the search; the
//! filtered, sorted and grouped view; the selection in it.

use super::*;

impl DesktopUi {
    pub(super) fn sync_filter(&mut self, st: &AppState) {
        let d = &st.config.desktop;
        let installed_only = d.preset == QuickPreset::Installed && self.preset_overridden(d.preset).is_none();
        let f = &mut self.filter;
        f.installed_only = installed_only;
        f.favorites_only = d.preset == QuickPreset::Favorites;
        if self.groups.by != d.group_by || self.groups.collapsed != d.collapsed_groups {
            self.groups.by = d.group_by;
            self.groups.collapsed.clone_from(&d.collapsed_groups);
        }
        self.preset = d.preset;
        let f = &mut self.filter;
        f.show_hidden = d.show_hidden || self.lib_sel == LibSel::Hidden;
        let (sort, descending, _) = self.effective_sort(d);
        let f = &mut self.filter;
        f.sort = sort;
        f.descending = descending;
        // One of the user's collections (gone: back to All games).
        if let Some(id) = self.coll_sel {
            match st.library.user_collection(id) {
                Some(u) => {
                    let same =
                        matches!(&f.collection, Some(Collection { kind: CollectionKind::User(x), .. }) if x == u);
                    if !same {
                        f.collection = Some(Collection { kind: CollectionKind::User(u.clone()), name: String::new() });
                    }
                    return;
                }
                None => self.coll_sel = None,
            }
        }
        let f = &mut self.filter;
        let want = match self.lib_sel {
            LibSel::All | LibSel::Hidden | LibSel::NotInstalled | LibSel::NotInSteamLibrary => None,
            LibSel::Installed => Some(CollectionKind::Installed),
            LibSel::Favorites => Some(CollectionKind::Favorites),
            LibSel::Recent => Some(CollectionKind::Recent),
        };
        if f.collection.as_ref().map(|c| &c.kind) != want.as_ref() {
            f.collection = want.map(|kind| Collection { kind, name: String::new() });
        }
    }

    pub(crate) fn set_lib_sel(&mut self, sel: LibSel) {
        self.lib_sel = sel;
        self.coll_sel = None;
        self.src_sel.clear();
        self.filter.tags.clear();
        self.facet_sel.iter_mut().for_each(Vec::clear);
    }

    /// No collection, and no source / tag / facet narrowing on top of the Library entry.
    pub(crate) fn no_extra_filters(&self) -> bool {
        self.coll_sel.is_none() && self.no_filters_on_top()
    }

    /// No source / tag / facet narrowing (the ones with chips above the games).
    pub(crate) fn no_filters_on_top(&self) -> bool {
        self.src_sel.is_empty() && self.filter.tags.is_empty() && self.facet_sel.iter().all(Vec::is_empty)
    }

    /// Why the top bar's Show: preset `p` has no effect, if it hasn't: "Not installed" in the
    /// sidebar wins over Show: Installed.
    pub(crate) fn preset_overridden(&self, p: QuickPreset) -> Option<&'static str> {
        (p == QuickPreset::Installed && self.lib_sel.not_installed()).then_some(
            "The sidebar is showing games that aren't installed, and the sidebar wins. \
             Pick another sidebar entry to show installed games.",
        )
    }

    /// The Show: drop-down's text, saying so when the sidebar overrides the preset.
    pub(crate) fn preset_text(&self, p: QuickPreset) -> String {
        match self.preset_overridden(p) {
            Some(_) => format!("Show: {} (overridden)", p.label()),
            None => format!("Show: {}", p.label()),
        }
    }

    /// The name of the collection shown, if one is.
    pub(crate) fn collection_name(&self) -> Option<&str> {
        let id = self.coll_sel?;
        self.counts.colls.iter().find(|c| c.0 == id).map(|c| c.1.as_str())
    }

    /// Anything narrows the games besides the search: the Show: preset, the sidebar. A
    /// collection shown doesn't count: it is where you are, not a filter.
    pub(crate) fn filtered_besides_search(&self, d: &crate::config::DesktopConfig) -> bool {
        d.preset != QuickPreset::All
            || d.installed_only
            || self.filter.favorites_only
            || self.lib_sel != LibSel::All
            || !self.no_filters_on_top()
    }

    /// How many games of the library the search fits, whatever the filters say, and how many of
    /// them the player hid.
    pub(crate) fn found_in_library(&mut self, lib: &crate::library::Library) -> (usize, usize) {
        let search = &self.filter.search;
        if let Some((text, generation, found)) = &self.found
            && text == search
            && *generation == lib.generation
        {
            return *found;
        }
        let mut v = lib.filter(&Filter { search: search.clone(), show_hidden: true, ..Default::default() });
        crate::search::leave_out_loose(search, &mut v, |i| lib.games[i].display_name());
        let found = (v.len(), v.iter().filter(|i| lib.games[**i].hidden).count());
        self.found = Some((search.clone(), lib.generation, found));
        found
    }

    /// The empty view's Clear filters: the Show: preset and the sidebar, not the search, and
    /// not the collection you are in (like Clear all on the chips).
    pub(crate) fn clear_filters(&mut self, d: &mut crate::config::DesktopConfig) {
        self.filter.favorites_only = false;
        d.installed_only = false;
        d.preset = QuickPreset::All;
        let coll = self.coll_sel;
        self.set_lib_sel(LibSel::All);
        self.coll_sel = coll;
        self.mark_config_dirty();
    }

    /// Is Library entry `sel` where you are? Installed, Favourites and the others stay so with
    /// filters Ctrl+clicked on top of them; All games only while nothing else is picked.
    pub(crate) fn lib_entry_shown(&self, sel: LibSel) -> bool {
        self.lib_sel == sel && self.coll_sel.is_none() && (sel != LibSel::All || self.no_extra_filters())
    }

    /// Sort actually applied to the view: "Recently played" is always newest first and "Most
    /// played" most first, whatever the configured sort. Returns (sort, reversed, locked).
    pub(crate) fn effective_sort(&self, d: &crate::config::DesktopConfig) -> (SortBy, bool, bool) {
        if self.lib_sel == LibSel::Recent || d.preset == QuickPreset::Recent {
            (SortBy::LastPlayed, false, true)
        } else if d.preset == QuickPreset::MostPlayed {
            (SortBy::Playtime, false, true)
        } else {
            (d.sort, d.sort_descending, false)
        }
    }

    /// Why the sort controls are locked (see `effective_sort`), and how to get them back.
    pub(crate) fn sort_lock_tip(&self, d: &crate::config::DesktopConfig) -> &'static str {
        if self.lib_sel == LibSel::Recent {
            "Recently played is always sorted by last played, newest first. \
             Pick another Library entry to choose the sort."
        } else if d.preset == QuickPreset::Recent {
            "Recent is always sorted by last played, newest first. Turn it off to choose the sort."
        } else {
            "Most played is always sorted by play time, most first. Turn it off to choose the sort."
        }
    }

    pub(super) fn refresh_view_for(&mut self, lib: &crate::library::Library) {
        // Something asked last frame to show the selected game (a jump from Statistics, an
        // added game): that wins over going to the top.
        let asked_for_sel = self.scroll_to_sel;
        let extra = (self.match_all, self.lib_sel, self.src_sel.clone());
        let generation = lib.view_generation(self.filter.sort);
        let fresh = matches!(&self.view_key, Some((g, f, fs, p, x))
            if *g == generation && *f == self.filter && *fs == self.facet_sel && *p == self.preset && *x == extra);
        if fresh {
            self.regroup(lib);
            return;
        }
        // Tags are matched with the fields (Match any / all, explorer.rs `extra_match`).
        let mut lib_filter = self.filter.clone();
        lib_filter.tags.clear();
        let mut indices: Vec<usize> = self.cache.get(lib, &lib_filter).to_vec();
        self.narrow(lib, &mut indices);
        self.view = indices;
        self.groups.stamp += 1;
        let same_filter = matches!(&self.view_key, Some((_, f, fs, p, x))
            if *f == self.filter && *fs == self.facet_sel && *p == self.preset && *x == extra);
        // The same games in another order (only the sort changed): the multi-selection stays.
        let same_games = same_filter
            || matches!(&self.view_key, Some((_, f, fs, p, x))
                if same_but_order(f, &self.filter) && *fs == self.facet_sel && *p == self.preset && *x == extra);
        if !same_games {
            self.multi.clear();
        } else if !self.multi.is_empty() {
            let in_view: std::collections::HashSet<GameId> = self.view.iter().map(|&i| lib.games[i].id).collect();
            self.multi.retain(|id| in_view.contains(id));
            if self.multi.len() < 2 {
                self.multi.clear();
            }
        }
        let had_view = self.view_key.is_some();
        self.view_key = Some((generation, self.filter.clone(), self.facet_sel.clone(), self.preset, extra));
        self.view_installed = self.view.iter().filter(|&&i| lib.games[i].installed).count();
        // `sel_pos` (a place in the shown, grouped list) is set by `regroup`.
        self.sel_pos = None;
        self.regroup(lib);
        // The user changed the sort, a filter, the search or the sidebar entry: show the list
        // from its top (the selected game stays selected). A library update alone (metadata,
        // art, a rescan) doesn't move the list; the first view shows the remembered selection.
        if !same_filter {
            if had_view && !asked_for_sel {
                self.scroll_to_top = true;
                self.scroll_to_sel = false;
            } else {
                self.scroll_to_sel = true;
            }
        }
    }

    /// What narrows the games on top of `Library::filter`, in order: the sidebar's entries,
    /// fields and tags (`extra_match`), the Show: preset, then the search's loose matches,
    /// which are decided on the games left (see `search::leave_out_loose`).
    pub(super) fn narrow(&self, lib: &crate::library::Library, v: &mut Vec<usize>) {
        v.retain(|&i| self.extra_match(lib, &lib.games[i]));
        random::preset_retain(self.preset, lib, v);
        crate::search::leave_out_loose(&self.filter.search, v, |i| lib.games[i].display_name());
    }

    pub(crate) fn select_pos(&mut self, st: &AppState, pos: usize) {
        if let Some(&i) = self.groups.items.get(pos) {
            self.sel_pos = Some(pos);
            self.selected = Some(st.library.games[i].id);
            self.scroll_to_sel = true;
        }
    }
}

/// `a` and `b` narrow the games alike (they may sort them differently).
fn same_but_order(a: &Filter, b: &Filter) -> bool {
    *a == Filter { sort: a.sort, descending: a.descending, ..b.clone() }
}
