//! Settings → Save backups: the switch (off until the player turns it on), when to back up, the backup folder, how long backups are kept, how much space they may use, what they use and "Back up all games
//! now"; every game's backups (the newest ten, then "Show all"), each with what it holds and
//! Restore…; games with cloud saves, the limit per game, the save-location list and its
//! credit under Advanced.

use super::*;
use crate::saves::rules::{Keep, When};
use crate::saves::{short_path, size_label};
use crate::ui::desktop::Action;
use crate::ui::desktop::emulation_ui::{ChipTone, card, empty_row, experimental_tag, plural, row, row_separator, tone};

/// Choices for the limit per game and in total, in MB.
const GAME_LIMITS_MB: [u64; 5] = [512, 1024, 2048, 5 * 1024, 10 * 1024];
const TOTAL_LIMITS_MB: [u64; 5] = [5 * 1024, 10 * 1024, 20 * 1024, 50 * 1024, 100 * 1024];

/// The page's own state while Settings is open.
#[derive(Default)]
pub(crate) struct SavesPage {
    /// What the backups use was asked for since the page opened.
    counted: bool,
    /// Testing hook (`settings-save-backups-advanced`): open the Advanced fold once.
    pub(crate) open_advanced: bool,
    /// "Show backups" was clicked: Settings closes and the Save backups page opens.
    pub(crate) show: bool,
    /// The list of backups: its search, "Show all", the games and backups open in it.
    search: String,
    all: bool,
    open_games: std::collections::HashSet<String>,
    open_backups: std::collections::HashSet<std::path::PathBuf>,
    /// Restore… or Restore latest was clicked: Settings closes and the game's Save backups asks.
    pub(crate) restore: Option<(crate::model::GameId, Option<std::path::PathBuf>)>,
}

/// Games listed before "Show all".
const LISTED: usize = 10;

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let p = &mut d.saves;
    let mut ch = false;
    let title = rows::page_heading(ui, "Save backups", pal);
    experimental_tag(ui, title.rect, crate::saves::EXPERIMENTAL_NOTE, pal);
    ui.add(egui::Label::new(RichText::new(crate::saves::EXPERIMENTAL_NOTE).size(12.5).color(pal.dim)).wrap());
    ui.add_space(6.0);
    let c = &mut st.config.save_backups;
    let mut switched = false;
    card(ui, pal, |ui| {
        switched = switch_row(
            ui,
            "Back up game saves",
            "Lodestar keeps copies of your games' saves, so you can go back to an earlier one.",
            &mut c.enabled,
            pal,
        );
        if c.enabled {
            row_separator(ui, pal);
            let when = c.when();
            choice_row(ui, pal, "When to back up", &when.says(), None, |ui| {
                if let Some(w) = pick_combo(ui, "ls_saves_when", when, &When::CHOICES, When::label) {
                    c.set_when(w);
                    ch = true;
                }
            });
            row_separator(ui, pal);
            ch |= switch_row(
                ui,
                "Mark games that are backed up",
                "A floppy disk with a tick on games whose saves are backed up.",
                &mut c.show_mark,
                pal,
            );
            if c.show_mark {
                let sub = |ui: &mut Ui, title: &str, says: &str, on: &mut bool| {
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.vertical(|ui| changed = switch_row(ui, title, says, on, pal));
                    });
                    changed
                };
                ch |= sub(ui, "In the game list", "Beside the game's name.", &mut c.mark_list);
                let page =
                    "It also says there when the saves changed since the last backup, and offers to back them up.";
                ch |= sub(ui, "On the game's page", page, &mut c.mark_page);
            }
        }
    });
    if switched {
        // Saves the settings and, when on, adds up what the backups use.
        st.saves_switched();
        p.counted = st.config.save_backups.enabled;
    }
    let used = st.saves_used();
    if !p.counted {
        p.counted = true;
        st.count_saves();
        if used {
            st.count_cloud_games();
        }
    }
    if !st.config.save_backups.enabled {
        if !used && !st.has_backups() {
            return ch;
        }
        ui.add_space(8.0);
        hint_text(ui, crate::saves_app::KEPT, pal);
    }
    ui.add_space(14.0);
    ch |= folder_and_totals(ui, st, p, pal);
    backups_list(ui, st, p, pal);
    if !used {
        return ch;
    }
    ui.add_space(10.0);
    let mut fold = egui::CollapsingHeader::new(RichText::new("Advanced").strong().color(pal.text))
        .id_salt("ls_saves_advanced")
        .default_open(false);
    if std::mem::take(&mut p.open_advanced) {
        fold = fold.open(Some(true));
    }
    fold.show(ui, |ui| ch |= advanced(ui, st, pal));
    ch
}

/// The backup folder (Open, Change…), the space they may use, what they use, "Back up all games
/// now" and its progress, and the last time the limits removed something.
fn folder_and_totals(ui: &mut Ui, st: &mut AppState, p: &mut SavesPage, pal: &Pal) -> bool {
    let mut ch = false;
    let folder = st.config.save_backups.folder(&st.paths);
    let shown = short_path(&folder, &st.paths.home);
    let (mut open, mut change, mut all, mut show) = (false, false, false, false);
    let picking = st.picking_backup_folder();
    let (uses, sub) = uses_line(st);
    let progress = st.saves.progress.clone();
    let on = st.config.save_backups.enabled;
    let away = st.backup_folder_away(None);
    let mut act = None;
    card(ui, pal, |ui| {
        let folder = match &away {
            Some(line) => (format!("{line}. {}", crate::saves::away::CONNECT), tone(ChipTone::Warn, pal)),
            None => (shown, pal.dim),
        };
        row(ui, pal, "Backup folder", &[folder], |ui| {
            if away.is_some() {
                act = crate::ui::desktop::details::saves::folder_away_buttons(ui);
                return;
            }
            change = ui
                .add_enabled(!picking, egui::Button::new("Change…"))
                .on_hover_text(
                    "Backups made from now on go to the folder you choose. Lodestar asks whether to move the ones you \
                     have there too.",
                )
                .clicked();
            open = ui.button("Open").clicked();
        });
        row_separator(ui, pal);
        let keep = st.config.save_backups.keep_rule();
        choice_row(ui, pal, "How long to keep backups", &keep.says(), keep.stay_too(), |ui| {
            if let Some(k) = pick_combo(ui, "ls_saves_keep", keep, &Keep::CHOICES, Keep::label) {
                st.config.save_backups.set_keep_rule(k);
                ch = true;
            }
        });
        row_separator(ui, pal);
        let total = st.config.save_backups.total_limit_mb;
        let mut picked = None;
        row(ui, pal, "Space for backups", &[("The oldest go first when it's full".into(), pal.dim)], |ui| {
            picked = limit_combo(ui, "ls_saves_total", total, &TOTAL_LIMITS_MB, mb_label);
        });
        if let Some(v) = picked {
            st.config.save_backups.total_limit_mb = v;
            ch = true;
        }
        row_separator(ui, pal);
        row(ui, pal, &uses, &[(sub, pal.dim)], |ui| {
            if on {
                all = ui.add_enabled(progress.is_none(), egui::Button::new("Back up all saves now")).clicked();
            }
            show = ui.button("Show backups").on_hover_text("Every game's backups: what each holds, restore").clicked();
        });
        if let Some((done, of, name)) = &progress {
            row_separator(ui, pal);
            let text = if name.is_empty() {
                "Getting ready…".to_string()
            } else {
                format!("Backing up saves: {name}… {} of {of}", (done + 1).min(*of))
            };
            empty_row(ui, &text, true, pal);
        }
    });
    if st.moving_says().is_some() {
        ui.add_space(8.0);
        crate::ui::desktop::move_backups::line(ui, st, pal);
    }
    if let Some(line) = st.saves.totals.as_ref().and_then(crate::sharing_app::saves::copies_line) {
        ui.add_space(4.0);
        hint_text(ui, &line, pal);
    }
    if let Some(n) = &st.saves.notice {
        ui.add_space(4.0);
        hint_text(ui, n, pal);
    }
    match act {
        Some(Action::StartBackupsAgain) => st.start_backups_again(),
        Some(_) => change = !picking,
        None => {}
    }
    if open {
        st.open_saves_folder(None);
    }
    if all {
        st.back_up_all_saves();
    }
    if show {
        p.show = true;
    }
    if change {
        st.pick_backup_folder();
    }
    ch
}

/// Every game's backups, newest first, with search: the newest ten, then "Show all". A game opens
/// to its backups (what each holds, Restore…), and has Restore latest. The Save backups page's list.
fn backups_list(ui: &mut Ui, st: &mut AppState, p: &mut SavesPage, pal: &Pal) {
    use crate::saves::store::day_label;
    use crate::ui::desktop::backups::{BackupClick, backup_list};
    let games = st.backed_up_games();
    if games.is_empty() {
        return;
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Your backups").strong().color(pal.text));
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut p.search)
                .hint_text("Search")
                .desired_width(200.0)
                .id_salt("ls_saves_settings_search"),
        );
    });
    ui.add_space(4.0);
    let q = p.search.trim().to_lowercase();
    let shown: Vec<&crate::saves_app::BackedUp> =
        games.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect();
    if shown.is_empty() {
        card(ui, pal, |ui| empty_row(ui, "No game with backups matches.", false, pal));
        return;
    }
    let busy = st.saves.progress.is_some()
        || st.saves.restoring.is_some()
        || st.saves.batch.as_ref().is_some_and(|b| !b.queue.is_empty());
    let blocked = busy || !st.launcher.active_games().is_empty();
    let limit = if p.all || !q.is_empty() { usize::MAX } else { LISTED };
    for e in shown.iter().take(limit) {
        let open = p.open_games.contains(&e.key);
        for b in e.backups.iter().filter(|b| open && p.open_backups.contains(&b.path)) {
            st.backup_contents(&b.path);
        }
        let mut sub = format!(
            "{} · {} · {}",
            day_label(e.newest),
            plural(e.backups.len(), "backup", "backups"),
            size_label(e.bytes)
        );
        if e.only_settings() {
            sub.push_str(" · only its settings, not its saves");
        }
        if e.id.is_none() {
            sub.push_str(" · not in your library");
        }
        let (mut toggle, mut latest) = (false, false);
        card(ui, pal, |ui| {
            row(ui, pal, &e.name, &[(sub, pal.dim)], |ui| {
                toggle = ui.button(if open { "Hide" } else { "Backups" }).clicked();
                if e.id.is_some() && e.latest().is_some() {
                    latest = ui
                        .add_enabled(!blocked, egui::Button::new("Restore latest"))
                        .on_hover_text("Restore its newest backup (asks first)")
                        .on_disabled_hover_text("Not while a game runs, or another backup or restore")
                        .clicked();
                }
            });
        });
        if toggle && !p.open_games.remove(&e.key) {
            p.open_games.insert(e.key.clone());
        }
        if latest && let Some(id) = e.id {
            p.restore = Some((id, None));
        }
        if open {
            ui.indent(("ls_saves_settings_game", &e.key), |ui| {
                ui.add_space(4.0);
                let shown = |_: usize, b: &crate::saves::store::Backup| p.open_backups.contains(&b.path);
                match backup_list(
                    ui,
                    &st.saves.contents,
                    &st.paths.home,
                    &e.backups,
                    shown,
                    e.id.is_some(),
                    blocked,
                    pal,
                ) {
                    Some(BackupClick::Contents(path, show)) => {
                        if show {
                            p.open_backups.insert(path);
                        } else {
                            p.open_backups.remove(&path);
                        }
                    }
                    Some(BackupClick::Remove(path)) => st.ask_remove(&path),
                    Some(BackupClick::Restore(b)) => {
                        if let Some(id) = e.id {
                            p.restore = Some((id, Some(b.path)));
                        }
                    }
                    None => {}
                }
            });
        }
        ui.add_space(4.0);
    }
    if shown.len() > limit && ui.button(format!("Show all {}", shown.len())).clicked() {
        p.all = true;
    }
}

/// "Also back up games whose saves are kept in the cloud": a box per source.
fn cloud_sources(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    ui.label(RichText::new(crate::saves::CLOUD_HEADING).color(pal.text));
    hint_text(ui, crate::saves::CLOUD_HELP, pal);
    ui.add_space(2.0);
    let counts = st.saves.cloud_counts.as_deref();
    let choices = crate::saves::cloud_choices(&st.config.save_backups, counts);
    let c = &mut st.config.save_backups;
    let backed = c.cloud_backed();
    for (s, n) in choices.iter().copied() {
        let mut on = backed.contains(&s);
        if ui.checkbox(&mut on, s.label(n)).changed() {
            c.set_cloud(s, on);
            ch = true;
        }
    }
    if counts.is_none() {
        hint_text(ui, crate::saves::CLOUD_COUNTING, pal);
    } else if choices.is_empty() {
        hint_text(ui, crate::saves::CLOUD_NONE, pal);
    }
    ch
}

/// "Backups use 1.2 GB" and "12 backups of 3 games' saves" (the space for them is the row above).
fn uses_line(st: &AppState) -> (String, String) {
    let Some(t) = &st.saves.totals else {
        return ("Adding up your backups…".into(), String::new());
    };
    if t.away.is_some() {
        return ("Your backups can't be read now".into(), "The backup folder isn't there".into());
    }
    if t.backups == 0 {
        let how = if st.config.save_backups.enabled { "Play a game, or back up all saves now" } else { "" };
        return ("No backups yet".into(), how.into());
    }
    let mut sub = format!("{} of {}", plural(t.backups, "backup", "backups"), st.backed_up_count());
    if st.config.save_backups.total_limit_mb.is_some_and(|mb| t.bytes > mb.saturating_mul(1024 * 1024)) {
        sub.push_str(" · Over the space you set: the oldest go at the next backup, except those always kept");
    }
    (format!("Backups use {}", size_label(t.bytes)), sub)
}

/// Advanced: games with cloud saves, the limits, the save-location list and where it comes from.
fn advanced(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = cloud_sources(ui, st, pal);
    let c = &mut st.config.save_backups;
    ui.add_space(8.0);
    egui::Grid::new("ls_saves_limits").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Limit per game");
        if let Some(v) = limit_combo(ui, "ls_saves_game", c.game_limit_mb, &GAME_LIMITS_MB, mb_label) {
            c.game_limit_mb = v;
            ch = true;
        }
        ui.end_row();
    });
    hint_text(
        ui,
        "Over a limit, the oldest backups go first. Always kept: each game's newest backup from each place it has \
         saved in, one that held far more than the later ones, the one you last restored, and those made before a \
         restore. This page notes the latest removal until Lodestar closes.",
        pal,
    );
    ui.add_space(8.0);
    let meta = st.save_list_meta();
    let mut check = false;
    ui.horizontal(|ui| {
        let when = if meta.updated > 0 {
            format!("Save locations list updated {}", crate::saves::store::day_label(meta.updated))
        } else {
            "Save locations list not downloaded yet".to_string()
        };
        ui.label(RichText::new(when).size(13.0).color(pal.text));
        ui.label(RichText::new("·").color(pal.dim));
        // Not again within a few minutes, nor while a check runs: no hammering the server.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let recent = now.saturating_sub(meta.checked) < 5 * 60;
        check = ui
            .add_enabled(!recent && !st.saves.busy, egui::Button::new("Check now").small())
            .on_hover_text("Asks for a newer list (once a week on its own)")
            .on_disabled_hover_text("Checked a moment ago")
            .clicked();
    });
    if meta.failed {
        ui.label(
            RichText::new("The last check didn't work; Lodestar tries again later.")
                .size(12.0)
                .color(tone(crate::ui::desktop::emulation_ui::ChipTone::Warn, pal)),
        );
    }
    hint_text(ui, "Save locations come from Ludusavi's list, built from PCGamingWiki.", pal);
    if check {
        st.check_save_list();
    }
    ch
}

/// A [`row`] with a drop-down, and under both what the choice in use does, in full (a row's own
/// sub-line is cut to the room beside the drop-down).
/// `more`: the exact rule, for who points at it.
fn choice_row(ui: &mut Ui, pal: &Pal, title: &str, says: &str, more: Option<&str>, right: impl FnOnce(&mut Ui)) {
    row(ui, pal, title, &[], right);
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 0, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let line = ui.add(egui::Label::new(RichText::new(says).size(11.5).color(pal.dim)).wrap());
        if let Some(more) = more {
            line.on_hover_text(more);
        }
    });
}

/// A drop-down of `choices` (one set by hand that isn't among them is listed first). Returns the
/// new one when it was picked.
pub(crate) fn pick_combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    cur: T,
    choices: &[T],
    label: impl Fn(T) -> String,
) -> Option<T> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(id).width(230.0).height(340.0).selected_text(label(cur)).show_ui(ui, |ui| {
        let other = (!choices.contains(&cur)).then_some(cur);
        for v in other.into_iter().chain(choices.iter().copied()) {
            if ui.selectable_label(v == cur, label(v)).clicked() && v != cur {
                picked = Some(v);
            }
        }
    });
    picked
}

/// A drop-down of `choices` plus "No limit" (0 in `choices`, or None). Returns the new value
/// when one was picked. A value set by hand that isn't a choice is listed too.
fn limit_combo(
    ui: &mut Ui,
    id: &str,
    cur: Option<u64>,
    choices: &[u64],
    label: fn(u64) -> String,
) -> Option<Option<u64>> {
    let mut list: Vec<Option<u64>> = choices.iter().map(|&n| (n > 0).then_some(n)).collect();
    if !list.contains(&cur) {
        list.push(cur);
        list.sort_by_key(|v| v.unwrap_or(u64::MAX));
    }
    let name = |v: Option<u64>| v.map_or_else(|| "No limit".to_string(), label);
    let mut picked = None;
    egui::ComboBox::from_id_salt(id).width(190.0).selected_text(name(cur)).show_ui(ui, |ui| {
        for v in list {
            if ui.selectable_label(v == cur, name(v)).clicked() && v != cur {
                picked = Some(v);
            }
        }
    });
    picked
}

/// "512 MB", "2 GB".
fn mb_label(mb: u64) -> String {
    crate::saves::mb_label(mb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_read_plainly() {
        assert_eq!(mb_label(512), "512 MB");
        assert_eq!(mb_label(2048), "2 GB");
        assert_eq!(mb_label(1536), "1536 MB");
    }
}
