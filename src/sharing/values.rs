//! What two of the player's PCs keep the same about a game (a favourite, notes, a place in a collection …), and which
//! of two values stays.
//!
//! Every value has the time it was changed. The later change wins, and what comes out doesn't depend on which PC spoke
//! to which first: with three of them, all end up the same ([`agree`]). A change is always given a later time than the
//! one it replaces ([`Kept::changed`]), so a PC with a wrong clock doesn't win for ever.
//!
//! From before the PCs shared anything there are no times. Then nothing is lost: what they have is put together, also
//! when one of them had shared with others before ([`agree_at_first`]).

use crate::model::CompletionStatus;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", content = "of", rename_all = "snake_case")]
pub enum Value {
    Favourite(bool),
    /// It is in a collection.
    Within(bool),
    Completion(Option<CompletionStatus>),
    /// Of five stars.
    Stars(Option<u8>),
    /// Of a hundred.
    Score(Option<u8>),
    Tags(Vec<String>),
    Notes(String),
}

/// [`Kept::at`]: from before the first time two PCs spoke of it.
pub const BEFORE: i64 = 0;
/// … and as they agreed on then.
const AGREED: i64 = 1;

/// A value as one PC has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub value: Value,
    /// When it was changed (seconds since 1970, or later than that when a clock is wrong).
    pub at: i64,
    /// Of notes: the texts that came before it (when each was written, and which it was). One that isn't among them
    /// was written elsewhere without knowing of this one, and isn't lost.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub after: BTreeSet<(i64, u32)>,
}

/// So many of those are kept, the latest. (One that is older than all of them counts as unknown: rather a text twice
/// than one that is lost.)
const MOST_AFTER: usize = 200;

/// Longer ones aren't told, nor made of two.
const LONGEST_NOTES: usize = 64 * 1024;
const MOST_TAGS: usize = 200;

/// Between two notes that were written on two PCs.
const APART: &str = "\n\n* * *\n\n";

impl Kept {
    /// As it was found, before anything was shared.
    pub fn before(value: Value) -> Kept {
        Kept { value, at: BEFORE, after: BTreeSet::new() }
    }

    /// The player changed it here.
    pub fn changed(&self, value: Value, now: i64) -> Kept {
        let at = now.max(self.at.saturating_add(1)).max(AGREED + 1);
        Kept { value, at, after: self.and_before() }
    }

    fn name(&self) -> Option<(i64, u32)> {
        let Value::Notes(text) = &self.value else { return None };
        let sum = Sha256::digest(text.as_bytes());
        (!text.is_empty()).then(|| (self.at, u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]])))
    }

    /// It and what came before it.
    fn and_before(&self) -> BTreeSet<(i64, u32)> {
        latest(self.after.iter().copied().chain(self.name()))
    }

    /// It was written knowing of `other`.
    fn knows(&self, other: &Kept) -> bool {
        other.name().is_none_or(|name| self.after.contains(&name))
    }
}

fn latest(all: impl Iterator<Item = (i64, u32)>) -> BTreeSet<(i64, u32)> {
    let mut all: BTreeSet<_> = all.collect();
    while all.len() > MOST_AFTER {
        all.pop_first();
    }
    all
}

impl Kept {
    /// Nothing is said to have come before it that didn't, nor too much.
    pub fn fits(&self) -> bool {
        self.after.len() <= MOST_AFTER
            && self.after.iter().all(|a| (BEFORE..=self.at).contains(&a.0))
            && (self.after.is_empty() || matches!(self.value, Value::Notes(_)))
    }

    /// Not longer than what goes from one PC to the other.
    pub fn is_short(&self) -> bool {
        match &self.value {
            Value::Tags(t) => t.len() <= MOST_TAGS,
            Value::Notes(n) => n.len() <= LONGEST_NOTES,
            _ => true,
        }
    }
}

/// What both PCs have from now on. (A value of another kind than `mine` is left alone.)
pub fn agree(mine: &Kept, theirs: &Kept) -> Kept {
    settled(mine, theirs, false)
}

/// … the first time these two speak. What one of them has from before doesn't go because of a change on the other:
/// nobody knew of it then.
pub fn agree_at_first(mine: &Kept, theirs: &Kept) -> Kept {
    settled(mine, theirs, true)
}

/// A place in one collection that was two: the game is in it when it was in either.
pub fn in_either(a: &Kept, b: &Kept) -> Kept {
    Kept { value: both(&a.value, &b.value), at: a.at.max(b.at), after: BTreeSet::new() }
}

fn settled(mine: &Kept, theirs: &Kept, first: bool) -> Kept {
    if std::mem::discriminant(&mine.value) != std::mem::discriminant(&theirs.value) {
        return mine.clone();
    }
    let (early, late) = if mine.at <= theirs.at { (mine, theirs) } else { (theirs, mine) };
    let at = late.at.max(AGREED);
    let same = early.value == late.value;
    let together = same
        || early.at == late.at
        // Nobody changed either since before …
        || late.at <= AGREED
        // … or there is more to lose than a yes or no.
        || early.at == BEFORE && matches!(late.value, Value::Tags(_))
        // (From before, too, when a third PC had it as well.)
        || first && early.at <= AGREED && !is_notes(late)
        // Written on both, neither knowing of the other.
        || !late.knows(early);
    match together {
        true => {
            let value = match (&early.value, &late.value) {
                _ if same => late.value.clone(),
                // (Two numbers can't be put together: the one that was changed since.)
                (_, Value::Stars(Some(_)) | Value::Score(Some(_)))
                    if first && late.at > AGREED && early.at < late.at =>
                {
                    late.value.clone()
                }
                (early, late) => both(early, late),
            };
            let mut new = Kept { value, at, after: BTreeSet::new() };
            let name = new.name();
            new.after = latest(early.and_before().into_iter().chain(late.and_before()).filter(|n| Some(*n) != name));
            new
        }
        false => late.clone(),
    }
}

fn is_notes(k: &Kept) -> bool {
    matches!(k.value, Value::Notes(_))
}

/// `a` and `b` put together, the same whichever is which but for the order of a list: that is settled when the PCs
/// speak next.
fn both(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Favourite(a), Value::Favourite(b)) => Value::Favourite(*a || *b),
        (Value::Within(a), Value::Within(b)) => Value::Within(*a || *b),
        (Value::Completion(a), Value::Completion(b)) => {
            Value::Completion(if further(a) >= further(b) { *a } else { *b })
        }
        (Value::Stars(a), Value::Stars(b)) => Value::Stars(*a.max(b)),
        (Value::Score(a), Value::Score(b)) => Value::Score(*a.max(b)),
        (Value::Tags(a), Value::Tags(b)) => Value::Tags(tags(a, b)),
        (Value::Notes(a), Value::Notes(b)) => Value::Notes(notes(a, b)),
        _ => b.clone(),
    }
}

/// How far the player is with a game that has this status.
fn further(c: &Option<CompletionStatus>) -> Option<u8> {
    c.map(|c| match c {
        CompletionStatus::NotPlayed => 0,
        CompletionStatus::PlanToPlay => 1,
        CompletionStatus::Playing => 2,
        CompletionStatus::OnHold => 3,
        CompletionStatus::Abandoned => 4,
        CompletionStatus::Beaten => 5,
        CompletionStatus::Completed => 6,
    })
}

/// All of both. With nothing new in one of them the other stays as it is.
fn tags(a: &[String], b: &[String]) -> Vec<String> {
    let set = |t: &[String]| t.iter().map(|t| t.to_lowercase()).collect::<BTreeSet<_>>();
    let (sa, sb) = (set(a), set(b));
    let (first, then, known) = match (sa.is_superset(&sb), sb.is_superset(&sa)) {
        (true, true) => return a.max(b).to_vec(),
        (true, false) => return a.to_vec(),
        (false, true) => return b.to_vec(),
        _ if a > b => (a, b, sa),
        _ => (b, a, sb),
    };
    let new = then.iter().filter(|t| !known.contains(&t.to_lowercase()));
    first.iter().chain(new).cloned().collect()
}

/// Both texts, one below the other, unless one is in the other.
fn notes(a: &str, b: &str) -> String {
    let parts = |t: &str| {
        let all = t.split(APART.trim()).map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        all.collect::<Vec<_>>()
    };
    let (pa, pb) = (parts(a), parts(b));
    let has = |all: &[String], some: &[String]| some.iter().all(|s| all.iter().any(|a| a.contains(s.as_str())));
    match (has(&pa, &pb), has(&pb, &pa)) {
        (true, true) => return a.max(b).to_string(),
        (true, false) => return a.to_string(),
        (false, true) => return b.to_string(),
        _ => {}
    }
    let (first, then) = if a > b { (pa, pb) } else { (pb, pa) };
    let new: Vec<_> = then.into_iter().filter(|p| !first.iter().any(|f| f.contains(p.as_str()))).collect();
    let old = first.into_iter().filter(|p| !new.iter().any(|n| n.contains(p.as_str())));
    old.chain(new.iter().cloned()).collect::<Vec<_>>().join(APART)
}

#[cfg(test)]
mod tests;
