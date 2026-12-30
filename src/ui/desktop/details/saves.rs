//! The Saves section of a game's page, beside Achievements: one plain line on its saves
//! ("Backed up 2 hours ago · 4 backups", "Saves changed since the backup from 3 hours ago", "No saves on this
//! computer. Saves from … are in your backups."), and one button, "Saves", with all that can be done
//! (`saves_app/menu.rs`); beside it the one that is wanted from the player, if any. "All backups"
//! lists them in place with what each holds and Restore… on each: the same list as the Save backups
//! page's (`backups::backup_list`).

use super::super::backups::{BackupClick, Read, backup_list};
use super::super::emulation_ui::{ChipTone, experimental_tag, tone};
use super::super::settings::saves::pick_combo;
use super::super::shared_saves::{self, WithPc};
use super::super::{Action, Pal};
use super::achievements::Look;
use crate::app::AppState;
use crate::model::GameId;
use crate::saves::rules::{Keep, When};
use crate::saves::store::Backup;
use crate::saves_app::menu::{Do, Entry, SavesMenu};
use crate::saves_app::{NUMBER_OTHER, NUMBER_SAME, SaveStatus};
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
    /// A game runs, or a backup or restore (of any game): nothing is restored.
    blocked: bool,
    menu: SavesMenu,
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
    /// Which of the player's other PCs are known to have newer saves, a line for each.
    newer: Vec<String>,
    /// The player's other PCs, to get its saves from and send them to.
    pcs: Vec<WithPc>,
}

/// "All backups" is open for this game.
pub(crate) fn all_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_all", id))
}

/// A memory card's choices are open.
fn own_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_own", id))
}

/// The backups whose contents are open (egui memory).
fn open_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_saves_open", id))
}

impl Saves {
    /// Looks for the game's saves once (`look_for_page`) and takes what the section shows.
    pub(crate) fn of(st: &mut AppState, ctx: &egui::Context, id: GameId) -> Option<Saves> {
        st.look_for_page(id);
        let status = st.save_status(id).filter(|s| *s != SaveStatus::Off)?;
        let backups = st.page_backups(id);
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
        let (newer, mut pcs) = (st.newer_lines(id), shared_saves::of_game(st, id));
        if !newer.is_empty() {
            pcs.iter_mut().for_each(WithPc::newer_is_said);
        }
        Some(Saves {
            id,
            status,
            newer,
            number: st.number_ask(id).filter(|a| !a.answered),
            now: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
            backups,
            read,
            home: st.paths.home.clone(),
            blocked: st.restore_waits(id) || st.saves_busy(),
            menu: st.saves_menu(id),
            restoring: st.saves.restoring == Some(id),
            restored: st.saves.restored.as_ref().filter(|(r, _)| *r == id).map(|(_, r)| r.clone()),
            unread: (st.page_saves(id)).and_then(|v| crate::saves_app::page_note(v, &st.paths.home)),
            known: st.folders(id) == crate::saves_app::doubt::Folders::Right,
            new_folders: st.new_folders(id),
            unsure: st.unsure_line(id),
            doubt: st.folder_doubt(id).map(|d| (d.folder.clone(), d.line(&st.paths.home))),
            choosing: st.choosing_another_folder(),
            pcs,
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
    let mut line = |icon, colour, text: String, of_text| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r, icon, colour);
            ui.add(egui::Label::new(RichText::new(text).size(look.text_pt).color(of_text)).wrap());
        });
    };
    // (With newer saves on another PC, that backups are off isn't what to know.)
    if s.newer.is_empty() || s.status != SaveStatus::Synced {
        line(icon, colour, s.status.line(s.now), pal.text);
    }
    let warn = tone(ChipTone::Warn, pal);
    for newer in &s.newer {
        line(Icon::Save, warn, newer.clone(), warn);
    }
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
    let all = ui.data(|d| d.get_temp::<bool>(all_id(id))).unwrap_or(false);
    if !s.menu.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(what) = saves_button(ui, &s.menu, pal) {
                acts.extend(on_page(ui, id, &what));
            }
            // (Filled where it brings saves back: the one thing to do then.)
            if let Some(e) = &s.menu.wanted {
                let b = match e.what {
                    Do::RestoreLatest => {
                        egui::Button::new(RichText::new(&e.label).color(pal.accent_text).strong()).fill(pal.accent)
                    }
                    _ => egui::Button::new(&e.label),
                };
                if entry(ui, e, b) {
                    acts.extend(on_page(ui, id, &e.what));
                }
            }
        });
    }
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
    }
    if all && !s.backups.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let title = format!("All backups ({})", s.backups.len());
            ui.label(RichText::new(title).size(look.text_pt).strong().color(pal.text));
            let hide = RichText::new("Hide").size(look.text_pt - 1.0).color(pal.accent);
            let hide = ui.add(egui::Label::new(hide).sense(Sense::click()));
            if hide.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ui.data_mut(|d| d.insert_temp(all_id(id), false));
            }
        });
        ui.add_space(4.0);
        let open: HashSet<PathBuf> = ui.data(|d| d.get_temp(open_id(id))).unwrap_or_default();
        let shown = |_: usize, b: &Backup| open.contains(&b.path);
        match backup_list(ui, &s.read, &s.home, &s.backups, shown, true, s.blocked, pal) {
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

/// "Saves" with a small arrow, and its menu: which was clicked.
fn saves_button(ui: &mut Ui, menu: &SavesMenu, pal: &Pal) -> Option<Do> {
    // (The arrow is drawn: the default fonts have none.)
    let b = ui.button("Saves      ").on_hover_text("Back up, restore, and where its saves are");
    let icon = egui::Rect::from_center_size(egui::pos2(b.rect.right() - 13.0, b.rect.center().y), vec2(11.0, 11.0));
    paint_icon(ui.painter(), icon, Icon::ChevronDown, pal.dim);
    egui::Popup::menu(&b).show(|ui| entries(ui, menu)).and_then(|r| r.inner)
}

/// All of the menu, a line between its groups: which was clicked. (The page's button, the chip and the right-click
/// menu.)
pub(crate) fn entries(ui: &mut Ui, menu: &SavesMenu) -> Option<Do> {
    let mut clicked = None;
    for (n, group) in menu.groups.iter().enumerate() {
        if n > 0 {
            ui.separator();
        }
        for e in group {
            if entry(ui, e, egui::Button::new(&e.label)) {
                clicked = Some(e.what.clone());
            }
        }
    }
    clicked
}

fn entry(ui: &mut Ui, e: &Entry, b: egui::Button) -> bool {
    let r = ui.add_enabled(e.waits.is_none(), b).on_hover_text(e.help);
    r.on_disabled_hover_text(e.waits.unwrap_or_default()).clicked()
}

/// What a click on the game's page does: its backups open there.
pub(crate) fn on_page(ui: &Ui, id: GameId, what: &Do) -> Option<Action> {
    if *what == Do::All {
        let all = ui.data(|d| d.get_temp::<bool>(all_id(id))).unwrap_or(false);
        ui.data_mut(|d| d.insert_temp(all_id(id), !all));
        return None;
    }
    Some(action(id, what))
}

/// … and anywhere else.
pub(crate) fn action(id: GameId, what: &Do) -> Action {
    match what {
        Do::BackUp => Action::BackUpGame(id),
        Do::RestoreLatest => Action::RestoreSaves(id),
        Do::All => Action::AllBackups(id),
        Do::Choices | Do::AddFolder => Action::SaveBackups(id),
        Do::Sync(pc) => Action::SyncSaves(*pc, id),
        Do::Card(key) => Action::BackupsOf(key.clone()),
        Do::AnotherBackupFolder => Action::ChooseBackupFolder,
        Do::StartAgain => Action::StartBackupsAgain,
    }
}

/// When a game is backed up and how long its backups are kept, in its Save backups dialog.
pub(crate) fn game_choices(ui: &mut Ui, st: &AppState, id: GameId, pal: &Pal, acts: &mut Vec<Action>) {
    pickers(ui, &Choices::of(st, id, "This game"), pal, 12.5, acts);
}

/// The same for a memory card, on the Save backups page.
pub(crate) fn choices_of(ui: &mut Ui, st: &AppState, id: GameId, pal: &Pal, acts: &mut Vec<Action>) {
    choices(ui, &Choices::of(st, id, "This card"), pal, 12.5, acts);
}

/// When a game or a memory card (`it`) is backed up and how long its backups are kept: its own, and what all have.
struct Choices {
    id: GameId,
    own: (Option<When>, Option<Keep>),
    all: (When, Keep),
    it: &'static str,
    /// Save backups are on: there is a when.
    on: bool,
}

impl Choices {
    fn of(st: &AppState, id: GameId, it: &'static str) -> Choices {
        let own = st.saves_game(id).map(|g| st.game_rules(g)).unwrap_or_default();
        let c = &st.config.save_backups;
        Choices { id, own: (own.when(), own.keep()), all: (c.when(), c.keep_rule()), it, on: c.enabled }
    }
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
    if open {
        pickers(ui, s, pal, small, acts);
    }
}

fn pickers(ui: &mut Ui, s: &Choices, pal: &Pal, small: f32, acts: &mut Vec<Action>) {
    let id = s.id;
    let same = |all: String| format!("Same as all games ({})", lower(&all));
    let title = |ui: &mut Ui, t: &str| {
        ui.add_space(4.0);
        ui.label(RichText::new(t).size(small).color(pal.text));
    };
    if s.on {
        title(ui, "When to back up");
        let whens: Vec<Option<When>> = std::iter::once(None).chain(When::CHOICES.map(Some)).collect();
        let label = |w: Option<When>| w.map_or_else(|| same(s.all.0.label()), When::label);
        if let Some(w) = pick_combo(ui, "ls_saves_own_when", s.own.0, &whens, label) {
            acts.push(Action::SavesWhen(id, w));
        }
    }
    title(ui, "How long to keep backups");
    let keeps: Vec<Option<Keep>> = std::iter::once(None).chain(Keep::CHOICES.map(Some)).collect();
    let label = |k: Option<Keep>| k.map_or_else(|| same(s.all.1.label()), Keep::label);
    if let Some(k) = pick_combo(ui, "ls_saves_own_keep", s.own.1, &keeps, label) {
        acts.push(Action::SavesKeep(id, k));
    }
    let keep = s.own.1.unwrap_or(s.all.1);
    ui.add_space(2.0);
    let line = ui.add(egui::Label::new(RichText::new(keep.says_of_one()).size(small).color(pal.dim)).wrap());
    if let Some(more) = keep.stay_too() {
        line.on_hover_text(more);
    }
}

/// A choice's name inside a sentence.
fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}
