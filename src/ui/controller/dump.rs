//! `LODESTAR_DUMP_VIEW` for controller mode (see ui/view_dump.rs): the open game list in its
//! order, with the cursor.

use super::*;
use crate::ui::view_dump::game_line;
use std::fmt::Write as _;

impl ControllerUi {
    /// The text written when the screenshot is taken. Themes draw the list themselves and keep
    /// the cursor in view, so there is no separate scroll position to report.
    pub(crate) fn dump_view(&self, st: &AppState) -> String {
        let lib = &st.library;
        let mut out = String::new();
        let _ = writeln!(out, "mode: controller, screen {:?}", self.screen);
        let coll = self.cur.and_then(|i| self.colls.get(i));
        let _ = writeln!(out, "category: {}", coll.map_or("none", |c| c.name.as_str()));
        let _ = writeln!(
            out,
            "sort: {} {}{}",
            self.sort.map_or("Default", SortBy::label),
            if self.descending { "reversed" } else { "normal" },
            if self.list_key.as_ref().is_some_and(|k| k.home_order) { " (list in the home row's order)" } else { "" }
        );
        let _ = writeln!(out, "search: {:?}", self.search.trim());
        let _ = writeln!(out, "selected: {} of {}", self.game_sel, self.list.len());
        // Without a chosen sort the category keeps its own order: show the name as the value.
        let by = self.sort.unwrap_or_default();
        for (pos, &i) in self.list.iter().enumerate() {
            game_line(&mut out, lib, pos, i, by, if pos == self.game_sel { "> " } else { "  " });
        }
        out
    }
}
