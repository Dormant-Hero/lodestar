//! Who has the newer saves. Not by time: two PCs' clocks differ and copied files keep old times. For each game
//! and paired PC a note is kept of what both had when they were last in step, and what each has now is compared
//! with that, by content.
//!
//! Only when the other PC's saves went on from there and these didn't are they taken without a question; both
//! changed, or anything odd, is always asked.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

/// How many states from before the last one a note remembers.
const EARLIER: usize = 12;

/// A game's saves on one PC, in short.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Of every file's name (as that PC names it) and content.
    pub digest: String,
    pub files: usize,
    pub bytes: u64,
    /// When its player last put a backup back by hand (that PC's clock).
    pub by_hand: Option<i64>,
    /// The Wine prefix they are in, told apart from one made anew at the same place.
    pub place: Option<String>,
}

impl State {
    /// Of `files`: (name, SHA-256, size).
    pub fn of<'a>(files: impl Iterator<Item = (&'a str, &'a str, u64)>) -> State {
        let all: BTreeMap<&str, (&str, u64)> = files.map(|(n, sha, size)| (n, (sha, size))).collect();
        let mut hash = Sha256::new();
        for (name, (sha, _)) in &all {
            hash.update(format!("{}:{name}{sha}", name.len()));
        }
        let digest = if all.is_empty() { String::new() } else { crate::saves::archive::hex(&hash.finalize()) };
        State { digest, files: all.len(), bytes: all.values().map(|f| f.1).sum(), ..Default::default() }
    }

    fn holds(&self) -> bool {
        self.files > 0
    }
}

/// A save file here, as the note has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    pub sha: String,
    /// The other PC had the same file.
    pub both: bool,
}

/// What this PC and another had of a game when they were last in step.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// The saves here, by name.
    pub mine: BTreeMap<String, Mine>,
    pub theirs: State,
    /// The states of the other PC from before (digests), newest first.
    pub earlier: Vec<String>,
    /// This PC's clock.
    pub at: i64,
    /// Its number in the other PC's library: another one there is another game, or was added anew.
    pub game: i64,
    /// They weren't in step: the player kept both PCs' saves as they are. Whatever changes there didn't go on from
    /// these.
    pub apart: bool,
}

impl Note {
    /// The one after this: both have `mine` and `theirs` now.
    pub fn next(before: Option<&Note>, mine: BTreeMap<String, Mine>, theirs: State, game: i64, at: i64) -> Note {
        let mut earlier = vec![];
        if let Some(b) = before {
            earlier.push(b.theirs.digest.clone());
            earlier.extend(b.earlier.iter().cloned());
        }
        earlier.retain(|d| !d.is_empty() && *d != theirs.digest);
        earlier.truncate(EARLIER);
        Note { mine, theirs, earlier, at, game, apart: false }
    }
}

/// A save file on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Here {
    pub path: PathBuf,
    /// As the note names it, the same whichever folder it was found by.
    pub name: String,
    pub sha: String,
    pub size: u64,
}

/// One of the other PC's, and where it would go here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theirs {
    pub path: PathBuf,
    pub sha: String,
    /// There is another file here that isn't one of the saves found (settings, say).
    pub over: bool,
}

/// Why the other PC's saves aren't simply taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Doubt {
    /// Both PCs have saves, and were never in step.
    NeverInStep,
    /// Both changed since.
    BothChanged,
    /// There were saves here, and now there are none.
    GoneHere,
    /// There is far less there than before.
    FarLess,
    /// It is what that PC had before the last time.
    Older,
    /// A backup was put back by hand there.
    PutBack,
    /// One was put back by hand here since: the player wanted these.
    PutBackHere,
    /// The game runs in a new Wine prefix there.
    NewPlace,
    /// Most of the files here would go.
    MostGo,
    /// A file would be replaced that only this PC had.
    OnlyHere,
}

/// How the saves of two PCs stand to each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    /// The same on both.
    Equal,
    /// The other PC has nothing newer. True: this one does.
    NothingNewer(bool),
    /// The other PC's went on from these.
    Newer,
    Ask(Vec<Doubt>),
}

/// How `theirs` (all of the other PC's: `state`) stand to `here`. `away`: the files here that would be put away.
/// `by_hand`: when a backup was last put back here (below 0: that can't be told).
pub fn stand(
    note: Option<&Note>,
    here: &[Here],
    theirs: &[Theirs],
    state: &State,
    away: &[PathBuf],
    by_hand: Option<i64>,
) -> Stand {
    let now: HashMap<&PathBuf, &Here> = here.iter().map(|h| (&h.path, h)).collect();
    let coming: BTreeSet<&PathBuf> = theirs.iter().map(|t| &t.path).collect();
    let same = theirs.iter().all(|t| now.get(&t.path).is_some_and(|h| h.sha == t.sha));
    // (Kept apart, files that are only here are no sign of being in step.)
    let last = note.filter(|n| !n.apart);
    let only_here = |h: &Here| last.and_then(|n| n.mine.get(&h.name)).is_some_and(|m| !m.both && m.sha == h.sha);
    if same && here.iter().all(|h| coming.contains(&h.path) || only_here(h)) {
        return Stand::Equal;
    }
    let over = theirs.iter().any(|t| t.over);
    let Some(note) = note else {
        return match (here.is_empty(), over) {
            (true, false) => Stand::Newer,
            (true, true) => Stand::Ask(vec![Doubt::OnlyHere]),
            _ => Stand::Ask(vec![Doubt::NeverInStep]),
        };
    };
    if here.is_empty() && !note.mine.is_empty() {
        return Stand::Ask(vec![Doubt::GoneHere]);
    }
    if note.apart {
        let known = state.digest == note.theirs.digest;
        return if known { Stand::NothingNewer(true) } else { Stand::Ask(vec![Doubt::BothChanged]) };
    }
    let same_here =
        here.len() == note.mine.len() && here.iter().all(|h| note.mine.get(&h.name).is_some_and(|m| m.sha == h.sha));
    match (same_here, state.digest == note.theirs.digest) {
        (_, true) => return Stand::NothingNewer(!same_here),
        (false, false) => return Stand::Ask(vec![Doubt::BothChanged]),
        (true, false) => {}
    }
    let before = &note.theirs;
    let mut doubts = vec![];
    let mut doubt = |is: bool, d: Doubt| {
        if is {
            doubts.push(d);
        }
    };
    doubt(before.bytes > state.bytes.saturating_mul(crate::saves::store::FAR_MORE), Doubt::FarLess);
    doubt(note.earlier.contains(&state.digest), Doubt::Older);
    doubt(state.by_hand.is_some() && state.by_hand != before.by_hand, Doubt::PutBack);
    // (These may be what the note has because they were put back: word that the other PC had taken newer ones from
    // here can get lost.)
    doubt(by_hand.is_some_and(|t| t < 0 || t >= note.at), Doubt::PutBackHere);
    doubt(before.holds() && state.place != before.place, Doubt::NewPlace);
    doubt(away.len() * 2 > here.len(), Doubt::MostGo);
    let replaced = |t: &Theirs| {
        now.get(&t.path).is_some_and(|h| h.sha != t.sha && !note.mine.get(&h.name).is_some_and(|m| m.both))
    };
    doubt(over || theirs.iter().any(replaced), Doubt::OnlyHere);
    if doubts.is_empty() { Stand::Newer } else { Stand::Ask(doubts) }
}

/// The files here that are put away when the other PC's saves take their place: those `may_go` lets go that aren't
/// among `theirs`. `asked`: the player chose the other PC's saves and was told; else only those both PCs had.
pub fn put_away(
    note: Option<&Note>,
    here: &[Here],
    theirs: &[Theirs],
    asked: bool,
    may_go: impl Fn(&Here) -> bool,
) -> Vec<PathBuf> {
    let coming: BTreeSet<&PathBuf> = theirs.iter().map(|t| &t.path).collect();
    let both = |h: &Here| note.and_then(|n| n.mine.get(&h.name)).is_some_and(|m| m.both && m.sha == h.sha);
    let goes = |h: &&Here| !coming.contains(&h.path) && (asked || both(h)) && may_go(h);
    here.iter().filter(goes).map(|h| h.path.clone()).collect()
}
