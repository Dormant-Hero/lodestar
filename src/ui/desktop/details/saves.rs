//! The Saves section of a game's page, beside Achievements: one plain line on its saves
//! ("Backed up 2 hours ago · 4 backups", "Saves changed since the last backup", "No saves on this
//! computer. Saves from … are in your backups."), Back up now and Restore… right there, and
//! "See all backups", which lists them in place with what each holds and Restore… on each. The
//! same list as the Save backups page's (`backups::backup_list`).

use super::super::backups::{BackupClick, Read, backup_list};
use super::super::emulation_ui::{ChipTone, experimental_tag, tone};
use super::super::settings::Tab;
use super::super::settings::saves::pick_combo;
use super::super::shared_saves::{self, WithPc};
use super::super::{Action, Pal};
use super::achievements::Look;
use crate::app::AppState;
use crate::model::GameId;
use crate::saves::rules::{Keep, When};
use crate::saves::store::Backup;
use crate::saves_app::{NUMBER_OTHER, NUMBER_SAME, SaveStatus, latest_of};
use crate::ui::widgets::{Icon, paint_icon};
use egui::{RichText, Sense, Ui, vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What the section shows, taken before the page lends the rest of the state out.
pub(crate) struct Saves {
    id: GameId,
    status: SaveStatus,
    /// The question about its Lutris number, until it is answered.
    number: Option<crate::saves_app::NumberAsk>,
    now: i64,
    /// Newest first (its own, and those from when it had another id).
    backups: Vec<Backup>,
    /// What the open backups hold, as read so far.
    read: Read,
    home: PathBuf,
    /// A backup or restore is running (of any game).
    busy: bool,
    /// A game runs: nothing is restored.
    blocked: bool,
    restoring: bool,
    restored: Option<Result<String, String>>,
    /// Its folders that aren't backed up, and why ([`crate::saves_app::page_note`]).
    unread: Option<String>,
    /// A folder the player added that may be the wrong one, and the line that says so.
    doubt: Option<(PathBuf, String)>,
    /// The folders the player added are known to hold its saves (or there are none).
    known: bool,
    /// … or this one isn't yet.
    unsure: Option<(PathBuf, String)>,
    /// What those no backup has yet hold.
    new_folders: Vec<String>,
    /// The picker for another folder in its place is open.
    choosing: bool,
    /// The game's own choices, and what all games have.
    own: (Option<When>, Option<Keep>),
    all: (When, Keep),
    /// The player's other PCs, to get its saves from and send them to.
    pcs: Vec<WithPc>,
}

/// "See all backups" is open for this game.
pub(crate) fn all_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_all", id))
}

/// "This game"'s choices are open for this game.
pub(crate) fn own_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_own", id))
}

/// The backups whose contents are open (egui memory).
fn open_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_open", id))
}

impl Saves {
    /// Looks for the game's saves once (`look_for_page`) and takes what the section shows.
    pub(crate) fn of(st: &mut AppState, ctx: &egui::Context, id: GameId) -> Option<Saves> {
        // (Its saves are on the PC that has it, until it is here.)
        if st.library.get(id).is_some_and(|g| g.source == crate::model::Source::Paired) {
            return None;
        }
        st.look_for_page(id);
        let status = st.save_status(id)?;
        let backups = match st.page_saves(id) {
            Some(v) => v.backups.clone(),
            None => st.backups_of(id),
        };
        let open: HashSet<PathBuf> = ctx.data(|d| d.get_temp(open_id(id))).unwrap_or_default();
        let all = ctx.data(|d| d.get_temp::<bool>(all_id(id))).unwrap_or(false);
        // What the open backups hold: asked for once, read from the backups' own lists.
        let mut read = Read::default();
        if all {
            for b in backups.iter().filter(|b| open.contains(&b.path)) {
                st.backup_contents(&b.path);
                if let Some(r) = st.saves.contents.get(&b.path) {
                    read.insert(b.path.clone(), r.clone());
                }
            }
        }
        let busy = st.saves.progress.is_some()
            || st.saves.restoring.is_some()
            || st.saves.batch.as_ref().is_some_and(|b| !b.queue.is_empty());
        let c = &st.config.save_backups;
        let own = st.library.get(id).map(|g| st.game_rules(g)).unwrap_or_default();
        Some(Saves {
            id,
            status,
            number: st.number_ask(id).filter(|a| !a.answered),
            now: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
            backups,
            read,
            home: st.paths.home.clone(),
            busy,
            blocked: st.restore_waits(id),
            restoring: st.saves.restoring == Some(id),
            restored: st.saves.restored.as_ref().filter(|(r, _)| *r == id).map(|(_, r)| r.clone()),
            unread: (st.page_saves(id)).and_then(|v| crate::saves_app::page_note(v, &st.paths.home)),
            known: st.folders(id) == crate::saves_app::doubt::Folders::Right,
            new_folders: st.new_folders(id),
            unsure: st.unsure_line(id),
            doubt: st.folder_doubt(id).map(|d| (d.folder.clone(), d.line(&st.paths.home))),
            choosing: st.choosing_another_folder(),
            own: (own.when(), own.keep()),
            all: (c.when(), c.keep_rule()),
            pcs: shared_saves::of_game(st, id),
        })
    }
}

/// The ways on when the backup folder isn't there: which was clicked.
pub(crate) fn folder_away_buttons(ui: &mut Ui) -> Option<Action> {
    use crate::saves::away::{AGAIN, AGAIN_HELP, ANOTHER, ANOTHER_HELP};
    let another = ui.button(ANOTHER).on_hover_text(ANOTHER_HELP).clicked();
    let again = ui.button(AGAIN).on_hover_text(AGAIN_HELP).clicked();
    another.then_some(Action::ChooseBackupFolder).or(again.then_some(Action::StartBackupsAgain))
}

/// The line that a folder the player added may be the wrong one, with its two answers: which was clicked.
/// `choosing`: the picker for another folder is open.
pub(crate) fn doubt_line(
    ui: &mut Ui,
    id: GameId,
    it: (&Path, &str),
    choosing: bool,
    size: f32,
    pal: &Pal,
) -> Option<Action> {
    use crate::saves_app::doubt::{ANOTHER, ANOTHER_HELP, RIGHT, RIGHT_HELP};
    let (folder, line) = it;
    ui.add(egui::Label::new(RichText::new(line).size(size).color(pal.text)).wrap());
    ui.add_space(4.0);
    let answers = ui.horizontal_wrapped(|ui| {
        let another = ui.add_enabled(!choosing, egui::Button::new(ANOTHER)).on_hover_text(ANOTHER_HELP).clicked();
        (another, ui.button(RIGHT).on_hover_text(RIGHT_HELP).clicked())
    });
    match answers.inner {
        (true, _) => Some(Action::AnotherSaveFolder(id, folder.to_path_buf())),
        (_, true) => Some(Action::SaveFolderRight(id, folder.to_path_buf())),
        _ => None,
    }
}

/// Draw the section (spacing above it first). Returns what was clicked.
pub(crate) fn section(ui: &mut Ui, s: &Saves, pal: &Pal, look: &Look, space_above: f32) -> Vec<Action> {
    let mut acts = vec![];
    let id = s.id;
    ui.add_space(space_above);
    let title = RichText::new("Saves").family(look.bold.clone()).size(look.heading_pt).strong().color(pal.text);
    let title = ui.label(title);
    experimental_tag(ui, title.rect, crate::saves::EXPERIMENTAL_NOTE, pal);
    ui.add_space(6.0);
    // The status, with its mark.
    let (icon, colour) = match &s.status {
        _ if s.unread.is_some() => (Icon::Save, tone(ChipTone::Warn, pal)),
        // (A tick on a folder that may be the wrong one would look safe.)
        SaveStatus::BackedUp { .. } | SaveStatus::InBackups { settings: false, .. } if !s.known => {
            (Icon::Save, pal.dim)
        }
        SaveStatus::BackedUp { .. } => (Icon::SavedCheck, tone(ChipTone::Good, pal)),
        SaveStatus::Changed { .. } | SaveStatus::NotYet | SaveStatus::FolderAway(_) => {
            (Icon::Save, tone(ChipTone::Warn, pal))
        }
        SaveStatus::InBackups { settings: true, .. } => (Icon::Save, tone(ChipTone::Warn, pal)),
        SaveStatus::InBackups { .. } => (Icon::SavedCheck, pal.accent),
        _ => (Icon::Save, pal.dim),
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        paint_icon(ui.painter(), r, icon, colour);
        let text = RichText::new(s.status.line(s.now)).size(look.text_pt).color(pal.text);
        ui.add(egui::Label::new(text).wrap());
    });
    if let Some(note) = &s.unread {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(note).size(look.text_pt - 1.0).color(tone(ChipTone::Warn, pal))).wrap());
    }
    if let Some((folder, line)) = &s.doubt {
        ui.add_space(6.0);
        acts.extend(doubt_line(ui, id, (folder, line), s.choosing, look.text_pt, pal));
    }
    for line in &s.new_folders {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(line).size(look.text_pt).color(pal.dim)).wrap());
    }
    if let Some((folder, line)) = &s.unsure {
        use crate::saves_app::doubt::{RIGHT, SURE_HELP};
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(line).size(look.text_pt).color(pal.dim)).wrap());
            if ui.small_button(RIGHT).on_hover_text(SURE_HELP).clicked() {
                acts.push(Action::SaveFolderRight(id, folder.clone()));
            }
        });
    }
    if let Some(q) = &s.number {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(q.text()).size(look.text_pt).color(pal.text)).wrap());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (label, same) in [(NUMBER_SAME, true), (NUMBER_OTHER, false)] {
                if ui.button(label).clicked() {
                    acts.push(Action::SavesNumber(id, q.of.clone(), same));
                }
            }
        });
    }
    ui.add_space(6.0);
    let latest = latest_of(&s.backups);
    let all = ui.data(|d| d.get_temp::<bool>(all_id(id))).unwrap_or(false);
    let can_restore = !s.blocked && !s.busy;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        match &s.status {
            SaveStatus::NoRom | SaveStatus::Streamed | SaveStatus::Registry => {}
            SaveStatus::OnCard(on) => {
                for c in on.cards() {
                    let label =
                        if on.cards().len() == 1 { "Show the card…".into() } else { format!("Show {}…", c.name) };
                    if ui.button(label).on_hover_text("Its backups, on the Save backups page").clicked() {
                        acts.push(Action::BackupsOf(c.key.clone()));
                    }
                }
            }
            SaveStatus::FolderAway(_) => {
                acts.extend(folder_away_buttons(ui));
            }
            SaveStatus::Off => {
                if ui.button("Settings…").on_hover_text("Settings → Save backups").clicked() {
                    acts.push(Action::Settings(Tab::SaveBackups));
                }
            }
            SaveStatus::Unplaced(_) => {
                let b =
                    ui.button("Save backups…").on_hover_text("Its backups, and folders and files of your own for it");
                if b.clicked() {
                    acts.push(Action::SaveBackups(id));
                }
            }
            SaveStatus::Unknown { .. } | SaveStatus::NotPlayed => {
                if ui.button("Add folder…").on_hover_text("Choose the folder this game saves in").clicked() {
                    acts.push(Action::SaveBackups(id));
                }
            }
            SaveStatus::InBackups { settings, .. } => {
                let what = if *settings { "settings" } else { "saves" };
                let b = egui::Button::new(RichText::new(format!("Restore {what}")).color(pal.accent_text).strong())
                    .fill(pal.accent);
                if ui
                    .add_enabled(can_restore, b)
                    .on_hover_text(format!("Put the {what} from its newest backup back (asks first)"))
                    .on_disabled_hover_text(wait_text(s))
                    .clicked()
                {
                    acts.push(Action::RestoreSaves(id));
                }
            }
            _ => {
                if s.status == (SaveStatus::OnlySettings { registry: false })
                    && ui.button("Add folder…").on_hover_text("Choose the folder this game saves in").clicked()
                {
                    acts.push(Action::SaveBackups(id));
                }
                if !matches!(s.status, SaveStatus::LeftOut { .. })
                    && ui
                        .add_enabled(!s.busy, egui::Button::new("Back up now"))
                        .on_hover_text("Back up this game's saves now")
                        .clicked()
                {
                    acts.push(Action::BackUpGame(id));
                }
                if latest.is_some()
                    && ui
                        .add_enabled(can_restore, egui::Button::new("Restore…"))
                        .on_hover_text("Restore its newest backup (asks first), or pick one under See all backups")
                        .on_disabled_hover_text(wait_text(s))
                        .clicked()
                {
                    acts.push(Action::RestoreSaves(id));
                }
            }
        }
        if !s.backups.is_empty() {
            let label = if all { "Hide backups".to_string() } else { format!("See all backups ({})", s.backups.len()) };
            if ui.button(label).clicked() {
                ui.data_mut(|d| d.insert_temp(all_id(id), !all));
            }
        }
        if !matches!(s.status, SaveStatus::NoRom | SaveStatus::Streamed | SaveStatus::Off | SaveStatus::OnCard(_))
            && ui
                .add(
                    egui::Label::new(RichText::new("Save folders…").size(look.text_pt - 1.0).color(pal.accent))
                        .sense(Sense::click()),
                )
                .on_hover_text("Where its saves are: add or leave out folders")
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            acts.push(Action::SaveBackups(id));
        }
    });
    // A restore of this game: running, or how it went.
    if s.restoring {
        ui.horizontal(|ui| {
            crate::ui::widgets::lazy_spinner(ui, 14.0, pal.dim);
            ui.label(RichText::new("Restoring…").size(look.text_pt - 1.0).color(pal.dim));
        });
    } else if let Some(r) = &s.restored {
        let (text, colour) = match r {
            Ok(t) => (t, tone(ChipTone::Good, pal)),
            Err(t) => (t, pal.danger),
        };
        ui.add(egui::Label::new(RichText::new(text).size(look.text_pt - 1.0).color(colour)).wrap());
    }
    if matches!(s.status, SaveStatus::OnCard(_)) {
        shared_saves::on_card(ui, &s.pcs, look.text_pt - 1.0, pal);
    }
    if !matches!(s.status, SaveStatus::NoRom | SaveStatus::Streamed | SaveStatus::Off | SaveStatus::OnCard(_)) {
        acts.extend(shared_saves::rows(ui, id, &s.pcs, look.text_pt, pal));
        this_game(ui, s, pal, look, &mut acts);
    }
    if all && !s.backups.is_empty() {
        ui.add_space(8.0);
        let open: HashSet<PathBuf> = ui.data(|d| d.get_temp(open_id(id))).unwrap_or_default();
        let shown = |_: usize, b: &Backup| open.contains(&b.path);
        match backup_list(ui, &s.read, &s.home, &s.backups, shown, true, !can_restore, pal) {
            Some(BackupClick::Contents(p, show)) => {
                let mut open = open.clone();
                if show {
                    open.insert(p);
                } else {
                    open.remove(&p);
                }
                ui.data_mut(|d| d.insert_temp(open_id(id), open));
            }
            Some(BackupClick::Remove(p)) => acts.push(Action::RemoveBackup(p)),
            Some(BackupClick::Restore(b)) => acts.push(Action::RestoreBackup(id, b.path)),
            None => {}
        }
    }
    acts
}

/// "This game: the same as all games. Change…", and once changed or opened, when it is backed up
/// and how long its backups are kept.
fn this_game(ui: &mut Ui, s: &Saves, pal: &Pal, look: &Look, acts: &mut Vec<Action>) {
    let c = Choices { id: s.id, own: s.own, all: s.all, it: "This game" };
    choices(ui, &c, pal, look.text_pt - 1.0, acts);
}

/// The same for a memory card, on the Save backups page.
pub(crate) fn choices_of(ui: &mut Ui, st: &AppState, id: GameId, pal: &Pal, acts: &mut Vec<Action>) {
    let own = st.saves_game(id).map(|g| st.game_rules(g)).unwrap_or_default();
    let c = &st.config.save_backups;
    let c = Choices { id, own: (own.when(), own.keep()), all: (c.when(), c.keep_rule()), it: "This card" };
    choices(ui, &c, pal, 12.5, acts);
}

/// When a game or a memory card (`it`) is backed up and how long its backups are kept: its own, and what all have.
struct Choices {
    id: GameId,
    own: (Option<When>, Option<Keep>),
    all: (When, Keep),
    it: &'static str,
}

fn choices(ui: &mut Ui, s: &Choices, pal: &Pal, small: f32, acts: &mut Vec<Action>) {
    let (id, it) = (s.id, s.it);
    let open = ui.data(|d| d.get_temp::<bool>(own_id(id))).unwrap_or(false);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let text = match s.own {
            (None, None) => format!("{it}: same as all games"),
            (w, k) => {
                let (w, k) = (w.unwrap_or(s.all.0), k.unwrap_or(s.all.1));
                format!("{it}: {} · {}", lower(&w.label()), lower(&k.label()))
            }
        };
        ui.add(egui::Label::new(RichText::new(text).size(small).color(pal.dim)).wrap());
        let link = RichText::new(if open { "Done" } else { "Change…" }).size(small).color(pal.accent);
        if ui
            .add(egui::Label::new(link).sense(Sense::click()))
            .on_hover_text(format!("When {}'s saves are backed up, and how long its backups are kept", lower(it)))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(own_id(id), !open));
        }
    });
    if !open {
        return;
    }
    let same = |all: String| format!("Same as all games ({})", lower(&all));
    let title = |ui: &mut Ui, t: &str| {
        ui.add_space(4.0);
        ui.label(RichText::new(t).size(small).color(pal.text));
    };
    title(ui, "When to back up");
    let whens: Vec<Option<When>> = std::iter::once(None).chain(When::CHOICES.map(Some)).collect();
    let label = |w: Option<When>| w.map_or_else(|| same(s.all.0.label()), When::label);
    if let Some(w) = pick_combo(ui, "ls_saves_own_when", s.own.0, &whens, label) {
        acts.push(Action::SavesWhen(id, w));
    }
    title(ui, "How long to keep backups");
    let keeps: Vec<Option<Keep>> = std::iter::once(None).chain(Keep::CHOICES.map(Some)).collect();
    let label = |k: Option<Keep>| k.map_or_else(|| same(s.all.1.label()), Keep::label);
    if let Some(k) = pick_combo(ui, "ls_saves_own_keep", s.own.1, &keeps, label) {
        acts.push(Action::SavesKeep(id, k));
    }
    let says = s.own.1.unwrap_or(s.all.1).says_of_one();
    ui.add_space(2.0);
    ui.add(egui::Label::new(RichText::new(says).size(small).color(pal.dim)).wrap());
}

/// A choice's name inside a sentence.
fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

fn wait_text(s: &Saves) -> &'static str {
    if s.blocked {
        "Close the game first: saves are never restored while a game runs"
    } else {
        "Wait for the backup or restore running"
    }
}
