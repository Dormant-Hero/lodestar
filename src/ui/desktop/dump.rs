//! `LODESTAR_DUMP_VIEW` for desktop mode (see ui/view_dump.rs): the shown list with its group
//! headers, and what decided it.

use super::*;
use crate::ui::view_dump::game_line;
use std::fmt::Write as _;

impl DesktopUi {
    /// The text written when the screenshot is taken.
    pub(crate) fn dump_view(&self, st: &AppState) -> String {
        let d = &st.config.desktop;
        let lib = &st.library;
        let (sort, descending, locked) = self.effective_sort(d);
        let mut out = String::new();
        let _ = writeln!(out, "mode: desktop, view {:?}", d.view);
        let _ = writeln!(
            out,
            "sort: {} {}{}",
            sort.label(),
            if descending { "reversed" } else { "normal" },
            if locked { " (locked)" } else { "" }
        );
        let _ = writeln!(out, "group by: {}", d.group_by.label());
        let overridden = if self.preset_overridden(d.preset).is_some() { " (overridden)" } else { "" };
        let _ = writeln!(out, "show: {}{overridden}", d.preset.label());
        let _ = writeln!(out, "library entry: {:?}", self.lib_sel);
        let _ = writeln!(out, "collection: {}", self.collection_name().unwrap_or("none"));
        let chips: Vec<String> = self.active_filters().into_iter().map(|(label, _)| label).collect();
        let _ = writeln!(
            out,
            "filters: {}{}",
            if chips.is_empty() { "none".to_string() } else { chips.join(" | ") },
            if self.match_all { " (match all)" } else { "" }
        );
        let _ = writeln!(out, "search: {:?}", self.filter.search);
        let name = |id: GameId| lib.get(id).map_or("?", |g| g.display_name());
        let _ = writeln!(
            out,
            "selected: {} at {}",
            self.selected.map_or("none", name),
            self.sel_pos.map_or("none".to_string(), |p| p.to_string())
        );
        let mut multi: Vec<&str> = self.multi.iter().map(|&id| name(id)).collect();
        multi.sort_unstable();
        let _ = writeln!(out, "multi-selected: {} {multi:?}", multi.len());
        let _ = writeln!(out, "first visible: {}", self.first_shown.map_or("none".to_string(), |p| p.to_string()));
        let _ = writeln!(out, "games: {} in the view, {} shown", self.view.len(), self.groups.items.len());
        let items = &self.groups.items;
        let line = |out: &mut String, pos: usize| {
            let mark = if self.sel_pos == Some(pos) { "> " } else { "  " };
            game_line(out, lib, pos, items[pos], sort, mark);
        };
        if self.groups.spans.is_empty() {
            (0..items.len()).for_each(|p| line(&mut out, p));
        }
        for s in &self.groups.spans {
            let _ = writeln!(out, "## {} ({}){}", s.label, s.count, if s.collapsed { " collapsed" } else { "" });
            (s.start..s.start + s.len).for_each(|p| line(&mut out, p));
        }
        out
    }
}
