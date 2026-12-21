//! Settings → Save backups: the switch (off until the player turns it on), backing up after
//! playing, the backup folder, how much space they may use, what they use and "Back up all games
//! now"; games with cloud saves, keep-N, the limit per game, the save-location list and its credit
//! under Advanced.

use super::*;
use crate::saves::{short_path, size_label};
use crate::ui::desktop::add::{Pick, PickKind};
use crate::ui::desktop::emulation_ui::{card, empty_row, plural, row, row_separator, tone};

/// Choices for "Keep the last … backups per game" (0 = no limit).
const KEEP_CHOICES: [u64; 5] = [3, 5, 10, 20, 0];
/// Choices for the limit per game and in total, in MB.
const GAME_LIMITS_MB: [u64; 5] = [512, 1024, 2048, 5 * 1024, 10 * 1024];
const TOTAL_LIMITS_MB: [u64; 5] = [5 * 1024, 10 * 1024, 20 * 1024, 50 * 1024, 100 * 1024];

/// The page's own state while Settings is open.
#[derive(Default)]
pub(crate) struct SavesPage {
    /// What the backups use was asked for since the page opened.
    counted: bool,
    /// "Change…": the folder picker.
    pick: Option<Pick>,
    /// Testing hook (`settings-save-backups-advanced`): open the Advanced fold once.
    pub(crate) open_advanced: bool,
    /// "Show backups" was clicked: Settings closes and the Save backups page opens.
    pub(crate) show: bool,
}

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let p = &mut d.saves;
    let mut ch = false;
    heading(ui, "Save backups", pal);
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
            ch |= switch_row(
                ui,
                "Back up saves after playing",
                "A game's saves are backed up when it closes.",
                &mut c.after_play,
                pal,
            );
            row_separator(ui, pal);
            ch |= switch_row(
                ui,
                "Mark games that are backed up",
                "A floppy disk with a tick beside the game's name, and on its page.",
                &mut c.show_mark,
                pal,
            );
        }
    });
    if switched {
        // Saves the settings and, when on, adds up what the backups use.
        st.saves_switched();
        p.counted = st.config.save_backups.enabled;
    }
    if !st.config.save_backups.enabled {
        return ch;
    }
    if !p.counted {
        p.counted = true;
        st.count_saves();
        st.count_cloud_games();
    }
    ch |= poll_pick(st, p);
    ui.add_space(14.0);
    ch |= folder_and_totals(ui, st, p, pal);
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

/// The folder picked with Change… arrived: backups go there from now on.
fn poll_pick(st: &mut AppState, p: &mut SavesPage) -> bool {
    let Some(picked) = p.pick.as_ref().and_then(Pick::poll) else { return false };
    p.pick = None;
    let Some(dir) = picked.into_iter().next() else { return false };
    if !st.keepable(&dir) {
        return false;
    }
    let c = &mut st.config.save_backups;
    c.folder = (dir != crate::saves::default_folder(&st.paths)).then_some(dir);
    st.count_saves();
    true
}

/// The backup folder (Open, Change…), the space they may use, what they use, "Back up all games
/// now" and its progress, and the last time the limits removed something.
fn folder_and_totals(ui: &mut Ui, st: &mut AppState, p: &mut SavesPage, pal: &Pal) -> bool {
    let mut ch = false;
    let folder = st.config.save_backups.folder(&st.paths);
    let shown = short_path(&folder, &st.paths.home);
    let (mut open, mut change, mut all, mut show) = (false, false, false, false);
    let picking = p.pick.is_some();
    let (uses, sub) = uses_line(st);
    let progress = st.saves.progress.clone();
    card(ui, pal, |ui| {
        row(ui, pal, "Backup folder", &[(shown, pal.dim)], |ui| {
            change = ui
                .add_enabled(!picking, egui::Button::new("Change…"))
                .on_hover_text(
                    "Backups made from now on go to the folder you choose. Older ones stay where they are: to \
                     restore one of them, change the folder back.",
                )
                .clicked();
            open = ui.button("Open").clicked();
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
            all = ui.add_enabled(progress.is_none(), egui::Button::new("Back up all saves now")).clicked();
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
    if let Some(n) = &st.saves.notice {
        ui.add_space(4.0);
        hint_text(ui, n, pal);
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
        p.pick = Some(Pick::start(ui.ctx(), PickKind::Folder, "Choose where save backups go", Some(folder)));
    }
    ch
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
    if t.backups == 0 {
        return ("No backups yet".into(), "Play a game, or back up all saves now".into());
    }
    let mut sub =
        format!("{} of {}", plural(t.backups, "backup", "backups"), plural(t.games, "game's saves", "games' saves"));
    if st.config.save_backups.total_limit_mb.is_some_and(|mb| t.bytes > mb.saturating_mul(1024 * 1024)) {
        sub.push_str(" · Over the space you set: the oldest go at the next backup");
    }
    (format!("Backups use {}", size_label(t.bytes)), sub)
}

/// Advanced: games with cloud saves, the limits, the save-location list and where it comes from.
fn advanced(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = cloud_sources(ui, st, pal);
    let c = &mut st.config.save_backups;
    ui.add_space(8.0);
    egui::Grid::new("ls_saves_limits").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Keep the last");
        let keep = (c.keep > 0).then_some(u64::from(c.keep));
        if let Some(v) = limit_combo(ui, "ls_saves_keep", keep, &KEEP_CHOICES, keep_label) {
            c.keep = v.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            ch = true;
        }
        ui.end_row();
        ui.label("Limit per game");
        if let Some(v) = limit_combo(ui, "ls_saves_game", c.game_limit_mb, &GAME_LIMITS_MB, mb_label) {
            c.game_limit_mb = v;
            ch = true;
        }
        ui.end_row();
    });
    hint_text(
        ui,
        "Over a limit, the oldest backups go first. Each game's newest backup, and the backups made before a \
         restore, are always kept, and you're told whenever one is removed.",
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

fn keep_label(n: u64) -> String {
    format!("{n} backups per game")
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
