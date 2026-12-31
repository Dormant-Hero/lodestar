//! Copying games between two paired PCs. The one that wants a game asks what files it has, and then for one piece
//! after another; each is a question of its own, so that saves can go in between.
//!
//! A PC gives games only to those the player allowed it to (`Service::set_gives`). That is looked at for each piece:
//! switched off, the next one isn't sent. PC games have a permission of their own besides (`Service::set_gives_pc`).

use super::super::copy::give::{Given, Kept, NoPiece, Reader, Why};
use super::super::copy::list::{Entry, MOST_ENTRIES};
use super::super::copy::take::Want;
use super::super::find::new_announced_name;
use super::super::games::Shown;
use super::super::link::Link;
use super::super::pair::clean_text;
use super::super::wire;
use super::links::{Answer, HELLO, Request};
use super::saves::{Answered, Answering, Asked, Asker, Installed, LIST, Not, PIECE, STALLED, WAIT_MOST};
use super::saves::{answer_of, refusal, send, some, whole};
use crate::model::GameId;
use crate::saves::received::No;
use crate::saves_app::name_key;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::Ordering;

/// The largest piece that is sent (more than is asked for today).
const MOST_PIECE: usize = 32 << 20;
/// The longest list taken, as text.
const MOST_TEXT: usize = 256 << 20;

/// So many lists of one PC are kept: one game is copied while the page looks at others.
const LISTS: usize = 4;

/// What a game consists of there. Nothing of it is checked yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    /// Its name there, for [`Asker::pieces`]: only as long as the connection lasts.
    pub list: String,
    pub entries: Vec<Entry>,
    /// What starts it.
    pub main: String,
    /// The files that stay there: BIOS files, keys, licences.
    pub left: Vec<String>,
    /// … of a PC game, and why.
    pub kept: Vec<Kept>,
    /// Files that come, but may be saves.
    pub maybe_saves: Vec<String>,
    /// So many names of these three weren't told.
    pub unnamed: usize,
    /// The processor its program is made for, if that PC knows it.
    pub made_for: Option<String>,
    /// It is started with options there, which aren't told.
    pub options: bool,
}

/// A piece of a file. None: the file isn't that one any more.
pub type Piece = Result<Option<Vec<u8>>, Not>;

/// The longest name of a game or a file that is shown.
const LONGEST: usize = 200;

/// A name as the other PC tells of it, as one short line.
fn fit_to_show(name: &str) -> String {
    clean_text(name, LONGEST).unwrap_or_else(|| "(no name)".into())
}

fn to_show(mut s: Shown) -> Shown {
    s.told.name = fit_to_show(&s.told.name);
    s.told.version = s.told.version.map(|v| fit_to_show(&v));
    if let Some(r) = &mut s.told.rom {
        r.console = fit_to_show(&r.console);
    }
    s
}

/// So many games of one name on one system are believed. (No library has more, and each is compared with all others.)
const MOST_OF_ONE_NAME: usize = 100;

fn not_too_many_alike(games: &mut Vec<Shown>) {
    let mut of: HashMap<(String, Option<String>), usize> = HashMap::new();
    let before = games.len();
    games.retain(|g| {
        let n = of.entry((name_key(&g.told.name), g.told.rom.as_ref().map(|r| r.console.clone()))).or_default();
        *n += 1;
        *n <= MOST_OF_ONE_NAME
    });
    if games.len() < before {
        log::warn!("sharing: {} games with the name of many others are left out", before - games.len());
    }
}

/// The games of the other PC that this one may copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// None: those that are known.
    pub games: Option<Vec<Shown>>,
    /// Which list it is. (None: that Lodestar is older.)
    pub tag: Option<String>,
    /// More can be copied soon.
    pub looking: bool,
}

fn list(link: &mut Link, known: Option<String>) -> Result<Result<List, Not>, wire::Error> {
    let of = RefCell::new((None, false, false));
    let games = whole(
        link,
        |from| Request::Installed { from, known: known.clone() },
        |a| match a {
            Answer::Installed { games, more, tag, same, looking } => {
                // (The first message says which list it is.)
                let mut of = of.borrow_mut();
                *of = (tag.or(of.0.take()), same, of.2 || looking);
                Ok((games.into_iter().map(to_show).collect(), more))
            }
            other => Err(Box::new(other)),
        },
    )?;
    let (tag, same, looking) = of.into_inner();
    Ok(games.map(|mut games| {
        not_too_many_alike(&mut games);
        List { games: (!same).then_some(games), tag, looking }
    }))
}

impl Asker {
    /// The games installed there, if this PC may copy them.
    pub fn installed(&self) -> Answered<Vec<Shown>> {
        self.ask(|link| Ok(list(link, None)?.map(|l| l.games.unwrap_or_default())))
    }

    /// … unless they are the list `known` ([`List::tag`]).
    pub fn installed_since(&self, known: Option<String>) -> Answered<List> {
        self.ask(|link| list(link, known))
    }

    /// The files of `game` there, for the player to see.
    pub fn game_files(&self, game: GameId) -> Answered<Listed> {
        self.files(game, false)
    }

    /// … to copy them now: `No::Running` while a game runs there, before that PC looks for a file.
    pub fn files_to_copy(&self, game: GameId) -> Answered<Listed> {
        self.files(game, true)
    }

    fn files(&self, game: GameId, now: bool) -> Answered<Listed> {
        self.ask(move |link| {
            let (mut all, mut text) = (Listed::default(), 0);
            send(link, &Request::Files { game, now })?;
            loop {
                match answer_of(link, WAIT_MOST)? {
                    Ok(Answer::Files {
                        list,
                        entries,
                        main,
                        left,
                        kept,
                        maybe_saves,
                        unnamed,
                        made_for,
                        options,
                        more,
                    }) => {
                        let none = entries.is_empty();
                        text += serde_json::to_vec(&entries).map_or(MOST_TEXT, |v| v.len());
                        all.entries.extend(entries);
                        if all.entries.len() > MOST_ENTRIES || text > MOST_TEXT {
                            return Err(wire::Error::Unknown);
                        }
                        (all.list, all.main, all.unnamed) = (list, main, unnamed);
                        (all.made_for, all.options) = (made_for.map(|m| fit_to_show(&m)), options);
                        all.left = left.iter().map(|n| fit_to_show(n)).collect();
                        all.kept = kept.into_iter().map(|k| Kept { path: fit_to_show(&k.path), why: k.why }).collect();
                        all.maybe_saves = maybe_saves.iter().map(|n| fit_to_show(n)).collect();
                        if !more || none {
                            return Ok(Ok(all));
                        }
                        send(link, &Request::More { list: all.list.clone(), from: all.entries.len() })?;
                    }
                    other => return refusal(other),
                }
            }
        })
    }

    /// Pieces of the files of `list` ([`Listed::list`]), up to the first that doesn't come. All are asked for before the
    /// first answer is read, so they are to be few enough for the questions to go through at once.
    pub fn pieces(&self, list: String, wants: Vec<Want>) -> Answered<Vec<Piece>> {
        self.ask(move |link| {
            for w in &wants {
                send(link, &Request::Piece { list: list.clone(), file: w.file, from: w.from, size: w.size })?;
            }
            let mut all: Vec<Piece> = vec![];
            for w in &wants {
                let piece = match answer_of(link, WAIT_MOST)? {
                    Ok(Answer::Piece) => Ok(Some(bytes(link, w.size)?)),
                    Ok(Answer::Changed) => Ok(None),
                    other => refusal(other)?,
                };
                // (The others have to be read all the same.)
                if all.last().is_none_or(|p| matches!(p, Ok(Some(_)))) {
                    all.push(piece);
                }
            }
            Ok(Ok(all))
        })
    }
}

fn bytes(link: &mut Link, size: usize) -> Result<Vec<u8>, wire::Error> {
    let mut bytes = vec![0; size];
    for part in bytes.chunks_mut(PIECE) {
        link.within(STALLED);
        link.read_exact(part)?;
    }
    Ok(bytes)
}

/// Which list this is, told by all that is in it.
pub(super) fn tag_of<T: serde::Serialize>(games: &[T]) -> String {
    let mut all = Sha256::new();
    games.iter().for_each(|g| all.update(serde_json::to_vec(g).unwrap_or_default()));
    all.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

impl Answering<'_> {
    fn may_have_games(&self) -> bool {
        self.inner.gives.lock().contains(&self.from)
    }

    /// Whether it may have this one: a PC game only by the second permission.
    fn may_have(&self, given: &Given) -> bool {
        self.may_have_games() && (!given.is_pc() || self.inner.gives_pc.lock().contains(&self.from))
    }

    /// The games that are installed, from the one at `from` on.
    pub fn installed(&mut self, link: &mut Link, from: usize, known: Option<String>) -> Result<Answer, wire::Error> {
        if self.may_have_games() && from == 0 {
            match self.app(link, |reply| Asked::Installed { reply })?.unwrap_or(Err(No::Failed)) {
                Ok(shown) => self.shown = shown,
                Err(no) => return Ok(Answer::No(no)),
            }
        }
        if !self.may_have_games() {
            self.shown = Installed::default();
            return Ok(Answer::No(No::Off));
        }
        let tag = (from == 0).then(|| tag_of(&self.shown.games));
        let (same, looking) = (tag.is_some() && tag == known, self.shown.looking);
        let (games, more) = if same { (vec![], false) } else { some(&self.shown.games, from) };
        Ok(Answer::Installed { games, more, tag, same, looking })
    }

    /// The files of `game`, as many as go in one message.
    pub fn files(&mut self, link: &mut Link, game: GameId, now: bool) -> Result<Answer, wire::Error> {
        if !self.may_have_games() {
            self.lists.clear();
            return Ok(Answer::No(No::Off));
        }
        if now && self.inner.playing.load(Ordering::Relaxed) {
            return Ok(Answer::No(No::Running));
        }
        let given = match self.app(link, |reply| Asked::Files { game, reply })?.unwrap_or(Err(No::Failed)) {
            Ok(given) => given,
            Err(no) => return Ok(Answer::No(no)),
        };
        let Ok(list) = new_announced_name() else { return Ok(Answer::No(No::Failed)) };
        self.lists.truncate(LISTS - 1);
        self.lists.insert(0, (list.clone(), Reader::new(given)));
        // (Looked at again there: the app may have taken a while.)
        Ok(self.more(&list, 0))
    }

    fn list(&mut self, list: &str) -> Option<&mut Reader> {
        // (The one that is read stays, however many games the page looks at meanwhile.)
        let at = self.lists.iter().position(|(l, _)| l == list)?;
        self.lists[..=at].rotate_right(1);
        self.lists.first_mut().map(|(_, r)| r)
    }

    pub fn more(&mut self, list: &str, from: usize) -> Answer {
        if !self.may_have_games() {
            self.lists.clear();
            return Answer::No(No::Off);
        }
        match self.list(list).map(|r| r.given()) {
            None => Answer::No(No::NotThere),
            Some(given) if !self.may_have(&given) => {
                self.lists.retain(|(l, _)| l != list);
                Answer::No(No::Off)
            }
            Some(given) => some_files(list, &given, from),
        }
    }

    pub fn piece_of(
        &mut self,
        link: &mut Link,
        list: &str,
        file: usize,
        from: u64,
        size: usize,
    ) -> Result<(), wire::Error> {
        let playing = self.inner.playing.load(Ordering::Relaxed);
        let given = self.list(list).map(|r| r.given());
        let may = given.map_or_else(|| self.may_have_games(), |g| self.may_have(&g));
        let answer = match self.list(list) {
            _ if !may => Err(Answer::No(No::Off)),
            _ if playing => Err(Answer::No(No::Running)),
            // (Of another connection, or too many others were asked for since: it has to be told anew.)
            None => Err(Answer::No(No::NotThere)),
            Some(_) if size > MOST_PIECE => Err(Answer::No(No::Failed)),
            Some(r) => r.read(file, from, size).map_err(|e| match e {
                NoPiece::Changed => Answer::Changed,
                NoPiece::Odd => Answer::No(No::Failed),
            }),
        };
        link.within(HELLO);
        let bytes = match answer {
            Err(no) => return wire::send(link, &no),
            Ok(bytes) => bytes,
        };
        wire::send(link, &Answer::Piece)?;
        for part in bytes.chunks(PIECE) {
            link.within(STALLED);
            link.write_all(part)?;
        }
        link.within(STALLED);
        Ok(link.flush()?)
    }
}

fn some_files(list: &str, given: &Given, from: usize) -> Answer {
    let (entries, more) = some(&given.entries, from);
    // (Many names only say that there are many. A login's is worth more than a save's.)
    let mut room = LIST / 4;
    let mut fits = |n: &str| {
        room = room.saturating_sub(n.len() + 32);
        room > 0
    };
    let left: Vec<String> = given.left.iter().take_while(|n| fits(n)).cloned().collect();
    let mut kept: Vec<Kept> = given.kept.clone();
    kept.sort_by_key(|k| k.why == Why::Save);
    let kept: Vec<Kept> = kept.into_iter().take_while(|k| fits(&k.path)).collect();
    let maybe_saves: Vec<String> = given.maybe_saves.iter().take_while(|n| fits(n)).cloned().collect();
    let all = given.left.len() + given.kept.len() + given.maybe_saves.len();
    let unnamed = all - left.len() - kept.len() - maybe_saves.len();
    Answer::Files {
        list: list.into(),
        more,
        entries,
        main: given.main.clone(),
        left,
        kept,
        maybe_saves,
        unnamed,
        made_for: given.made_for.clone(),
        options: given.options,
    }
}

#[cfg(test)]
mod tests;
