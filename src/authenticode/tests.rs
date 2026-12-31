//! Programs, certificates and signatures made up here: no store's file is in the repository.

use super::*;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair};

/// 1 Dec 2026, 12:00 UTC.
pub const NOW: i64 = 1_796_126_400;
const DAY: i64 = 86_400;
const FIRM: &str = "Made Up Games, Inc.";

// ---- writing DER ----

fn el(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut v = vec![tag];
    match body.len() {
        n if n < 0x80 => v.push(n as u8),
        n if n < 0x100 => v.extend([0x81, n as u8]),
        n => v.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    v.extend(body);
    v
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    el(der::SEQUENCE, parts)
}

fn oid(b: &[u8]) -> Vec<u8> {
    el(der::OID, &[b])
}

fn int(n: u8) -> Vec<u8> {
    el(der::INTEGER, &[&[n]])
}

fn octets(b: &[u8]) -> Vec<u8> {
    el(der::OCTET_STRING, &[b])
}

fn time(t: i64) -> Vec<u8> {
    let (y, m, d) = crate::model::civil_from_days(t.div_euclid(DAY));
    let s = t.rem_euclid(DAY);
    let text = format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}Z", s / 3600, s / 60 % 60, s % 60);
    el(der::GENERALIZED_TIME, &[text.as_bytes()])
}

const SHA256: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1];
const SHA1: &[u8] = &[0x2b, 0x0e, 3, 2, 26];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, 2];
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1];
const RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11];
const CODE: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 3];
const STAMPS: &[u8] = &[0x2b, 6, 1, 5, 5, 7, 3, 8];

fn sha256_alg() -> Vec<u8> {
    seq(&[&oid(SHA256), &[5, 0]])
}

// ---- certificates ----

enum Key {
    Curve(EcdsaKeyPair),
    /// The stores' kind. Always the same one, from a file: making one takes too long.
    Rsa(RsaKeyPair),
}

impl Key {
    fn rsa() -> Key {
        Key::Rsa(RsaKeyPair::from_pkcs8(include_bytes!("tests-only-key.pk8")).unwrap())
    }

    fn new() -> Key {
        let rng = SystemRandom::new();
        let k = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        Key::Curve(EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, k.as_ref(), &rng).unwrap())
    }

    fn sign(&self, data: &[u8]) -> Vec<u8> {
        let rng = SystemRandom::new();
        match self {
            Key::Curve(k) => k.sign(&rng, data).unwrap().as_ref().to_vec(),
            Key::Rsa(k) => {
                let mut sig = vec![0; k.public().modulus_len()];
                k.sign(&RSA_PKCS1_SHA256, &rng, data, &mut sig).unwrap();
                sig
            }
        }
    }

    /// How it signs a certificate.
    fn alg(&self) -> Vec<u8> {
        match self {
            Key::Curve(_) => seq(&[&oid(ECDSA_SHA256)]),
            Key::Rsa(_) => seq(&[&oid(RSA_SHA256), &[5, 0]]),
        }
    }

    /// … and a message, whose hash is named beside it.
    fn message_alg(&self) -> Vec<u8> {
        match self {
            Key::Curve(_) => self.alg(),
            Key::Rsa(_) => seq(&[&oid(RSA), &[5, 0]]),
        }
    }

    /// The key itself, as a certificate names it.
    fn public(&self) -> Vec<u8> {
        let (kind, key) = match self {
            Key::Curve(k) => (
                [oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1]), oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7])].concat(),
                k.public_key().as_ref(),
            ),
            Key::Rsa(k) => ([oid(RSA), vec![5, 0]].concat(), k.public_key().as_ref()),
        };
        seq(&[&seq(&[&kind]), &el(der::BIT_STRING, &[&[0], key])])
    }
}

/// How a certificate is made up; the usual ones are changed by the tests.
#[derive(Clone)]
struct Make {
    name: String,
    serial: u8,
    days: (i64, i64),
    makes: bool,
    between: Option<u8>,
    key_usage: u8,
    uses: Vec<&'static [u8]>,
    extra: Vec<u8>,
    country: &'static str,
    rsa: bool,
}

fn maker(name: &str, serial: u8) -> Make {
    Make {
        name: name.into(),
        serial,
        days: (NOW - 1000 * DAY, NOW + 1000 * DAY),
        makes: true,
        between: None,
        key_usage: 0x06,
        uses: vec![],
        extra: vec![],
        country: "US",
        rsa: false,
    }
}

fn leaf(name: &str, serial: u8, uses: &'static [u8]) -> Make {
    let days = (NOW - 100 * DAY, NOW + 100 * DAY);
    Make { days, makes: false, key_usage: 0x80, uses: vec![uses], ..maker(name, serial) }
}

fn name_of(firm: &str, country: &str) -> Vec<u8> {
    let part = |id: u8, text: &str| el(der::SET, &[&seq(&[&oid(&[0x55, 4, id]), &el(0x0c, &[text.as_bytes()])])]);
    seq(&[&part(6, country), &part(10, firm), &part(3, firm)])
}

fn extension(id: &[u8], matters: bool, value: &[u8]) -> Vec<u8> {
    let yes = el(der::BOOLEAN, &[&[0xff]]);
    seq(&[&oid(id), if matters { &yes } else { &[] }, &octets(value)])
}

struct Made {
    key: Key,
    der: Vec<u8>,
    make: Make,
    issuer: Vec<u8>,
}

/// A certificate made by `by`, or by itself.
fn make(m: Make, by: Option<&Made>) -> Made {
    let key = if m.rsa { Key::rsa() } else { Key::new() };
    let maker = by.map_or(&m, |b| &b.make);
    let issuer = name_of(&maker.name, maker.country);
    let alg = by.map_or(&key, |b| &b.key).alg();
    let yes = el(der::BOOLEAN, &[&[0xff]]);
    let between = m.between.map(int).unwrap_or_default();
    let mut ext = extension(&[0x55, 0x1d, 19], true, &seq(&[if m.makes { &yes } else { &[] }, &between]));
    ext.extend(extension(&[0x55, 0x1d, 15], true, &el(der::BIT_STRING, &[&[0, m.key_usage]])));
    if !m.uses.is_empty() {
        let uses: Vec<u8> = m.uses.iter().flat_map(|u| oid(u)).collect();
        ext.extend(extension(&[0x55, 0x1d, 37], m.uses.contains(&STAMPS), &seq(&[&uses])));
    }
    ext.extend(&m.extra);
    let tbs = seq(&[
        &el(0xa0, &[&int(2)]),
        &int(m.serial),
        &alg,
        &issuer,
        &seq(&[&time(m.days.0), &time(m.days.1)]),
        &name_of(&m.name, m.country),
        &key.public(),
        &el(0xa3, &[&seq(&[&ext])]),
    ]);
    let sig = by.map_or(&key, |b| &b.key).sign(&tbs);
    let der = seq(&[&tbs, &alg, &el(der::BIT_STRING, &[&[0], &sig])]);
    Made { key, der, make: m, issuer }
}

// ---- signatures and programs ----

fn attribute(id: &[u8], value: &[u8]) -> Vec<u8> {
    seq(&[&oid(id), &el(der::SET, &[value])])
}

/// Something signed by `by`: its kind, the content as it is wrapped, and as it is hashed.
fn message(
    kind: &[u8],
    wrapped: &[u8],
    hashed: &[u8],
    by: &Made,
    certs: &[&[u8]],
    more: &[u8],
    beside: impl Fn(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let said =
        [attribute(KIND, &oid(kind)), attribute(DIGEST, &octets(&Hash::Sha256.of(hashed))), more.to_vec()].concat();
    let sig = by.key.sign(&el(der::SET, &[&said]));
    let beside = beside(&sig);
    let signer = seq(&[
        &int(1),
        &seq(&[&by.issuer, &int(by.make.serial)]),
        &sha256_alg(),
        &el(0xa0, &[&said]),
        &by.key.message_alg(),
        &octets(&sig),
        &if beside.is_empty() { vec![] } else { el(0xa1, &[&beside]) },
    ]);
    seq(&[
        &oid(SIGNED_DATA),
        &el(
            0xa0,
            &[&seq(&[
                &int(if kind == STAMP { 3 } else { 1 }),
                &el(der::SET, &[&sha256_alg()]),
                &seq(&[&oid(kind), &el(0xa0, &[wrapped])]),
                &el(0xa0, certs),
                &el(der::SET, &[&signer]),
            ])],
        ),
    ])
}

/// A time stamp for `signature`.
fn stamp(signature: &[u8], when: i64, by: &Made, named: &[u8], certs: &[&[u8]]) -> Vec<u8> {
    stamp_with(signature, when, by, named, certs, &[])
}

/// … with something beside its own signature.
fn stamp_with(signature: &[u8], when: i64, by: &Made, named: &[u8], certs: &[&[u8]], more: &[u8]) -> Vec<u8> {
    let info = seq(&[
        &int(1),
        &oid(&[0x2a, 3]),
        &seq(&[&sha256_alg(), &octets(&Hash::Sha256.of(signature))]),
        &int(7),
        &time(when),
        &seq(&[&int(1)]),
    ]);
    let cert = attribute(STAMP_CERT, &seq(&[&seq(&[&seq(&[&octets(&Hash::Sha256.of(named))])])]));
    message(STAMP, &octets(&info), &info, by, certs, &cert, |_| more.to_vec())
}

/// A small program with room for a signature.
fn program(wide: bool) -> Vec<u8> {
    let mut p = vec![0u8; 0x400];
    p[..2].copy_from_slice(b"MZ");
    p[0x3c] = 0x80;
    p[0x80..0x84].copy_from_slice(b"PE\0\0");
    let list = if wide { 112 } else { 96 };
    p[0x94] = (list + 16 * 8) as u8;
    p[0x98..0x9a].copy_from_slice(if wide { &[0x0b, 2] } else { &[0x0b, 1] });
    p[0x98 + list - 4] = 16;
    for (i, b) in p[0x200..].iter_mut().enumerate() {
        *b = i as u8;
    }
    p
}

/// Where the program says its signature is.
fn place(p: &[u8]) -> usize {
    0x98 + if p[0x99] == 2 { 112 } else { 96 } + 32
}

fn hash_of(p: &[u8]) -> Vec<u8> {
    let at = place(p);
    Hash::Sha256.of(&[&p[..0x98 + 64], &p[0x98 + 68..at], &p[at + 8..]].concat())
}

fn attach(mut p: Vec<u8>, block: &[u8]) -> Vec<u8> {
    let (at, start) = (place(&p), p.len() as u32);
    let long = (block.len() + 8).next_multiple_of(8) as u32;
    p[at..at + 4].copy_from_slice(&start.to_le_bytes());
    p[at + 4..at + 8].copy_from_slice(&long.to_le_bytes());
    p.extend(long.to_le_bytes());
    p.extend([0, 2, 2, 0]);
    p.extend(block);
    p.resize((start + long) as usize, 0);
    p
}

/// What a program says about itself in its signature.
fn about(p: &[u8]) -> Vec<u8> {
    let digest = seq(&[&sha256_alg(), &octets(&hash_of(p))]);
    [seq(&[&oid(PE_IMAGE), &seq(&[])]), digest].concat()
}

/// A firm with a certificate, its maker, the root; and one for time stamps beside it.
struct World {
    root: Made,
    middle: Made,
    firm: Made,
    stamps_middle: Made,
    stamps: Made,
}

impl World {
    fn new() -> World {
        World::with(maker("Middle", 2), leaf(FIRM, 3, CODE), leaf("Clock", 5, STAMPS))
    }

    fn with(middle: Make, firm: Make, stamps: Make) -> World {
        let root = make(maker("Root", 1), None);
        let middle = make(middle, Some(&root));
        let firm = make(firm, Some(&middle));
        let stamps_middle = make(maker("Clock Middle", 4), Some(&root));
        let stamps = make(stamps, Some(&stamps_middle));
        World { root, middle, firm, stamps_middle, stamps }
    }

    fn expected(&self) -> Expected {
        expected(&self.root)
    }

    fn sign(&self, p: &[u8], beside: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
        let a = about(p);
        message(INDIRECT, &seq(&[&a]), &a, &self.firm, &[&self.middle.der, &self.firm.der], &[], beside)
    }

    fn stamped(&self, p: &[u8], when: i64) -> Vec<u8> {
        self.sign(p, |sig| self.beside(&self.stamp(sig, when)))
    }

    fn stamp(&self, sig: &[u8], when: i64) -> Vec<u8> {
        stamp(sig, when, &self.stamps, &self.stamps.der, &[&self.stamps_middle.der, &self.stamps.der])
    }

    fn beside(&self, stamp: &[u8]) -> Vec<u8> {
        attribute(STAMP_BESIDE, stamp)
    }

    fn block(&self, block: &[u8], now: i64) -> Result<(), Refused> {
        check_block(block, &self.expected(), now).map(|_| ())
    }
}

fn expected(root: &Made) -> Expected {
    let root = Root::Test(Box::leak(root.der.clone().into_boxed_slice()));
    Expected { firm: FIRM, country: "US", roots: Box::leak(Box::new([root])), since: NOW - 60 * DAY }
}

fn checked(p: &[u8], by: &Expected, now: i64) -> Result<(), Refused> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("setup.exe");
    std::fs::write(&file, p).unwrap();
    check(&file, by, now)
}

/// A program signed by a made-up firm, and who that is.
pub fn signed_program() -> (Vec<u8>, Expected) {
    let (w, p) = (World::new(), program(true));
    (attach(p.clone(), &w.stamped(&p, NOW - DAY)), w.expected())
}

#[test]
fn a_program_its_firm_signed_is_taken() {
    let w = World::new();
    for wide in [false, true] {
        let p = program(wide);
        assert_eq!(checked(&attach(p.clone(), &w.stamped(&p, NOW - DAY)), &w.expected(), NOW), Ok(()));
    }
}

#[test]
fn a_changed_program_is_refused_wherever_it_was_changed() {
    let w = World::new();
    let p = program(true);
    let good = attach(p.clone(), &w.stamped(&p, NOW - DAY));
    let (free, at) = (0x98 + 64..0x98 + 68, place(&p));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x01;
        let r = checked(&bad, &w.expected(), NOW);
        // Only the checksum isn't covered; Windows' programs don't use it.
        assert_eq!(r.is_ok(), free.contains(&i), "byte {i}: {r:?}");
        if i >= 0x200 && i < p.len() {
            assert_eq!(r, Err(Refused::Changed));
        }
    }
    assert!(at < 0x200);
}

#[test]
fn nothing_may_follow_the_signature() {
    let w = World::new();
    let p = program(false);
    let block = w.stamped(&p, NOW - DAY);
    let mut longer = attach(p.clone(), &block);
    longer.extend([0; 8]);
    assert_eq!(checked(&longer, &w.expected(), NOW), Err(Refused::BadSignature));
    // … nor hide in the filling, however long the block says it is.
    let hidden = attach(p.clone(), &[&block[..], b"more to read"].concat());
    assert_eq!(checked(&hidden, &w.expected(), NOW), Err(Refused::BadSignature));
    let zeros = attach(p, &[&block[..], &[0; 16]].concat());
    assert_eq!(checked(&zeros, &w.expected(), NOW), Err(Refused::BadSignature));
}

#[test]
fn what_isnt_a_signed_program_is_refused() {
    let w = World::new();
    for p in [vec![], b"MZ".to_vec(), b"#!/bin/sh\n".repeat(20), program(true), program(false)] {
        assert_eq!(checked(&p, &w.expected(), NOW), Err(Refused::NotSigned));
    }
    let p = program(true);
    let good = attach(p.clone(), &w.stamped(&p, NOW - DAY));
    for n in 0..good.len() {
        assert!(checked(&good[..n], &w.expected(), NOW).is_err(), "cut at {n}");
    }
    assert_eq!(check(Path::new("/nonexistent/setup.exe"), &w.expected(), NOW), Err(Refused::Unreadable));
}

#[test]
fn someone_elses_signature_is_refused() {
    let p = program(true);
    // Another firm with a real certificate; and one that calls itself nearly the same.
    for name in ["Another Firm", "Made Up Games, Inc", "MADE UP GAMES, INC."] {
        let w = World::with(maker("Middle", 2), leaf(name, 3, CODE), leaf("Clock", 5, STAMPS));
        assert_eq!(w.block(&w.stamped(&p, NOW - DAY), NOW), Err(Refused::WrongSigner));
    }
    // The right name from an authority that isn't trusted, though it has a trusted one's name.
    let (ours, theirs) = (World::new(), World::new());
    let block = theirs.sign(&p, |s| ours.beside(&ours.stamp(s, NOW - DAY)));
    assert_eq!(check_block(&block, &ours.expected(), NOW).map(|_| ()), Err(Refused::WrongSigner));
}

#[test]
fn a_signature_by_a_key_that_isnt_the_certificates_is_refused() {
    let (w, other) = (World::new(), World::new());
    let a = about(&program(true));
    // The certificate is the firm's, the key somebody else's.
    let fake = Made { key: other.firm.key, der: vec![], make: w.firm.make.clone(), issuer: w.firm.issuer.clone() };
    let block = message(INDIRECT, &seq(&[&a]), &a, &fake, &[&w.middle.der, &w.firm.der], &[], |s| {
        w.beside(&w.stamp(s, NOW - DAY))
    });
    assert_eq!(w.block(&block, NOW), Err(Refused::BadSignature));
}

#[test]
fn every_certificate_on_the_way_must_be_allowed_to_be_there() {
    let p = program(true);
    let firm = || leaf(FIRM, 3, CODE);
    let clock = || leaf("Clock", 5, STAMPS);
    let bad = |what: &str, middle: Make, firm: Make| {
        let w = World::with(middle, firm, clock());
        assert_eq!(w.block(&w.stamped(&p, NOW - DAY), NOW), Err(Refused::WrongSigner), "{what}");
    };
    let m = || maker("Middle", 2);
    bad("makes no certificates", Make { makes: false, ..m() }, firm());
    bad("its key doesn't sign certificates", Make { key_usage: 0x80, ..m() }, firm());
    bad("only for time stamps", Make { uses: vec![STAMPS], ..m() }, firm());
    bad("over", Make { days: (NOW - 9 * DAY, NOW - 2 * DAY), ..m() }, firm());
    bad("the firm's is for time stamps", m(), leaf(FIRM, 3, STAMPS));
    bad("the firm's doesn't say what for", m(), Make { uses: vec![], ..firm() });
    bad("the firm's key doesn't sign", m(), Make { key_usage: 0x20, ..firm() });
    bad("not good yet", m(), Make { days: (NOW + DAY, NOW + 9 * DAY), ..firm() });
}

#[test]
fn a_firm_cant_make_certificates_for_others() {
    // Somebody with a real certificate makes one in the firm's name.
    let w = World::with(maker("Middle", 2), leaf("Another Firm", 3, CODE), leaf("Clock", 5, STAMPS));
    let forged = make(leaf(FIRM, 9, CODE), Some(&w.firm));
    let a = about(&program(true));
    let certs = [&w.middle.der[..], &w.firm.der, &forged.der];
    let block = message(INDIRECT, &seq(&[&a]), &a, &forged, &certs, &[], |s| w.beside(&w.stamp(s, NOW - DAY)));
    assert_eq!(w.block(&block, NOW), Err(Refused::WrongSigner));
}

#[test]
fn a_maker_that_allows_none_between_has_none() {
    let w = World::new();
    for (between, ok) in [(None, true), (Some(1), true), (Some(0), false)] {
        let first = make(Make { between, ..maker("First", 2) }, Some(&w.root));
        let second = make(maker("Second", 3), Some(&first));
        let firm = make(leaf(FIRM, 4, CODE), Some(&second));
        let a = about(&program(true));
        let certs = [&first.der[..], &second.der, &firm.der];
        let block = message(INDIRECT, &seq(&[&a]), &a, &firm, &certs, &[], |s| w.beside(&w.stamp(s, NOW - DAY)));
        assert_eq!(check_block(&block, &w.expected(), NOW).is_ok(), ok, "{between:?}");
    }
}

#[test]
fn a_certificate_with_a_rule_that_isnt_understood_is_refused() {
    let p = program(true);
    for (matters, ok) in [(false, true), (true, false)] {
        let extra = extension(&[0x55, 0x1d, 30], matters, &seq(&[]));
        let w = World::with(maker("Middle", 2), Make { extra, ..leaf(FIRM, 3, CODE) }, leaf("Clock", 5, STAMPS));
        assert_eq!(w.block(&w.stamped(&p, NOW - DAY), NOW).is_ok(), ok);
    }
}

#[test]
fn the_same_certificate_twice_and_the_root_in_the_block_dont_matter() {
    // (Ubisoft's are written like this.)
    let w = World::new();
    let a = about(&program(true));
    let certs = [&w.root.der[..], &w.firm.der, &w.firm.der, &w.middle.der];
    let block = message(INDIRECT, &seq(&[&a]), &a, &w.firm, &certs, &[], |s| w.beside(&w.stamp(s, NOW - DAY)));
    assert_eq!(w.block(&block, NOW), Ok(()));
}

#[test]
fn a_certificate_that_ran_out_counts_with_a_time_stamp_from_its_days() {
    let p = program(true);
    let firm = Make { days: (NOW - 13 * DAY, NOW - 10 * DAY), ..leaf(FIRM, 3, CODE) };
    let w = World::with(maker("Middle", 2), firm, leaf("Clock", 5, STAMPS));
    assert_eq!(w.block(&w.stamped(&p, NOW - 12 * DAY), NOW), Ok(()));
    // With one from after, or before.
    assert_eq!(w.block(&w.stamped(&p, NOW - 9 * DAY), NOW), Err(Refused::WrongSigner));
    assert_eq!(w.block(&w.stamped(&p, NOW - 14 * DAY), NOW), Err(Refused::WrongSigner));
}

#[test]
fn a_time_stamp_that_isnt_right_is_refused() {
    let p = program(true);
    let (w, other) = (World::new(), World::new());
    let bad = |what: &str, block: Vec<u8>| {
        assert_eq!(w.block(&block, NOW), Err(Refused::BadSignature), "{what}");
    };
    let when = NOW - DAY;
    let certs = [&w.stamps_middle.der[..], &w.stamps.der];
    bad("for another signature", w.sign(&p, |_| w.beside(&w.stamp(b"another", when))));
    bad("from an authority that isn't trusted", w.sign(&p, |s| w.beside(&other.stamp(s, when))));
    bad("names another certificate", w.sign(&p, |s| w.beside(&stamp(s, when, &w.stamps, &w.firm.der, &certs))));
    bad("from the future", w.stamped(&p, NOW + 3 * DAY));
    bad("two of them", w.sign(&p, |s| [w.beside(&w.stamp(s, when)), w.beside(&w.stamp(s, when))].concat()));
    // The firm's own certificate can't say when it was used.
    let own = [&w.middle.der[..], &w.firm.der];
    bad("by the firm itself", w.sign(&p, |s| w.beside(&stamp(s, when, &w.firm, &w.firm.der, &own))));
    // One for time stamps that had run out itself by then.
    let over = Make { days: (NOW - 50 * DAY, NOW - 40 * DAY), ..leaf("Clock", 5, STAMPS) };
    let late = World::with(maker("Middle", 2), leaf(FIRM, 3, CODE), over);
    assert_eq!(late.block(&late.stamped(&p, when), NOW), Err(Refused::BadSignature));
}

#[test]
fn nothing_unsigned_hides_beside_the_signature() {
    let w = World::new();
    let p = program(true);
    let a = about(&p);
    let note = attribute(&[0x2a, 3, 4], &octets(b"read me"));
    // Something that is no certificate, one that can't be read, and one nobody known here made.
    let stranger = make(leaf("Read Me", 9, CODE), Some(&make(maker("Nobody", 8), None)));
    let own = make(maker("Root", 1), None);
    for extra in [octets(b"read me"), seq(&[&octets(b"read me")]), stranger.der, own.der] {
        let with = |certs: [&[u8]; 3], stamp: &dyn Fn(&[u8]) -> Vec<u8>| {
            let more = |s: &[u8]| w.beside(&stamp(s));
            w.block(&message(INDIRECT, &seq(&[&a]), &a, &w.firm, &certs, &[], more), NOW)
        };
        let certs = [&w.middle.der[..], &w.firm.der, &extra];
        assert_eq!(with(certs, &|s| w.stamp(s, NOW - DAY)), Err(Refused::BadSignature));
        let clocks = [&w.stamps_middle.der[..], &w.stamps.der, &extra];
        let stamped = |s: &[u8]| stamp(s, NOW - DAY, &w.stamps, &w.stamps.der, &clocks);
        assert_eq!(with([&w.middle.der, &w.firm.der, &w.firm.der], &stamped), Err(Refused::BadSignature));
    }
    // Beside the program's signature, and beside the stamp's.
    let beside = w.sign(&p, |s| [w.beside(&w.stamp(s, NOW - DAY)), note.clone()].concat());
    assert_eq!(w.block(&beside, NOW), Err(Refused::BadSignature));
    let certs = [&w.stamps_middle.der[..], &w.stamps.der];
    let deeper = w.sign(&p, |s| w.beside(&stamp_with(s, NOW - DAY, &w.stamps, &w.stamps.der, &certs, &note)));
    assert_eq!(w.block(&deeper, NOW), Err(Refused::BadSignature));
}

#[test]
fn signatures_of_the_stores_kind_are_read() {
    let rsa = |m: Make| Make { rsa: true, ..m };
    let w = World::with(rsa(maker("Middle", 2)), rsa(leaf(FIRM, 3, CODE)), rsa(leaf("Clock", 5, STAMPS)));
    let p = program(false);
    let good = attach(p.clone(), &w.stamped(&p, NOW - DAY));
    assert_eq!(checked(&good, &w.expected(), NOW), Ok(()));
    let mut bad = good;
    bad[0x300] ^= 1;
    assert_eq!(checked(&bad, &w.expected(), NOW), Err(Refused::Changed));
}

#[test]
fn an_old_program_of_the_firm_is_refused() {
    let w = World::new();
    let p = program(true);
    assert_eq!(w.block(&w.stamped(&p, NOW - 59 * DAY), NOW), Ok(()));
    assert_eq!(w.block(&w.stamped(&p, NOW - 61 * DAY), NOW), Err(Refused::TooOld));
    // Its age can't be hidden by leaving the stamp out: that isn't covered by the signature.
    assert_eq!(w.block(&w.sign(&p, |_| vec![]), NOW), Err(Refused::BadSignature));
}

#[test]
fn a_certificate_for_too_much_or_too_little_is_refused() {
    let p = program(true);
    let block = |firm: Make, clock: Make| {
        let w = World::with(maker("Middle", 2), firm, clock);
        w.block(&w.stamped(&p, NOW - DAY), NOW)
    };
    let (firm, clock) = (|| leaf(FIRM, 3, CODE), || leaf("Clock", 5, STAMPS));
    assert_eq!(block(firm(), clock()), Ok(()));
    let abroad = Make { country: "FR", ..firm() };
    assert_eq!(block(abroad, clock()), Err(Refused::WrongSigner));
    // Its signatures say that they end with it, whatever a stamp says.
    let ends = Make { uses: vec![CODE, &[0x2b, 6, 1, 4, 1, 0x82, 0x37, 10, 3, 13]], ..firm() };
    assert_eq!(block(ends, clock()), Err(Refused::WrongSigner));
    let both = Make { uses: vec![STAMPS, CODE], ..clock() };
    assert_eq!(block(firm(), both), Err(Refused::BadSignature));
    let many = (0..60).flat_map(|i| extension(&[0x2a, 9, i], false, &[])).collect();
    assert_eq!(block(Make { extra: many, ..firm() }, clock()), Err(Refused::BadSignature));
}

#[test]
fn a_weak_hash_is_refused() {
    let w = World::new();
    let digest = seq(&[&seq(&[&oid(SHA1), &[5, 0]]), &octets(&[7; 20])]);
    let a = [seq(&[&oid(PE_IMAGE), &seq(&[])]), digest].concat();
    let block = message(INDIRECT, &seq(&[&a]), &a, &w.firm, &[&w.middle.der, &w.firm.der], &[], |s| {
        w.beside(&w.stamp(s, NOW - DAY))
    });
    assert_eq!(w.block(&block, NOW), Err(Refused::BadSignature));
}

#[test]
fn broken_blocks_never_panic() {
    let w = World::new();
    let good = w.stamped(&program(true), NOW - DAY);
    assert_eq!(w.block(&good, NOW), Ok(()));
    for i in 0..good.len() {
        assert!(w.block(&good[..i], NOW).is_err());
        for v in [0, 0x7f, 0x80, 0x84, 0xff] {
            let mut bad = good.clone();
            bad[i] = v;
            let _ = w.block(&bad, NOW);
        }
    }
}

#[test]
fn the_roots_brought_along_are_the_published_ones() {
    let print = |r: Root| {
        let der = r.cert().unwrap().whole;
        Hash::Sha256.of(der).iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    assert_eq!(print(Root::DigiCert), "552f7bdcf1a7af9e6ce672017f4f12abf77240c78e761ac203d1d9d20ac89988");
    assert_eq!(print(Root::Microsoft), "5367f20c7ade0e2bca790915056d086b720c33c1fa2a2661acf787e3292e1270");
    // Each signed itself, with RSA: the stores' signatures are of that kind.
    for r in [Root::DigiCert, Root::Microsoft] {
        let c = r.cert().unwrap();
        assert!(c.made_by(&c) && c.good_at(NOW));
    }
    let (d, m) = (Root::DigiCert.cert().unwrap(), Root::Microsoft.cert().unwrap());
    assert!(!d.made_by(&m) && !m.made_by(&d));
}

#[test]
fn der_is_read_strictly() {
    let bad: [&[u8]; 8] = [
        &[],
        &[0x30],
        &[0x30, 2, 0],
        &[0x30, 0x80, 0, 0],
        &[0x30, 0x81, 1, 0],
        &[0x30, 0x82, 0, 0x80],
        &[0x1f, 1, 0],
        &[0x30, 0x84, 0xff, 0xff, 0xff, 0xff],
    ];
    for b in bad {
        assert_eq!(Reader::new(b).any(), Err(Bad), "{b:?}");
    }
    let t = |tag, s: &str| Reader::new(&el(tag, &[s.as_bytes()])).any().unwrap().time();
    assert_eq!(t(der::UTC_TIME, "261201120000Z"), Ok(NOW));
    assert_eq!(t(der::GENERALIZED_TIME, "20261201120000Z"), Ok(NOW));
    assert_eq!(t(der::GENERALIZED_TIME, "20261201120000.123Z"), Ok(NOW));
    for s in ["2612011200Z", "261201120000", "261301120000Z", "2612011200+1Z", ""] {
        assert_eq!(t(der::UTC_TIME, s), Err(Bad), "{s}");
    }
}
