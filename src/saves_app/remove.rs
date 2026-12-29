//! "Remove this backup…", in the lists of backups of both modes: the one question before it, and what became of it.

use super::*;
use crate::saves::emu::card;
use crate::saves::store::{Backup, when_in_text};
use crossbeam_channel::{Receiver, TryRecvError, bounded};

/// The button in a list, the question's title and its answer.
pub const ACTION: &str = "Remove this backup…";
pub const ASK: &str = "Remove this backup?";
pub const YES: &str = "Remove";

/// Whose saves a backup has besides its game's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Within {
    #[default]
    Its,
    /// The games on a memory card, and those of them with no other backup. None: they can't be read.
    Card(Option<(Vec<String>, Vec<String>)>),
    /// The games that save in the same file.
    Shared(Vec<String>),
}

/// The backup the question is about.
struct Asked {
    backup: Backup,
    name: String,
    /// What it says of the game's other backups.
    others: Option<String>,
    within: Option<Within>,
    looking: Receiver<Within>,
}

#[derive(Default)]
pub struct Removing {
    asked: Option<Asked>,
    /// Those whose question was answered with yes, not done yet.
    sent: std::collections::HashSet<PathBuf>,
}

/// The question, as both modes ask it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Question {
    pub path: PathBuf,
    /// The game's name, or the card's.
    pub name: String,
    /// Paragraphs, with an empty line between two.
    pub text: String,
    /// All there is to say is known: it can be answered with yes.
    pub ready: bool,
}

/// What is said when `b` is the last of a game's `all`, or the last with its saves.
fn last_note(all: &[Backup], b: &Backup, card: bool) -> Option<String> {
    let mut others = all.iter().filter(|o| o.path != b.path).peekable();
    let it = if card { "this card" } else { "this game" };
    if others.peek().is_none() {
        return Some(format!("It is the only backup of {it}. Without it, there is none."));
    }
    let alone = !b.settings && others.all(|o| o.settings);
    alone.then(|| "It is the only backup with this game's saves: the others have only its settings.".to_string())
}

fn text(a: &Asked) -> String {
    let mut lines = vec![format!(
        "The backup of {} from {} is deleted for good. It can't be brought back.",
        a.name,
        when_in_text(a.backup.created)
    )];
    lines.extend(a.others.clone());
    if a.backup.kind == Kind::BeforeRestore {
        lines.push("It has the saves that were here before a restore. They may be nowhere else.".into());
    }
    match &a.within {
        None => lines.push("Looking at whose saves are in it…".into()),
        Some(Within::Its) => {}
        Some(Within::Card(None)) => {
            lines.push("It is of a whole memory card. Lodestar can't read which games are on it.".into())
        }
        Some(Within::Card(Some((on, _)))) if on.is_empty() => {}
        Some(Within::Card(Some((on, only)))) => {
            lines.push(format!("It is of a whole memory card, with the saves of: {}.", on.join(", ")));
            // (With no other backup at all, that is said already.)
            if !only.is_empty() && a.others.is_none() {
                lines.push(format!("No other backup of this card has the saves of: {}.", only.join(", ")));
            }
        }
        Some(Within::Shared(with)) => {
            let with: Vec<&str> = with.iter().map(String::as_str).collect();
            lines.push(format!("It also has the saves of {}, which uses the same save file.", names(&with)));
        }
    }
    lines.join("\n\n")
}

impl AppState {
    /// The backup at `path` is one this Lodestar is about to put back, or does.
    fn is_put_back(&self, path: &Path) -> bool {
        let s = &self.saves;
        let queued = s.batch.iter().flat_map(|b| b.queue.iter().map(|(_, _, p)| p));
        s.restoring_from.iter().filter(|_| s.restoring.is_some()).chain(queued).any(|p| p == path)
    }

    /// The game, or card, `path` is listed for, by its name, with all its backups.
    fn listed_with(&self, path: &Path) -> Option<(Option<GameId>, String, Vec<Backup>)> {
        let has = |all: &[Backup]| all.iter().any(|b| b.path == path);
        if let Some(e) = self.backed_up_games().into_iter().find(|e| has(&e.backups)) {
            return Some((e.id, e.name, e.backups));
        }
        // (The backup folder isn't listed yet.)
        let shown = self.saves.view.iter().chain(&self.saves.page_view);
        let (id, v) = shown.filter_map(|(id, v)| Some((*id, v.as_ref()?))).find(|(_, v)| has(&v.backups))?;
        Some((Some(id), self.saves_game(id)?.display_name().to_string(), v.backups.clone()))
    }

    /// Ask whether to remove the backup at `path`. Nothing is removed until [`AppState::remove_asked`].
    pub fn ask_remove(&mut self, path: &Path) {
        if self.saves.removing.sent.contains(path) {
            self.notify("This backup is removed once the backups and restores under way are done.");
            return;
        }
        if self.is_put_back(path) {
            self.notify("This backup is being restored: wait until that is done.");
            return;
        }
        let Some((id, name, mut all)) = self.listed_with(path) else { return };
        // (Those that go already aren't others it has.)
        all.retain(|b| !self.saves.removing.sent.contains(&b.path));
        let Some(backup) = all.iter().find(|b| b.path == path).cloned() else { return };
        let key = backup.game.key();
        let others = last_note(&all, &backup, card::is_key(&key));
        let (tx, looking) = bounded(1);
        let (ui, from) = (self.ctx().clone(), path.to_path_buf());
        let rest: Vec<(PathBuf, String)> =
            all.iter().filter(|b| b.path != path).map(|b| (b.path.clone(), b.game.key())).collect();
        let titles = self.card_titles();
        // (An emulated game's alone may be another's too.)
        let game = id.and_then(|id| self.library.get(id)).filter(|g| g.emu.is_some());
        let mut game = game.map(|g| self.game_info(g));
        if let Some(g) = &mut game {
            self.fill_emulated(std::slice::from_mut(g));
        }
        std::thread::spawn(move || {
            let within = if card::is_key(&key) {
                let on = cards::games_in(&from, &key, &titles);
                Within::Card(on.map(|on| {
                    let mut only = on.clone();
                    for (path, key) in &rest {
                        if only.is_empty() {
                            break;
                        }
                        let has = cards::games_in(path, key, &titles).unwrap_or_default();
                        only.retain(|g| !has.contains(g));
                    }
                    (on, only)
                }))
            } else {
                let emu = game.and_then(|g| g.emu).filter(|e| !e.alike.is_empty());
                let with = emu.and_then(|e| {
                    let i = crate::saves::archive::read_index(&from).ok()?;
                    let files: Vec<PathBuf> = i.files.iter().filter_map(|f| i.dest(f)).collect();
                    Some(e.shares_with(&files)).filter(|v| !v.is_empty())
                });
                with.map_or(Within::Its, Within::Shared)
            };
            let _ = tx.send(within);
            ui.request_repaint();
        });
        self.saves.removing.asked = Some(Asked { backup, name, others, within: None, looking });
    }

    /// The question that is open.
    pub fn remove_question(&self) -> Option<Question> {
        let a = self.saves.removing.asked.as_ref()?;
        Some(Question { path: a.backup.path.clone(), name: a.name.clone(), text: text(a), ready: a.within.is_some() })
    }

    /// It is answered with no.
    pub fn keep_asked(&mut self) {
        self.saves.removing.asked = None;
    }

    /// … with yes, as it was shown: that backup goes.
    pub fn remove_asked(&mut self, shown: &Question) {
        if self.remove_question().as_ref() != Some(shown) || !shown.ready {
            return;
        }
        let Some(a) = self.saves.removing.asked.take() else { return };
        if self.is_put_back(&a.backup.path) {
            self.notify("This backup is being restored: wait until that is done.");
            return;
        }
        self.saves.removing.sent.insert(a.backup.path.clone());
        self.saves_send(Job::Remove(Box::new(a.backup)));
    }

    pub(super) fn poll_removing(&mut self) {
        let Some(a) = self.saves.removing.asked.as_mut().filter(|a| a.within.is_none()) else { return };
        match a.looking.try_recv() {
            Err(TryRecvError::Empty) => {}
            // (The question isn't left waiting.)
            Err(TryRecvError::Disconnected) => {
                let card = card::is_key(&a.backup.game.key());
                a.within = Some(if card { Within::Card(None) } else { Within::Its });
            }
            Ok(within) => a.within = Some(within),
        }
    }

    pub(super) fn backup_removed(&mut self, b: &Backup, result: Result<(), String>) {
        self.saves.removing.sent.remove(&b.path);
        let when = when_in_text(b.created);
        match result {
            Ok(()) => {
                self.saves.contents.remove(&b.path);
                self.notify(format!("The backup from {when} was removed."));
                // (Not in the lists while they are read again.)
                let shown = self.saves.view.iter_mut().chain(&mut self.saves.page_view);
                shown.filter_map(|(_, v)| v.as_mut()).for_each(|v| v.backups.retain(|o| o.path != b.path));
                let all = self.saves.totals.iter_mut().flat_map(|t| &mut t.all);
                all.for_each(|bs| bs.retain(|o| o.path != b.path));
            }
            Err(why) => self.notify_error(format!("The backup from {when} wasn't removed: {why}.")),
        }
        self.count_saves();
        let mut shown: Vec<GameId> =
            [&self.saves.view, &self.saves.page_view].into_iter().flatten().map(|(id, _)| *id).collect();
        shown.dedup();
        shown.into_iter().for_each(|id| self.look_again(id));
    }
}

#[cfg(test)]
mod tests;
