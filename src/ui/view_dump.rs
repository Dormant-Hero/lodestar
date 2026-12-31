//! Testing hook: `LODESTAR_DUMP_VIEW=<file>` makes a screenshot run (desktop or controller
//! mode) also write the games it shows as text when the screenshot is taken: one line per game
//! in the shown order with the value the active sort compares, plus the sort, the filters, the
//! search and the selection. Order checks read that file instead of the picture.

use crate::config::SortBy;
use crate::library::Library;
use crate::model::{Game, civil_from_days, format_playtime};
use std::fmt::Write as _;
use std::path::PathBuf;

/// The file asked for, if any (read only when the screenshot is taken).
pub(crate) fn path() -> Option<PathBuf> {
    std::env::var_os("LODESTAR_DUMP_VIEW").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Write `text` to the asked-for file and say so on stderr, like the screenshot itself.
pub(crate) fn write(path: &std::path::Path, text: &str) {
    match std::fs::write(path, text) {
        Ok(()) => eprintln!("view dump saved: {}", path.display()),
        Err(e) => eprintln!("view dump failed: {e}"),
    }
}

/// "2026-11-30 14:05" (UTC), the form that sorts like the time itself.
fn when(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    let s = ts.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s % 3600 / 60)
}

/// What `Library::sort` compares for `by`, in words.
pub(crate) fn sort_value(lib: &Library, g: &Game, by: SortBy) -> String {
    let none = || "none".to_string();
    match by {
        SortBy::Name => g.sort_name.clone(),
        SortBy::LastPlayed => g.last_played_anywhere().map_or_else(|| "never".into(), when),
        SortBy::Playtime => format!("{} ({} s)", format_playtime(g.total_secs()), g.total_secs()),
        SortBy::PlayCount => g.total_count().to_string(),
        SortBy::Added => g.added_here().map_or_else(none, when),
        SortBy::Modified => match g.modified {
            Some(t) => when(t),
            None => g.added_here().map_or_else(none, |t| format!("added {}", when(t))),
        },
        SortBy::ReleaseYear => match crate::library::release_key(g) {
            Some((y, 0, _)) => y.to_string(),
            Some((y, m, d)) => format!("{y}-{m:02}-{d:02}"),
            None => none(),
        },
        SortBy::Source => g.source_name().to_string(),
        SortBy::InstallSize => g.size_bytes.map_or_else(none, |b| format!("{b} bytes")),
        SortBy::UserScore => match (g.edits.user_score, g.user_rating.filter(|&r| r > 0)) {
            (None, None) => none(),
            (s, r) => {
                let mut out = String::new();
                if let Some(s) = s {
                    let _ = write!(out, "score {s}");
                }
                if let Some(r) = r {
                    let _ = write!(out, "{}{r} stars", if out.is_empty() { "" } else { ", " });
                }
                out
            }
        },
        SortBy::Completion => g.completion().map_or_else(|| "not set".into(), |c| c.label().to_string()),
        SortBy::InstallFolder => g.install_dir.as_ref().map_or_else(none, |p| p.display().to_string()),
        SortBy::RomPath => g.emu.as_ref().map_or_else(none, |e| e.rom.display().to_string()),
        SortBy::Achievements => match lib.achievements.get(&g.id) {
            Some((u, t)) if *t > 0 => format!("{u} of {t}"),
            _ => none(),
        },
        SortBy::TimeToBeat => match g.meta.time_to_beat.as_ref().and_then(|t| t.typical()) {
            Some(s) => format!("{} ({s} s)", crate::model::format_time_to_beat(s)),
            None => none(),
        },
    }
}

/// One line of a game: its place in the shown list, name and sort value.
pub(crate) fn game_line(out: &mut String, lib: &Library, pos: usize, i: usize, by: SortBy, mark: &str) {
    let Some(g) = lib.games.get(i) else { return };
    let _ = writeln!(out, "{mark}{pos:>5}  {}  | {}", g.display_name(), sort_value(lib, g, by));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_like_the_sort() {
        let mut g = Game::blank("The Witcher 3");
        g.sort_name = crate::model::sort_key(&g.name);
        g.last_played = Some(1_700_000_000);
        g.playtime_secs = 3 * 3600 + 60;
        g.meta.release_year = Some(2015);
        g.edits.user_score = Some(80);
        g.user_rating = Some(4);
        let lib = Library::new(vec![g.clone()]);
        assert_eq!(sort_value(&lib, &g, SortBy::Name), "witcher 3");
        assert_eq!(sort_value(&lib, &g, SortBy::LastPlayed), "2023-11-14 22:13");
        assert_eq!(sort_value(&lib, &g, SortBy::Playtime), "3h 1m (10860 s)");
        assert_eq!(sort_value(&lib, &g, SortBy::ReleaseYear), "2015");
        assert_eq!(sort_value(&lib, &g, SortBy::UserScore), "score 80, 4 stars");
        assert_eq!(sort_value(&lib, &g, SortBy::InstallSize), "none");
        let mut out = String::new();
        game_line(&mut out, &lib, 3, 0, SortBy::Name, "> ");
        assert_eq!(out, ">     3  The Witcher 3  | witcher 3\n");
    }
}
