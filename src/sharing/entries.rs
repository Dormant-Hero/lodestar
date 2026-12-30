//! Which games of the paired PCs get an entry of their own in this library: none that is here already, installed or
//! not, and none twice when two PCs have it.

use super::games::{Match, Shown, Told, matches};
use crate::model::GameId;
use std::collections::{HashMap, HashSet};

/// What a paired PC has, and what the player said of it.
#[derive(Default)]
pub struct Theirs<'a> {
    pub games: Vec<&'a Shown>,
    /// Its games that are known to be one here: by the player's word, or copied from there.
    pub same: HashMap<GameId, GameId>,
    /// Games here that it doesn't have, by the player's word.
    pub without: HashSet<GameId>,
}

/// A game of a paired PC: which of the PCs (by its place among them), and its number there.
pub type Of = (usize, GameId);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Own,
    /// It is this game of the library.
    Here(GameId),
    /// It has the entry of that one, which another PC has.
    As(Of),
    /// It may be one of these games of the library: only the player knows. Until then it isn't listed a second time.
    Maybe(Vec<GameId>),
}

/// Where each game of `pcs` is, with `here` the whole library. The PCs before come first.
pub fn places(here: &[Told], pcs: &[Theirs]) -> HashMap<Of, Place> {
    let mut places = HashMap::new();
    // (Numbered by their place in `own`: two PCs may have the same numbers.)
    let (mut own, mut whose): (Vec<Told>, Vec<Of>) = (vec![], vec![]);
    for (n, pc) in pcs.iter().enumerate() {
        let known: HashSet<GameId> = pc.same.values().copied().collect();
        let here: Vec<Told> =
            here.iter().filter(|t| !known.contains(&t.id) && !pc.without.contains(&t.id)).cloned().collect();
        let mut left: Vec<Told> = vec![];
        for g in &pc.games {
            match pc.same.get(&g.told.id) {
                Some(id) => drop(places.insert((n, g.told.id), Place::Here(*id))),
                None => left.push(g.told.clone()),
            }
        }
        let is_here = matches(&left, &here);
        left.retain(|t| !is_here.contains_key(&t.id));
        places.extend(is_here.into_iter().map(|(id, m)| {
            let place = match m {
                Match::Same(it) | Match::OtherVersion(it) => Place::Here(it),
                Match::Ask(maybe) => Place::Maybe(maybe),
            };
            ((n, id), place)
        }));
        let of_others = matches(&left, &own);
        let first = own.len();
        for t in left {
            let place = match of_others.get(&t.id) {
                Some(Match::Same(i) | Match::OtherVersion(i)) => Place::As(whose[*i as usize]),
                Some(Match::Ask(maybe)) => Place::As(whose[maybe[0] as usize]),
                None => Place::Own,
            };
            let of = (n, t.id);
            if place == Place::Own {
                own.push(t);
                whose.push(of);
            }
            places.insert(of, place);
        }
        own.iter_mut().enumerate().skip(first).for_each(|(i, t)| t.id = i as GameId);
    }
    places
}

#[cfg(test)]
mod tests;
