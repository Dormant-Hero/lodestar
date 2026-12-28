//! The question before a Windows game from itch starts with Proton for the first time: its saves so far are in the
//! itch app's prefix. Asked once, and only when there is something to lose.

use super::*;
use crate::model::{ItchHeld, LaunchSpec};
use crate::saves::find::GameInfo;
use crate::saves::worker::Job;
use crate::saves::worker::bring::{ItchSaves, Ways};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Played for less than this through the itch app: nothing to miss when no saves are found.
const PLAYED: u64 = 120;

#[derive(Default)]
pub struct ItchState {
    /// What a start waits for.
    pub ask: Option<Ask>,
    /// The program the player chose just now: kept once the game starts.
    program: Option<PathBuf>,
    /// The question is answered: the next launch of this game isn't asked about again.
    pass: Option<GameId>,
    /// The launch that just ended with an error, until its game is seen to be over.
    pub(crate) errored: Option<GameId>,
    /// The Windows games from itch started by this Lodestar, and how.
    started: HashMap<GameId, Started>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Started {
    /// By Play, with Proton as the scan found it.
    Proton,
    /// Without the itch app, but not just that: a tool of the game's, or a command of the player's own.
    Other,
    App,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: GameId,
    pub kind: AskKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskKind {
    /// Which of these programs is the game?
    Program(Vec<PathBuf>),
    /// Nothing to answer yet.
    Looking,
    Copying,
    Copy {
        files: usize,
        bytes: u64,
        /// A part of its progress is in the registry.
        registry: bool,
    },
    /// All its progress is in the registry.
    Registry,
    /// It was played, but no saves were found.
    Unknown,
    /// With Proton it ended with an error soon after it started.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    Program(PathBuf),
    Copy,
    /// Start with Proton as it is.
    Proton,
    App,
    Cancel,
}

impl AskKind {
    pub fn title(&self) -> &'static str {
        match self {
            AskKind::Program(_) => "Which program is the game?",
            AskKind::Looking => "Looking for its saves…",
            AskKind::Copying => "Copying its saves…",
            AskKind::Copy { .. } => "Bring your saves along?",
            AskKind::Registry | AskKind::Unknown => "Start it with Proton?",
            AskKind::Failed => "It didn't work with Proton",
        }
    }

    pub fn text(&self) -> String {
        const NEW: &str = "Lodestar now starts this game with Proton, in a Windows folder of its own.";
        match self {
            AskKind::Program(_) => "It has several. Lodestar remembers your choice.".into(),
            AskKind::Looking => "The game starts right after.".into(),
            AskKind::Copying => {
                "Proton makes the game's own Windows folder first. That can take a few minutes the first time.".into()
            }
            AskKind::Copy { files, bytes, registry } => {
                let n = if *files == 1 { "1 file".into() } else { format!("{files} files") };
                let part = if *registry {
                    " A part of its progress is in the Windows registry, which can't be copied."
                } else {
                    ""
                };
                format!(
                    "{NEW} Its saves so far ({n}, {}) are in the itch app's Windows folder. They stay there too.{part}",
                    crate::saves::size_label(*bytes)
                )
            }
            AskKind::Registry => format!(
                "{NEW} Its progress so far is in the itch app's Windows registry, which can't be copied. With Proton \
                 the game starts from the beginning."
            ),
            AskKind::Unknown => format!(
                "{NEW} You have played it with the itch app, but Lodestar can't tell where its saves are, so it can't \
                 copy them. With Proton the game may start from the beginning."
            ),
            AskKind::Failed => {
                "The game closed with an error soon after it started. The itch app may do better: the game \
                                then starts with that from now on, without the saves you made with Proton. You can \
                                change it back in Edit → Installation."
                    .into()
            }
        }
    }

    /// The answers there are, the recommended one first. (Closing the question starts nothing.)
    pub fn answers(&self) -> Vec<(Answer, String)> {
        let of = |v: &[(Answer, &str)]| v.iter().map(|(a, l)| (a.clone(), l.to_string())).collect();
        match self {
            AskKind::Program(all) => {
                let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let mut v: Vec<_> = all.iter().map(|p| (Answer::Program(p.clone()), name(p))).collect();
                v.push((Answer::App, "Use the itch app".into()));
                v
            }
            AskKind::Looking => of(&[(Answer::App, "Use the itch app")]),
            AskKind::Copying => vec![],
            AskKind::Failed => of(&[(Answer::App, "Use the itch app")]),
            AskKind::Copy { .. } => of(&[
                (Answer::Copy, "Copy saves and start"),
                (Answer::Proton, "Start without them"),
                (Answer::App, "Use the itch app"),
            ]),
            AskKind::Registry | AskKind::Unknown => {
                of(&[(Answer::App, "Stay with the itch app"), (Answer::Proton, "Start with Proton")])
            }
        }
    }
}

/// What to ask of a game played for `played` seconds through the itch app; None: nothing, it starts.
fn question(played: u64, s: &ItchSaves) -> Option<AskKind> {
    if s.already {
        return None;
    }
    if s.elsewhere {
        return Some(AskKind::Unknown);
    }
    if s.files > 0 {
        return Some(AskKind::Copy { files: s.files, bytes: s.bytes, registry: s.registry.is_some() });
    }
    if played <= PLAYED {
        return None;
    }
    match s.registry {
        Some(_) => Some(AskKind::Registry),
        None if s.beside => None,
        None => Some(AskKind::Unknown),
    }
}

/// How long `g` was played. itch counts anew when a game is installed again; the library doesn't.
fn played(g: &Game) -> u64 {
    g.itch_game().map_or(0, |i| i.played_secs).max(g.playtime_secs)
}

/// `g` as the itch app starts it.
pub(crate) fn by_app(g: &Game) -> Game {
    let mut g = g.clone();
    if let Some(i) = g.installs.iter().find(|i| i.via == Install::ITCH) {
        g.launch = Some(i.launch.clone());
        g.edits.launch_via = Some(Install::ITCH.into());
    }
    g
}

/// Said when `g`, which was moved to Proton, starts with the itch app again and the player didn't choose that for it.
pub(crate) fn back_with_app(g: &Game) -> Option<String> {
    let back = g.edits.itch.asked && g.edits.launch_via.is_none() && g.itch_game().is_some() && !g.itch_with_proton();
    back.then(|| {
        let name = g.display_name();
        format!("Starting {name} with the itch app. The saves you made with Proton stay with Proton.")
    })
}

/// `g` as a start that can't ask anything runs it: with the itch app until the question is answered.
pub(crate) fn unasked(g: &Game) -> Game {
    if asks(g) { by_app(g) } else { g.clone() }
}

/// Whether the first Play of `g` asks, or looks whether it has to.
fn asks(g: &Game) -> bool {
    !own_command(g)
        && (programs(g).is_some() || (g.itch_with_proton() && g.edits.launch_via.is_none() && !g.edits.itch.asked))
}

/// The programs to choose from before `g` can start with Proton.
fn programs(g: &Game) -> Option<&Vec<PathBuf>> {
    let itch = g.itch_game().filter(|i| i.held == Some(ItchHeld::Several) && !i.programs.is_empty())?;
    let app = g.edits.launch_via.as_deref() == Some(Install::ITCH);
    (!app && g.edits.itch.program.is_none()).then_some(&itch.programs)
}

/// `g` has a command of the player's own.
fn own_command(g: &Game) -> bool {
    g.launch_override.as_ref().and_then(|o| o.command.as_deref()).is_some_and(|c| !c.trim().is_empty())
}

impl AppState {
    /// `g` was started just now: by Play, or (`action`) one of its actions.
    pub(crate) fn itch_started(&mut self, g: &Game, action: bool) {
        if g.itch_game().is_none() {
            return;
        }
        let how = match g.itch_with_proton() {
            true if !action && !own_command(g) => Started::Proton,
            true => Started::Other,
            false => Started::App,
        };
        self.itch.started.insert(g.id, how);
        // (A tool of the game's makes the prefix too.)
        if how != Started::App {
            self.itch_keep_prefix(g.id);
        }
    }

    /// Whether the session of `id` that just ended is one the itch app doesn't know of. (The choice may have been
    /// changed while it ran.)
    pub(crate) fn itch_played_without_app(&self, id: GameId) -> bool {
        match self.itch.started.get(&id) {
            Some(how) => *how != Started::App,
            None => self.library.get(id).is_some_and(Game::itch_with_proton),
        }
    }

    /// Before a game starts: true when it may. Else the launch waits for a look at its saves, or an answer.
    pub(crate) fn itch_launch_gate(&mut self, id: GameId) -> bool {
        self.itch.errored.take_if(|e| *e == id);
        if self.itch.pass.take_if(|p| *p == id).is_some() {
            return true;
        }
        let Some(g) = self.library.get(id).filter(|g| asks(g)) else { return true };
        match &self.itch.ask {
            Some(a) if matches!(a.kind, AskKind::Copying) => {
                self.notify("Saves are still being copied. Try again in a moment.");
                return false;
            }
            Some(a) if a.id == id => return false,
            _ => {}
        }
        self.itch.program = None;
        match programs(g).cloned() {
            Some(all) => self.itch.ask = Some(Ask { id, kind: AskKind::Program(all) }),
            None => self.itch_look(id),
        }
        false
    }

    fn itch_look(&mut self, id: GameId) {
        let Some(g) = self.library.get(id) else { return };
        let prefix = self.itch_prefix(g);
        if let Some(why) = prefix.and_then(|p| crate::launch::itch::prefix_problem(&p, g.install_dir.as_deref())) {
            self.itch.ask = None;
            self.notify_error(why);
            return;
        }
        let fetch = played(g) > PLAYED;
        let ways = self.itch_ways(g);
        self.itch.ask = Some(Ask { id, kind: AskKind::Looking });
        self.saves_send(Job::ItchLook { ways, fetch });
    }

    /// The prefix `g` starts in with Proton.
    fn itch_prefix(&self, g: &Game) -> Option<PathBuf> {
        let own = g.installs.iter().find(|i| i.via == Install::PROTON)?;
        ItchProton::of(&g.edits.itch.over(&own.launch)).prefix
    }

    fn itch_ways(&self, g: &Game) -> Ways {
        let mut own = g.clone();
        own.edits.launch_via = Some(Install::PROTON.into());
        if let Some(i) = g.installs.iter().find(|i| i.via == Install::PROTON) {
            own.launch = Some(g.edits.itch.over(&i.launch));
        }
        let info = |g: &Game| GameInfo::of(g, &self.config.save_backups);
        Ways { games: Box::new([info(&by_app(g)), info(&own)]) }
    }

    /// The look at `id`'s saves is done.
    pub(crate) fn itch_looked(&mut self, id: GameId, found: ItchSaves) {
        if self.itch.ask != Some(Ask { id, kind: AskKind::Looking }) {
            return; // closed, or answered meanwhile
        }
        if found.unsettled {
            self.itch.ask = None;
            self.notify_error(
                "The game wasn't started: its saves can't be looked at now, or copying them was cut off before. Close \
                 other games and try again.",
            );
            return;
        }
        let played = self.library.get(id).map_or(0, played);
        match question(played, &found) {
            Some(kind) => self.itch.ask = Some(Ask { id, kind }),
            None => self.itch_start(id),
        }
    }

    /// `id`'s saves are being copied to the prefix it starts in from now on.
    pub(crate) fn itch_copying(&self, id: GameId) -> bool {
        self.itch.ask.as_ref().is_some_and(|a| a.id == id && a.kind == AskKind::Copying)
    }

    pub(crate) fn itch_copied(&mut self, id: GameId, result: Result<usize, String>) {
        if self.itch.ask != Some(Ask { id, kind: AskKind::Copying }) {
            return;
        }
        match result {
            Ok(n) => {
                log::info!("itch: {n} save files copied for game {id}");
                self.itch_start(id);
            }
            Err(why) => self.itch_not_copied(&why),
        }
    }

    fn itch_not_copied(&mut self, why: &str) {
        self.itch.ask = None;
        self.notify_error(format!(
            "The saves weren't copied: {why}. The game wasn't started. The itch app's folder is as it was."
        ));
    }

    /// The player's answer.
    pub fn itch_answer(&mut self, a: Answer) {
        let Some(ask) = self.itch.ask.take() else { return };
        let id = ask.id;
        match a {
            // (What is being copied goes on to the end.)
            _ if ask.kind == AskKind::Copying => self.itch.ask = Some(ask),
            Answer::Cancel => {}
            Answer::Program(p) => {
                self.itch.program = Some(p);
                self.itch_look(id);
            }
            Answer::Proton => self.itch_start(id),
            Answer::App => {
                let Some(g) = self.library.get(id) else { return };
                let mut e = g.edits.clone();
                e.launch_via = Some(Install::ITCH.into());
                if ask.kind == AskKind::Failed {
                    e.itch.failed = g.itch_game().map(|i| i.build.clone());
                }
                self.set_edits(id, e);
                self.launch(id);
            }
            Answer::Copy => {
                self.itch_keep_prefix(id);
                let Some(g) = self.library.get(id) else { return };
                let mut chosen = g.clone();
                chosen.edits.itch.program = self.itch.program.clone().or(chosen.edits.itch.program);
                match crate::launch::itch::command(&chosen) {
                    Err(why) => self.itch_not_copied(&format!("{why:#}")),
                    Ok(launch) => self.itch_copy(id, launch),
                }
            }
        }
    }

    fn itch_copy(&mut self, id: GameId, launch: LaunchSpec) {
        let Some(ways) = self.library.get(id).map(|g| self.itch_ways(g)) else { return };
        self.itch.ask = Some(Ask { id, kind: AskKind::Copying });
        self.saves_send(Job::ItchCopy { ways, launch });
    }

    /// A game is over. One from itch that ended with an error soon after it started with Proton: the itch app is
    /// offered. A player who went to that app before with this build and is back found that it didn't work either:
    /// then only that is said, until the game is updated.
    pub(crate) fn itch_ended(&mut self, id: GameId) {
        let how = self.itch.started.remove(&id);
        if self.itch.errored.take_if(|e| *e == id).is_none() || how != Some(Started::Proton) || self.itch.ask.is_some()
        {
            return;
        }
        let Some(g) = self.library.get(id).filter(|g| g.itch_with_proton()) else { return };
        let build = g.itch_game().map(|i| &i.build);
        if build.is_some() && g.edits.itch.failed.as_ref() == build {
            let name = g.display_name().to_string();
            self.notify_error(format!(
                "{name} closed with an error again. The itch app was tried too, so an update of the game may be needed."
            ));
            return;
        }
        self.itch.ask = Some(Ask { id, kind: AskKind::Failed });
    }

    /// Everything is answered: `id` starts with Proton, now and from now on.
    fn itch_start(&mut self, id: GameId) {
        self.itch.ask = None;
        let Some(g) = self.library.get(id) else { return };
        let mut e = g.edits.clone();
        e.itch.asked = true;
        if let Some(p) = self.itch.program.take() {
            e.itch.program = Some(p);
            e.launch_via = Some(Install::PROTON.into());
        }
        self.set_edits(id, e);
        self.itch.pass = Some(id);
        self.launch(id);
    }
}

/// `program`'s name in the game's folder, to tell two of the same name apart.
pub fn place_of(program: &Path, install_dir: Option<&Path>) -> String {
    install_dir.and_then(|d| program.strip_prefix(d).ok()).unwrap_or(program).display().to_string()
}

#[cfg(test)]
mod tests;
