//! "Sync with …": a look at a game's saves on both PCs, and what the player may do then. The look replaces nothing and
//! offers nothing. It gets the other PC's saves and compares them as getting them does, so who is ahead comes from
//! what both had when they were last the same, and an older Lodestar on the other PC is asked nothing new.

use super::*;
use crate::saves::store::when_in_text;

/// What a look at one game found. It is gone once the player closes it.
#[derive(Clone, Debug)]
pub struct Card {
    pub pc: i64,
    pub game: GameId,
    pub(super) found: Found,
}

#[derive(Clone, Debug)]
pub(super) enum Found {
    Both {
        there: GameId,
        came: Box<Came>,
        compared: Box<Compared>,
    },
    Same {
        here: Side,
        there: Side,
    },
    /// The other PC has none; so many files are here.
    NoneThere(usize),
}

/// What a look at all games found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    /// Those that are newer there (that PC's numbers), and those that are newer here.
    pub there: Vec<GameId>,
    pub here: Vec<GameId>,
    pub same: usize,
    /// The player keeps both PCs' as they are.
    pub apart: usize,
}

impl Sum {
    pub(super) fn games(&self) -> usize {
        self.there.len() + self.here.len() + self.same + self.apart
    }

    /// There is something a click may do for all of them.
    pub fn clear(&self) -> bool {
        !(self.there.is_empty() && self.here.is_empty())
    }

    /// What that click does.
    pub fn does(&self, pc: &str) -> String {
        match (self.there.len(), self.here.len()) {
            (n, 0) => format!("Get {n} from {pc}"),
            (0, n) => format!("Send {n} to {pc}"),
            (get, send) => format!("Get {get}, send {send}"),
        }
    }
}

/// Who has the latest saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ahead {
    Here,
    There,
    Same,
    /// Both went on.
    Both,
    /// Only the dates say so, or something speaks against it.
    SeemsHere,
    SeemsThere,
    Unknown,
}

impl Card {
    fn ahead(&self) -> Ahead {
        let Found::Both { came, compared: c, .. } = &self.found else {
            return if matches!(self.found, Found::NoneThere(n) if n > 0) { Ahead::Here } else { Ahead::Same };
        };
        let by_dates = match (c.here.newest, c.there.newest) {
            (Some(here), Some(there)) if here > there => Ahead::SeemsHere,
            (Some(here), Some(there)) if here == there => Ahead::Unknown,
            (_, Some(_)) => Ahead::SeemsThere,
            (Some(_), None) => Ahead::SeemsHere,
            (None, None) => Ahead::Unknown,
        };
        match &c.stand {
            Stand::Newer => Ahead::There,
            Stand::Equal | Stand::NothingNewer(false) => Ahead::Same,
            // (Which of them went on isn't known, only that the player kept both.)
            Stand::NothingNewer(true) if came.note.as_ref().is_some_and(|n| n.apart) => by_dates,
            Stand::NothingNewer(true) => Ahead::Here,
            Stand::Ask(d) if d.contains(&Doubt::BothChanged) => Ahead::Both,
            Stand::Ask(d) if d.contains(&Doubt::NeverInStep) => by_dates,
            Stand::Ask(_) => Ahead::SeemsThere,
        }
    }
}

/// How a game's saves stand with the player's other PCs, for the mark on its page while save backups are off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncMark {
    pub label: String,
    pub says: String,
    pub how: Marked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Marked {
    /// The player has something to do.
    Wants,
    /// Neither: nothing tells whether they are the same now.
    Plain,
    InStep,
}

/// What the player can do on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Get,
    Send,
    /// To the question that came up instead.
    Answer(Answered),
    /// It is still looked, or got.
    Stop,
    Close,
}

/// One PC's line: whose, when its saves last changed, and whether they are the latest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideShown {
    pub name: String,
    pub when: String,
    pub latest: bool,
}

/// The card as both modes show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardShown {
    pub title: String,
    pub sides: Vec<SideShown>,
    pub lines: Vec<String>,
    pub choices: Vec<(String, Choice)>,
    /// The sensible one of them, when there is one.
    pub main: Option<Choice>,
    /// Something is under way.
    pub works: bool,
}

/// What becomes of saves that are sent.
pub fn asks_there(pc: &str) -> String {
    format!("Sending asks on {pc} first, unless it always gets this PC's saves.")
}

fn when_line(s: &Side) -> String {
    if s.files == 0 {
        return "No saves yet".into();
    }
    let files = if s.files == 1 { "1 file".to_string() } else { format!("{} files", s.files) };
    let size = format!("{files}, {}", size_label(s.bytes));
    s.newest.map_or(size.clone(), |t| format!("Last changed {} · {size}", when_in_text(t)))
}

impl Exchanges {
    /// The card goes, and what came for it.
    pub(super) fn drop_card(&mut self, it: impl Fn(&Card) -> bool) {
        if let Some(Card { found: Found::Both { came, .. }, .. }) = self.card.take_if(|c| it(c)) {
            remove(&came);
        }
    }

    pub(super) fn show_card(&mut self, card: Card) {
        self.drop_card(|_| true);
        self.card = Some(card);
    }

    /// What the last look at all games found, once it is over.
    pub fn sum(&self, pc: i64) -> Option<&Sum> {
        self.sums.get(&pc).filter(|_| !self.busy(pc))
    }

    /// Games of the PC `pc` whose saves are only looked at now.
    pub(super) fn looks(&self, pc: i64) -> bool {
        self.now.as_ref().is_some_and(|(p, _)| p.pc == pc && p.by == By::Look)
    }
}

impl AppState {
    /// "Sync with …" on the game `game`: look at both PCs' saves.
    pub(crate) fn look_with(&mut self, pc: i64, game: GameId) {
        self.get_saves(pc, Which::Look(game));
    }

    /// The card of `game` with the PC `pc`: what was found, or how far it is.
    pub(crate) fn sync_card(&self, pc: i64, game: GameId) -> CardShown {
        let ex = &self.sharing.exchanges;
        let its = (pc, game);
        let name = self.pc_named(pc);
        if let Some(c) = ex.card.as_ref().filter(|c| (c.pc, c.game) == its) {
            return self.card_shown(c, &name);
        }
        let plain = |lines, choices, works| {
            let title = format!("Sync with {name}");
            CardShown { title, sides: vec![], lines, choices, main: None, works }
        };
        if let Some(o) = ex.open.iter().find(|o| (o.pc(), o.game()) == its) {
            let q = self.open_shown(o);
            let choices = q.answers.into_iter().map(|(l, a)| (l, Choice::Answer(a))).collect();
            return CardShown { title: q.title, lines: q.lines, ..plain(vec![], choices, false) };
        }
        let of = ex.reports.get(&pc).is_some_and(|r| r.of == Some(game));
        let pc_of = self.sharing.pcs.iter().find(|p| p.id == pc);
        let line = pc_of.filter(|_| of || ex.busy(pc)).and_then(|p| exchange_line(self, p)).map(|l| l.0);
        if ex.busy(pc) {
            return plain(line.into_iter().collect(), vec![("Stop".into(), Choice::Stop)], true);
        }
        let line = line.unwrap_or_else(|| "Nothing was changed.".into());
        plain(vec![line], vec![("Close".into(), Choice::Close)], false)
    }

    fn card_shown(&self, card: &Card, pc: &str) -> CardShown {
        let ahead = card.ahead();
        let sides = |here: String, there: String| {
            let of = |name: &str, when, latest| SideShown { name: name.into(), when, latest };
            vec![of("This PC", here, ahead == Ahead::Here), of(pc, there, ahead == Ahead::There)]
        };
        let (get, send) = ((format!("Get from {pc}"), Choice::Get), (format!("Send to {pc}"), Choice::Send));
        let (not_now, close) = (("Not now".to_string(), Choice::Close), ("Close".to_string(), Choice::Close));
        let asks = asks_there(pc);
        let none = "No saves yet".to_string();
        let (title, sides, lines, choices, main) = match &card.found {
            Found::NoneThere(0) => {
                ("Neither PC has saves of it yet".into(), sides(none.clone(), none), vec![], vec![close], None)
            }
            Found::NoneThere(n) => {
                let files = if *n == 1 { "1 file".into() } else { format!("{n} files") };
                let title = format!("{pc} has no saves of it yet");
                (title, sides(files, none), vec![asks], vec![send, not_now], Some(Choice::Send))
            }
            Found::Same { here, there } => {
                let title = "Both have the same saves".to_string();
                (title, sides(when_line(here), when_line(there)), vec![], vec![close], None)
            }
            Found::Both { compared: c, .. } => {
                let sides = sides(when_line(&c.here), when_line(&c.there));
                let title = match ahead {
                    Ahead::Here => "This PC has the latest saves".into(),
                    Ahead::There => format!("{pc} has the latest saves"),
                    Ahead::Same => "Both have the same saves".into(),
                    Ahead::Both => "Played on both since they were last the same".into(),
                    Ahead::SeemsHere => "This PC's saves seem newer".into(),
                    Ahead::SeemsThere => format!("{pc}'s saves seem newer"),
                    Ahead::Unknown => "Both PCs have saves of it".into(),
                };
                let mut lines = vec![];
                if let Stand::Ask(doubts) = &c.stand {
                    lines.extend(doubts.iter().filter_map(|d| doubt_line(*d, pc)));
                }
                if ahead == Ahead::Same {
                    (title, sides, lines, vec![close], None)
                } else {
                    let some_here = c.here.files > 0;
                    if some_here && !c.go.is_empty() {
                        lines.push(format!("With {pc}'s saves, these go from this PC: {}.", some_names(&c.go)));
                    }
                    if some_here {
                        lines.push(match ahead {
                            Ahead::Here => {
                                format!("Get from {pc} replaces this PC's newer saves. They are backed up first.")
                            }
                            _ => "This PC's saves are backed up before they are replaced.".into(),
                        });
                        if ahead == Ahead::There {
                            lines.push(format!(
                                "Send to {pc} replaces its newer saves. They are backed up there first."
                            ));
                        }
                        lines.push(asks);
                    }
                    let main = match ahead {
                        Ahead::Here => Some(Choice::Send),
                        Ahead::There => Some(Choice::Get),
                        _ => None,
                    };
                    let choices = [Some(get), some_here.then_some(send), Some(not_now)];
                    (title, sides, lines, choices.into_iter().flatten().collect(), main)
                }
            }
        };
        CardShown { title, sides, lines, choices, main, works: false }
    }

    /// The player's choice on the card.
    pub(crate) fn choose_on_card(&mut self, pc: i64, game: GameId, choice: &Choice) {
        match choice {
            Choice::Get => {
                let its = |c: &mut Card| (c.pc, c.game) == (pc, game);
                match self.sharing.exchanges.card.take_if(its) {
                    Some(Card { found: Found::Both { there, came, compared }, .. }) => {
                        let pair = Pair { pc, here: game, there, one: true, by: By::Click, again: 0 };
                        // (Nothing speaks against newer ones: then they are taken as without a question.)
                        let asked = compared.stand != Stand::Newer;
                        let ex = &mut self.sharing.exchanges;
                        ex.reports.insert(pc, Report { of: Some(game), ..Default::default() });
                        ex.todo.push_front(Todo::Take(pair, came, compared.shown, asked));
                    }
                    other => self.sharing.exchanges.card = other,
                }
            }
            Choice::Send => self.send_saves(pc, Some(game)),
            Choice::Answer(a) => self.answer_saves(pc, game, a),
            Choice::Stop => self.stop_getting_saves(pc),
            Choice::Close => self.sharing.exchanges.drop_card(|c| (c.pc, c.game) == (pc, game)),
        }
    }

    /// A PC that has told of newer saves of `game`.
    pub(crate) fn newer_on(&self, game: GameId) -> Option<i64> {
        let newer = |pc: &&PairedPc| self.by_itself_line(pc, game).is_some_and(|l| l.1);
        self.sharing.pcs.iter().find(newer).map(|p| p.id)
    }

    /// None: nothing is known of it yet. Of several PCs, the one that wants the player most. (From what the PCs have told
    /// each other: with "When I ask" that is only when both were last the same.)
    pub(crate) fn sync_mark(&self, game: GameId) -> Option<SyncMark> {
        let its = self.save_ref(game)?;
        let of = |pc: &PairedPc| {
            let name = &pc.name;
            let note = self.db.shared_game(pc.id, &its).ok().and_then(|s| s.note).filter(|n| !n.apart);
            let (label, how, says) = match (self.by_itself_line(pc, game), note) {
                (Some((says, true)), _) => (format!("Newer saves on {name}"), Marked::Wants, says),
                (Some((says, false)), Some(n)) if self.told_all(pc, game, &n) => {
                    (format!("In step with {name}"), Marked::InStep, says)
                }
                (Some((says, false)), _) => (format!("Not on {name} yet"), Marked::Plain, says),
                (None, Some(n)) => {
                    let says = format!("Both PCs had the same saves on {}.", when_in_text(n.at));
                    (format!("Synced with {name}"), Marked::Plain, says)
                }
                (None, None) => return None,
            };
            Some(SyncMark { label, says, how })
        };
        let pcs = self.sharing.pcs.iter().filter(|p| p.saves != SavesWith::Off);
        pcs.filter_map(of).min_by_key(|m| m.how)
    }

    /// The card is closed, however: a look that isn't over ends, and what is being got goes on.
    pub(crate) fn close_card(&mut self, pc: i64, game: GameId) {
        let ex = &self.sharing.exchanges;
        let looks = ex.looks(pc) || ex.listing.iter().any(|l| l.0 == pc && l.1 == Which::Look(game));
        if looks {
            self.sharing.exchanges.stop_getting(pc);
            self.sharing.exchanges.reports.remove(&pc);
        }
        self.sharing.exchanges.drop_card(|c| (c.pc, c.game) == (pc, game));
    }

    /// The one click for all games where it is clear who is ahead: the newer ones are got, then this PC's are offered.
    /// (Each is compared anew. Where it isn't clear any more it is asked.)
    pub(crate) fn sync_the_clear(&mut self, pc: i64) {
        let Some(sum) = self.sharing.exchanges.sum(pc).cloned().filter(Sum::clear) else { return };
        self.sharing.exchanges.sums.remove(&pc);
        if sum.there.is_empty() {
            return self.offer_saves(pc, sum.here);
        }
        // (The questions that are open stay.)
        self.get_saves(pc, Which::Offered(sum.there));
        if !sum.here.is_empty() {
            self.sharing.exchanges.then_send.push((pc, sum.here));
        }
    }

    /// … or not.
    pub(crate) fn leave_the_clear(&mut self, pc: i64) {
        self.sharing.exchanges.sums.remove(&pc);
    }

    pub(super) fn send_what_waits(&mut self) {
        let ex = &mut self.sharing.exchanges;
        let waiting = std::mem::take(&mut ex.then_send);
        let (wait, go): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(pc, _)| ex.busy(*pc));
        ex.then_send = wait;
        for (pc, games) in go {
            self.offer_saves(pc, games);
        }
    }

    /// Ask the PC `pc` to get this one's saves of `games`. What was got before is still said.
    fn offer_saves(&mut self, pc: i64, games: Vec<GameId>) {
        let before = self.sharing.exchanges.reports.remove(&pc);
        let name = self.pc_named(pc);
        let said = match self.asker(pc) {
            None => (not_line(&Not::Connected, &name), true),
            Some(asker) => {
                self.sharing.exchanges.offering.push((pc, asker.offer(games)));
                (format!("Asking {name}…"), false)
            }
        };
        self.sharing.exchanges.reports.insert(pc, Report { said: Some(said), ..before.unwrap_or_default() });
    }

    /// One game of a look is over: `found` for the card or the sum.
    pub(super) fn looked(&mut self, pair: &Pair, found: impl FnOnce(&mut Exchanges, &Pair)) {
        found(&mut self.sharing.exchanges, pair);
        let left = self.sharing.exchanges.todo.iter().filter(|t| t.pair().pc == pair.pc).count();
        self.sharing.exchanges.reports.entry(pair.pc).or_default().left = left;
    }

    /// The other PC's saves came for a look and are compared. That they are the same is noted on both, as after getting.
    pub(super) fn look_compared(&mut self, pair: Pair, came: Came, c: Compared) {
        let same = c.stand == Stand::Equal;
        let (there, shown) = (pair.there, c.shown.clone());
        if pair.one {
            let found = match c.stand {
                Stand::Equal | Stand::NothingNewer(false) => Found::Same { here: c.here, there: c.there },
                _ => Found::Both { there, came: Box::new(came.clone()), compared: Box::new(c) },
            };
            let keeps = matches!(found, Found::Both { .. });
            let card = Card { pc: pair.pc, game: pair.here, found };
            self.looked(&pair, |ex, _| ex.show_card(card));
            if keeps {
                return;
            }
        } else {
            let apart = came.note.as_ref().is_some_and(|n| n.apart);
            if matches!(c.stand, Stand::Ask(_)) {
                let (pc, game) = (pair.pc, pair.here);
                let open = Open::Whose { pc, game, there, came: Box::new(came), compared: Box::new(c) };
                self.sharing.exchanges.open.push(open);
                return self.went(&pair, Went::Asked);
            }
            self.looked(&pair, |ex, p| {
                let sum = ex.sums.entry(p.pc).or_default();
                match c.stand {
                    Stand::Newer => sum.there.push(p.there),
                    Stand::NothingNewer(true) if apart => sum.apart += 1,
                    Stand::NothingNewer(true) => sum.here.push(p.here),
                    _ => sum.same += 1,
                }
            });
        }
        if same {
            return self.take(pair, came, shown, false);
        }
        remove(&came);
    }

    /// The other PC's saves of a game are those of the note: whether this PC's went on from it.
    pub(super) fn look_here(&mut self, pair: &Pair, state: &State) {
        let Some(note) = self.game_note(pair.pc, pair.here, pair.there) else { return };
        let as_noted = by_itself::digest_of(&note) == state.digest;
        self.looked(pair, |ex, p| {
            let sum = ex.sums.entry(p.pc).or_default();
            match () {
                _ if note.apart => sum.apart += 1,
                _ if as_noted => sum.same += 1,
                _ => sum.here.push(p.here),
            }
        });
    }
}

/// What the look at all games found, in short.
pub(super) fn sum_line(ex: &Exchanges, pc: &PairedPc) -> Option<String> {
    let sum = ex.sums.get(&pc.id)?;
    let open: Vec<&Open> = ex.open.iter().filter(|o| o.pc() == pc.id).collect();
    let both = |o: &&&Open| matches!(o, Open::Whose { compared, .. } if matches!(&compared.stand, Stand::Ask(d) if d.contains(&Doubt::BothChanged)));
    let both = open.iter().filter(both).count();
    let not = ex.reports.get(&pc.id).map_or(0, |r| r.went.iter().filter(|w| matches!(w.2, Went::Not(_))).count());
    let parts = [
        (sum.there.len(), format!("newer on {}", pc.name)),
        (sum.here.len(), "newer here".into()),
        (both, "played on both".into()),
        (open.len() - both, "for you to look at".into()),
        (sum.apart, "kept apart".into()),
        (not, "not compared".into()),
    ];
    let parts: Vec<String> = parts.into_iter().filter(|p| p.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
    Some(if parts.is_empty() { "Both PCs have the same saves.".into() } else { format!("{}.", parts.join(", ")) })
}

#[cfg(test)]
mod tests;
