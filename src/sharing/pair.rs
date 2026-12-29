//! Making two PCs known to each other with a short code.
//!
//! One PC shows six digits, the player types them on the other. The code never goes over the
//! network, and nothing sent lets anyone try codes on their own: SPAKE2 gives a stranger one guess
//! per attempt, and both sides count the attempts.
//!
//! The two [`Side`]s are fixed, so a message can't be sent back to who sent it. Whether both had
//! the same code is proved last: each sends an HMAC over everything that has to be the same on
//! both PCs (both keys, both SPAKE2 messages and the connection itself), the typing one first.
//! Someone who ends both connections in the middle has two connections, so the proofs don't fit.

use super::identity::{PublicKey, from_hex, hex};
use super::link::Link;
use super::wire;
use parking_lot::Mutex;
use ring::{hkdf, hmac};
use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity as Name, Password, Spake2};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a code is good for.
pub const WINDOW: Duration = Duration::from_secs(3 * 60);
/// How often a code may be tried, on each side.
pub const TRIES: u8 = 3;
/// How long the showing PC gives one attempt, from its first message.
const ATTEMPT: Duration = Duration::from_secs(10);
/// How long the typing PC waits: another PC's attempt may be under way there.
const ANSWER: Duration = Duration::from_secs(15);
/// The version of these messages. Another one can't pair.
pub(super) const VERSION: u32 = 1;
/// The longest name of a PC that is shown.
const NAME: usize = 40;

/// Which part a PC has in the pairing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// It shows the code.
    Shows,
    /// The code is typed on it.
    Types,
}

#[derive(Serialize, Deserialize)]
struct Hello {
    version: u32,
    side: Side,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Message {
    /// A SPAKE2 message: the typing side's opens an attempt, the showing side's answers it.
    Exchange(String),
    /// This side had the right code.
    Proof(String),
    /// The code was wrong; so many tries are left.
    Wrong(u8),
    /// The code can't be used any more.
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The connection ended or took too long.
    Lost,
    /// The other side sent something that has no place here.
    Nonsense,
    /// The other PC's Lodestar pairs in another way (an older or newer version).
    Version(u32),
    /// Both show a code, or both want one typed.
    SameSide,
    /// The code was wrong; so many tries are left.
    Wrong(u8),
    /// The code is used up, or its time is over: a new one is needed.
    Over,
    /// The other PC didn't have the code it should have shown.
    Faked,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Lost => f.write_str("the connection ended"),
            Error::Nonsense => f.write_str("the other side sent something else"),
            Error::Version(v) => write!(f, "the other PC pairs with version {v}"),
            Error::SameSide => f.write_str("both PCs have the same part"),
            Error::Wrong(left) => write!(f, "wrong code, {left} tries left"),
            Error::Over => f.write_str("the code can't be used any more"),
            Error::Faked => f.write_str("the other PC doesn't have the code"),
        }
    }
}

impl From<wire::Error> for Error {
    fn from(e: wire::Error) -> Self {
        match e {
            wire::Error::Io(_) => Error::Lost,
            wire::Error::TooLong(_) | wire::Error::Unknown => Error::Nonsense,
        }
    }
}

/// `name` as another PC sent it, fit to be shown: one short line without characters that show as
/// nothing or turn the text around. None when nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    clean_text(name, NAME)
}

/// … at most `most` characters of it.
pub fn clean_text(name: &str, most: usize) -> Option<String> {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}')
    };
    let shown: String = name.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !odd(*c)).collect();
    let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(most).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_string())
}

/// The first thing on a pairing connection, the same way round from both ends: which part each
/// has and what it is called. The other PC's name; nothing proves it yet.
pub fn greet(link: &mut Link, side: Side, name: &str) -> Result<String, Error> {
    wire::send(link, &Hello { version: VERSION, side, name: name.to_string() })?;
    let other: Hello = wire::receive(link, wire::SMALL)?;
    if other.version != VERSION {
        return Err(Error::Version(other.version));
    }
    if other.side == side {
        return Err(Error::SameSide);
    }
    Ok(clean_name(&other.name).unwrap_or_else(|| "PC".into()))
}

/// What has to be the same on both PCs, seen from either.
struct Both<'a> {
    shows: &'a PublicKey,
    types: &'a PublicKey,
    binding: [u8; 32],
}

impl<'a> Both<'a> {
    fn new(link: &Link, side: Side, me: &'a PublicKey, other: &'a PublicKey) -> Result<Both<'a>, Error> {
        let (shows, types) = if side == Side::Shows { (me, other) } else { (other, me) };
        Ok(Both { shows, types, binding: link.binding().map_err(|_| Error::Lost)? })
    }

    /// Who the two are, for SPAKE2.
    fn names(&self) -> (Name, Name) {
        let name = |part: &[u8], key: &PublicKey| Name::new(&[b"lodestar-pair/1 ", part, b" ", key.bytes()].concat());
        (name(b"shows", self.shows), name(b"types", self.types))
    }

    /// The key `side` proves with that it had the code. `secret`: what SPAKE2 gave.
    fn proof_key(&self, secret: &[u8], side: Side) -> Result<hmac::Key, Error> {
        let label: [&[u8]; 1] = [if side == Side::Shows { b"proof of shows" } else { b"proof of types" }];
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"lodestar-pair/1").extract(secret);
        let key = prk.expand(&label, hmac::HMAC_SHA256).map_err(|_| Error::Nonsense)?;
        Ok(hmac::Key::from(key))
    }

    /// What is proved. Every part has its length before it, so no two sets of parts read alike.
    fn text(&self, side: Side, of_types: &[u8], of_shows: &[u8]) -> Vec<u8> {
        let side: &[u8] = if side == Side::Shows { b"shows" } else { b"types" };
        let parts: [&[u8]; 7] =
            [b"lodestar-pair/1", side, self.shows.bytes(), self.types.bytes(), of_types, of_shows, &self.binding];
        parts.iter().flat_map(|p| (p.len() as u32).to_be_bytes().into_iter().chain(p.iter().copied())).collect()
    }
}

/// A code this PC shows, and what is left of it.
pub struct ShownCode {
    digits: String,
    until: Instant,
    /// Tries left; None once it paired a PC.
    left: Mutex<Option<u8>>,
    /// Held by the attempt under way: there is one at a time.
    attempt: Mutex<()>,
}

/// (The code itself never gets into a log.)
impl std::fmt::Debug for ShownCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ShownCode({:?} tries left)", self.left.lock())
    }
}

impl ShownCode {
    pub fn new() -> Result<ShownCode, String> {
        Ok(ShownCode::with(random_digits()?, WINDOW))
    }

    fn with(digits: String, time: Duration) -> ShownCode {
        ShownCode { digits, until: Instant::now() + time, left: Mutex::new(Some(TRIES)), attempt: Mutex::new(()) }
    }

    pub fn digits(&self) -> &str {
        &self.digits
    }

    /// The time it is still good for.
    pub fn time_left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }

    /// It can still pair a PC.
    #[cfg(test)]
    pub fn open(&self) -> bool {
        !self.time_left().is_zero() && self.left.lock().is_some_and(|n| n > 0)
    }

    /// It can't pair a PC any more, and didn't. (While it is being tried that isn't known.)
    pub fn dead(&self) -> bool {
        let Some(_none) = self.attempt.try_lock() else { return false };
        self.left.lock().is_some_and(|n| n == 0) || (self.time_left().is_zero() && self.left.lock().is_some())
    }

    /// Take one try, for good. None: there is none to take.
    fn take_try(&self) -> Option<u8> {
        if self.time_left().is_zero() {
            return None;
        }
        let mut left = self.left.lock();
        let now = left.filter(|n| *n > 0)? - 1;
        *left = Some(now);
        Some(now)
    }

    /// Wait for the other PC (greeted already) to try a code, once. Ok: it had the right one, and
    /// this code is used up. After [`Error::Wrong`] it may try again on the same connection.
    /// `right` runs before the other PC hears that its code was right, as it may call at once;
    /// false: the player doesn't want it any more.
    pub fn answer(&self, link: &mut Link, me: &PublicKey, right: impl FnOnce() -> bool) -> Result<(), Error> {
        link.within(self.time_left());
        let of_types = match wire::receive(link, wire::SMALL)? {
            Message::Exchange(m) => from_hex(&m).ok_or(Error::Nonsense)?,
            _ => return Err(Error::Nonsense),
        };
        link.within(ATTEMPT);
        let Some(_one) = self.attempt.try_lock_for(ATTEMPT) else { return Err(Error::Lost) };
        // (The time counts from here for the one whose turn it is now.)
        link.within(ATTEMPT);
        // The try is gone before anything is told, however this ends: a guess that hangs up
        // instead of proving itself would be free otherwise.
        let Some(left) = self.take_try() else {
            wire::send(link, &Message::Over)?;
            return Err(Error::Over);
        };
        let other = link.peer();
        let both = Both::new(link, Side::Shows, me, &other)?;
        let (shows, types) = both.names();
        let (spake, of_shows) = Spake2::<Ed25519Group>::start_a(&Password::new(&self.digits), &shows, &types);
        let secret = spake.finish(&of_types).map_err(|_| Error::Nonsense)?;
        wire::send(link, &Message::Exchange(hex(&of_shows)))?;
        let proof = match wire::receive(link, wire::SMALL)? {
            Message::Proof(p) => from_hex(&p).ok_or(Error::Nonsense)?,
            _ => return Err(Error::Nonsense),
        };
        let text = both.text(Side::Types, &of_types, &of_shows);
        // (ring compares in constant time.)
        if hmac::verify(&both.proof_key(&secret, Side::Types)?, &text, &proof).is_err() {
            wire::send(link, &if left > 0 { Message::Wrong(left) } else { Message::Over })?;
            return Err(if left > 0 { Error::Wrong(left) } else { Error::Over });
        }
        // One code pairs one PC.
        *self.left.lock() = None;
        if !right() {
            wire::send(link, &Message::Over)?;
            return Err(Error::Over);
        }
        let mine = hmac::sign(&both.proof_key(&secret, Side::Shows)?, &both.text(Side::Shows, &of_types, &of_shows));
        wire::send(link, &Message::Proof(hex(mine.as_ref()))).map_err(Error::from)
    }
}

/// Six digits, every one as likely as any other.
fn random_digits() -> Result<String, String> {
    const CODES: u32 = 1_000_000;
    let rng = ring::rand::SystemRandom::new();
    loop {
        let random = ring::rand::generate::<[u8; 4]>(&rng).map_err(|_| "the system gave no random numbers")?;
        let n = u32::from_be_bytes(random.expose());
        // (The last, incomplete round of the million would make its codes more likely.)
        if n < u32::MAX / CODES * CODES {
            return Ok(format!("{:06}", n % CODES));
        }
    }
}

/// The codes typed on this PC. A PC that only pretends to show the code gets one guess each time
/// one is typed, so they are counted here too, for as long as Lodestar runs.
#[derive(Default)]
pub struct TypedCodes {
    codes: HashMap<String, u8>,
}

impl TypedCodes {
    /// `digits` was typed: false when it was typed too often, and must not be used again.
    fn count(&mut self, digits: &str) -> bool {
        let n = self.codes.entry(digits.to_string()).or_default();
        *n = n.saturating_add(1);
        *n <= TRIES
    }
}

/// The digits of a code as typed (`123 456`, `123-456`). None: not a code.
pub fn digits_of(typed: &str) -> Option<String> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

/// Try the code `digits` ([`digits_of`]) with the PC at the other end (greeted already). Ok: it
/// is the PC that shows it. The caller keeps the tries of its own window; `typed` those of the code.
pub fn try_code(link: &mut Link, me: &PublicKey, digits: &str, typed: &Mutex<TypedCodes>) -> Result<(), Error> {
    if !typed.lock().count(digits) {
        return Err(Error::Over);
    }
    link.within(ANSWER);
    let other = link.peer();
    let both = Both::new(link, Side::Types, me, &other)?;
    let (shows, types) = both.names();
    let (spake, of_types) = Spake2::<Ed25519Group>::start_b(&Password::new(digits), &shows, &types);
    wire::send(link, &Message::Exchange(hex(&of_types)))?;
    let of_shows = match wire::receive(link, wire::SMALL)? {
        Message::Exchange(m) => from_hex(&m).ok_or(Error::Nonsense)?,
        Message::Over => return Err(Error::Over),
        _ => return Err(Error::Nonsense),
    };
    let secret = spake.finish(&of_shows).map_err(|_| Error::Nonsense)?;
    let mine = hmac::sign(&both.proof_key(&secret, Side::Types)?, &both.text(Side::Types, &of_types, &of_shows));
    wire::send(link, &Message::Proof(hex(mine.as_ref())))?;
    let proof = match wire::receive(link, wire::SMALL)? {
        Message::Proof(p) => from_hex(&p).ok_or(Error::Nonsense)?,
        Message::Wrong(left) => return Err(Error::Wrong(left.min(TRIES))),
        Message::Over => return Err(Error::Over),
        Message::Exchange(_) => return Err(Error::Nonsense),
    };
    let text = both.text(Side::Shows, &of_types, &of_shows);
    hmac::verify(&both.proof_key(&secret, Side::Shows)?, &text, &proof).map_err(|_| Error::Faked)
}

#[cfg(test)]
mod tests;
