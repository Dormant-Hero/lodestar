//! What two Lodestars send each other on a [`Link`](super::link::Link): messages in JSON, each
//! with its length before it. The length is checked before anything is read or kept, so the other
//! side can't fill the memory.

use serde::{Serialize, de::DeserializeOwned};
use std::io::{Read, Write};

/// The largest message read before the two PCs are paired.
pub const SMALL: usize = 4 * 1024;

#[derive(Debug)]
pub enum Error {
    /// The connection ended, or took too long.
    Io(std::io::Error),
    /// Longer than it may be.
    TooLong(usize),
    /// Not a message this Lodestar knows: broken, or a newer one's.
    Unknown,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "the connection failed: {e}"),
            Error::TooLong(n) => write!(f, "a message of {n} bytes is too long"),
            Error::Unknown => write!(f, "a message couldn't be understood"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub fn send(to: &mut impl Write, message: &impl Serialize) -> Result<(), Error> {
    let body = serde_json::to_vec(message).map_err(|_| Error::Unknown)?;
    let len = u32::try_from(body.len()).map_err(|_| Error::TooLong(body.len()))?;
    // (In one piece: one TLS record for a small message.)
    to.write_all(&[&len.to_be_bytes()[..], &body].concat())?;
    to.flush()?;
    Ok(())
}

/// The next message, of at most `most` bytes.
pub fn receive<T: DeserializeOwned>(from: &mut impl Read, most: usize) -> Result<T, Error> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > most {
        return Err(Error::TooLong(len));
    }
    let mut body = vec![0; len];
    from.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|_| Error::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_comes_back_as_sent() {
        let mut sent = vec![];
        send(&mut sent, &("hello", 7)).unwrap();
        send(&mut sent, &"next").unwrap();
        let mut from = &sent[..];
        assert_eq!(receive::<(String, u32)>(&mut from, SMALL).unwrap(), ("hello".into(), 7));
        assert_eq!(receive::<String>(&mut from, SMALL).unwrap(), "next");
        assert!(matches!(receive::<String>(&mut from, SMALL), Err(Error::Io(_))));
    }

    #[test]
    fn a_long_or_broken_message_is_refused() {
        // (Only its length came: nothing is waited for, or kept, of the rest.)
        let huge = u32::MAX.to_be_bytes();
        assert!(matches!(receive::<String>(&mut &huge[..], SMALL), Err(Error::TooLong(_))));
        let mut sent = vec![];
        send(&mut sent, &"x".repeat(100)).unwrap();
        assert!(matches!(receive::<String>(&mut &sent[..], 50), Err(Error::TooLong(102))));
        assert!(matches!(receive::<u32>(&mut &sent[..], SMALL), Err(Error::Unknown)));
        assert!(matches!(receive::<String>(&mut &sent[..40], SMALL), Err(Error::Io(_))));
    }
}
