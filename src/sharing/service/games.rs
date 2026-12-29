//! Copying games between two paired PCs. The one that wants a game asks what files it has, and then for one piece
//! after another; each is a question of its own, so that saves can go in between.
//!
//! A PC gives games only to those the player allowed it to (`Service::set_gives`). That is looked at for each piece:
//! switched off, the next one isn't sent.

use super::super::copy::give::{Given, NoPiece, Reader};
use super::super::copy::list::{Entry, MOST_ENTRIES};
use super::super::find::new_announced_name;
use super::super::link::Link;
use super::super::wire;
use super::links::{Answer, HELLO, Request};
use super::saves::{Answered, Answering, Asked, Asker, LIST, LIST_PIECE, PIECE, STALLED, WAIT_MOST};
use super::saves::{answer_of, refusal, send};
use crate::model::GameId;
use crate::saves::received::No;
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
    /// Its name there, for [`Asker::piece`]: only as long as the connection lasts.
    pub list: String,
    pub entries: Vec<Entry>,
    /// What starts it.
    pub main: String,
    /// The files that stay there: BIOS files, keys, licences.
    pub left: Vec<String>,
}

impl Asker {
    /// The files of `game` there.
    pub fn game_files(&self, game: GameId) -> Answered<Listed> {
        self.ask(move |link| {
            let (mut all, mut text) = (Listed::default(), 0);
            send(link, &Request::Files { game })?;
            loop {
                match answer_of(link, WAIT_MOST)? {
                    Ok(Answer::Files { list, entries, main, left, more }) => {
                        let none = entries.is_empty();
                        text += serde_json::to_vec(&entries).map_or(MOST_TEXT, |v| v.len());
                        all.entries.extend(entries);
                        if all.entries.len() > MOST_ENTRIES || text > MOST_TEXT {
                            return Err(wire::Error::Unknown);
                        }
                        (all.list, all.main, all.left) = (list, main, left);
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

    /// `size` bytes of a file of `list` ([`Listed::list`]), by its place there. None: the file isn't that one any more.
    pub fn piece(&self, list: String, file: usize, from: u64, size: usize) -> Answered<Option<Vec<u8>>> {
        self.ask(move |link| {
            send(link, &Request::Piece { list, file, from, size })?;
            match answer_of(link, WAIT_MOST)? {
                Ok(Answer::Piece) => {
                    let mut bytes = vec![0; size];
                    for part in bytes.chunks_mut(PIECE) {
                        link.within(STALLED);
                        link.read_exact(part)?;
                    }
                    Ok(Ok(Some(bytes)))
                }
                Ok(Answer::Changed) => Ok(Ok(None)),
                other => refusal::<Option<Vec<u8>>>(other),
            }
        })
    }
}

impl Answering<'_> {
    fn may_have_games(&self) -> bool {
        self.inner.gives.lock().contains(&self.from)
    }

    /// The files of `game`, as many as go in one message.
    pub fn files(&mut self, link: &mut Link, game: GameId) -> Result<Answer, wire::Error> {
        if !self.may_have_games() {
            self.lists.clear();
            return Ok(Answer::No(No::Off));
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
        self.list(list).map_or(Answer::No(No::NotThere), |r| some_files(list, r.given(), from))
    }

    pub fn piece_of(
        &mut self,
        link: &mut Link,
        list: &str,
        file: usize,
        from: u64,
        size: usize,
    ) -> Result<(), wire::Error> {
        let (may, playing) = (self.may_have_games(), self.inner.playing.load(Ordering::Relaxed));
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
    let (mut entries, mut size) = (vec![], 0);
    for e in given.entries.iter().skip(from) {
        size += serde_json::to_vec(e).map_or(0, |v| v.len());
        if size > LIST_PIECE && !entries.is_empty() {
            break;
        }
        entries.push(e.clone());
    }
    // (Many names only say that there are many.)
    let mut room = LIST / 4;
    let left = given.left.iter().take_while(|n| {
        room = room.saturating_sub(n.len() + 8);
        room > 0
    });
    Answer::Files {
        list: list.into(),
        more: from + entries.len() < given.entries.len(),
        entries,
        main: given.main.clone(),
        left: left.cloned().collect(),
    }
}

#[cfg(test)]
mod tests;
