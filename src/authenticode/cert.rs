//! Certificates: who is named, whose key it is, and whether it leads to an authority Lodestar
//! trusts for this. Only what the stores' signatures need; anything else is refused.

use super::der::{self, Bad, Item, Reader};
use ring::signature::{self, VerificationAlgorithm};

/// The authorities at the end of a chain, brought along: neither is on every Linux' list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    DigiCert,
    /// Microsoft's for the firms it checked itself ("Trusted Signing").
    Microsoft,
    /// Made up by a test.
    #[cfg(test)]
    Test(&'static [u8]),
}

impl Root {
    fn der(self) -> &'static [u8] {
        match self {
            Root::DigiCert => include_bytes!("../../assets/roots/digicert-trusted-root-g4.der"),
            Root::Microsoft => include_bytes!("../../assets/roots/microsoft-identity-verification-root-2020.der"),
            #[cfg(test)]
            Root::Test(der) => der,
        }
    }

    pub fn cert(self) -> Result<Cert<'static>, Bad> {
        Cert::read(self.der())
    }
}

/// What a certificate may be used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Code,
    TimeStamp,
}

impl Use {
    fn oid(self) -> &'static [u8] {
        match self {
            // 1.3.6.1.5.5.7.3.3 and .8
            Use::Code => &[0x2b, 6, 1, 5, 5, 7, 3, 3],
            Use::TimeStamp => &[0x2b, 6, 1, 5, 5, 7, 3, 8],
        }
    }
}

/// The hash a signature is made over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// From an algorithm's name and what goes with it (nothing here).
    pub fn read(alg: &Item) -> Result<Hash, Bad> {
        match oid_only(alg)? {
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1] => Ok(Hash::Sha256),
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 2] => Ok(Hash::Sha384),
            [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 3] => Ok(Hash::Sha512),
            // (SHA-1 and MD5 can be forged.)
            _ => Err(Bad),
        }
    }

    pub fn of(self, data: &[u8]) -> Vec<u8> {
        ring::digest::digest(self.with(), data).as_ref().to_vec()
    }

    pub fn with(self) -> &'static ring::digest::Algorithm {
        match self {
            Hash::Sha256 => &ring::digest::SHA256,
            Hash::Sha384 => &ring::digest::SHA384,
            Hash::Sha512 => &ring::digest::SHA512,
        }
    }
}

/// An algorithm that takes no parameters, or says so.
fn oid_only<'a>(alg: &Item<'a>) -> Result<&'a [u8], Bad> {
    let mut r = alg.inside();
    let oid = r.take(der::OID)?;
    if !r.is_empty() && r.any()?.whole != [5, 0] {
        return Err(Bad);
    }
    r.end().map(|()| oid.body)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyKind {
    Rsa,
    P256,
    P384,
}

/// RSA (1.2.840.113549.1.1.1) and keys on a curve (1.2.840.10045.2.1).
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1];
const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d];

/// Which hash a signature's algorithm says it is over (None: it leaves that to the message), and
/// whether it is made with a curve's key.
fn signed_with(alg: &Item) -> Result<(bool, Option<Hash>), Bad> {
    let oid = oid_only(alg)?;
    if let Some(n) = oid.strip_prefix(RSA) {
        return match n {
            [1] => Ok((false, None)),
            [11] => Ok((false, Some(Hash::Sha256))),
            [12] => Ok((false, Some(Hash::Sha384))),
            [13] => Ok((false, Some(Hash::Sha512))),
            _ => Err(Bad),
        };
    }
    match oid.strip_prefix(EC) {
        Some([4, 3, 2]) => Ok((true, Some(Hash::Sha256))),
        Some([4, 3, 3]) => Ok((true, Some(Hash::Sha384))),
        _ => Err(Bad),
    }
}

/// 1.3.6.1.4.1.311.10.3.13: what it signed counts only until it runs out.
const NO_LONGER: &[u8] = &[0x2b, 6, 1, 4, 1, 0x82, 0x37, 10, 3, 13];
/// (Real ones have about ten.)
const MOST_EXTENSIONS: usize = 50;

/// One certificate, read but not yet believed.
#[derive(Clone, Debug)]
pub struct Cert<'a> {
    pub whole: &'a [u8],
    pub serial: &'a [u8],
    /// Names as they are written: a certificate and its maker's must be the same to the byte.
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    from: i64,
    to: i64,
    key: (KeyKind, &'a [u8]),
    /// The part that is signed, how, and the signature.
    signed: &'a [u8],
    alg: Item<'a>,
    signature: &'a [u8],
    /// It may make certificates, with at most so many others between.
    makes: bool,
    between: Option<u32>,
    /// Its key may sign other things than certificates.
    signs: bool,
    /// What for. None: it doesn't say.
    uses: Option<Vec<&'a [u8]>>,
    /// (Whether that is said to matter.)
    uses_matter: bool,
}

impl<'a> Cert<'a> {
    pub fn read(der: &'a [u8]) -> Result<Cert<'a>, Bad> {
        let mut r = Reader::new(der);
        let c = Cert::from(&r.take(der::SEQUENCE)?)?;
        r.end().map(|()| c)
    }

    pub fn from(whole: &Item<'a>) -> Result<Cert<'a>, Bad> {
        let mut r = whole.inside();
        let (tbs, alg, sig) = (r.take(der::SEQUENCE)?, r.take(der::SEQUENCE)?, r.take(der::BIT_STRING)?);
        r.end()?;
        let mut t = tbs.inside();
        // Version 3: one that can say what it is for.
        if t.take(0xa0)?.only(der::INTEGER)?.body != [2] {
            return Err(Bad);
        }
        let serial = t.take(der::INTEGER)?.body;
        if t.take(der::SEQUENCE)?.whole != alg.whole {
            return Err(Bad);
        }
        let issuer = t.take(der::SEQUENCE)?.whole;
        let mut days = t.take(der::SEQUENCE)?.inside();
        let (from, to) = (days.any()?.time()?, days.any()?.time()?);
        days.end()?;
        let subject = t.take(der::SEQUENCE)?.whole;
        let key = read_key(&t.take(der::SEQUENCE)?)?;
        let mut c = Cert {
            whole: whole.whole,
            serial,
            issuer,
            subject,
            from,
            to,
            key,
            signed: tbs.whole,
            alg,
            signature: sig.bits()?,
            makes: false,
            between: None,
            signs: true,
            uses: None,
            uses_matter: false,
        };
        // (Numbers of the maker and the owner, which nobody uses any more.)
        t.maybe(0x81)?;
        t.maybe(0x82)?;
        if let Some(x) = t.maybe(0xa3)? {
            c.read_extensions(&x.only(der::SEQUENCE)?)?;
        }
        t.end().map(|()| c)
    }

    fn read_extensions(&mut self, list: &Item<'a>) -> Result<(), Bad> {
        let mut seen: Vec<&[u8]> = vec![];
        let mut may_sign_certs = true;
        let all = list.inside().all()?;
        if all.len() > MOST_EXTENSIONS {
            return Err(Bad);
        }
        for x in all {
            if x.tag != der::SEQUENCE {
                return Err(Bad);
            }
            let mut r = x.inside();
            let oid = r.take(der::OID)?.body;
            let matters = r.maybe(der::BOOLEAN)?.map_or(Ok(false), |b| b.yes())?;
            let value = r.take(der::OCTET_STRING)?;
            r.end()?;
            if seen.contains(&oid) {
                return Err(Bad);
            }
            seen.push(oid);
            match oid {
                // 2.5.29.19: may it make certificates?
                [0x55, 0x1d, 19] => {
                    let mut v = value.only(der::SEQUENCE)?.inside();
                    self.makes = v.maybe(der::BOOLEAN)?.map_or(Ok(false), |b| b.yes())?;
                    self.between = v.maybe(der::INTEGER)?.map(|n| n.small()).transpose()?;
                    v.end()?;
                }
                // 2.5.29.15: what its key may do; bit 0: sign, bit 5: sign certificates.
                [0x55, 0x1d, 15] => match value.only(der::BIT_STRING)?.body {
                    [_, first, ..] => {
                        self.signs = first & 0x80 != 0;
                        may_sign_certs = first & 0x04 != 0;
                    }
                    _ => return Err(Bad),
                },
                // 2.5.29.37: what for.
                [0x55, 0x1d, 37] => {
                    let all = value.only(der::SEQUENCE)?.inside().all()?;
                    if all.iter().any(|u| u.tag != der::OID) {
                        return Err(Bad);
                    }
                    self.uses = Some(all.iter().map(|u| u.body).collect());
                    self.uses_matter = matters;
                }
                // 2.5.29.32, the rules it was given under: nothing to check.
                [0x55, 0x1d, 32] => {}
                // One that must be understood, and isn't.
                _ if matters => return Err(Bad),
                _ => {}
            }
        }
        self.makes &= may_sign_certs;
        Ok(())
    }

    pub fn good_at(&self, t: i64) -> bool {
        (self.from..=self.to).contains(&t)
    }

    /// The signature over `data` is this certificate's owner's. `hash`: what the message says.
    pub fn signed(&self, alg: &Item, hash: Option<Hash>, data: &[u8], sig: &[u8]) -> Result<(), Bad> {
        let (curve, own) = signed_with(alg)?;
        let hash = match (own, hash) {
            (Some(a), Some(b)) if a != b => return Err(Bad),
            (a, b) => a.or(b).ok_or(Bad)?,
        };
        let with: &dyn VerificationAlgorithm = match (self.key.0, hash) {
            (KeyKind::Rsa, _) if curve => return Err(Bad),
            (KeyKind::Rsa, Hash::Sha256) => &signature::RSA_PKCS1_2048_8192_SHA256,
            (KeyKind::Rsa, Hash::Sha384) => &signature::RSA_PKCS1_2048_8192_SHA384,
            (KeyKind::Rsa, Hash::Sha512) => &signature::RSA_PKCS1_2048_8192_SHA512,
            _ if !curve => return Err(Bad),
            (KeyKind::P256, Hash::Sha256) => &signature::ECDSA_P256_SHA256_ASN1,
            (KeyKind::P256, Hash::Sha384) => &signature::ECDSA_P256_SHA384_ASN1,
            (KeyKind::P384, Hash::Sha256) => &signature::ECDSA_P384_SHA256_ASN1,
            (KeyKind::P384, Hash::Sha384) => &signature::ECDSA_P384_SHA384_ASN1,
            (_, Hash::Sha512) => return Err(Bad),
        };
        signature::UnparsedPublicKey::new(with, self.key.1).verify(data, sig).map_err(|_| Bad)
    }

    /// `self` was made by the owner of `by`.
    pub fn made_by(&self, by: &Cert) -> bool {
        self.issuer == by.subject && by.signed(&self.alg, None, self.signed, self.signature).is_ok()
    }

    /// For one use only where it is said, and by none that says it is for something else.
    fn is_for(&self, what: Use) -> bool {
        self.uses.as_ref().is_some_and(|u| match what {
            // (One that says a time stamp doesn't make it last longer isn't used by the stores.)
            Use::Code => u.contains(&what.oid()) && !u.contains(&NO_LONGER),
            // A time stamp's certificate is for nothing else, and must say so.
            Use::TimeStamp => u[..] == [what.oid()] && self.uses_matter,
        })
    }

    /// The firm it was given to, and its country.
    pub fn firm(&self) -> Result<(String, String), Bad> {
        Ok((self.named(&[0x55, 4, 10])?, self.named(&[0x55, 4, 6])?))
    }

    /// A part of the owner's name. An error when it isn't there, or more than once.
    fn named(&self, part: &[u8]) -> Result<String, Bad> {
        let mut found = None;
        for set in Reader::new(self.subject).take(der::SEQUENCE)?.inside().all()? {
            for pair in set.inside().all()? {
                let mut r = pair.inside();
                let (oid, value) = (r.take(der::OID)?, r.any()?);
                r.end()?;
                if oid.body != part {
                    continue;
                }
                // (UTF-8 or plain letters: the older ways to write a name aren't used here.)
                let name = match value.tag {
                    0x0c | 0x13 => std::str::from_utf8(value.body).map_err(|_| Bad)?,
                    _ => return Err(Bad),
                };
                if found.replace(name.to_string()).is_some() {
                    return Err(Bad);
                }
            }
        }
        found.ok_or(Bad)
    }
}

fn read_key<'a>(info: &Item<'a>) -> Result<(KeyKind, &'a [u8]), Bad> {
    let mut r = info.inside();
    let (alg, key) = (r.take(der::SEQUENCE)?, r.take(der::BIT_STRING)?);
    r.end()?;
    let mut a = alg.inside();
    let oid = a.take(der::OID)?.body;
    let kind = if oid.strip_prefix(RSA) == Some(&[1]) {
        oid_only(&alg)?;
        KeyKind::Rsa
    } else if oid.strip_prefix(EC) == Some(&[2, 1]) {
        let curve = a.take(der::OID)?.body;
        a.end()?;
        match curve {
            [0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7] => KeyKind::P256,
            [0x2b, 0x81, 4, 0, 34] => KeyKind::P384,
            _ => return Err(Bad),
        }
    } else {
        return Err(Bad);
    };
    Ok((kind, key.bits()?))
}

/// The longest chain looked at: the stores' have one or two between.
const LONGEST: usize = 5;
/// At most so many signatures are checked for one chain, whatever is in the file.
const MOST_TRIES: usize = 60;

/// `leaf` is for `what`, and leads to one of `roots` through `others`, all good at the time `t`.
pub fn leads_to(leaf: &Cert, others: &[Cert], roots: &[Root], what: Use, t: i64) -> Result<Root, Bad> {
    if !leaf.signs || !leaf.is_for(what) || !leaf.good_at(t) {
        return Err(Bad);
    }
    let anchors = roots.iter().map(|r| r.cert().map(|c| (*r, c))).collect::<Result<Vec<_>, _>>()?;
    let mut tries = MOST_TRIES;
    up(leaf, others, &anchors, what, t, 0, &mut tries).ok_or(Bad)
}

/// From `c`, which has `below` certificates that make others under it, to a root.
fn up(
    c: &Cert,
    others: &[Cert],
    anchors: &[(Root, Cert)],
    what: Use,
    t: i64,
    below: usize,
    tries: &mut usize,
) -> Option<Root> {
    let mut made_by = |by: &Cert| {
        // (Names first: a signature takes time.)
        if c.issuer != by.subject || *tries == 0 {
            return false;
        }
        *tries -= 1;
        c.made_by(by)
    };
    if let Some((root, _)) = anchors.iter().find(|(_, a)| a.good_at(t) && made_by(a)) {
        return Some(*root);
    }
    if below + 1 >= LONGEST {
        return None;
    }
    let may = |by: &&Cert| {
        by.makes
            && by.good_at(t)
            && by.between.is_none_or(|n| below <= n as usize)
            // One that says what it is for says this.
            && by.uses.as_ref().is_none_or(|u| u.contains(&what.oid()))
            && by.whole != c.whole
    };
    let next: Vec<&Cert> = others.iter().filter(may).filter(|by| made_by(by)).collect();
    next.into_iter().find_map(|by| up(by, others, anchors, what, t, below + 1, tries))
}

/// More certificates than any signature has.
const MOST_CERTS: usize = 12;
/// The SHA-256 of DigiCert's root as an older authority of theirs signed it: DigiCert's time stamps
/// carry it for old programs that don't know the root itself.
const DIGICERT_FOR_OLD: [u8; 32] = [
    0x33, 0x84, 0x6b, 0x54, 0x5a, 0x49, 0xc9, 0xbe, 0x49, 0x03, 0xc6, 0x0e, 0x01, 0x71, 0x3c, 0x1b, 0xd4, 0xe4, 0xef,
    0x31, 0xea, 0x65, 0xcd, 0x95, 0xd6, 0x9e, 0x62, 0x79, 0x4f, 0x30, 0xb9, 0x41,
];

/// Every certificate in a block leads to an authority known here. They aren't signed with the
/// program, so one made up could carry anything along, for the installer to read.
pub fn all_known(certs: &[Cert], roots: &[Root]) -> Result<(), Bad> {
    if certs.len() > MOST_CERTS {
        return Err(Bad);
    }
    let roots = roots.iter().map(|r| r.cert()).collect::<Result<Vec<_>, _>>()?;
    let mut known: Vec<&Cert> = roots.iter().collect();
    let old = |c: &Cert| Hash::Sha256.of(c.whole) == DIGICERT_FOR_OLD;
    let (mut left, mut before): (Vec<&Cert>, _) = (certs.iter().filter(|c| !old(c)).collect(), usize::MAX);
    while left.len() < before {
        before = left.len();
        let (more, rest) =
            left.into_iter().partition(|c| known.iter().any(|k| c.whole == k.whole || (k.makes && c.made_by(k))));
        known.extend::<Vec<_>>(more);
        left = rest;
    }
    if left.is_empty() { Ok(()) } else { Err(Bad) }
}
