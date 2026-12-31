//! Saves between two paired PCs. The PC that wants them asks; the other one's app says what may go
//! ([`Question`]), and a zip is sent as it is. Nothing here decides anything about saves: what came is read, checked
//! and compared by the save backups (`saves::worker::pcs`).
//!
//! What takes a moment on the answering side (its saves are being packed) is answered with [`Answer::Wait`] now and
//! then, so that a PC that is gone is told from a busy one.

use super::super::copy::give::{Given, Reader};
use super::super::games::{Shown, Told};
use super::super::link::Link;
use super::super::wire;
use super::links::{Answer, HELLO, Request};
use super::steps::Said;
use super::{Inner, PublicKey};
use crate::model::GameId;
use crate::saves::received::No;
use crate::saves::received::note::State;
use crate::saves::worker::pcs::Made;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How often the asking side hears that it is still being worked on.
const WAIT: Duration = Duration::from_secs(2);
/// … and how long at most.
pub(super) const WAIT_MOST: Duration = Duration::from_secs(10 * 60);
/// Nothing went through for this long: the connection is gone.
pub(super) const STALLED: Duration = Duration::from_secs(20);
/// Before saves are replaced, the other PC has to say this fast that they are still the same.
const STILL: Duration = Duration::from_secs(45);
/// So often it is looked whether that is still wanted.
const LOOK: Duration = Duration::from_millis(50);
/// The largest zip taken.
const MOST_BYTES: u64 = 16 << 30;
/// Room left on the drive.
const MARGIN: u64 = 1 << 30;
pub(super) const PIECE: usize = 64 * 1024;
/// The largest message with a list in it.
pub(super) const LIST: usize = 1 << 20;
/// How much of a list goes in one message, and the most games taken of one PC.
pub(super) const LIST_PIECE: usize = LIST / 4;
const MOST_GAMES: usize = 100_000;
/// … and how long a list that is.
const MOST_LIST: usize = 32 << 20;
/// A transfer slower than this (bytes a second) isn't one on a home network. Its first minute is free.
const SLOWEST: u64 = 100_000;

/// What a paired PC wants of this one's saves. The app answers; a dropped reply is "failed".
pub struct Question {
    pub from: PublicKey,
    pub what: Asked,
}

pub enum Asked {
    /// Which games there are.
    Games { reply: Sender<Vec<Told>> },
    /// `game`'s saves, unless they are `known`.
    Saves { game: GameId, known: Option<String>, reply: Sender<Result<Option<Made>, No>> },
    /// Whether its saves are still `digest`, and stay so: that PC puts them in their place now.
    Still { game: GameId, digest: String, reply: Sender<Result<(), No>> },
    /// That PC has the saves `digest` now (the game is `theirs` there), and its own are `state`.
    Settled { game: GameId, theirs: GameId, digest: String, state: State },
    /// It wants to send the saves of these.
    Offer { games: Vec<GameId>, reply: Sender<Result<(), No>> },
    /// It has other saves of these now, and which.
    News { games: Vec<(GameId, String)>, reply: Sender<Result<(), No>> },
    /// Whether `game`'s saves are others than the `known`: which.
    Newer { game: GameId, known: Option<String>, reply: Sender<Result<Option<State>, No>> },
    /// Which games are installed, to be copied there.
    Installed { reply: Sender<Result<Installed, No>> },
    /// What of the library is to be the same there. (Also when that is off here, to know that it is wanted.)
    InStep { reply: Sender<Result<Arc<Said>, No>> },
    /// The files of `game`, to be copied there.
    Files { game: GameId, reply: Sender<Result<Arc<Given>, No>> },
}

/// The games of a PC that another one may copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub games: Vec<Shown>,
    /// Not all of them were looked at yet: more can be copied soon.
    pub looking: bool,
}

/// Why asking the other PC came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Not {
    /// It isn't connected, or the connection ended.
    Connected,
    /// Its Lodestar is older and doesn't know this.
    Older,
    /// It says no.
    No(No),
    /// Not enough room here: needed, free.
    Room(u64, u64),
    /// What came isn't what was sent, or it can't be written.
    Failed(String),
}

/// The saves that came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Got {
    pub zip: PathBuf,
    pub state: State,
    pub held: Vec<(usize, String)>,
}

/// How much of the zip is here: (bytes, of); and whether it is still wanted.
#[derive(Clone, Default)]
pub struct Progress(Arc<(AtomicU64, AtomicU64)>, Arc<AtomicBool>);

impl Progress {
    pub fn now(&self) -> (u64, u64) {
        (self.0.0.load(Ordering::Relaxed), self.0.1.load(Ordering::Relaxed))
    }

    /// Nobody waits for it any more.
    pub fn stop(&self) {
        self.1.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }
}

/// To ask a paired PC, from any thread.
#[derive(Clone)]
pub struct Asker {
    pub(super) inner: Arc<Inner>,
    pub(super) key: PublicKey,
}

pub(super) type Answered<T> = Receiver<Result<T, Not>>;

impl Asker {
    /// `f` on the connection; its answer comes on the channel (closed without one: the connection ended).
    pub(super) fn ask<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Link) -> Result<Result<T, Not>, wire::Error> + Send + 'static,
    ) -> Answered<T> {
        let (reply, answered) = bounded(1);
        let inner = self.inner.clone();
        let job = Box::new(move |link: &mut Link| {
            let (said, end) = match f(link) {
                Ok(said) if link.ended() => (said, Err(wire::Error::Unknown)),
                Ok(said) => (said, Ok(())),
                Err(e) => (Err(Not::Connected), Err(e)),
            };
            let _ = reply.send(said);
            (inner.wake)();
            end
        });
        // (Not connected: the job is dropped, and the channel closed.)
        self.inner.links.lock().ask(&self.key, job);
        answered
    }

    pub fn games(&self) -> Answered<Vec<Told>> {
        self.ask(|link| {
            whole(
                link,
                |from| Request::Games { from },
                |a| match a {
                    Answer::Games { games, more } => Ok((games, more)),
                    other => Err(Box::new(other)),
                },
            )
        })
    }

    /// `game`'s saves, into the folder `dir`. None: they are `known`.
    pub fn saves(
        &self,
        game: GameId,
        known: Option<String>,
        dir: PathBuf,
        progress: Progress,
    ) -> Answered<Option<Got>> {
        self.ask(move |link| {
            send(link, &Request::Saves { game, known })?;
            match answer_while(link, WAIT_MOST, &|| !progress.stopped())? {
                Ok(Answer::Saves { state, .. }) if state.bytes > crate::saves::archive::RECEIVED_BYTES => {
                    // (Said before it is sent for nothing. What comes isn't read.)
                    link.end();
                    Ok(Err(Not::Failed("it is too large".into())))
                }
                Ok(Answer::Saves { size, sha, state, held }) => {
                    let zip = match receive_zip(link, &dir, size, &sha, &progress) {
                        Ok(zip) => zip,
                        Err(Broken::Here(not)) => {
                            log::warn!("sharing: saves not taken: {not:?}");
                            // What still comes isn't read: this connection can't be used any more.
                            if progress.now() != (size, size) {
                                link.end();
                            }
                            return Ok(Err(not));
                        }
                        Err(Broken::Link(e)) => return Err(e),
                    };
                    Ok(Ok(Some(Got { zip, state, held })))
                }
                Ok(Answer::Same) => Ok(Ok(None)),
                other => refusal(other),
            }
        })
    }

    /// Whether `game`'s saves there are still `digest`. Waits for the answer as long as it is `wanted`.
    pub fn still(&self, game: GameId, digest: &str, wanted: &dyn Fn() -> bool) -> Result<(), Not> {
        let request = Request::Still { game, digest: digest.into() };
        let said = self.ask(move |link| {
            send(link, &request)?;
            yes(answer_of(link, STILL)?)
        });
        let until = Instant::now() + STILL;
        while wanted() && Instant::now() < until {
            match said.recv_timeout(LOOK) {
                Err(RecvTimeoutError::Timeout) => {}
                answer => return answer.unwrap_or(Err(Not::Connected)),
            }
        }
        Err(Not::Connected)
    }

    /// Tell it that its saves `digest` are here now, among `state`.
    pub fn settled(&self, game: GameId, theirs: GameId, digest: String, state: State) {
        self.ask(move |link| {
            send(link, &Request::Settled { game, theirs, digest, state })?;
            yes(answer_of(link, STILL)?)
        });
    }

    pub fn offer(&self, games: Vec<GameId>) -> Answered<()> {
        self.ask(move |link| {
            send(link, &Request::Offer { games })?;
            yes(answer_of(link, STILL)?)
        })
    }

    /// Which saves of `game` it has now, unless they are the `known`.
    pub fn newer(&self, game: GameId, known: Option<String>) -> Answered<Option<State>> {
        self.ask(move |link| {
            send(link, &Request::Newer { game, known })?;
            match answer_of(link, STILL)? {
                Ok(Answer::Now(state)) => Ok(Ok(Some(state))),
                Ok(Answer::Same) => Ok(Ok(None)),
                other => refusal(other),
            }
        })
    }

    /// Tell it that the saves of these are other ones now.
    pub fn news(&self, games: Vec<(GameId, String)>) -> Answered<()> {
        self.ask(move |link| {
            send(link, &Request::News { games })?;
            yes(answer_of(link, STILL)?)
        })
    }
}

pub(super) fn send(link: &mut Link, request: &Request) -> Result<(), wire::Error> {
    link.within(HELLO);
    wire::send(link, request)
}

/// The answer, once the other PC is done with it.
pub(super) fn answer_of(link: &mut Link, most: Duration) -> Result<Result<Answer, Not>, wire::Error> {
    answer_while(link, most, &|| true)
}

/// The same while it is `wanted`. (Then the connection ends: what still comes would be taken for another answer.)
fn answer_while(
    link: &mut Link,
    most: Duration,
    wanted: &dyn Fn() -> bool,
) -> Result<Result<Answer, Not>, wire::Error> {
    let until = Instant::now() + most;
    loop {
        link.within(STALLED);
        match wire::receive(link, LIST)? {
            Answer::Wait if Instant::now() > until || !wanted() => return Err(wire::Error::Unknown),
            Answer::Wait => {}
            Answer::No(no) => return Ok(Err(Not::No(no))),
            Answer::Unknown => return Ok(Err(Not::Older)),
            other => return Ok(Ok(other)),
        }
    }
}

/// Another answer than was asked for ends the connection.
pub(super) fn refusal<T>(said: Result<Answer, Not>) -> Result<Result<T, Not>, wire::Error> {
    said.map_or_else(|not| Ok(Err(not)), |_| Err(wire::Error::Unknown))
}

fn yes(said: Result<Answer, Not>) -> Result<Result<(), Not>, wire::Error> {
    match said {
        Ok(Answer::Yes) => Ok(Ok(())),
        other => refusal(other),
    }
}

enum Broken {
    Link(wire::Error),
    Here(Not),
}

impl From<std::io::Error> for Broken {
    fn from(e: std::io::Error) -> Self {
        Broken::Link(e.into())
    }
}

/// The `size` bytes that come next, as `<sha>.zip` in `dir`. A name with `.part` until all of it is there and is
/// what was sent; that is removed when it isn't.
fn receive_zip(link: &mut Link, dir: &Path, size: u64, sha: &str, progress: &Progress) -> Result<PathBuf, Broken> {
    let here = |e: std::io::Error| Broken::Here(Not::Failed(e.to_string()));
    let plain = sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit());
    if !plain || size > MOST_BYTES {
        return Err(Broken::Here(Not::Failed("it is too large, or not described in full".into())));
    }
    std::fs::create_dir_all(dir).map_err(here)?;
    let free = crate::saves::restore::free_space(dir).unwrap_or(u64::MAX);
    if free < size.saturating_add(MARGIN) {
        return Err(Broken::Here(Not::Room(size.saturating_add(MARGIN), free)));
    }
    let zip = dir.join(format!("{sha}.zip"));
    let part = dir.join(format!("{sha}.part"));
    let done = (|| {
        let mut file = std::fs::File::create(&part).map_err(here)?;
        let (mut hash, mut left) = (Sha256::new(), size);
        let mut buf = vec![0; PIECE];
        progress.0.1.store(size, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(60 + size / SLOWEST);
        while left > 0 {
            let n = left.min(PIECE as u64) as usize;
            if progress.stopped() || Instant::now() > until {
                return Err(Broken::Here(Not::Failed("it was stopped".into())));
            }
            link.within(STALLED);
            link.read_exact(&mut buf[..n])?;
            hash.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(here)?;
            left -= n as u64;
            progress.0.0.store(size - left, Ordering::Relaxed);
        }
        if crate::saves::archive::hex(&hash.finalize()) != sha {
            return Err(Broken::Here(Not::Failed("it isn't what was sent".into())));
        }
        file.sync_all().map_err(here)?;
        std::fs::rename(&part, &zip).map_err(here)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done.map(|()| zip)
}

/// What answers the paired PC `from` on one connection.
pub(super) struct Answering<'a> {
    pub inner: &'a Arc<Inner>,
    pub from: PublicKey,
    /// The games, while they are being told in pieces.
    pub told: Vec<Told>,
    /// … those that may be copied, likewise.
    pub shown: Installed,
    /// … what is to be the same on both PCs, likewise.
    pub said: Option<Arc<Said>>,
    /// The last games it asked for the files of, to copy them, with the name of each list.
    pub lists: Vec<(String, Reader)>,
}

impl Answering<'_> {
    /// Hand it to the app, and wait for what it says. None: nothing, or too late.
    pub(super) fn app<T>(
        &self,
        link: &mut Link,
        what: impl FnOnce(Sender<T>) -> Asked,
    ) -> Result<Option<T>, wire::Error> {
        let (reply, said) = bounded(1);
        let _ = self.inner.questions.send(Question { from: self.from, what: what(reply) });
        (self.inner.wake)();
        let since = Instant::now();
        loop {
            match said.recv_timeout(WAIT) {
                Ok(said) => return Ok(Some(said)),
                Err(RecvTimeoutError::Timeout) if since.elapsed() < WAIT_MOST => {
                    link.within(HELLO);
                    wire::send(link, &Answer::Wait)?;
                }
                Err(_) => return Ok(None),
            }
        }
    }

    pub fn answer(&mut self, link: &mut Link, asked: Request) -> Result<(), wire::Error> {
        let done = |r: Option<Result<(), No>>| match r.unwrap_or(Err(No::Failed)) {
            Ok(()) => Answer::Yes,
            Err(no) => Answer::No(no),
        };
        let answer = match asked {
            Request::Ping => Answer::Pong,
            Request::Games { from } => {
                if from == 0 {
                    self.told = self.app(link, |reply| Asked::Games { reply })?.unwrap_or_default();
                }
                let (games, more) = some(&self.told, from);
                Answer::Games { games, more }
            }
            Request::Saves { game, known } => {
                match self.app(link, |reply| Asked::Saves { game, known, reply })?.unwrap_or(Err(No::Failed)) {
                    Ok(Some(made)) => return send_zip(link, made),
                    Ok(None) => Answer::Same,
                    Err(no) => Answer::No(no),
                }
            }
            Request::Still { game, digest } => done(self.app(link, |reply| Asked::Still { game, digest, reply })?),
            Request::Settled { game, theirs, digest, state } => {
                let _ = self
                    .inner
                    .questions
                    .send(Question { from: self.from, what: Asked::Settled { game, theirs, digest, state } });
                (self.inner.wake)();
                Answer::Yes
            }
            Request::Offer { games } => done(self.app(link, |reply| Asked::Offer { games, reply })?),
            Request::News { games } => done(self.app(link, |reply| Asked::News { games, reply })?),
            Request::Newer { game, known } => {
                match self.app(link, |reply| Asked::Newer { game, known, reply })?.unwrap_or(Err(No::Failed)) {
                    Ok(Some(state)) => Answer::Now(state),
                    Ok(None) => Answer::Same,
                    Err(no) => Answer::No(no),
                }
            }
            Request::Installed { from, known } => self.installed(link, from, known)?,
            Request::Step { from, known } => self.step(link, from, known)?,
            Request::Files { game, now } => self.files(link, game, now)?,
            Request::More { list, from } => self.more(&list, from),
            Request::Piece { list, file, from, size } => return self.piece_of(link, &list, file, from, size),
        };
        link.within(HELLO);
        wire::send(link, &answer)
    }
}

/// Those of `all` from the one at `from` on, as many as go in one message; and whether there are more.
pub(super) fn some<T: Clone + serde::Serialize>(all: &[T], from: usize) -> (Vec<T>, bool) {
    let (mut part, mut size) = (vec![], 0);
    for t in all.iter().skip(from) {
        size += serde_json::to_vec(t).map_or(0, |v| v.len());
        if size > LIST_PIECE && !part.is_empty() {
            break;
        }
        part.push(t.clone());
    }
    let more = from.saturating_add(part.len()) < all.len();
    (part, more)
}

/// A list of games, asked for piece by piece: `want` from a place on, and `read` what came.
pub(super) fn whole<T: serde::Serialize>(
    link: &mut Link,
    want: impl Fn(usize) -> Request,
    read: impl Fn(Answer) -> Result<(Vec<T>, bool), Box<Answer>>,
) -> Result<Result<Vec<T>, Not>, wire::Error> {
    let (mut all, mut long) = (vec![], 0);
    loop {
        send(link, &want(all.len()))?;
        let (part, more) = match answer_of(link, WAIT_MOST)? {
            Ok(a) => match read(a) {
                Ok(got) => got,
                Err(other) => return refusal(Ok(*other)),
            },
            Err(not) => return refusal(Err(not)),
        };
        let none = part.is_empty();
        long += serde_json::to_vec(&part).map_or(MOST_LIST, |v| v.len());
        if long > MOST_LIST {
            return Err(wire::Error::Unknown);
        }
        all.extend(part);
        if !more || none || all.len() > MOST_GAMES {
            return Ok(Ok(all));
        }
    }
}

/// Removes the zip once it is sent, or can't be.
struct Remove<'a>(&'a Path);

impl Drop for Remove<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

fn send_zip(link: &mut Link, made: Made) -> Result<(), wire::Error> {
    let _remove = Remove(&made.zip);
    let told =
        Answer::Saves { size: made.size, sha: made.sha.clone(), state: made.state.clone(), held: made.held.clone() };
    link.within(HELLO);
    let file = std::fs::File::open(&made.zip);
    let mut file = match file {
        // (So many settings beside a few saves: not a game.)
        Ok(f) if serde_json::to_vec(&told).is_ok_and(|t| t.len() < LIST) => f.take(made.size),
        _ => return wire::send(link, &Answer::No(No::Failed)),
    };
    wire::send(link, &told)?;
    let mut buf = vec![0; PIECE];
    let mut left = made.size;
    while left > 0 {
        let n = file.read(&mut buf)?;
        if n == 0 {
            // It is shorter than was said: the other side can't go on from here.
            return Err(wire::Error::Unknown);
        }
        link.within(STALLED);
        link.write_all(&buf[..n])?;
        left -= n as u64;
    }
    link.within(STALLED);
    Ok(link.flush()?)
}

#[cfg(test)]
pub(super) mod tests;
