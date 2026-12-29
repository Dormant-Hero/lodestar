//! The backup folder was changed: whether the earlier backups are moved there too (`saves::worker::moving` does it),
//! what both modes say of it, and going on after it was interrupted.

use super::*;
use crate::saves::worker::moving::{self, End, Move, Way};
use crate::saves::{short_path, size_label};

/// The question's title and answers.
pub const ASK: &str = "Move your earlier backups?";
pub const MOVE: &str = "Move them";
pub const LEAVE: &str = "Leave them there";
/// The answers when a move was interrupted.
pub const GO_ON: &str = "Go on moving them";
pub const LEAVE_REST: &str = "Leave the rest there";

#[derive(Default)]
pub struct Moving {
    /// The question, not answered yet: from where to where, how many, their size.
    asked: Option<(Way, usize, u64)>,
    /// One under way, that made way for something else.
    waits: Option<Box<Move>>,
    /// One is with the backup thread, or waits.
    way: Option<Way>,
    /// How many of how many are in the new folder.
    done: Option<(usize, usize)>,
    /// One that stopped, and why.
    stopped: Option<(Way, String)>,
}

/// What there is to say of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Says {
    /// The question ([`ASK`]); its text.
    Asks(String),
    Runs(String),
    /// It stopped, and can go on or be left.
    Stopped(String),
}

impl Moving {
    pub(super) fn set_done(&mut self, done: usize, of: usize) {
        self.done = Some((done, of));
    }
}

impl AppState {
    pub fn moving_says(&self) -> Option<Says> {
        let m = &self.saves.moving;
        let short = |p: &Path| short_path(p, &self.paths.home);
        if let Some((way, n, bytes)) = &m.asked {
            let what = if *n == 1 { "1 backup".to_string() } else { format!("{n} backups") };
            return Some(Says::Asks(format!(
                "There are {what} ({}) in {}. Lodestar can move them to the new folder, {}. All of them are copied and \
                 checked first, and only then are the old ones removed.\n\nIf you leave them there, Lodestar doesn't list \
                 them. To restore one of them, change the folder back.",
                size_label(*bytes),
                short(&way.from),
                short(&way.to)
            )));
        }
        if let Some(way) = &m.way {
            let done = m.done.map(|(done, of)| format!(": {done} of {of}")).unwrap_or_default();
            let plays = !self.launcher.active_games().is_empty();
            let plays = if plays { ". It goes on when no game runs" } else { "" };
            return Some(Says::Runs(format!("Moving your earlier backups to {}{done}{plays}", short(&way.to))));
        }
        let (way, why) = m.stopped.as_ref()?;
        Some(Says::Stopped(format!(
            "Moving your earlier backups stopped. {why} Those that aren't in {} yet are still in {}.",
            short(&way.to),
            short(&way.from)
        )))
    }

    /// The question is open.
    pub fn asks_to_move(&self) -> bool {
        self.saves.moving.asked.is_some()
    }

    /// Backups are on their way from one folder to another, or that was interrupted.
    pub(super) fn is_moving(&self) -> bool {
        self.saves.moving.way.is_some() || self.saves.moving.stopped.is_some()
    }

    /// `<data>/save-backups`, where the note of it is.
    fn moving_note(&self) -> PathBuf {
        self.paths.data_dir.join("save-backups")
    }

    /// No other backup folder is chosen while some backups are still in the one before: it is said.
    pub(super) fn moving_holds(&mut self) -> bool {
        if self.is_moving() {
            self.notify_long(format!(
                "Your earlier backups aren't all moved yet. Wait for it, or choose \"{LEAVE_REST}\" in Settings → Save \
                 backups."
            ));
        }
        self.is_moving()
    }

    /// The backup folder was `from` until now: look whether there are backups to move.
    pub(super) fn look_for_earlier(&mut self, from: PathBuf) {
        // (A question about the folder before that one is answered by going on without it.)
        if self.asks_to_move() {
            self.leave_backups();
        }
        let to = self.config.save_backups.folder(&self.paths);
        if from != to {
            self.saves_send(Job::Earlier(Way::new(from, to)));
        }
    }

    pub(super) fn earlier_found(&mut self, way: Way, found: Option<(usize, u64)>) {
        if let Some((n, bytes)) = found
            && way.to == self.config.save_backups.folder(&self.paths)
            && !self.is_moving()
        {
            self.saves.moving.asked = Some((way, n, bytes));
        }
    }

    /// Yes to the question, or go on with what was interrupted.
    pub fn move_backups(&mut self) {
        let m = &mut self.saves.moving;
        let asked = m.asked.take().map(|(way, ..)| way);
        let Some(way) = asked.or_else(|| Some(m.stopped.take()?.0)) else { return };
        (m.way, m.done) = (Some(way.clone()), None);
        m.waits = Some(Box::new(Move::new(way)));
        self.poll_moving();
    }

    /// No to it, or what is left stays where it is.
    pub fn leave_backups(&mut self) {
        let note = self.moving_note();
        let m = &mut self.saves.moving;
        let shown = |p: &Path| short_path(p, &self.paths.home);
        if let Some((way, ..)) = m.asked.take() {
            if let Err(e) = moving::forget(&note) {
                log::warn!("the note of a question couldn't be removed: {e}");
            }
            let text = format!(
                "Your earlier backups stay in {}. To restore one of them, change the backup folder back.",
                shown(&way.from)
            );
            self.notify_long(text);
        } else if let Some((way, why)) = m.stopped.take() {
            if let Err(e) = moving::forget(&note) {
                m.stopped = Some((way, why));
                self.notify_error(format!("That couldn't be noted: {e}"));
                return;
            }
            let text = format!(
                "The backups that weren't moved stay in {}. To restore one of them, change the backup folder back.",
                shown(&way.from)
            );
            self.notify_long(text);
        }
    }

    /// At start: one that was interrupted, or the question that had no answer yet.
    pub(super) fn moving_start(&mut self) {
        if self.is_moving() {
            return;
        }
        let note = self.moving_note();
        if let Some(way) = moving::unfinished(&note) {
            self.saves.moving.stopped = Some((way, "Lodestar was closed before all were moved.".into()));
        } else if let Some(way) = moving::unanswered(&note).filter(|_| !self.asks_to_move())
            && way.to == self.config.save_backups.folder(&self.paths)
        {
            self.saves_send(Job::Earlier(way));
        }
    }

    /// The next part of it, once nothing else is to be done and no game runs.
    pub(super) fn poll_moving(&mut self) {
        if self.saves.moving.waits.is_none() || self.saves.busy || !self.launcher.active_games().is_empty() {
            return;
        }
        if let Some(m) = self.saves.moving.waits.take() {
            self.saves_send(Job::Move(m));
        }
    }

    pub(super) fn moving_done(&mut self, m: Box<Move>, end: End) {
        let shown = |p: &Path| short_path(p, &self.paths.home);
        let (from, to) = (shown(&m.way.from), shown(&m.way.to));
        let s = &mut self.saves.moving;
        if end == End::Waits {
            s.waits = Some(m);
            return;
        }
        (s.way, s.done) = (None, None);
        match end {
            End::Waits => {}
            End::Same => self.notify_long(format!("{from} and {to} are the same folder, so nothing had to be moved.")),
            End::Done { old, unread, .. } => {
                let mut text = format!("Your earlier backups are in {to} now.");
                let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
                if unread > 0 {
                    let stay = if unread == 1 { "It stays" } else { "They stay" };
                    text.push_str(&format!(" But {} couldn't be read. {stay} in {from}.", files(unread)));
                }
                if old > 0 {
                    text.push_str(&format!(" The old copies in {from} couldn't all be removed: {} left.", files(old)));
                }
                self.notify_long(text);
            }
            End::Stopped(why) => {
                s.stopped = Some((m.way, why));
                if let Some(Says::Stopped(text)) = self.moving_says() {
                    self.notify_error_unlogged(text);
                }
            }
        }
        self.list_backups_again();
    }

    /// The backups changed: every list of them is read again.
    pub(super) fn list_backups_again(&mut self) {
        self.count_saves();
        let mut shown: Vec<GameId> =
            [&self.saves.view, &self.saves.page_view].into_iter().flatten().map(|(id, _)| *id).collect();
        shown.dedup();
        shown.into_iter().for_each(|id| self.look_again(id));
    }
}

#[cfg(test)]
mod tests;
