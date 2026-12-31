//! Reading DER, the form certificates and signatures are written in: a tag, a length, the content.
//! Strict where it matters for a signature: one way to write a length, nothing left over.

pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const OID: u8 = 0x06;
pub const BOOLEAN: u8 = 0x01;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// One element: its tag, its content, and all of it as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    pub whole: &'a [u8],
}

/// It isn't DER, or not what was expected there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad;

/// The elements in a content, one after the other.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader(b)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What is left to read.
    pub fn rest(&self) -> &'a [u8] {
        self.0
    }

    /// The next one, whatever it is.
    pub fn any(&mut self) -> Result<Item<'a>, Bad> {
        let b = self.0;
        let (&tag, &first) = (b.first().ok_or(Bad)?, b.get(1).ok_or(Bad)?);
        // (Tags above 30 take more bytes: nothing here uses them.)
        if tag & 0x1f == 0x1f {
            return Err(Bad);
        }
        let (at, len) = match first {
            0..=0x7f => (2, first as usize),
            0x81..=0x84 => {
                let n = (first & 0x7f) as usize;
                let bytes = b.get(2..2 + n).ok_or(Bad)?;
                let len = bytes.iter().fold(0u64, |v, x| v << 8 | *x as u64);
                // The shortest way to write it.
                if bytes[0] == 0 || len < 0x80 {
                    return Err(Bad);
                }
                (2 + n, usize::try_from(len).map_err(|_| Bad)?)
            }
            _ => return Err(Bad),
        };
        let end = at.checked_add(len).ok_or(Bad)?;
        let whole = b.get(..end).ok_or(Bad)?;
        self.0 = &b[end..];
        Ok(Item { tag, body: &whole[at..], whole })
    }

    pub fn take(&mut self, tag: u8) -> Result<Item<'a>, Bad> {
        self.any().and_then(|i| if i.tag == tag { Ok(i) } else { Err(Bad) })
    }

    /// The next one if it has this tag.
    pub fn maybe(&mut self, tag: u8) -> Result<Option<Item<'a>>, Bad> {
        if self.0.first() == Some(&tag) { self.any().map(Some) } else { Ok(None) }
    }

    pub fn end(&self) -> Result<(), Bad> {
        if self.0.is_empty() { Ok(()) } else { Err(Bad) }
    }

    /// All of them.
    pub fn all(mut self) -> Result<Vec<Item<'a>>, Bad> {
        let mut v = vec![];
        while !self.is_empty() {
            v.push(self.any()?);
        }
        Ok(v)
    }
}

impl<'a> Item<'a> {
    pub fn inside(&self) -> Reader<'a> {
        Reader(self.body)
    }

    /// The one element in it.
    pub fn only(&self, tag: u8) -> Result<Item<'a>, Bad> {
        let mut r = self.inside();
        let i = r.take(tag)?;
        r.end().map(|()| i)
    }

    /// A bit string of whole bytes.
    pub fn bits(&self) -> Result<&'a [u8], Bad> {
        match self.body {
            [0, bytes @ ..] if self.tag == BIT_STRING => Ok(bytes),
            _ => Err(Bad),
        }
    }

    /// A yes or no.
    pub fn yes(&self) -> Result<bool, Bad> {
        match (self.tag, self.body) {
            (BOOLEAN, [0xff]) => Ok(true),
            (BOOLEAN, [0]) => Ok(false),
            _ => Err(Bad),
        }
    }

    /// A small number that isn't negative.
    pub fn small(&self) -> Result<u32, Bad> {
        match self.body {
            [] => Err(Bad),
            b if self.tag != INTEGER || b[0] & 0x80 != 0 || b.len() > 4 => Err(Bad),
            b => Ok(b.iter().fold(0, |v, x| v << 8 | *x as u32)),
        }
    }

    /// A time, in unix seconds. Always UTC, with seconds.
    pub fn time(&self) -> Result<i64, Bad> {
        let s = self.body.strip_suffix(b"Z").ok_or(Bad)?;
        let (year, s) = match self.tag {
            UTC_TIME => (2, s),
            // (A time stamp may have parts of a second: left out.)
            GENERALIZED_TIME => (4, s.split(|c| *c == b'.').next().unwrap_or_default()),
            _ => return Err(Bad),
        };
        if s.len() != year + 10 || !s.iter().all(u8::is_ascii_digit) {
            return Err(Bad);
        }
        let n = |b: &[u8]| b.iter().fold(0u32, |v, x| v * 10 + (x - b'0') as u32);
        let two = |i: usize| n(&s[year + 2 * i..year + 2 * i + 2]);
        let y = match n(&s[..year]) {
            y if year == 4 => y,
            y if y < 50 => 2000 + y,
            y => 1900 + y,
        };
        let (mo, d, h, mi, sec) = (two(0), two(1), two(2), two(3), two(4));
        if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
            return Err(Bad);
        }
        Ok(crate::model::days_from_civil(y as i64, mo, d) * 86_400 + (h * 3600 + mi * 60 + sec) as i64)
    }
}
