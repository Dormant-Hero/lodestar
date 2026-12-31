//! What can be done about a game's saves now: the one list behind the "Saves" button of its page, the chip there,
//! its right-click menu and controller mode. A new entry goes in here, and is in all of them.

use super::{SaveStatus, latest_of};
use crate::app::AppState;
use crate::model::GameId;
use crate::saves::rules::When;
use crate::saves::store::Backup;
use crate::sharing_app::by_itself::Known;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    BackUp,
    /// Its newest backup, after a question.
    RestoreLatest,
    /// All its backups, each with what it holds.
    All,
    /// The backups of a memory card its saves are on (`BackedUp::key`).
    Card(String),
    /// Where its saves are, when they are backed up and how many backups are kept.
    Choices,
    /// The same, for adding its save folder.
    AddFolder,
    /// Look at them here and on this paired PC, to get or send them (`sharing_app/saves/card.rs`).
    Sync(i64),
    /// The backup folder isn't there: another one, or the same made again.
    AnotherBackupFolder,
    StartAgain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub what: Do,
    pub label: String,
    pub help: &'static str,
    /// Why it can't be done now.
    pub waits: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavesMenu {
    /// In groups, for a line between them. None of them is empty.
    pub groups: Vec<Vec<Entry>>,
    /// The one the player is waited for: a button of its own beside the menu.
    pub wanted: Option<Entry>,
}

impl SavesMenu {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

pub const GAME_RUNS: &str = "Close the game first: saves are never restored while a game runs";
pub const BUSY: &str = "Wait for the backup or restore running";
pub const NOT_CONNECTED: &str = "It isn't connected now. Lodestar has to be open on both PCs";
pub const ON_THEIR_WAY: &str = "Saves are on their way between the two PCs";

impl AppState {
    /// A backup or a restore is running, of any game.
    pub fn saves_busy(&self) -> bool {
        self.saves.progress.is_some()
            || self.saves.restoring.is_some()
            || self.saves.batch.as_ref().is_some_and(|b| !b.queue.is_empty())
    }

    /// The backups its page, or its Saves menu in controller mode, shows, newest first.
    pub fn page_backups(&self, id: GameId) -> Vec<Backup> {
        let menu = self.saves.view.as_ref().filter(|(v, _)| *v == id).and_then(|(_, v)| v.as_ref());
        self.page_saves(id).or(menu).map_or_else(|| self.backups_of(id), |v| v.backups.clone())
    }

    /// The one of them "Restore latest" puts back.
    pub fn page_latest(&self, id: GameId) -> Option<Backup> {
        latest_of(&self.page_backups(id)).cloned()
    }

    /// What can be done about the saves of `id` now: only what makes sense for it. Empty: nothing.
    pub fn saves_menu(&self, id: GameId) -> SavesMenu {
        let Some(status) = self.save_status(id).filter(|s| *s != SaveStatus::Off) else { return Default::default() };
        let busy = self.saves_busy().then_some(BUSY);
        let entry = |what, label: &str, help| Entry { what, label: label.into(), help, waits: None };
        let back_up = Entry { waits: busy, ..entry(Do::BackUp, "Back up now", "Back up this game's saves now") };
        let restore = |label: &str| Entry {
            waits: self.restore_waits(id).then_some(GAME_RUNS).or(busy),
            ..entry(Do::RestoreLatest, label, "Put its newest backup back. It asks first.")
        };

        let mut first = vec![];
        match &status {
            SaveStatus::FolderAway(_) => {
                use crate::saves::away::{AGAIN, AGAIN_HELP, ANOTHER, ANOTHER_HELP};
                first.push(entry(Do::AnotherBackupFolder, &format!("{ANOTHER}…"), ANOTHER_HELP));
                first.push(entry(Do::StartAgain, AGAIN, AGAIN_HELP));
            }
            SaveStatus::OnCard(on) => {
                let one = on.cards().len() == 1;
                first.extend(on.cards().iter().map(|c| {
                    let label = if one { "Show the card…".into() } else { format!("Show {}…", c.name) };
                    entry(Do::Card(c.key.clone()), &label, "Its backups, on the Save backups page")
                }));
            }
            _ => {}
        }
        if self.config.save_backups.enabled && has_saves_to_back_up(&status) {
            first.push(back_up.clone());
        }
        if !matches!(status, SaveStatus::FolderAway(_)) {
            let backups = self.page_backups(id);
            if !matches!(status, SaveStatus::NoRom | SaveStatus::Streamed) && latest_of(&backups).is_some() {
                first.push(restore("Restore latest…"));
            }
            if !backups.is_empty() {
                let label = format!("All backups ({})…", backups.len());
                first.push(entry(Do::All, &label, "Its backups, and what each of them holds"));
            }
        }
        let sync = self.sync_entries(id, &status);
        let mut last = vec![];
        if !matches!(status, SaveStatus::NoRom | SaveStatus::Streamed) {
            let help = "Where its saves are, when they are backed up and how many backups are kept";
            last.push(entry(Do::Choices, "Save folders and choices…", help));
        }

        let add = |label| entry(Do::AddFolder, label, "Choose where this game saves");
        let wanted = match &status {
            SaveStatus::Changed { .. } | SaveStatus::NotYet => self.only_by_hand(id).then_some(back_up),
            SaveStatus::InBackups { settings: false, .. } => Some(restore("Restore saves")),
            SaveStatus::InBackups { settings: true, .. } => Some(restore("Restore settings")),
            SaveStatus::Unknown { .. } | SaveStatus::NotPlayed | SaveStatus::OnlySettings { registry: false } => {
                Some(add("Add folder…"))
            }
            // (Where there is something they could add.)
            SaveStatus::Unplaced(_) => {
                let hint = self.page_saves(id).and_then(|v| v.hint.as_ref());
                hint.map(|h| add(if h.file { "Add file…" } else { "Add folder…" }))
            }
            _ => None,
        };
        // (Newer ones on another PC come before a backup of these, in the menu too.)
        let newer = self.newer_on(id).and_then(|pc| sync.iter().find(|e| e.what == Do::Sync(pc)).cloned());
        let sync_first = newer.is_some() && !matches!(status, SaveStatus::FolderAway(_));
        let wanted = match wanted {
            Some(Entry { what: Do::AddFolder, .. }) => wanted,
            _ => newer.or(wanted),
        };
        let groups = if sync_first { [sync, first, last] } else { [first, sync, last] };
        SavesMenu { groups: groups.into_iter().filter(|g| !g.is_empty()).collect(), wanted }
    }

    /// "Sync with …" for each paired PC its saves may go to. Of one that is known to have newer ones it says what
    /// for: all of them open the same card.
    fn sync_entries(&self, id: GameId, status: &SaveStatus) -> Vec<Entry> {
        use crate::db::sharing::SavesWith;
        let no = matches!(status, SaveStatus::OnCard(_) | SaveStatus::NoRom | SaveStatus::Streamed);
        let there = self.library.get(id).is_some_and(|g| g.installed && super::can_back_up(g));
        let Some(now) = self.sharing.status().filter(|_| there && !no) else { return vec![] };
        let entry = |pc: &crate::db::sharing::PairedPc| Entry {
            what: Do::Sync(pc.id),
            label: match self.known_there(pc, id) {
                Some(Known::Newer) => format!("Get saves from {}…", pc.name),
                Some(Known::Both) => format!("Compare with {}…", pc.name),
                None => format!("Sync with {}…", pc.name),
            },
            help: "See which PC has the latest saves, then get or send them",
            waits: match () {
                _ if self.restore_waits(id) => Some(GAME_RUNS),
                _ if !now.pcs.get(&pc.key).is_some_and(|p| p.connected) => Some(NOT_CONNECTED),
                _ if self.sharing.exchanges.busy(pc.id) => Some(ON_THEIR_WAY),
                _ => None,
            },
        };
        self.sharing.pcs.iter().filter(|p| p.saves != SavesWith::Off).map(entry).collect()
    }

    /// Nothing backs up the saves of `id` but the player.
    fn only_by_hand(&self, id: GameId) -> bool {
        self.saves_game(id).is_some_and(|g| self.game_when(g) == When::ByHand)
    }
}

/// "Back up now" does something, or may: not where it is known that there is nothing to back up here.
fn has_saves_to_back_up(status: &SaveStatus) -> bool {
    use SaveStatus::*;
    match status {
        BackedUp { .. } | Last { .. } | Changed { .. } | NotYet | Cloud(_) | Online | OnlySettings { .. } => true,
        // (They may be there since it was looked.)
        Looking | Locked | NoSaves { .. } | NoWorlds => true,
        Off | Synced | NoRom | Streamed | InBackups { .. } | Unknown { .. } | LeftOut { .. } | NotPlayed | Registry => {
            false
        }
        Unplaced(_) | OnCard(_) | FolderAway(_) => false,
    }
}

#[cfg(test)]
mod tests;
