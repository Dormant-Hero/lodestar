//! Lutris numbers that change hands ([`crate::saves::number`]): what the player is asked about them, and
//! the folders kept for a game that was added again under another number.

use super::name_key;
use crate::app::AppState;
use crate::model::{Game, GameId};
use crate::saves::number::{Ask, Found, Holder, reuses};
use crate::saves::worker::Job;
use crate::saves::{GameRules, SavesConfig};

/// Whether what is under a game's Lutris number is its own: the question, or how it was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberAsk {
    /// The id what is asked about is under.
    pub of: String,
    /// The game that had the number.
    pub was: String,
    /// More games that did, whose backups are with its.
    pub others: Vec<String>,
    /// It has backups (else only folders or choices).
    pub backups: bool,
    pub same: bool,
    pub answered: bool,
}

/// The question's answers.
pub const NUMBER_SAME: &str = "They're this game's";
pub const NUMBER_OTHER: &str = "Another game";

impl NumberAsk {
    /// The question, or (answered) what holds now.
    pub fn text(&self) -> String {
        let what = if self.backups { "backups" } else { "save folders and choices" };
        let of = self.games();
        match (self.answered, self.same) {
            (false, _) => {
                format!("There are {what} of {of} under this game's number in Lutris. Are they this game's?")
            }
            (true, true) => format!("The {what} of {of} are this game's too, as you said."),
            (true, false) => {
                format!("The {what} of {of}, which had this game's number in Lutris, aren't this game's.")
            }
        }
    }

    /// The games it is about, as an answer is for all of them: `"One", "Two" and 2 others`.
    fn games(&self) -> String {
        let all: Vec<String> = std::iter::once(&self.was).chain(&self.others).map(|n| format!("\"{n}\"")).collect();
        match all.as_slice() {
            [one] => one.clone(),
            [first @ .., last] if all.len() <= 3 => format!("{} and {last}", first.join(", ")),
            _ => format!("{}, {} and {} others", all[0], all[1], all.len() - 2),
        }
    }
}

/// Backups that are held back until the player says whether they are of the game `id`, as the Save backups
/// page asks it beside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupsAsk {
    pub id: GameId,
    /// Its name.
    pub game: String,
    /// The id they are under, for [`AppState::answer_number`].
    pub of: String,
}

impl BackupsAsk {
    pub fn text(&self) -> String {
        format!("These were made under the number {} has in Lutris now. Are they its backups?", self.game)
    }

    /// The answers, and whether they are then its.
    pub fn answers(&self) -> [(String, bool); 2] {
        [(format!("They're {}'s", self.game), true), (NUMBER_OTHER.to_string(), false)]
    }
}

/// Something is still asked.
fn asks(h: &Holder) -> bool {
    h.asks.iter().any(|a| !a.answered)
}

impl AppState {
    /// The games whose Lutris number may be another's by what is kept under it, and the backup thread
    /// hasn't looked yet: nothing is shown or set as theirs until then.
    pub(super) fn open_numbers(&self) -> std::collections::HashSet<GameId> {
        let c = &self.config.save_backups;
        let all = self.saves.totals.iter().flat_map(|t| &t.all).filter_map(|bs| Some((bs.first()?.game.key(), bs)));
        let under: std::collections::HashMap<String, &Vec<crate::saves::store::Backup>> = all.collect();
        let used = self.saves_used();
        let open = |g: &&Game| {
            let Some(n) = c.unsettled(g).filter(|_| used) else { return false };
            let others = |bs: &&Vec<crate::saves::store::Backup>| {
                bs.iter().any(|b| name_key(b.launcher_name()) != name_key(&g.name))
            };
            let known = self.saves.numbers_known.contains(&(g.id, g.name.clone()));
            !known && (n.folders_of.is_some() || under.get(&c.key(g)).is_some_and(others))
        };
        self.library.games.iter().filter(open).map(|g| g.id).collect()
    }

    /// Whether the game's number isn't looked into yet; said when the player sets something for it.
    pub(super) fn number_waits(&mut self, id: GameId) -> bool {
        let open = self.saves.numbers_open.contains(&id);
        if open {
            self.notify_error("Lodestar is still looking for this game's backups. Try again in a moment.");
        }
        open
    }

    /// The questions about a game's Lutris number, or their answers: one for each game that left
    /// something there.
    pub fn number_asks(&self, id: GameId) -> Vec<NumberAsk> {
        let c = &self.config.save_backups;
        let g = self.library.get(id).filter(|_| self.saves_used());
        let Some((g, t)) = g.zip(self.saves.totals.as_ref()) else { return vec![] };
        let ask = |a: &Ask| {
            let key = format!("{}-{}", g.source.key(), a.of);
            let backups = t.per_game.get(&key).is_some_and(|(n, _)| *n > 0) || c.given_to(&key).is_some();
            let kept = c.own.contains_key(&key) || c.off.contains_key(&key) || c.games.contains_key(&key);
            let (of, was) = (a.of.clone(), a.was.clone());
            // All that a yes gives the game, but for its own.
            let own = c.key(g);
            let under = c.linked(&key).into_iter().filter(|k| *k != own).collect::<Vec<_>>();
            let backed = t.all.iter().filter(|bs| bs.first().is_some_and(|b| under.contains(&b.game.key())));
            let mut others: Vec<String> = vec![];
            for n in backed.flatten().map(|b| b.launcher_name()) {
                let new = |o: &String| name_key(o) != name_key(n);
                if new(&was) && others.iter().all(new) {
                    others.push(n.to_string());
                }
            }
            (backups || kept).then_some(NumberAsk { of, was, others, backups, same: a.same, answered: a.answered })
        };
        c.holder(g).into_iter().flat_map(|h| &h.asks).filter_map(ask).collect()
    }

    /// The first of them that isn't answered yet, else the first.
    pub fn number_ask(&self, id: GameId) -> Option<NumberAsk> {
        let mut asks = self.number_asks(id);
        let at = asks.iter().position(|a| !a.answered).unwrap_or(0);
        (at < asks.len()).then(|| asks.swap_remove(at))
    }

    /// The game that is asked whether the backups under `key` are its, while that isn't answered: until
    /// then they are no game's, also when a game of their name is in the library.
    pub fn asked_about(&self, key: &str) -> Option<BackupsAsk> {
        let c = &self.config.save_backups;
        let games = self.library.games.iter().filter(|g| c.holder(g).is_some_and(asks));
        let its = |g: &Game| {
            let under = |a: &NumberAsk| c.linked(&format!("{}-{}", g.source.key(), a.of)).iter().any(|k| k == key);
            let ask = self.number_asks(g.id).into_iter().find(|a| !a.answered && under(a))?;
            Some(BackupsAsk { id: g.id, game: g.display_name().to_string(), of: ask.of })
        };
        games.filter_map(its).next()
    }

    /// The player says whether what is under `of` (the game's Lutris number, or the id of another
    /// game that had it) is its own. Its backups, added folders and choices are then this game's
    /// too, or stay the other's: nothing is deleted.
    pub fn answer_number(&mut self, id: GameId, of: &str, same: bool) {
        let Some(g) = self.library.get(id) else { return };
        let c = &mut self.config.save_backups;
        let key = c.key(g);
        let Some(its_id) = c.holder(g).map(|h| h.id.clone()) else { return };
        let h = c.numbers.get_mut(&SavesConfig::number_key(g));
        let h = h.and_then(|v| v.iter_mut().find(|h| h.id == its_id));
        let Some(a) = h.and_then(|h| h.asks.iter_mut().find(|a| a.of == of)) else { return };
        let before = std::mem::replace(&mut a.same, same);
        a.answered = true;
        let gave = if before == same { vec![] } else { std::mem::take(&mut a.gave) };
        let mut gives = vec![];
        // What the other game left.
        let number = format!("{}-{of}", g.source.key());
        if before != same {
            for all in [&mut c.own, &mut c.off] {
                let theirs = all.get(&number).cloned().unwrap_or_default();
                let mut its = all.remove(&key).unwrap_or_default();
                if same {
                    let new: Vec<_> = theirs.into_iter().filter(|p| !its.contains(p)).collect();
                    gives.extend(new.iter().cloned());
                    its.extend(new);
                } else {
                    // (One it had itself stays.)
                    its.retain(|p| !gave.contains(p));
                }
                if !its.is_empty() {
                    all.insert(key.clone(), its);
                }
            }
            c.name_folders(g);
            let h = c.numbers.values_mut().flatten().find(|h| h.id == its_id);
            if let Some(a) = h.and_then(|h| h.asks.iter_mut().find(|a| a.of == of)) {
                a.gave = gives;
            }
            let theirs = c.games.get(&number).cloned().unwrap_or_default();
            let its = c.games.get(&key).cloned().unwrap_or_default();
            if same && its.is_empty() && !theirs.is_empty() {
                c.set_game_rules(&key, GameRules { name: g.name.clone(), ..theirs });
            } else if !same && !its.is_empty() && (&its.when, &its.keep) == (&theirs.when, &theirs.keep) {
                c.set_game_rules(&key, Default::default());
            }
        }
        self.save_config();
        self.name_backups();
        self.look_again(id);
    }

    /// The backup thread found what a game's number holds ([`crate::saves::number::settle`]).
    pub(super) fn number_settled(&mut self, id: GameId, found: Option<Found>) {
        let Some(g) = self.library.get(id) else { return };
        self.saves.numbers_known.insert((id, g.name.clone()));
        self.saves.numbers_open.remove(&id);
        let Some(found) = found else { return };
        // Some of its backups were listed as the other game's.
        let listed_anew = matches!(&found, Found::Holder(h, _) if !h.names.is_empty());
        let mut own_id = None;
        let c = &mut self.config.save_backups;
        match found {
            Found::Same => {
                c.name_folders(g);
                let key = c.key(g);
                if let Some(r) = c.games.get_mut(&key) {
                    r.name = g.name.clone();
                }
                c.given.values_mut().filter(|b| b.to == key).for_each(|b| b.name = g.name.clone());
            }
            // (Renamed since it was asked: it is looked into again.)
            Found::Holder(h, _) if name_key(&h.name) != name_key(&g.name) || c.holder(g).is_some() => return,
            Found::Holder(mut h, rest) => {
                let was = h.asks.iter().find(|a| a.of == g.source_id).map(|a| a.was.clone()).unwrap_or_default();
                let number = SavesConfig::number_key(g);
                let all = c.numbers.entry(number.clone()).or_default();
                // (Not for one that had an id of its own: that has what it set last.)
                let before = all.iter().position(|o| o.id == h.id).map(|i| all.remove(i));
                let new = before.is_none();
                before.into_iter().for_each(|o| h.keep_answers(o));
                let renamed = self.saves.renamed.contains(&id);
                let last = self.library.games.iter().chain(&self.excl.games).map(|g| g.added).max();
                for a in h.asks.iter_mut().filter(|a| !a.answered) {
                    a.since = a.since.max(last.unwrap_or_default());
                    a.renamed |= renamed;
                }
                all.push(h);
                // What was set for this game under the number goes with it to its own id.
                let key = c.key(g);
                if !new {
                    // Nothing to move.
                } else if c.names.get(&number).is_some_and(|n| name_key(n) == name_key(&g.name)) {
                    c.move_folders(&number, &key, &g.name);
                } else if !c.names.contains_key(&number) {
                    // From before their names were kept: only what is surely this game's goes with it.
                    let own = c.own.remove(&number).unwrap_or_default();
                    let (its, left): (Vec<_>, Vec<_>) = own.into_iter().partition(|p| rest.its.contains(p));
                    for (key, folders) in [(&key, its), (&number, left)].into_iter().filter(|(_, v)| !v.is_empty()) {
                        let v = c.own.entry(key.clone()).or_default();
                        v.extend(folders.into_iter().filter(|p| !v.contains(p)).collect::<Vec<_>>());
                    }
                    let left = c.own.contains_key(&number) || c.off.contains_key(&number);
                    if left && rest.others && !was.is_empty() {
                        c.names.insert(number.clone(), was);
                    }
                }
                c.name_folders(g);
                let its = |r: &&GameRules| new && name_key(&r.name) == name_key(&g.name);
                if let Some(r) = c.games.get(&number).filter(its).filter(|_| !c.games.contains_key(&key)).cloned() {
                    c.set_game_rules(&number, Default::default());
                    c.set_game_rules(&key, r);
                }
                own_id = Some((number, key));
            }
        }
        if let Some((number, key)) = own_id {
            self.missed_as(&number, key);
        }
        self.saves.numbers_new.push(id);
        self.saves.numbers_recount |= listed_anew;
    }

    /// Keep what was found about games' numbers: once for all found together, as Lutris's whole
    /// library may have got other numbers.
    pub(super) fn numbers_noted(&mut self) {
        let new = std::mem::take(&mut self.saves.numbers_new);
        if new.is_empty() {
            return;
        }
        self.answer_anothers();
        self.save_config();
        self.name_backups();
        if std::mem::take(&mut self.saves.numbers_recount) {
            self.count_saves();
        }
        new.into_iter().for_each(|id| self.look_again(id));
    }

    /// The games' names changed in Lutris, or another game got their number (which it is can't be told):
    /// remember it, for [`answer_anothers`](Self::answer_anothers). Before the library is replaced.
    pub(crate) fn note_renamed(&mut self, games: &[Game]) {
        let before = self.library.games.iter().chain(&self.excl.games);
        let was: std::collections::HashMap<GameId, &str> =
            before.filter(|g| reuses(g.source)).map(|g| (g.id, g.name.as_str())).collect();
        let changed = |g: &&Game| was.get(&g.id).is_some_and(|n| name_key(n) != name_key(&g.name));
        let ids: Vec<GameId> = games.iter().filter(changed).map(|g| g.id).collect();
        self.saves.renamed.extend(ids);
    }

    /// The backups and folders a game of the library is still asked about, by key: until then they
    /// are nobody else's.
    pub(super) fn undecided(&self) -> std::collections::HashSet<String> {
        let c = &self.config.save_backups;
        let mut v = std::collections::HashSet::new();
        for g in self.library.games.iter().filter(|_| !c.numbers.is_empty()) {
            for a in c.holder(g).into_iter().flat_map(|h| &h.asks).filter(|a| !a.answered) {
                v.extend(c.linked(&format!("{}-{}", g.source.key(), a.of)));
            }
        }
        v
    }

    /// What is asked about and is, by its backups, of other games of the library needs no question:
    /// they find those by name. Only when the game asked about can't be the one those were made for,
    /// renamed since. The answer can still be changed. Whether there was any.
    pub(super) fn answer_anothers(&mut self) -> bool {
        let c = &self.config.save_backups;
        let Some(t) = self.saves.totals.as_ref().filter(|_| c.numbers.values().flatten().any(asks)) else {
            return false;
        };
        let mut named: std::collections::HashMap<String, Vec<&Game>> = Default::default();
        for g in &self.library.games {
            for n in super::game_names(c, g) {
                named.entry(n).or_default().push(g);
            }
        }
        let under: std::collections::HashMap<String, &Vec<crate::saves::store::Backup>> =
            t.all.iter().filter_map(|bs| Some((bs.first()?.game.key(), bs))).collect();
        // Whether the backup is of one other game, by its launcher's name, else by the list's.
        let of_one = |b: &crate::saves::store::Backup, g: &Game| {
            let all = |n: &str| named.get(&name_key(n)).filter(|v| !v.is_empty());
            let all = all(b.launcher_name()).or_else(|| all(&b.list))?;
            // (From another launcher only when this one has none.)
            let same = all.iter().filter(|o| o.source == g.source).count();
            let one = if same > 0 { same == 1 } else { all.len() == 1 };
            let one = all.iter().find(|o| same == 0 || o.source == g.source).filter(|_| one);
            one.copied().filter(|_| all.iter().all(|o| o.id != g.id))
        };
        // Its own backups are under another number: Lutris numbered the games anew.
        let elsewhere = |g: &Game| {
            let number = SavesConfig::number_key(g);
            let own = format!("{number}-");
            let its = |b: &crate::saves::store::Backup| {
                let key = b.game.key();
                b.game.source == g.source.key()
                    && name_key(b.launcher_name()) == name_key(&g.name)
                    && key != number
                    && !key.starts_with(&own)
            };
            let named = named.get(&name_key(&g.name));
            named.is_some_and(|v| v.iter().filter(|o| o.source == g.source).count() == 1)
                && t.all.iter().flatten().any(its)
        };
        let mut found: Vec<(String, String)> = vec![];
        for g in self.library.games.iter().filter(|g| reuses(g.source)) {
            let Some(h) = c.holder(g).filter(|h| asks(h)) else { continue };
            for a in h.asks.iter().filter(|a| !a.answered) {
                let bs = under.get(&format!("{}-{}", g.source.key(), a.of));
                // (Its own are filed under its own id, once they are listed anew.)
                let theirs = |b: &&crate::saves::store::Backup| name_key(b.launcher_name()) != name_key(&g.name);
                let mut bs = bs.into_iter().flat_map(|bs| bs.iter()).filter(theirs).peekable();
                // The game came into the library after they were made (a new computer), or the other one did
                // after this was asked (as it was added to Lutris again).
                let new = |b: &crate::saves::store::Backup, o: &Game| {
                    !a.renamed && g.added > b.created || o.source == g.source && o.added > b.created.max(a.since)
                };
                let numbered_anew = elsewhere(g);
                let theirs = |b| of_one(b, g).is_some_and(|o| numbered_anew || new(b, o));
                if bs.peek().is_some() && bs.all(theirs) {
                    found.push((h.id.clone(), a.of.clone()));
                }
            }
        }
        for h in self.config.save_backups.numbers.values_mut().flatten() {
            for a in h.asks.iter_mut().filter(|a| found.iter().any(|(id, of)| *id == h.id && *of == a.of)) {
                a.answered = true;
            }
        }
        !found.is_empty()
    }

    /// A backup folder of several games of the library, none of which has its number any more (all
    /// were added again): each gets those made under its name, not the whole folder.
    fn part_shared_folders(&mut self) {
        let Some(t) = self.saves.totals.as_ref() else { return };
        let (owned, c) = (self.library_keys(), &self.config.save_backups);
        let mut new: Vec<(String, Holder)> = vec![];
        for bs in &t.all {
            let Some(b) = bs.first().filter(|b| b.game.source == crate::model::Source::Lutris.key()) else { continue };
            let key = b.game.key();
            if owned.contains(&key) {
                continue;
            }
            let mut names: Vec<String> = bs.iter().map(|b| name_key(b.launcher_name())).collect();
            names.sort();
            names.dedup();
            let game = |n: &String| {
                let mut all = self.library.games.iter().filter(|g| reuses(g.source) && name_key(&g.name) == *n);
                all.next().filter(|_| all.next().is_none())
            };
            let games: Vec<&Game> = names.iter().filter(|_| names.len() > 1).filter_map(game).collect();
            for g in games.iter().filter(|_| games.len() > 1) {
                let h = Holder { name: g.name.clone(), id: c.id_of(g).to_string(), ..Holder::default() };
                if !c.numbers.get(&key).is_some_and(|v| v.contains(&h)) {
                    new.push((key.clone(), h));
                }
            }
        }
        if new.is_empty() {
            return;
        }
        for (key, h) in new {
            self.config.save_backups.numbers.entry(key).or_default().push(h);
        }
        self.save_config();
        self.count_saves();
    }

    /// What was looked into for a game's earlier name is looked into again if it gets that name back.
    pub(super) fn forget_old_names(&mut self) {
        let now: std::collections::HashSet<(GameId, &str)> =
            self.library.games.iter().map(|g| (g.id, g.name.as_str())).collect();
        self.saves.numbers_checked.retain(|(id, name)| now.contains(&(*id, name.as_str())));
        self.saves.numbers_known.retain(|(id, name)| now.contains(&(*id, name.as_str())));
    }

    /// Ask the backup thread about the games whose number may have been another's: what is kept
    /// under it has another name. Each once, so the question is there before anything is backed up.
    pub(super) fn check_numbers(&mut self) {
        self.part_shared_folders();
        let c = &self.config.save_backups;
        let Some(t) = self.saves.totals.as_ref().filter(|_| self.saves_used()) else { return };
        let mut named: std::collections::HashMap<String, Vec<String>> = Default::default();
        for bs in &t.all {
            let Some(b) = bs.first().filter(|b| b.game.source == crate::model::Source::Lutris.key()) else { continue };
            let names = bs.iter().map(|b| name_key(b.launcher_name()));
            named.entry(b.game.key()).or_default().extend(names);
        }
        let asks = |g: &&Game| {
            c.unsettled(g).is_some_and(|n| {
                let other = named.get(&c.key(g)).is_some_and(|v| v.iter().any(|n| *n != name_key(&g.name)));
                n.folders_of.is_some() || n.unnamed || other || !n.others.is_empty() || n.before != Default::default()
            }) && !self.saves.numbers_checked.contains(&(g.id, g.name.clone()))
        };
        let games: Vec<&Game> = self.library.games.iter().filter(asks).collect();
        if games.is_empty() {
            return;
        }
        let checked: Vec<_> = games.iter().map(|g| (g.id, g.name.clone())).collect();
        let games = games.into_iter().map(|g| self.game_info(g)).collect();
        self.saves.numbers_checked.extend(checked);
        self.saves_send(Job::Numbers { games });
    }

    /// Added and left-out folders kept under a number no game has any more go to the one game of
    /// that name (removed from Lutris and added again). Those from before their names were kept
    /// wait until it is known whose they are ([`number_settled`](Self::number_settled)).
    pub(super) fn follow_folders(&mut self) {
        let c = &self.config.save_backups;
        if c.own.is_empty() && c.off.is_empty() {
            return;
        }
        let has = |c: &SavesConfig, key: &str| c.own.contains_key(key) || c.off.contains_key(key);
        let games = || self.library.games.iter().chain(&self.excl.games);
        let mut new = c.clone();
        let mut owned: std::collections::HashSet<String> = games().flat_map(|g| c.linked(&c.key(g))).collect();
        // (Nor what a game is asked about: it may be that one's.)
        owned.extend(self.undecided());
        for (key, name) in c.names.iter().filter(|(k, _)| !owned.contains(*k) && has(c, k)) {
            // (Of a game that had several ids, what it had last, by any of its names.)
            if c.last_linked(key) != *key && has(c, &c.last_linked(key)) {
                continue;
            }
            let of: Vec<String> =
                c.linked(key).iter().filter_map(|k| c.names.get(k)).flat_map(|n| c.one_by_name(n)).collect();
            let mut same = games().filter(|g| of.contains(&name_key(&g.name)));
            let (Some(g), None) = (same.next(), same.next()) else { continue };
            let its = c.key(g);
            if name_key(name).is_empty() || !reuses(g.source) || has(&new, &its) {
                continue;
            }
            new.move_folders(key, &its, &g.name);
            // (What it had under its other ids is in those already, or was taken out since.)
            for k in c.linked(key).iter().filter(|k| *k != key) {
                new.own.remove(k);
                new.off.remove(k);
                new.names.remove(k);
            }
        }
        if new != *c {
            self.config.save_backups = new;
            self.save_config();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::settle;
    use super::*;
    use crate::model::{ScannedGame, Source};
    use std::path::{Path, PathBuf};

    fn library(st: &mut AppState, games: &[(&str, &str)]) {
        let games: Vec<ScannedGame> =
            games.iter().map(|(id, name)| ScannedGame::new(Source::Lutris, *id, *name)).collect();
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&games, &[Source::Lutris]).unwrap();
        st.reload_library();
        settle(st);
    }

    /// The game was added to the library a while after all the rest.
    fn added_later(st: &mut AppState, name: &str) {
        let db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.set_added(id(st, name), crate::model::now_unix() + 1000).unwrap();
        st.reload_library();
        settle(st);
    }

    fn id(st: &AppState, name: &str) -> GameId {
        st.library.games.iter().find(|g| g.name == name).unwrap().id
    }

    fn saves(st: &AppState, dir: &str, text: &[u8]) -> PathBuf {
        let d = st.paths.home.join("saves").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("slot.sav"), text).unwrap();
        d
    }

    fn back_up(st: &mut AppState, game: GameId) {
        st.back_up_game_saves(game);
        settle(st);
        st.count_saves();
        settle(st);
    }

    /// "Made-up Quest" had the number 12, with an added folder and one backup; then "Another Quest"
    /// got the number.
    fn number_reused(dir: &Path) -> (AppState, GameId, PathBuf) {
        number_reused_since(dir, false)
    }

    /// … (`old`: with the settings as 0.18.23 leaves them).
    fn number_reused_since(dir: &Path, old: bool) -> (AppState, GameId, PathBuf) {
        let mut st = AppState::for_test(dir);
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.join("backups")));
        library(&mut st, &[("12", "Made-up Quest")]);
        let folder = saves(&st, "quest", b"quest one");
        let quest = id(&st, "Made-up Quest");
        st.add_own_save_folder(quest, folder.clone());
        back_up(&mut st, quest);
        assert_eq!(st.backups_of(quest).len(), 1);
        if old {
            st.config.save_backups.names.clear();
        }
        library(&mut st, &[("12", "Another Quest")]);
        let other = id(&st, "Another Quest");
        (st, other, folder)
    }

    /// Played while the backup folder was away, so whose its number is couldn't be told: it still is caught
    /// up on once the folder is back and the game has an id of its own.
    #[test]
    fn a_missed_backup_follows_the_game_to_its_own_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.saves.started = true;
        st.config.save_backups.enabled = true;
        let folder = crate::test_support::made(dir.path().join("backups"));
        st.config.save_backups.folder = Some(folder.clone());
        library(&mut st, &[("12", "Made-up Quest")]);
        let (quest, its) = (id(&st, "Made-up Quest"), saves(&st, "quest", b"quest one"));
        st.add_own_save_folder(quest, its);
        back_up(&mut st, quest);
        std::fs::rename(&folder, dir.path().join("away")).unwrap();
        st.count_saves();
        settle(&mut st);
        library(&mut st, &[("12", "Another Quest")]);
        let other = id(&st, "Another Quest");
        let number = |st: &AppState| st.config.save_backups.key(st.library.get(other).unwrap());
        st.saves_after_play(other);
        settle(&mut st);
        assert_eq!(number(&st), "lutris-12");
        std::fs::rename(dir.path().join("away"), &folder).unwrap();
        st.count_saves();
        settle(&mut st);
        assert_ne!(number(&st), "lutris-12");
        let its = saves(&st, "another", b"another one");
        st.add_own_save_folder(other, its);
        settle(&mut st);
        assert!(st.backups_of(other).is_empty());
        st.saves.timer.at = Some(std::time::Instant::now());
        st.poll_saves();
        settle(&mut st);
        assert_eq!(st.backups_of(other).len(), 1);
    }

    #[test]
    fn a_reused_number_is_asked_about_and_gives_nothing_away() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, quest_folder) = number_reused(dir.path());
        let ask = st.number_ask(other).expect("asked before anything is backed up");
        assert_eq!((ask.was.as_str(), ask.backups, ask.answered), ("Made-up Quest", true, false));
        assert!(st.backups_of(other).is_empty() && st.latest_backup(other).is_none());
        assert!(st.own_save_folders(other).is_empty());
        let g = st.library.get(other).unwrap().clone();
        assert_eq!(super::super::mark_of(&st.saves, &st.config.save_backups, &g), None);
        let listed = st.backed_up_games();
        assert_eq!(listed.iter().map(|b| (b.id, b.name.as_str())).collect::<Vec<_>>(), [(None, "Made-up Quest")]);

        // Not restored for it either, whatever asked for it.
        let theirs = listed[0].backups[0].path.clone();
        std::fs::write(quest_folder.join("slot.sav"), b"later").unwrap();
        st.restore_saves(other, theirs);
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Err(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(quest_folder.join("slot.sav")).unwrap(), b"later");

        // Backed up on its own; the limits never take the other game's backups for its.
        st.config.save_backups.set_keep_rule(crate::saves::rules::Keep::Last(1));
        let folder = saves(&st, "another", b"another one");
        st.add_own_save_folder(other, folder.clone());
        back_up(&mut st, other);
        std::fs::write(folder.join("slot.sav"), b"another two!").unwrap();
        back_up(&mut st, other);
        assert_eq!(st.backups_of(other).len(), 1);
        assert_eq!(st.saves.totals.as_ref().unwrap().backups, 2);

        // The same game after all: both games' backups and folders, and back again.
        st.answer_number(other, "12", true);
        settle(&mut st);
        assert_eq!(st.backups_of(other).len(), 2);
        assert_eq!(st.own_save_folders(other), [folder.clone(), quest_folder.clone()]);
        assert_eq!(st.backed_up_games().len(), 1);
        assert!(st.number_ask(other).is_some_and(|a| a.answered && a.same));
        st.answer_number(other, "12", false);
        settle(&mut st);
        assert_eq!(st.backups_of(other).len(), 1);
        assert_eq!(st.own_save_folders(other), [folder]);
        assert!(st.number_ask(other).is_some_and(|a| a.answered && !a.same));

        // The first game added again: its backup and its folder are there.
        library(&mut st, &[("12", "Another Quest"), ("30", "Made-up Quest")]);
        let quest = id(&st, "Made-up Quest");
        assert_eq!(st.backups_of(quest).len(), 1);
        assert_eq!(st.own_save_folders(quest), [quest_folder]);
        assert_eq!(st.backups_of(other).len(), 1);
    }

    /// Backups another game is asked about are nobody's, though their own game is in the library too: the
    /// Save backups page asks beside them, and either answer gives them to the right one. (A second computer
    /// whose library is older than the backup.)
    #[test]
    fn backups_held_back_say_whose_they_may_be() {
        for same in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            st.config.save_backups.enabled = true;
            st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
            library(&mut st, &[("12", "Another Quest"), ("30", "Made-up Quest")]);
            let (other, quest) = (id(&st, "Another Quest"), id(&st, "Made-up Quest"));
            for game in [other, quest] {
                crate::db::Db::open(&st.paths.db_file()).unwrap().set_added(game, 1_600_000_000).unwrap();
            }
            st.reload_library();
            let root = saves(&st, "quest", b"one");
            old_backup(&st, "12", "Made-up Quest", &root, 1_700_000_000);
            st.count_saves();
            for _ in 0..3 {
                settle(&mut st);
            }
            let listed = st.backed_up_games();
            let [e] = listed.as_slice() else { panic!("{listed:?}") };
            assert_eq!(e.id, None);
            let ask = st.asked_about(&e.key).expect("asked beside them");
            assert_eq!((ask.id, ask.game.as_str(), ask.of.as_str()), (other, "Another Quest", "12"));
            st.answer_number(ask.id, &ask.of, same);
            settle(&mut st);
            let listed = st.backed_up_games();
            assert_eq!(listed.iter().map(|e| e.id).collect::<Vec<_>>(), [Some(if same { other } else { quest })]);
            assert!(listed.iter().all(|e| st.asked_about(&e.key).is_none()));
        }
    }

    /// Backups the player gave to a game go with it, not with its number: held back and asked about when
    /// another game has that, though nothing else was kept under it.
    #[test]
    fn given_backups_do_not_follow_a_reused_number() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        library(&mut st, &[("12", "Made-up Quest")]);
        let root = saves(&st, "old", b"old");
        old_backup(&st, "99", "Old Quest", &root, 1_700_000_000);
        let given = crate::saves::Given { to: "lutris-12".into(), name: "Made-up Quest".into(), ..Default::default() };
        st.config.save_backups.given.insert("lutris-99".into(), given);
        st.count_saves();
        settle(&mut st);
        assert_eq!(names_in(&st, id(&st, "Made-up Quest")), ["Old Quest"]);

        library(&mut st, &[("12", "Another Quest")]);
        let other = id(&st, "Another Quest");
        let held = |st: &AppState| {
            assert!(names_in(st, other).is_empty() && st.latest_backup(other).is_none());
            assert!(st.given_to(other).is_empty());
            assert_eq!(st.backed_up_games().iter().map(|b| b.id).collect::<Vec<_>>(), [None]);
        };
        held(&st);
        let ask = st.number_ask(other).expect("asked");
        assert_eq!((ask.was.as_str(), ask.backups, ask.answered), ("Made-up Quest", true, false));
        // The same game after all, and not.
        st.answer_number(other, "12", true);
        settle(&mut st);
        assert_eq!(names_in(&st, other), ["Old Quest"]);
        st.answer_number(other, "12", false);
        settle(&mut st);
        held(&st);
        // The one they were given to is back.
        library(&mut st, &[("12", "Made-up Quest")]);
        assert_eq!(names_in(&st, id(&st, "Made-up Quest")), ["Old Quest"]);
    }

    /// A backup as version 0.18.23 made it: under the number, whichever game has it, and with the
    /// shown name only.
    fn old_backup(st: &AppState, number: &str, name: &str, root: &Path, created: i64) -> PathBuf {
        use crate::saves::archive::{About, GameRef, Kind, Plan, RootIn, write_about};
        let folder = st.config.save_backups.folder.clone().unwrap();
        let game = GameRef { source: "lutris".into(), source_id: number.into(), name: name.into() };
        let path = crate::saves::store::new_path(&crate::saves::store::game_dir(&folder, &game), created);
        let files = vec!["slot.sav".into()];
        let roots = vec![RootIn { path: root.to_path_buf(), portable: String::new(), files }];
        write_about(&path, &Plan { game, kind: Kind::Manual, created, roots, skipped: vec![] }, &About::default())
            .unwrap();
        path
    }

    /// The home as 0.18.23 leaves it: "Made-up Quest" had the number 12 and two backups, then
    /// "Another Quest" got the number, and its two backups went into the same folder.
    fn one_folder_for_two(dir: &Path) -> (AppState, GameId, PathBuf, PathBuf) {
        let mut st = AppState::for_test(dir);
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.join("backups")));
        let (quest, another) = (saves(&st, "quest", b"quest"), saves(&st, "another", b"another"));
        for (name, root, at) in
            [("Made-up Quest", &quest, 1), ("Made-up Quest", &quest, 2), ("Another Quest", &another, 3)]
        {
            old_backup(&st, "12", name, root, 1_700_000_000 + at);
        }
        std::fs::write(another.join("slot.sav"), b"another, later").unwrap();
        old_backup(&st, "12", "Another Quest", &another, 1_700_000_004);
        // (Folders were added to each, and no names were kept with them.)
        st.config.save_backups.own.insert("lutris-12".into(), vec![quest.clone(), another.clone()]);
        library(&mut st, &[("12", "Another Quest")]);
        let other = id(&st, "Another Quest");
        (st, other, quest, another)
    }

    fn names_in(st: &AppState, id: GameId) -> Vec<String> {
        st.backups_of(id).iter().map(|b| b.game.name.clone()).collect()
    }

    #[test]
    fn backups_of_two_games_in_one_folder_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, quest_folder, folder) = one_folder_for_two(dir.path());
        let ask = st.number_ask(other).expect("asked though it has backups there too");
        assert_eq!((ask.was.as_str(), ask.backups, ask.answered), ("Made-up Quest", true, false));
        assert_eq!(names_in(&st, other), ["Another Quest"; 2]);
        assert_eq!(st.own_save_folders(other), [folder.as_path()], "the one only its backups have");
        let mut listed: Vec<_> = st.backed_up_games().iter().map(|b| (b.id, b.backups.len())).collect();
        listed.sort();
        assert_eq!(listed, [(None, 2), (Some(other), 2)]);
        // Its own is restored, though it is in the other's folder; the other's isn't.
        std::fs::write(folder.join("slot.sav"), b"played on").unwrap();
        let mine = st.backups_of(other)[0].path.clone();
        st.restore_saves(other, mine);
        settle(&mut st);
        assert_eq!(std::fs::read(folder.join("slot.sav")).unwrap(), b"another, later");
        let theirs = st.backed_up_games().iter().find(|b| b.id.is_none()).unwrap().backups[0].path.clone();
        std::fs::write(quest_folder.join("slot.sav"), b"later").unwrap();
        st.restore_saves(other, theirs);
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Err(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(quest_folder.join("slot.sav")).unwrap(), b"later");

        // Its new backups push out its own old ones, never the other's.
        st.config.save_backups.set_keep_rule(crate::saves::rules::Keep::Last(2));
        std::fs::write(folder.join("slot.sav"), b"another, much later").unwrap();
        back_up(&mut st, other);
        let regular = |st: &AppState| {
            let all = st.backups_of(other);
            all.iter().filter(|b| b.kind != crate::saves::archive::Kind::BeforeRestore).count()
        };
        assert_eq!(regular(&st), 2);

        // The first game added again finds its own; the answer gives them to this one.
        library(&mut st, &[("12", "Another Quest"), ("30", "Made-up Quest")]);
        let quest = id(&st, "Made-up Quest");
        assert_eq!(names_in(&st, quest), ["Made-up Quest"; 2]);
        assert_eq!(st.own_save_folders(quest), [quest_folder]);
        assert_eq!(regular(&st), 2);
        library(&mut st, &[("12", "Another Quest")]);
        st.answer_number(other, "12", true);
        settle(&mut st);
        assert_eq!(regular(&st), 4);
    }

    /// The game with an id of its own gets another name in Lutris: it is asked about its own backups
    /// and folders first, and with a yes it has all it had.
    #[test]
    fn a_renamed_game_with_its_own_id_keeps_sight_of_its_backups() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, _) = number_reused(dir.path());
        let folder = saves(&st, "another", b"another one");
        st.add_own_save_folder(other, folder.clone());
        st.answer_number(other, "12", false);
        // Renamed before its first backup: only its folder is there.
        library(&mut st, &[("12", "Quest Deluxe")]);
        let renamed = id(&st, "Quest Deluxe");
        let asks: Vec<_> = st.number_asks(renamed).into_iter().map(|a| (a.was, a.backups, a.answered)).collect();
        assert_eq!(asks, [("Another Quest".into(), false, false), ("Made-up Quest".into(), true, false)]);
        let of = st.number_ask(renamed).unwrap().of;
        st.answer_number(renamed, &of, true);
        settle(&mut st);
        assert_eq!(st.own_save_folders(renamed), [folder.as_path()]);
        assert_eq!(st.number_ask(renamed).unwrap().was, "Made-up Quest", "the next question");
        st.answer_number(renamed, "12", false);
        back_up(&mut st, renamed);
        assert_eq!(names_in(&st, renamed), ["Quest Deluxe"]);
        // … and after it: the backups under both names are its own, and none of the first game's.
        library(&mut st, &[("12", "Quest Ultimate")]);
        let renamed = id(&st, "Quest Ultimate");
        let of = st.number_ask(renamed).unwrap().of;
        assert!(st.backups_of(renamed).is_empty());
        st.answer_number(renamed, &of, true);
        settle(&mut st);
        assert_eq!(names_in(&st, renamed), ["Quest Deluxe"]);
        assert_eq!(st.own_save_folders(renamed), [folder]);
        assert!(st.backed_up_games().iter().any(|b| b.id.is_none() && b.name == "Made-up Quest"));
    }

    /// A game renamed and said to be the same one: what it has under both its ids stays together,
    /// also when it gets its first name back, and when it is added again under either name.
    #[test]
    fn what_the_player_said_is_one_game_stays_one() {
        let added_again = [("31", "Another Quest"), ("32", "Made-up Quest")];
        one_game_through(&[("12", "Made-up Quest"), ("12", "Another Quest"), added_again[0], added_again[1]]);
        // … also without its first name in between.
        one_game_through(&added_again);
        one_game_through(&[added_again[1], added_again[0]]);
    }

    fn one_game_through(steps: &[(&str, &str)]) {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, renamed, quest_folder) = number_reused(dir.path());
        st.answer_number(renamed, "12", true);
        settle(&mut st);
        let folder = saves(&st, "another", b"another one");
        st.add_own_save_folder(renamed, folder.clone());
        back_up(&mut st, renamed);
        st.set_game_keep(renamed, Some(crate::saves::rules::Keep::Last(3)));
        let both = ["Another Quest", "Made-up Quest"];
        let folders = [quest_folder, folder];
        // (Made in the same second, they have no order.)
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(names_in(&st, renamed)), both);
        for &(number, name) in steps {
            library(&mut st, &[(number, name)]);
            settle(&mut st);
            let g = id(&st, name);
            assert_eq!(sorted(names_in(&st, g)), both, "{number} {name}");
            assert_eq!(st.own_save_folders(g), folders, "{number} {name}");
            assert_eq!(st.backed_up_games().len(), 1, "{number} {name}");
            if number == "12" {
                let keep = st.game_rules(st.library.get(g).unwrap()).keep();
                assert_eq!(keep, Some(crate::saves::rules::Keep::Last(3)), "{name}");
            }
            assert!(st.number_ask(g).is_none_or(|a| a.answered && a.same), "{number} {name}");
        }
    }

    /// How long the game's backups are kept is for those it was given too.
    #[test]
    fn a_games_own_limit_is_for_the_backups_it_was_given() {
        use crate::saves::rules::Keep;
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, ..) = one_folder_for_two(dir.path());
        st.answer_number(other, "12", true);
        st.config.save_backups.set_keep_rule(Keep::Last(1));
        st.set_game_keep(other, Some(Keep::Last(0)));
        settle(&mut st);
        let folder = st.config.save_backups.folder.clone().unwrap();
        let tidy = crate::saves::store::enforce(&folder, None, &st.saves_limits(), &[], 1_800_000_000);
        assert!(tidy.removed.is_empty(), "{:?}", tidy.removed);
        st.answer_number(other, "12", false);
        settle(&mut st);
        let tidy = crate::saves::store::enforce(&folder, None, &st.saves_limits(), &[], 1_800_000_000);
        assert_eq!(tidy.removed.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Made-up Quest"]);
    }

    /// A folder both games had added stays when a yes is taken back.
    #[test]
    fn taking_a_yes_back_leaves_the_games_own_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, shared) = number_reused(dir.path());
        st.add_own_save_folder(other, shared.clone());
        for same in [true, false] {
            st.answer_number(other, "12", same);
            settle(&mut st);
            assert_eq!(st.own_save_folders(other), [shared.as_path()], "{same}");
        }
    }

    /// Lutris's database made again: every game has a number another one had. All find their own
    /// backups, none is asked about, and the settings are written once.
    #[test]
    fn many_numbers_changing_at_once_are_noted_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let root = saves(&st, "all", b"one");
        let name = |n: usize| format!("Made-up Game {n}");
        for n in 0..100 {
            old_backup(&st, &format!("{}", n + 1), &name(n), &root, 1_700_000_000);
        }
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        let moved: Vec<ScannedGame> =
            (0..100).map(|n| ScannedGame::new(Source::Lutris, format!("{}", (n + 1) % 100 + 1), name(n))).collect();
        db.merge_scan(&moved, &[Source::Lutris]).unwrap();
        st.reload_library();
        settle(&mut st);
        for g in &st.library.games {
            assert!(st.number_ask(g.id).is_none_or(|a| a.answered && !a.same), "{}", g.name);
            assert_eq!(names_in(&st, g.id), [g.name.as_str()]);
        }
    }

    /// Folders added in 0.18.23, which kept no name with them: the game that has the number now gets
    /// none of the other's, whatever the answer was before.
    #[test]
    fn folders_without_a_name_stay_with_the_first_game() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, quest_folder) = number_reused_since(dir.path(), true);
        assert!(st.number_ask(other).is_some_and(|a| !a.answered));
        assert!(st.own_save_folders(other).is_empty(), "nothing is given away while it is asked");
        st.answer_number(other, "12", false);
        settle(&mut st);
        assert!(st.own_save_folders(other).is_empty());
        library(&mut st, &[("12", "Another Quest"), ("30", "Made-up Quest")]);
        assert_eq!(st.own_save_folders(id(&st, "Made-up Quest")), [quest_folder]);
        assert!(st.own_save_folders(other).is_empty());
    }

    /// Back to 0.18.23, which drops what it doesn't know of the settings, and forward again.
    #[test]
    fn two_games_stay_apart_after_going_back_a_version() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, quest_folder) = number_reused(dir.path());
        let folder = saves(&st, "another", b"another one");
        st.add_own_save_folder(other, folder.clone());
        back_up(&mut st, other);
        st.answer_number(other, "12", false);
        settle(&mut st);
        let mut c = st.config.save_backups.clone();
        drop(st);
        c.numbers.clear();
        c.names.clear();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups = c;
        // Played there: backed up into the first game's folder.
        old_backup(&st, "12", "Another Quest", &folder, crate::model::now_unix() + 10);
        st.reload_library();
        settle(&mut st);
        settle(&mut st);
        let other = id(&st, "Another Quest");
        assert!(st.number_ask(other).is_some_and(|a| a.was == "Made-up Quest" && !a.answered), "asked again");
        assert_eq!(names_in(&st, other), ["Another Quest"; 2]);
        assert_eq!(st.own_save_folders(other), [folder]);
        library(&mut st, &[("12", "Another Quest"), ("30", "Made-up Quest")]);
        added_later(&mut st, "Made-up Quest");
        let quest = id(&st, "Made-up Quest");
        assert_eq!(names_in(&st, quest), ["Made-up Quest"]);
        assert_eq!(st.own_save_folders(quest), [quest_folder]);
    }

    /// Both games were removed and added again: nobody has the number their folder is under.
    #[test]
    fn a_folder_of_two_games_added_again_is_parted() {
        let dir = tempfile::tempdir().unwrap();
        let (st, ..) = one_folder_for_two(dir.path());
        // (As after the update, before anything was settled.)
        let mut c = st.config.save_backups.clone();
        drop(st);
        (c.numbers, c.names) = Default::default();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups = c;
        library(&mut st, &[("30", "Made-up Quest"), ("31", "Another Quest")]);
        settle(&mut st);
        for name in ["Made-up Quest", "Another Quest"] {
            assert_eq!(names_in(&st, id(&st, name)), [name; 2]);
        }
        assert_eq!(st.backed_up_games().len(), 2);
    }

    /// An answer is for all the games whose backups are under the number, so the question names them.
    #[test]
    fn the_question_names_every_earlier_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let root = saves(&st, "all", b"one");
        let games = ["One", "Two", "Three", "Four"];
        let want = [
            "backups of \"Quest One\" under",
            "backups of \"Quest Two\" and \"Quest One\" under",
            "backups of \"Quest Three\", \"Quest Two\" and \"Quest One\" under",
            "backups of \"Quest Four\", \"Quest Three\" and 2 others under",
        ];
        for (n, (name, want)) in games.into_iter().zip(want).enumerate() {
            // (Two of each: every game is named once.)
            for at in [1, 2] {
                old_backup(&st, "12", &format!("Quest {name}"), &root, 1_700_000_000 + 10 * n as i64 + at);
            }
            st.config.save_backups.numbers.clear();
            library(&mut st, &[("12", &format!("Newest {n}"))]);
            st.count_saves();
            settle(&mut st);
            settle(&mut st);
            let ask = st.number_ask(id(&st, &format!("Newest {n}"))).unwrap();
            assert!(ask.text().contains(want), "{}", ask.text());
        }
    }

    /// A question is only for backups no other game of the library has: not for those of one that is
    /// there by its name or the list's, nor any more once it is added again.
    #[test]
    fn backups_of_another_library_game_are_not_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, _) = number_reused(dir.path());
        assert!(st.number_ask(other).is_some_and(|a| !a.answered), "nobody has them");
        library(&mut st, &[("12", "Another Quest"), ("31", "Made-up Quest")]);
        added_later(&mut st, "Made-up Quest");
        let ask = st.number_ask(id(&st, "Another Quest"));
        assert!(ask.is_none_or(|a| a.answered && !a.same));
        assert_eq!(names_in(&st, id(&st, "Made-up Quest")), ["Made-up Quest"]);
        // Two of that name: which one can't be told, but it isn't settled anew either way.
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let root = saves(&st, "quest", b"one");
        let path = old_backup(&st, "12", "MQ, my copy", &root, 1_700_000_000);
        library(&mut st, &[("12", "Another Quest"), ("31", "Made-up Quest"), ("32", "Made-up Quest")]);
        st.count_saves();
        settle(&mut st);
        settle(&mut st);
        let ask = |st: &AppState| st.number_ask(id(st, "Another Quest")).is_some_and(|a| !a.answered);
        assert!(ask(&st));
        // The list knows the backup's game as "Made-up Quest": then it is that one's.
        for (n, asked) in [(1, true), (2, false)] {
            if n == 2 {
                library(&mut st, &[("12", "Another Quest"), ("31", "Made-up Quest")]);
            }
            let all = &mut st.saves.totals.as_mut().unwrap().all;
            all.iter_mut().flatten().filter(|b| b.path == path).for_each(|b| b.list = "Made-up Quest".into());
            st.name_backups();
            assert_eq!(ask(&st), asked, "{n} of that name");
        }
    }

    /// The game that has the number 12 is renamed while another game of the library has its old name:
    /// it is asked about its backups and added folder, and the other one gets neither meanwhile.
    #[test]
    fn a_renamed_game_is_asked_though_another_has_its_old_name() {
        // (`seen`: Lodestar saw the name change; else an older one did.)
        for (other, seen, same) in [
            (Source::Lutris, true, true),
            (Source::Lutris, false, false),
            (Source::Steam, true, false),
            (Source::Steam, false, true),
        ] {
            let case = format!("{other:?}, seen: {seen}, same: {same}");
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            st.config.save_backups.enabled = true;
            st.config.save_backups.show_mark = true;
            st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
            let games = |st: &mut AppState, name: &str| {
                let games =
                    [ScannedGame::new(Source::Lutris, "12", name), ScannedGame::new(other, "30", "Made-up Quest")];
                let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
                db.merge_scan(&games, &[Source::Lutris, Source::Steam]).unwrap();
                st.reload_library();
                settle(st);
                settle(st);
            };
            games(&mut st, "Made-up Quest");
            let of = |st: &AppState, number: &str| st.library.games.iter().find(|g| g.source_id == number).unwrap().id;
            let folder = saves(&st, "quest", b"one");
            let renamed = of(&st, "12");
            st.add_own_save_folder(renamed, folder.clone());
            // (On a new computer: from before the library was made.)
            let at = if seen { 1_700_000_000 } else { crate::model::now_unix() + 10 };
            old_backup(&st, "12", "Made-up Quest", &folder, at);
            st.count_saves();
            settle(&mut st);
            if !seen {
                let (c, file) = (st.config.save_backups.clone(), st.paths.db_file());
                drop(st);
                let g = [ScannedGame::new(Source::Lutris, "12", "MQ (old version)")];
                crate::db::Db::open(&file).unwrap().merge_scan(&g, &[]).unwrap();
                st = AppState::for_test(dir.path());
                st.config.save_backups = c;
            }
            games(&mut st, "MQ (old version)");
            st.count_saves();
            settle(&mut st);
            settle(&mut st);
            let (renamed, other) = (of(&st, "12"), of(&st, "30"));
            let ask = st.number_ask(renamed).unwrap_or_else(|| panic!("{case}: not asked"));
            assert!(!ask.answered, "{case}: answered by itself");
            let mark = |st: &AppState| {
                super::super::mark_of(&st.saves, &st.config.save_backups, st.library.get(other).unwrap())
            };
            assert!(st.backups_of(other).is_empty() && mark(&st).is_none(), "{case}: the other game finds them");
            assert!(st.own_save_folders(other).is_empty(), "{case}: the other game has the folder");
            assert_eq!(st.backed_up_games().iter().map(|b| b.id).collect::<Vec<_>>(), [None], "{case}");
            st.answer_number(renamed, "12", same);
            settle(&mut st);
            let (its, not) = if same { (renamed, other) } else { (other, renamed) };
            assert_eq!(names_in(&st, its), ["Made-up Quest"], "{case}");
            assert!(st.backups_of(not).is_empty() && st.own_save_folders(not).is_empty(), "{case}");
            if same || st.library.get(other).unwrap().source == Source::Lutris {
                assert_eq!(st.own_save_folders(its), [folder], "{case}");
            }
        }
    }

    /// Two games "Made-up Quest", the first (12) with a backup and an added folder; then the first is
    /// renamed. `twin`: when the second (30) was added, from the backup on (None: in the scan that finds
    /// the rename). `new`: how long after the backup the first came into this library (below 0: before).
    /// `seen`: whether Lodestar saw the rename. What it asks, and what each game has then.
    fn renamed_beside_a_twin(twin: Option<i64>, new: i64, seen: bool) -> (bool, [(usize, usize); 2]) {
        const MADE: i64 = 1_700_000_000;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        let added = |st: &mut AppState, number: &str, at: i64| {
            let db = crate::db::Db::open(&st.paths.db_file()).unwrap();
            db.set_added(numbered(st, number), at).unwrap();
            st.reload_library();
        };
        library(&mut st, &[("12", "Made-up Quest")]);
        added(&mut st, "12", MADE + new);
        let folder = saves(&st, "quest", b"one");
        st.add_own_save_folder(numbered(&st, "12"), folder.clone());
        old_backup(&st, "12", "Made-up Quest", &folder, MADE);
        if let Some(at) = twin {
            library(&mut st, &[("12", "Made-up Quest"), ("30", "Made-up Quest")]);
            added(&mut st, "30", MADE + at);
        }
        let now = [("12", "Quest (old version)"), ("30", "Made-up Quest")];
        if seen {
            st.count_saves();
            settle(&mut st);
        } else {
            let c = st.config.save_backups.clone();
            let games = now.map(|(id, name)| ScannedGame::new(Source::Lutris, id, name));
            crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&games, &[Source::Lutris]).unwrap();
            st = AppState::for_test(dir.path());
            st.config.save_backups = c;
        }
        library(&mut st, &now);
        st.count_saves();
        for _ in 0..3 {
            settle(&mut st);
        }
        let ids = [numbered(&st, "12"), numbered(&st, "30")];
        let asked = st.number_ask(ids[0]).is_some_and(|a| !a.answered);
        (asked, ids.map(|id| (st.backups_of(id).len(), st.own_save_folders(id).len())))
    }

    fn numbered(st: &AppState, number: &str) -> GameId {
        st.library.games.iter().find(|g| g.source_id == number).unwrap().id
    }

    /// A game renamed while another has its old name is asked about its backups, whenever the other was
    /// added and also when Lodestar didn't see the rename: it was before an update, or Lodestar was closed.
    #[test]
    fn a_rename_lodestar_did_not_see_is_asked_about_too() {
        for (twin, seen) in [
            (Some(-500), true),
            (Some(-500), false),
            (Some(500), true),
            (Some(500), false),
            (None, true),
            (None, false),
        ] {
            let (asked, [_, other]) = renamed_beside_a_twin(twin, -1000, seen);
            assert!(asked, "{twin:?}, seen: {seen}");
            assert_eq!(other, (0, 0), "{twin:?}, seen: {seen}: nothing goes to the other game meanwhile");
        }
    }

    /// On a new computer both games came into the library after the backup: the one with its name gets it,
    /// and nothing is asked. A rename seen there is asked about.
    #[test]
    fn a_new_computer_asks_nothing_about_numbers() {
        for twin in [Some(1500), None] {
            let (asked, [first, other]) = renamed_beside_a_twin(twin, 1000, false);
            assert!(!asked, "{twin:?}");
            assert_eq!((first.0, other.0), (0, 1), "{twin:?}");
        }
        let (asked, [_, other]) = renamed_beside_a_twin(Some(1500), 1000, true);
        assert!(asked && other == (0, 0));
    }

    /// Renamed, renamed back, and renamed again with nothing backed up in between: what the player
    /// said still holds, also after a restart.
    #[test]
    fn a_game_renamed_back_and_forth_keeps_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, renamed, folder) = number_reused(dir.path());
        st.answer_number(renamed, "12", true);
        settle(&mut st);
        for name in ["Made-up Quest", "Another Quest"] {
            library(&mut st, &[("12", name)]);
            settle(&mut st);
        }
        let c = st.config.save_backups.clone();
        drop(st);
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups = c;
        st.reload_library();
        st.count_saves();
        settle(&mut st);
        settle(&mut st);
        let g = id(&st, "Another Quest");
        assert_eq!(names_in(&st, g), ["Made-up Quest"]);
        assert_eq!(st.own_save_folders(g), [folder]);
        assert!(st.number_asks(g).iter().all(|a| a.answered && a.same), "{:?}", st.number_asks(g));
    }

    /// Before it is known whose they are, no backup is removed.
    #[test]
    fn a_folder_of_two_games_is_left_alone_until_they_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (st, other, ..) = one_folder_for_two(dir.path());
        let mut fresh = crate::saves::store::Limits { keep: crate::saves::rules::Keep::Last(1), ..Default::default() };
        fresh.unsure.insert("lutris-12".into());
        let folder = st.config.save_backups.folder.clone().unwrap();
        assert!(crate::saves::store::enforce(&folder, None, &fresh, &[], 1_800_000_000).removed.is_empty());
        // Told apart, each has its own: the newest of each stays.
        let limits = crate::saves::store::Limits { unsure: Default::default(), ..st.saves_limits() };
        assert!(st.saves_limits().unsure.is_empty() && st.backups_of(other).len() == 2);
        let limits = crate::saves::store::Limits { keep: crate::saves::rules::Keep::Last(1), ..limits };
        crate::saves::store::enforce(&folder, None, &limits, &[], 1_800_000_000);
        let left = crate::saves::store::list_all(&folder, &limits.split);
        assert_eq!(left.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
    }

    #[test]
    fn a_settled_number_is_written_down_with_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        library(&mut st, &[("12", "Made-up Quest"), ("13", "Another Quest")]);
        let written = |st: &AppState| std::fs::read_to_string(st.paths.config_file()).unwrap_or_default();
        for (g, name) in ["Made-up Quest", "Another Quest"].map(|n| (id(&st, n), n)) {
            let h = crate::saves::number::Holder { name: name.into(), id: format!("{name}-id"), ..Default::default() };
            st.number_settled(g, Some(Found::Holder(h, Default::default())));
            assert!(!written(&st).contains("-id"), "not one by one");
        }
        st.numbers_noted();
        assert!(["Made-up Quest-id", "Another Quest-id"].iter().all(|i| written(&st).contains(i)));
    }

    /// Until the backup thread has looked, nothing of the first game is shown or changed.
    #[test]
    fn a_reused_number_is_nobodys_until_it_is_looked_into() {
        use crate::saves::rules::Keep;
        let dir = tempfile::tempdir().unwrap();
        let (mut st, _, quest_folder) = number_reused(dir.path());
        st.config.save_backups.numbers.clear();
        st.config.save_backups.names.insert("lutris-12".into(), "Made-up Quest".into());
        let rules = GameRules { name: "Made-up Quest".into(), keep: Keep::Last(0).code(), ..Default::default() };
        st.config.save_backups.set_game_rules("lutris-12", rules.clone());
        let mut db = crate::db::Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[ScannedGame::new(Source::Lutris, "12", "Third Quest")], &[Source::Lutris]).unwrap();
        st.reload_library();
        let third = id(&st, "Third Quest");
        let g = st.library.get(third).unwrap().clone();
        assert!(st.backups_of(third).is_empty() && st.latest_backup(third).is_none());
        assert!(super::super::mark_of(&st.saves, &st.config.save_backups, &g).is_none());
        st.set_game_keep(third, Some(Keep::Last(3)));
        st.add_own_save_folder(third, dir.path().to_path_buf());
        st.remove_own_save_folder(third, &quest_folder);
        let c = &st.config.save_backups;
        assert_eq!(c.games["lutris-12"], rules);
        assert_eq!(c.own["lutris-12"], std::slice::from_ref(&quest_folder));
        settle(&mut st);
        st.set_game_keep(third, Some(Keep::Last(3)));
        assert_eq!(st.game_rules(&st.library.get(third).unwrap().clone()).keep(), Some(Keep::Last(3)));
        assert_eq!(st.config.save_backups.games["lutris-12"], rules);
    }

    /// The answer lets its backups be restored.
    #[test]
    fn the_same_game_after_all_can_restore() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, other, folder) = number_reused(dir.path());
        std::fs::write(folder.join("slot.sav"), b"later").unwrap();
        st.answer_number(other, "12", true);
        settle(&mut st);
        st.restore_saves(other, st.latest_backup(other).unwrap().path);
        settle(&mut st);
        assert!(matches!(&st.saves.restored, Some((_, Ok(_)))), "{:?}", st.saves.restored);
        assert_eq!(std::fs::read(folder.join("slot.sav")).unwrap(), b"quest one");
    }

    #[test]
    fn folders_follow_a_game_added_again_only_when_one_has_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.save_backups.enabled = true;
        std::fs::create_dir(dir.path().join("backups")).unwrap();
        st.config.save_backups.folder = Some(crate::test_support::made(dir.path().join("backups")));
        library(&mut st, &[("12", "Made-up Quest")]);
        let (own, off) = (PathBuf::from("/made/up/own"), PathBuf::from("/made/up/off"));
        // From before the names were kept: the game that has the number now gives its own.
        st.config.save_backups.own.insert("lutris-12".into(), vec![own.clone()]);
        st.config.save_backups.off.insert("lutris-12".into(), vec![off.clone()]);
        st.reload_library();
        settle(&mut st);
        assert_eq!(st.config.save_backups.names["lutris-12"], "Made-up Quest");
        library(&mut st, &[("30", "Made-up Quest"), ("31", "Made-up Quest")]);
        assert_eq!(st.config.save_backups.own.keys().collect::<Vec<_>>(), ["lutris-12"], "which of the two?");
        library(&mut st, &[("30", "Made-up Quest")]);
        let c = &st.config.save_backups;
        assert_eq!((c.own.get("lutris-30"), c.off.get("lutris-30")), (Some(&vec![own]), Some(&vec![off])));
        assert_eq!((c.own.len(), c.off.len(), c.names.len()), (1, 1, 1));
    }
}
