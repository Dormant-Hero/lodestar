//! Save backups in controller mode (the work is `saves_app.rs`'s): the game menu's "Save backups"
//! line and its side menu (Back up now, the backups newest first, A on one asks before
//! restoring), Settings → General's block and the Library menu's "Back up saves of this
//! category". Nothing shows while save backups are off, except the switch in Settings.

use super::*;
use crate::saves::{RESTORE_NOTE, STEAM_CLOUD_NOTE, UNKNOWN_GAME, size_label, store};
use std::path::{Path, PathBuf};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The game menu's value: how many backups the game has and the newest one's day ("3 · 17 Dec";
/// "" without any). Read from the file names in its backup folder, so opening the menu never
/// opens a zip.
pub(super) fn menu_value(st: &AppState, g: &Game) -> String {
    let game = crate::saves::archive::GameRef {
        source: g.source.key().to_string(),
        source_id: g.source_id.clone(),
        name: g.display_name().to_string(),
    };
    let folder = st.config.save_backups.folder(&st.paths);
    match summary(&store::game_dir(&folder, &game)) {
        (0, _) => String::new(),
        (n, Some(day)) => format!("{n} · {day}"),
        (n, None) => n.to_string(),
    }
}

/// The backups in a game's folder: how many, and the newest one's day ("17 Dec"), from their
/// names (`YYYY-MM-DD_HH-MM-SS.zip`, see `store::new_path`).
fn summary(dir: &Path) -> (usize, Option<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, None) };
    let stems: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter_map(|n| n.strip_suffix(".zip").map(str::to_string))
        .collect();
    let day = stems.iter().max().and_then(|s| {
        let month: usize = s.get(5..7)?.parse().ok()?;
        let day: u32 = s.get(8..10)?.parse().ok()?;
        Some(format!("{day} {}", MONTHS.get(month.checked_sub(1)?)?))
    });
    (stems.len(), day)
}

impl ControllerUi {
    /// The game menu → Save backups: its side menu, filled once the backup thread has looked.
    pub(super) fn open_save_backups(&mut self, st: &mut AppState, id: GameId, now: f64) {
        st.look_at_saves(id);
        let m = Menu::new(MenuKind::SaveBackups(id), "Save backups", Self::save_backup_items(st, id), now)
            .with_subtitle(crate::ui::game_name(st, id))
            .wide();
        self.menus.push(m);
    }

    /// The Save backups menu's lines: Back up now, then the backups newest first, then notes.
    pub(super) fn save_backup_items(st: &AppState, id: GameId) -> Vec<Item> {
        let s = &st.saves;
        let mut v = vec![];
        let blocked = st.restore_waits(id);
        if blocked {
            let name = crate::ui::launching::running(st).map(|r| crate::ui::game_name(st, r));
            v.push(Item::info(
                "Close the game first",
                format!(
                    "Saves are never restored while {} runs. You can still back them up.",
                    name.as_deref().unwrap_or("a game")
                ),
            ));
        }
        v.push(Item::action("Back up now", Act::BackUpSaves(id)));
        let view = s.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let Some(view) = view else {
            v.push(Item::info("Backups", "Looking…"));
            return v;
        };
        if s.restoring == Some(id) {
            v.push(Item::info("Restoring", "Putting the backup's saves in place…"));
        } else if let Some((_, r)) = s.restored.as_ref().filter(|(r, _)| *r == id) {
            match r {
                Ok(t) => v.push(Item::info("Restored", t.clone())),
                Err(t) => v.push(Item::info("Not restored", t.clone())),
            }
        }
        if !view.known && view.folders.is_empty() {
            v.push(Item::info(
                "Where are its saves?",
                format!("{UNKNOWN_GAME} In desktop mode: right-click the game → Save backups… → Add folder…"),
            ));
            v.push(Item::action("Switch to desktop mode", Act::SwitchDesktop));
        }
        if view.backups.is_empty() {
            v.push(Item::info("Backups", "None yet."));
        } else {
            v.push(Item::heading("Backups"));
            for b in &view.backups {
                let label = store::when_label(b.created);
                if b.newer {
                    // Listed, never restored: this Lodestar can't read all of it.
                    v.push(Item { act: None, ..Item::value(label, "Made by a newer Lodestar", Act::Read) });
                    continue;
                }
                let value = format!("{} · {}", size_label(b.size), b.kind.label());
                let mut it = Item::value(label, value, Act::AskRestoreSaves(id, b.path.clone()));
                if s.restoring.is_some() {
                    it.act = None; // one restore at a time
                }
                v.push(it);
            }
        }
        if view.steam_cloud {
            v.push(Item::info("Steam Cloud", STEAM_CLOUD_NOTE));
        }
        if !view.folders.is_empty() {
            let lines: Vec<String> = view
                .folders
                .iter()
                .map(|f| {
                    let files = if f.files == 1 { "1 file".to_string() } else { format!("{} files", f.files) };
                    format!("{} · {files} · {}", crate::saves::short_path(&f.path, &st.paths.home), size_label(f.bytes))
                })
                .collect();
            v.push(Item::info("Where its saves are", lines.join("\n")));
        }
        v
    }

    /// A on a backup: a centred question first (Cancel selected). While a game runs it is
    /// refused at once, with the reason (`restore_saves` says it).
    pub(super) fn ask_restore_saves(&mut self, st: &mut AppState, id: GameId, path: PathBuf, now: f64) {
        if st.restore_waits(id) {
            st.restore_saves(id, path);
            self.refresh_save_backups(st);
            return;
        }
        let view = st.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        let Some(b) = view.and_then(|v| v.backups.iter().find(|b| b.path == path)) else { return };
        let mut text = RESTORE_NOTE.to_string();
        if view.is_some_and(|v| v.steam_cloud) {
            text = format!("{text}\n\n{STEAM_CLOUD_NOTE}");
        }
        let mut m = Menu::new(
            MenuKind::RestoreSaves(id),
            format!("Restore the backup from {}?", store::when_in_text(b.created)),
            vec![
                Item::info("Restore", text),
                Item::action("Restore", Act::RestoreSaves(id, path)).danger(),
                Item::action("Cancel", Act::CloseMenu),
            ],
            now,
        )
        .centred();
        // A stray double press must not replace the saves.
        m.select_act(&Act::CloseMenu);
        self.menus.push(m);
    }

    /// The confirm's Restore: back to the Save backups menu, which shows how it goes.
    pub(super) fn restore_saves(&mut self, st: &mut AppState, id: GameId, path: PathBuf) {
        if self.menus.last().is_some_and(|m| m.kind == MenuKind::RestoreSaves(id)) {
            self.menus.pop();
        }
        st.restore_saves(id, path);
        self.refresh_save_backups(st);
    }

    fn refresh_save_backups(&mut self, st: &AppState) {
        for m in &mut self.menus {
            if let MenuKind::SaveBackups(id) = m.kind {
                m.replace_items(Self::save_backup_items(st, id));
            }
        }
    }

    /// Settings → General: the switch, and once on, after playing and "Back up all games now".
    pub(super) fn saves_settings_items(st: &AppState, v: &mut Vec<Item>) {
        let c = &st.config.save_backups;
        v.push(Item::heading("Save backups"));
        v.push(
            Item::value("Back up game saves", settings::on(c.enabled), Act::Setting(menu::Setting::SaveBackups))
                .with_help("Lodestar keeps copies of your games' saves, so you can go back to an earlier one."),
        );
        if !c.enabled {
            return;
        }
        v.push(
            Item::value(
                "Back up after playing",
                settings::on(c.after_play),
                Act::Setting(menu::Setting::SavesAfterPlay),
            )
            .with_help("A game's saves are backed up when it closes."),
        );
        let progress = st.saves.progress.as_ref().filter(|(_, of, _)| *of > 0);
        let value = progress.map(|(done, of, _)| format!("{done} of {of}")).unwrap_or_default();
        v.push(Item::value("Back up all games now", value, Act::BackUpAllSaves));
        let mut text = String::new();
        if let Some(t) = &st.saves.totals {
            text = format!("Backups use {}", size_label(t.bytes));
            if let Some(mb) = c.total_limit_mb {
                text.push_str(&format!(" (of {})", size_label(mb * 1024 * 1024)));
            }
            text.push_str(". ");
        }
        if let Some(n) = &st.saves.notice {
            text.push_str(n);
            text.push(' ');
        }
        text.push_str(
            "The backup folder, the limits and a game's own save folders are in desktop mode: Settings → Save \
             backups.",
        );
        v.push(Item::info("Backups", text));
    }

    /// The category the player is in or on (as the Library menu's "Song for …" finds it), its
    /// name and its games.
    pub(super) fn saves_category(&self, st: &AppState) -> Option<(String, Vec<GameId>)> {
        let i = match self.screen {
            Screen::Details | Screen::Games => self.cur,
            Screen::Home if !self.home.rail_focus => self.home.rows.get(self.home.row).map(|(ci, _)| *ci),
            Screen::Collections if !self.home.rail_focus => Some(self.coll_sel),
            _ => None,
        }?;
        let c = self.colls.get(i)?;
        let ids = self.colls_games.get(i)?.iter().filter_map(|&k| st.library.games.get(k)).map(|g| g.id).collect();
        Some((card_name(&c.collection), ids))
    }

    /// Menu → Library → "Back up saves" (of the category on screen).
    pub(super) fn back_up_category_saves(&mut self, st: &mut AppState) {
        if let Some((_, ids)) = self.saves_category(st) {
            st.back_up_saves(&ids);
        }
        self.close_menus(st);
    }

    /// Per frame: the menus showing save backups follow the backup thread's answers (and a
    /// game starting or closing).
    pub(super) fn refresh_saves(&mut self, st: &AppState) {
        let shows = |k: &MenuKind| {
            matches!(k, MenuKind::SaveBackups(_) | MenuKind::Settings | MenuKind::GameOptions(_) | MenuKind::Library)
        };
        if !self.menus.iter().any(|m| shows(&m.kind)) {
            return;
        }
        let s = &st.saves;
        let view = s.view.as_ref().map(|(id, v)| {
            let v = v.as_ref().map(|v| {
                (v.backups.len(), v.backups.first().map(|b| (b.created, b.path.clone())), v.folders.len(), v.known)
            });
            (*id, v)
        });
        let sig = hash_of((
            s.busy,
            &s.progress,
            view,
            s.restoring,
            &s.restored,
            s.totals.as_ref().map(|t| (t.bytes, t.backups, t.games)),
            &s.notice,
            (st.config.save_backups.enabled, st.config.save_backups.after_play),
            st.launcher.active_games(),
            crate::ui::launching::running(st),
        ));
        if self.saves_sig == sig {
            return;
        }
        self.saves_sig = sig;
        self.refresh_save_backups(st);
        let games: Vec<GameId> = self
            .menus
            .iter()
            .filter_map(|m| if let MenuKind::GameOptions(id) = m.kind { Some(id) } else { None })
            .collect();
        for id in games {
            self.refresh_game_options(st, id);
        }
        self.refresh_quick(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_value_counts_backups_by_their_names() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(summary(&dir.path().join("none")), (0, None));
        for n in ["2026-12-03_10-00-00.zip", "2026-12-17_20-15-03.zip", "2026-12-17_20-15-03-2.zip", "notes.txt"] {
            std::fs::write(dir.path().join(n), b"").unwrap();
        }
        std::fs::write(dir.path().join("2026-12-18_10-00-00.zip.part"), b"").unwrap();
        assert_eq!(summary(dir.path()), (3, Some("17 Dec".to_string())), "half-written ones don't count");
    }
}
