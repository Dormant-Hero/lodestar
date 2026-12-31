//! Is this Windows program the one its maker signed? The check Windows does before it runs an
//! installer (Authenticode), for the stores' installers that Lodestar downloads: the file is as it
//! was when it was signed, the signature is right, and its certificate is the firm's that is
//! expected, from an authority trusted for that firm. Everything else is refused, and so is
//! anything here that isn't understood.
//!
//! Not checked: whether a certificate was withdrawn since. The formats: Microsoft's "Windows
//! Authenticode Portable Executable Signature Format", RFC 5652 (the signature), 5280
//! (certificates) and 3161 (time stamps).

mod cert;
mod der;
mod pe;

pub use cert::Root;
use cert::{Cert, Hash, Use, all_known, leads_to};
use der::{Bad, Item, Reader};
use std::path::Path;

/// Why a program is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It couldn't be read.
    Unreadable,
    /// It isn't a Windows program, or has no signature.
    NotSigned,
    /// It was changed after it was signed.
    Changed,
    /// The signature isn't right, or not one Lodestar understands.
    BadSignature,
    /// The firm's, but older than what it offers now.
    TooOld,
    /// Someone else's, out of date, or not from an authority trusted for this firm.
    WrongSigner,
}

impl From<Bad> for Refused {
    fn from(_: Bad) -> Refused {
        Refused::BadSignature
    }
}

/// Who may have signed it.
#[derive(Clone, Copy, Debug)]
pub struct Expected {
    /// The firm, exactly as its certificate names it.
    pub firm: &'static str,
    /// Its country there, in two letters.
    pub country: &'static str,
    pub roots: &'static [Root],
    /// Unix seconds. Anything it signed before is refused: an old installer with a known hole is
    /// signed just as well.
    pub since: i64,
}

/// The Windows program `file` is `by`'s, unchanged. `now`: unix seconds.
pub fn check(file: &Path, by: &Expected, now: i64) -> Result<(), Refused> {
    let mut f = std::fs::File::open(file).map_err(|_| Refused::Unreadable)?;
    let signed = pe::Signed::read(&mut f)?;
    let digest = check_block(&signed.block, by, now)?;
    if signed.hash(&mut f, digest.0)? == digest.1 { Ok(()) } else { Err(Refused::Changed) }
}

/// 1.2.840.113549.1.7.2: something signed, with who signed it.
const SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 2];
/// 1.3.6.1.4.1.311.2.1.4: what is signed is the hash of a program.
const INDIRECT: &[u8] = &[0x2b, 6, 1, 4, 1, 0x82, 0x37, 2, 1, 4];
/// 1.3.6.1.4.1.311.2.1.15: … of a Windows program.
const PE_IMAGE: &[u8] = &[0x2b, 6, 1, 4, 1, 0x82, 0x37, 2, 1, 15];
/// 1.2.840.113549.1.9.16.1.4: a time stamp.
const STAMP: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 16, 1, 4];
/// 1.3.6.1.4.1.311.3.3.1: … beside a program's signature.
const STAMP_BESIDE: &[u8] = &[0x2b, 6, 1, 4, 1, 0x82, 0x37, 3, 3, 1];
/// 1.2.840.113549.1.9.3 and .4: what kind of thing is signed, and its hash.
const KIND: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 3];
const DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 4];
/// 1.2.840.113549.1.9.16.2.47: which certificate signed a time stamp.
const STAMP_CERT: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 9, 16, 2, 47];

/// A signature block: right, and `by`'s. Returns the hash the program must have.
fn check_block(block: &[u8], by: &Expected, now: i64) -> Result<(Hash, Vec<u8>), Refused> {
    let m = Message::read(block, INDIRECT)?;
    m.checked()?;
    // (A firm may have its time stamps from elsewhere than its certificate.)
    let known = [by.roots, &[Root::DigiCert, Root::Microsoft]].concat();
    // The certificate counts on the day it was used, and a time stamp proves which that was.
    // (Without one nobody can tell an old installer from today's. All the stores' have one.)
    let when = stamped(m.stamp()?.ok_or(Bad)?, m.signature, &m.certs, &known)?;
    // (A day off: clocks, and where the day changes.)
    if when > now + 86_400 {
        return Err(Refused::BadSignature);
    }
    if when < by.since {
        return Err(Refused::TooOld);
    }
    leads_to(m.signer()?, &m.certs, by.roots, Use::Code, when).map_err(|_| Refused::WrongSigner)?;
    let (firm, country) = m.signer()?.firm()?;
    if firm != by.firm || country != by.country {
        return Err(Refused::WrongSigner);
    }
    all_known(&m.certs, &known)?;
    Ok(program_hash(m.content)?)
}

/// The hash of the program, from what was signed.
fn program_hash(content: &[u8]) -> Result<(Hash, Vec<u8>), Bad> {
    let mut r = Reader::new(content);
    let (about, digest) = (r.take(der::SEQUENCE)?, r.take(der::SEQUENCE)?);
    r.end()?;
    if about.inside().take(der::OID)?.body != PE_IMAGE {
        return Err(Bad);
    }
    let mut d = digest.inside();
    let hash = Hash::read(&d.take(der::SEQUENCE)?)?;
    let value = d.take(der::OCTET_STRING)?.body;
    d.end()?;
    if value.len() == hash.with().output_len() { Ok((hash, value.to_vec())) } else { Err(Bad) }
}

/// Something signed by one signer (RFC 5652).
struct Message<'a> {
    kind: &'static [u8],
    /// What is signed.
    content: &'a [u8],
    certs: Vec<Cert<'a>>,
    /// Who signed: the maker of their certificate, and its number there.
    issuer: &'a [u8],
    serial: &'a [u8],
    hash: Hash,
    /// The attributes that are signed, as they are signed.
    attributes: Vec<u8>,
    said: Vec<(&'a [u8], Item<'a>)>,
    alg: Item<'a>,
    signature: &'a [u8],
    /// Those that aren't.
    beside: Vec<(&'a [u8], Item<'a>)>,
}

impl<'a> Message<'a> {
    fn read(der: &'a [u8], kind: &'static [u8]) -> Result<Message<'a>, Bad> {
        let mut r = Reader::new(der);
        let mut outer = r.take(der::SEQUENCE)?.inside();
        r.end()?;
        if outer.take(der::OID)?.body != SIGNED_DATA {
            return Err(Bad);
        }
        let mut d = outer.take(0xa0)?.only(der::SEQUENCE)?.inside();
        outer.end()?;
        // Version 1, or 3 for what isn't plain data; and the hashes used.
        let version = d.take(der::INTEGER)?.small()?;
        if version != if kind == STAMP { 3 } else { 1 } {
            return Err(Bad);
        }
        let hashes = d.take(der::SET)?.only(der::SEQUENCE)?;
        let mut what = d.take(der::SEQUENCE)?.inside();
        if what.take(der::OID)?.body != kind {
            return Err(Bad);
        }
        // A program's hash is in a sequence, a time stamp in a string of bytes.
        let tag = if kind == STAMP { der::OCTET_STRING } else { der::SEQUENCE };
        let content = what.take(0xa0)?.only(tag)?.body;
        what.end()?;
        let mut certs = vec![];
        if let Some(all) = d.maybe(0xa0)? {
            for c in all.inside().all()? {
                if c.tag != der::SEQUENCE {
                    return Err(Bad);
                }
                // (Ubisoft's has one twice.)
                if !certs.iter().any(|x: &Cert| x.whole == c.whole) {
                    certs.push(Cert::from(&c)?);
                }
            }
        }
        let signer = d.take(der::SET)?.only(der::SEQUENCE)?;
        d.end()?;
        let mut s = signer.inside();
        if s.take(der::INTEGER)?.small()? != 1 {
            return Err(Bad);
        }
        let mut id = s.take(der::SEQUENCE)?.inside();
        let (issuer, serial) = (id.take(der::SEQUENCE)?.whole, id.take(der::INTEGER)?.body);
        id.end()?;
        let hash = Hash::read(&s.take(der::SEQUENCE)?)?;
        if Hash::read(&hashes)? != hash {
            return Err(Bad);
        }
        let signed = s.take(0xa0)?;
        // They are signed as the set they are, not as they are written in the block.
        let mut attributes = signed.whole.to_vec();
        attributes[0] = der::SET;
        let (alg, signature) = (s.take(der::SEQUENCE)?, s.take(der::OCTET_STRING)?.body);
        let beside = s.maybe(0xa1)?.map(|x| said(&x)).transpose()?.unwrap_or_default();
        s.end()?;
        let said = said(&signed)?;
        Ok(Message { kind, content, certs, issuer, serial, hash, attributes, said, alg, signature, beside })
    }

    fn signer(&self) -> Result<&Cert<'a>, Bad> {
        self.certs.iter().find(|c| c.issuer == self.issuer && c.serial == self.serial).ok_or(Bad)
    }

    /// The content is what was signed, by the certificate that is named. Whose that is comes later.
    fn checked(&self) -> Result<(), Bad> {
        if one(&self.said, KIND)?.ok_or(Bad)?.body != self.kind {
            return Err(Bad);
        }
        let digest = one(&self.said, DIGEST)?.ok_or(Bad)?;
        if digest.tag != der::OCTET_STRING || digest.body != self.hash.of(self.content) {
            return Err(Bad);
        }
        self.signer()?.signed(&self.alg, Some(self.hash), &self.attributes, self.signature)
    }

    /// The time stamp beside the signature. Nothing else may be there: it isn't signed, and an
    /// installer may read it.
    fn stamp(&self) -> Result<Option<Item<'a>>, Bad> {
        if self.beside.iter().any(|(oid, _)| *oid != STAMP_BESIDE) {
            return Err(Bad);
        }
        one(&self.beside, STAMP_BESIDE)
    }
}

/// A set of attributes: each one's name and its one value.
fn said<'a>(set: &Item<'a>) -> Result<Vec<(&'a [u8], Item<'a>)>, Bad> {
    let one = |a: &Item<'a>| {
        if a.tag != der::SEQUENCE {
            return Err(Bad);
        }
        let mut r = a.inside();
        let (oid, values) = (r.take(der::OID)?, r.take(der::SET)?);
        r.end()?;
        let mut v = values.inside();
        let value = v.any()?;
        v.end().map(|()| (oid.body, value))
    };
    set.inside().all()?.iter().map(one).collect()
}

/// The value of an attribute; an error when it is there twice.
fn one<'a>(all: &[(&[u8], Item<'a>)], oid: &[u8]) -> Result<Option<Item<'a>>, Bad> {
    let mut v = all.iter().filter(|(o, _)| *o == oid).map(|(_, i)| *i);
    let first = v.next();
    if v.next().is_some() { Err(Bad) } else { Ok(first) }
}

/// When `signature` was made, from its time stamp (RFC 3161): made for this very signature, by an
/// authority for time stamps that leads to one of `roots`.
fn stamped(token: Item, signature: &[u8], beside: &[Cert], roots: &[Root]) -> Result<i64, Bad> {
    let m = Message::read(token.whole, STAMP)?;
    m.checked()?;
    all_known(&m.certs, roots)?;
    if !m.beside.is_empty() {
        return Err(Bad);
    }
    let mut r = Reader::new(m.content);
    let mut info = r.take(der::SEQUENCE)?.inside();
    r.end()?;
    info.take(der::INTEGER)?;
    info.take(der::OID)?;
    let mut print = info.take(der::SEQUENCE)?.inside();
    let hash = Hash::read(&print.take(der::SEQUENCE)?)?;
    if print.take(der::OCTET_STRING)?.body != hash.of(signature) {
        return Err(Bad);
    }
    print.end()?;
    info.take(der::INTEGER)?;
    let when = info.take(der::GENERALIZED_TIME)?.time()?;
    // (How exact it is and the like: not needed. Extensions: none known, so none taken.)
    if info.all()?.iter().any(|i| i.tag == 0xa1) {
        return Err(Bad);
    }
    let signer = m.signer()?;
    // The stamp names its certificate, by hash, so that none can be put in its place.
    let named = one(&m.said, STAMP_CERT)?.ok_or(Bad)?;
    let mut first = named.inside().take(der::SEQUENCE)?.inside().take(der::SEQUENCE)?.inside();
    let hash = first.maybe(der::SEQUENCE)?.map_or(Ok(Hash::Sha256), |a| Hash::read(&a))?;
    if first.take(der::OCTET_STRING)?.body != hash.of(signer.whole) {
        return Err(Bad);
    }
    // Its makers may be in the program's own block.
    let others: Vec<Cert> = m.certs.iter().chain(beside).cloned().collect();
    leads_to(signer, &others, roots, Use::TimeStamp, when).map(|_| when)
}

#[cfg(test)]
pub(crate) mod tests;
