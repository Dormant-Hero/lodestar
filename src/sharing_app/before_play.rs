//! Before a game starts: whether a paired PC has newer saves of it, for the PCs that saves go to and come from
//! without a click ([`super::by_itself`]). For anyone else a start is as it always was.
//!
//! The other PCs get a second to answer. The player can always go on without them, and a start that isn't wanted
//! any more starts nothing. How saves are got, compared and put in their place is [`super::saves`]'s.

use super::by_itself::{BY_ITSELF, Refused, There};
use super::saves::{Answered, By, Pair, Shown, Todo, Went};
use crate::app::AppState;
use crate::db::sharing::{News, PairedPc};
use crate::model::{GameId, LaunchSpec};
use crate::saves::received::No;
use crate::saves::received::note::State;
use crate::saves::size_label;
use crate::saves_app::can_back_up;
use crate::sharing::service::Not;
use crossbeam_channel::{Receiver, TryRecvError};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The other PCs answer within this, or the game starts.
const MOST: Duration = Duration::from_secs(1);
/// An answer that comes this fast isn't worth a word before it.
const AT_ONCE: Duration = Duration::from_millis(250);

type Said = Receiver<Result<Option<State>, Not>>;

/// A PC that is asked about its game `there`.
struct Asking {
    pc: i64,
    there: GameId,
    said: Said,
    /// It told of saves that weren't got yet, and that the player didn't go on without.
    heard: bool,
}

/// What one of them has that this PC hasn't.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Newer {
        pc: i64,
        there: GameId,
        state: Option<State>,
        before: bool,
    },
    Playing {
        pc: i64,
        there: GameId,
        no: No,
    },
    Away {
        pc: i64,
        there: GameId,
        why: Option<Refused>,
    },
    /// They are on their way already, or wait to be.
    Coming {
        pc: i64,
        there: GameId,
    },
    /// They came already, and it isn't certain whose are the newer ones.
    Open {
        pc: i64,
    },
}

/// What a start waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The other PCs' answers.
    Asking,
    /// `state`: which, if it said so just now. `before`: both had the same once.
    Newer {
        pc: i64,
        there: GameId,
        state: Option<State>,
        before: bool,
    },
    /// Its newest saves aren't written yet, or were just now.
    Playing {
        pc: i64,
        there: GameId,
        no: No,
    },
    /// It said it has newer ones, and can't be reached, or doesn't answer this any more.
    Away {
        pc: i64,
        there: GameId,
        why: Option<Refused>,
    },
    Getting {
        pc: i64,
    },
    /// Whose saves to use.
    Whose {
        pc: i64,
    },
    /// They couldn't be got.
    Not {
        pc: i64,
        why: String,
    },
}

struct Start {
    id: GameId,
    /// As Play was asked for.
    action: Option<usize>,
    spec: Option<LaunchSpec>,
    since: Instant,
    asking: Vec<Asking>,
    found: VecDeque<Found>,
    stage: Stage,
}

#[derive(Default)]
pub struct BeforePlay {
    start: Option<Start>,
    /// The question is answered: this start isn't asked about again.
    pass: Option<GameId>,
    /// Answers nobody waited for: (PC, game here, asked).
    late: Vec<(GameId, Asking)>,
    /// By PC and its game: the state the player went on without, which isn't asked about again until Lodestar closes.
    without: HashMap<(i64, GameId), String>,
}

/// The player's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Get them, then start.
    Get,
    /// Start with what is here.
    Play,
    /// Whose saves to use.
    Whose(Answered),
    /// Don't start.
    Cancel,
}

/// The question as both modes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub game: GameId,
    /// Which question it is: another one is asked anew.
    pub stage: u8,
    pub title: String,
    pub lines: Vec<String>,
    /// Nothing to decide yet.
    pub busy: bool,
    /// The recommended one first, if one is ([`Question::recommends`]).
    pub answers: Vec<(String, Answer)>,
}

impl Question {
    /// Not while it goes on by itself, nor whose saves to use.
    pub fn recommends(&self) -> bool {
        !self.busy && !matches!(self.answers.first(), Some((_, Answer::Whose(_))))
    }

    /// What a button does that is pressed once more than was meant: nothing is replaced by it that the player didn't
    /// choose, and no wait is cut short.
    pub fn first(&self) -> Answer {
        match self.answers.first() {
            Some((_, a)) if self.recommends() => a.clone(),
            Some(_) if !self.busy => Answer::Whose(Answered::Later),
            _ => Answer::Cancel,
        }
    }
}

impl BeforePlay {
    /// The game that is about to start, once its question is answered.
    pub(crate) fn passed(&mut self, id: GameId) -> bool {
        self.pass.take() == Some(id)
    }

    /// Sharing ends: a start that waits isn't made.
    pub(super) fn clear(&mut self) {
        *self = BeforePlay::default();
    }

    /// The start that waits is of `id`, and for its saves from `pc`.
    pub(super) fn waits(&self, pc: i64, id: GameId) -> bool {
        let of = |s: &Stage| matches!(s, Stage::Getting { pc: p } | Stage::Whose { pc: p } if *p == pc);
        self.start.as_ref().is_some_and(|s| s.id == id && of(&s.stage))
    }
}

impl AppState {
    /// Whether the game `id` can start now. False: it does by itself once its saves are looked after, unless the
    /// player says otherwise.
    pub(crate) fn newer_saves_gate(&mut self, id: GameId, action: Option<usize>, spec: Option<LaunchSpec>) -> bool {
        // (Another start replaces the one that waits.)
        self.drop_start();
        // (None would be put in their place now.)
        if self.went_ahead_of_saves() {
            return true;
        }
        let pcs = self.pcs_by_itself();
        if pcs.is_empty() || self.sharing.service.is_none() || self.launcher.active_games().contains(&id) {
            return true;
        }
        if !self.library.get(id).is_some_and(|g| can_back_up(g) && !g.hidden) {
            return true;
        }
        let mut start = Start {
            id,
            action,
            spec,
            since: Instant::now(),
            asking: vec![],
            found: VecDeque::new(),
            stage: Stage::Asking,
        };
        for pc in &pcs {
            self.ask_before_play(pc, &mut start);
        }
        if start.asking.is_empty() && start.found.is_empty() {
            return true;
        }
        self.sharing.before_play.start = Some(start);
        self.ctx().request_repaint_after(AT_ONCE);
        false
    }

    fn ask_before_play(&mut self, pc: &PairedPc, start: &mut Start) {
        if self.sharing.exchanges.asks_whose(pc.id, start.id) {
            start.found.push_back(Found::Open { pc: pc.id });
            return;
        }
        if let Some(there) = self.sharing.exchanges.coming_for(pc.id, start.id) {
            start.found.push_back(Found::Coming { pc: pc.id, there });
            return;
        }
        let Some(There { there, known, heard, connected, refused }) = self.shared_with(pc, start.id) else { return };
        let without = self.sharing.before_play.without.get(&(pc.id, there));
        let heard = heard.is_some_and(|digest| without != Some(&digest));
        match self.asker(pc.id).filter(|_| connected && refused.is_none()) {
            // (It sends another game's: it wouldn't answer in time.)
            Some(_) if heard && self.sharing.exchanges.sent_by(pc.id).is_some() => {
                start.found.push_back(self.told_of(start.id, pc.id, there));
            }
            Some(asker) => {
                let said = asker.newer(there, known);
                start.asking.push(Asking { pc: pc.id, there, said, heard });
            }
            None if heard => start.found.push_back(Found::Away { pc: pc.id, there, why: refused }),
            None => {}
        }
    }

    /// The PC `pc` told of newer saves, and doesn't say more now.
    fn told_of(&self, id: GameId, pc: i64, there: GameId) -> Found {
        let before = self.game_note(pc, id, there).is_some_and(|n| !n.apart);
        Found::Newer { pc, there, state: None, before }
    }

    /// Each frame while sharing is on.
    pub(super) fn poll_before_play(&mut self) {
        self.late_answers();
        let Some(mut start) = self.sharing.before_play.start.take() else { return };
        if self.library.get(start.id).is_none() {
            return;
        }
        if start.stage != Stage::Asking {
            // (Got anew by a click or an offer meanwhile, and that came to nothing: it doesn't wait for ever.)
            let ex = &self.sharing.exchanges;
            if let Stage::Getting { pc } | Stage::Whose { pc } = start.stage
                && !ex.may_come(pc, start.id)
            {
                let why = ex.why_none(pc, start.id).unwrap_or_else(|| "They aren't on their way any more.".into());
                start.stage = Stage::Not { pc, why };
                self.ctx().request_repaint();
            }
            self.sharing.before_play.start = Some(start);
            return;
        }
        let over = start.since.elapsed() >= MOST;
        for a in std::mem::take(&mut start.asking) {
            let (pc, there, heard) = (a.pc, a.there, a.heard);
            let said = match a.said.try_recv() {
                Err(TryRecvError::Empty) if !over => {
                    start.asking.push(a);
                    continue;
                }
                Err(TryRecvError::Empty) => {
                    self.sharing.before_play.late.push((start.id, a));
                    None
                }
                said => Some(said.unwrap_or(Err(Not::Connected))),
            };
            match said {
                Some(Ok(Some(state))) => start.found.extend(self.found(start.id, pc, there, state)),
                Some(Ok(None)) => self.drop_news(pc, there),
                Some(Err(Not::No(no @ (No::Running | No::JustChanged)))) => {
                    start.found.push_back(Found::Playing { pc, there, no });
                }
                // (It said it has some, and has gone since …)
                Some(Err(Not::Connected)) if heard => start.found.push_back(Found::Away { pc, there, why: None }),
                None if heard && self.asker(pc).is_none() => {
                    start.found.push_back(Found::Away { pc, there, why: None });
                }
                // (… or is busy.)
                None | Some(Err(Not::No(No::Busy | No::Failed))) if heard => {
                    start.found.push_back(self.told_of(start.id, pc, there));
                }
                // (Switched off there since it told of them.)
                Some(Err(not)) => {
                    let why = Refused::of(&not).filter(|_| heard);
                    start.found.extend(why.map(|_| Found::Away { pc, there, why }));
                }
                None => {}
            }
        }
        if start.asking.is_empty() {
            self.next_before_play(start);
            return;
        }
        let next = if start.since.elapsed() < AT_ONCE { AT_ONCE } else { MOST };
        self.ctx().request_repaint_after(next.saturating_sub(start.since.elapsed()));
        self.sharing.before_play.start = Some(start);
    }

    /// The PC `pc` has `state`, which isn't what this one knows. It is news from now on, whatever the player says.
    fn found(&mut self, id: GameId, pc: i64, there: GameId, state: State) -> Option<Found> {
        self.keep_found(pc, there, &state.digest);
        if self.sharing.before_play.without.get(&(pc, there)) == Some(&state.digest) {
            return None;
        }
        let before = self.game_note(pc, id, there).is_some_and(|n| !n.apart);
        Some(Found::Newer { pc, there, state: Some(state), before })
    }

    fn late_answers(&mut self) {
        for (id, a) in std::mem::take(&mut self.sharing.before_play.late) {
            match a.said.try_recv() {
                Err(TryRecvError::Empty) => self.sharing.before_play.late.push((id, a)),
                Ok(Ok(Some(state))) => {
                    let new = self.keep_found(a.pc, a.there, &state.digest);
                    if new && self.launcher.active_games().contains(&id) {
                        let (pc, name) = (self.pc_named(a.pc), self.name_of(id));
                        self.notify_long(format!("{pc} has newer saves of {name}. You are playing with this PC's."));
                    }
                }
                _ => {}
            }
        }
    }

    /// The next thing to look after, or the start itself.
    fn next_before_play(&mut self, mut start: Start) {
        let takes = |pc: i64| self.sharing.pcs.iter().any(|p| p.id == pc && p.takes);
        start.stage = match start.found.pop_front() {
            None => return self.start_now(start),
            Some(Found::Coming { pc, there }) => {
                self.get_before_play(start.id, pc, there);
                Stage::Getting { pc }
            }
            Some(Found::Newer { pc, there, .. }) if takes(pc) => {
                self.get_before_play(start.id, pc, there);
                Stage::Getting { pc }
            }
            Some(Found::Newer { pc, there, state, before }) => Stage::Newer { pc, there, state, before },
            Some(Found::Playing { pc, there, no }) => Stage::Playing { pc, there, no },
            Some(Found::Away { pc, there, why }) => Stage::Away { pc, there, why },
            Some(Found::Open { pc }) => Stage::Whose { pc },
        };
        self.sharing.before_play.start = Some(start);
        self.ctx().request_repaint();
    }

    fn get_before_play(&mut self, here: GameId, pc: i64, there: GameId) {
        // (Under way already, by a click or by itself: this start waits for that one.)
        if !self.sharing.exchanges.now_for_play(pc, here) {
            let pair = Pair { pc, here, there, one: false, by: By::Play, again: 0 };
            self.sharing.exchanges.add_first(Todo::Get(pair));
        }
    }

    fn start_now(&mut self, start: Start) {
        self.sharing.before_play.pass = Some(start.id);
        self.start_game_as(start.id, start.action, start.spec);
        self.sharing.before_play.pass = None;
    }

    /// Another start replaces the one that waits.
    pub(crate) fn replace_start(&mut self) {
        self.drop_start();
    }

    /// The start that waits isn't made. Saves that are being put in their place are, in full.
    fn drop_start(&mut self) -> Option<Start> {
        let start = self.sharing.before_play.start.take()?;
        self.sharing.exchanges.stop_for_play(start.id);
        Some(start)
    }

    /// Getting the saves for a start came to this.
    pub(super) fn got_before_play(&mut self, pc: i64, game: GameId, went: &Went) {
        let Some(mut start) = self.sharing.before_play.start.take_if(|s| s.id == game) else { return };
        match went {
            Went::Got | Went::InStep | Went::NothingNewer => return self.next_before_play(start),
            Went::Asked => start.stage = Stage::Whose { pc },
            Went::Not(why) => start.stage = Stage::Not { pc, why: why.clone() },
        }
        self.sharing.before_play.start = Some(start);
    }

    pub(crate) fn answer_before_play(&mut self, answer: &Answer) {
        let Some(start) = &self.sharing.before_play.start else { return };
        let (id, stage) = (start.id, start.stage.clone());
        // (Being put in their place: that ends in a moment, and then the game starts, unless it isn't to any more.)
        let swaps = match answer {
            Answer::Play => !self.sharing.exchanges.keep_from_swapping(id),
            _ => self.sharing.exchanges.taking_for(id).is_some(),
        };
        if swaps && *answer != Answer::Cancel {
            return;
        }
        match (answer, stage) {
            (Answer::Get, Stage::Newer { pc, there, .. }) => {
                self.get_before_play(id, pc, there);
                if let Some(s) = &mut self.sharing.before_play.start {
                    s.stage = Stage::Getting { pc };
                }
            }
            (Answer::Whose(a), Stage::Whose { pc }) => {
                if let Some(s) = &mut self.sharing.before_play.start {
                    s.stage = Stage::Getting { pc };
                }
                self.answer_saves(pc, id, a);
                // (Later: with this PC's, and it is asked again.)
                if *a == Answered::Later
                    && let Some(start) = self.drop_start()
                {
                    self.start_now(start);
                }
            }
            (Answer::Play, stage) => {
                self.go_without(&stage);
                let Some(mut start) = self.drop_start() else { return };
                let asking = std::mem::take(&mut start.asking);
                self.sharing.before_play.late.extend(asking.into_iter().map(|a| (id, a)));
                self.start_now(start);
            }
            (Answer::Cancel, _) => drop(self.drop_start()),
            _ => {}
        }
    }

    /// The same saves there aren't asked about before each start.
    fn go_without(&mut self, stage: &Stage) {
        let (pc, there) = match stage {
            Stage::Newer { pc, there, .. } | Stage::Away { pc, there, .. } => (*pc, *there),
            _ => return,
        };
        let news: Vec<News> = self.db.news(pc).unwrap_or_default();
        if let Some(n) = news.into_iter().find(|n| n.theirs == there) {
            self.sharing.before_play.without.insert((pc, there), n.digest);
        }
    }

    /// What the player is asked, or told, before a start. None: nothing waits.
    pub(crate) fn before_play_question(&self) -> Option<Question> {
        let start = self.sharing.before_play.start.as_ref()?;
        let (game, name) = (start.id, self.name_of(start.id));
        let on = |pc: &i64| self.pc_named(*pc);
        let play = |label: &str| (label.to_string(), Answer::Play);
        let not_now = || ("Not now".to_string(), Answer::Cancel);
        // (The question is gone when they are got anew, as when that PC offers them.)
        let stage = match &start.stage {
            Stage::Whose { pc } if self.whose_shown(*pc, game).is_none() => &Stage::Getting { pc: *pc },
            stage => stage,
        };
        let (stage, title, lines, busy, answers) = match stage {
            Stage::Asking => {
                if start.since.elapsed() < AT_ONCE {
                    return None;
                }
                let pcs: Vec<String> = start.asking.iter().map(|a| on(&a.pc)).collect();
                let line = format!("Asking {}.", pcs.join(" and "));
                (0, "Looking for newer saves…".into(), vec![line], true, vec![play("Play now")])
            }
            Stage::Newer { pc, state, before, .. } => {
                let pc = on(pc);
                let newer = if *before { "newer saves" } else { "saves" };
                let size = state.as_ref().map_or(String::new(), |s| {
                    let files = if s.files == 1 { "1 file".into() } else { format!("{} files", s.files) };
                    format!("{files}, {}. ", size_label(s.bytes))
                });
                let line = format!("{size}What is here is backed up first.");
                let get = ("Get them and play".to_string(), Answer::Get);
                (1, format!("{pc} has {newer} of {name}"), vec![line], false, vec![get, play("Play without them")])
            }
            Stage::Playing { pc, no, .. } => {
                let pc = on(pc);
                let (title, line) = if *no == No::Running {
                    (format!("{name} is open on {pc}"), format!("Close it there to go on here with {pc}'s saves."))
                } else {
                    (format!("{name} saved on {pc} just now"), "In a minute you can get those saves.".to_string())
                };
                (2, title, vec![line], false, vec![play("Play anyway"), not_now()])
            }
            Stage::Away { pc, why, .. } => {
                let pc = on(pc);
                let line = match why {
                    None => format!("{pc} can't be reached now. Turn it on and open Lodestar there to get them."),
                    Some(Refused::Off) => {
                        format!("{pc} doesn't share saves now. Look there in Settings, Share between PCs.")
                    }
                    Some(Refused::ByHand) => {
                        format!("Saves don't go \"{BY_ITSELF}\" on {pc}. You can still get them on the game's page.")
                    }
                    Some(Refused::Older) => {
                        format!("Lodestar on {pc} is an older one. You can still get them on the game's page.")
                    }
                };
                (3, format!("{pc} has newer saves of {name}"), vec![line], false, vec![play("Play anyway"), not_now()])
            }
            Stage::Getting { pc } => {
                let other = self.sharing.exchanges.sent_by(*pc).filter(|g| *g != game);
                let pc = on(pc);
                if self.sharing.exchanges.taking_for(game).is_some() {
                    let line = "The game starts right after.".to_string();
                    (4, "Putting the saves in their place…".into(), vec![line], true, vec![])
                } else {
                    let line = match self.sharing.exchanges.progress_of(game) {
                        Some((n, of)) => {
                            format!("{} of {}. The game starts right after.", size_label(n), size_label(of))
                        }
                        None => match other {
                            Some(g) => format!("Those of {} come first.", self.name_of(g)),
                            None => "The game starts right after.".into(),
                        },
                    };
                    (5, format!("Getting the saves from {pc}…"), vec![line], true, vec![play("Play now")])
                }
            }
            Stage::Whose { pc } => {
                let Shown { title, lines, answers } = self.whose_shown(*pc, game)?;
                let word = |(label, a): (String, Answered)| {
                    let label = if a == Answered::Later { "Play, decide later".to_string() } else { label };
                    (label, Answer::Whose(a))
                };
                (6, title, lines, false, answers.into_iter().map(word).collect())
            }
            Stage::Not { pc, why } => {
                let title = format!("Couldn't get the saves from {}", on(pc));
                (7, title, vec![why.clone()], false, vec![play("Play anyway"), not_now()])
            }
        };
        Some(Question { game, stage, title, lines, busy, answers })
    }
}

#[cfg(test)]
mod tests;
