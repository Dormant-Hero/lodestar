//! Who a PC is: one Ed25519 key per Lodestar. The other PCs know its public half, and nothing
//! else says who is calling (not the address, not the name).

use ring::signature::{Ed25519KeyPair, KeyPair};
use rustls::pki_types::PrivatePkcs8KeyDer;
use std::sync::Arc;

/// What comes before the 32 bytes of an Ed25519 key in its usual form (RFC 8410's
/// SubjectPublicKeyInfo), which TLS sends for a raw public key (RFC 7250).
const SPKI: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];

/// The public half of a PC's key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublicKey([u8; 32]);

impl PublicKey {
    /// From the form TLS sends. None for a key of any other kind.
    pub fn from_spki(der: &[u8]) -> Option<PublicKey> {
        Some(PublicKey(der.strip_prefix(&SPKI)?.try_into().ok()?))
    }

    /// From what [`PublicKey::text`] gave.
    pub fn parse(text: &str) -> Option<PublicKey> {
        Some(PublicKey(from_hex(text)?.try_into().ok()?))
    }

    /// As it is kept in the library's database.
    pub fn text(&self) -> String {
        hex(&self.0)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Never the whole key in a log or an error.
impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PublicKey({}…)", hex(&self.0[..3]))
    }
}

/// This Lodestar's own key.
#[derive(Clone)]
pub struct Identity {
    signer: Arc<rustls::sign::CertifiedKey>,
    public: PublicKey,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({:?})", self.public)
    }
}

impl Identity {
    /// A new key, as the text the secrets store keeps ([`Identity::read`] takes it).
    pub fn new_key() -> Result<String, String> {
        let key = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new());
        Ok(hex(key.map_err(|_| "the system gave no random numbers")?.as_ref()))
    }

    /// The key kept as `text`. The error never has any of it.
    pub fn read(text: &str) -> Result<Identity, String> {
        const BAD: &str = "the key kept for sharing can't be read";
        let der = from_hex(text.trim()).ok_or(BAD)?;
        let pair = Ed25519KeyPair::from_pkcs8(&der).map_err(|_| BAD)?;
        let public = PublicKey(pair.public_key().as_ref().try_into().map_err(|_| BAD)?);
        let key = rustls::crypto::ring::sign::any_eddsa_type(&PrivatePkcs8KeyDer::from(der)).map_err(|_| BAD)?;
        let spki = [&SPKI[..], &public.0].concat();
        Ok(Identity { signer: Arc::new(rustls::sign::CertifiedKey::new(vec![spki.into()], key)), public })
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }

    pub(super) fn signer(&self) -> Arc<rustls::sign::CertifiedKey> {
        self.signer.clone()
    }
}

pub(super) fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_kept_as_text_and_read_back() {
        let text = Identity::new_key().unwrap();
        let (a, b) = (Identity::read(&text).unwrap(), Identity::read(&format!("{text}\n")).unwrap());
        assert_eq!(a.public(), b.public());
        assert_ne!(a.public(), Identity::read(&Identity::new_key().unwrap()).unwrap().public());
        assert_eq!(PublicKey::parse(&a.public().text()), Some(a.public()));
        // The form TLS sends is the one rustls makes of the same key.
        let signer = a.signer();
        let spki = signer.key.public_key().unwrap();
        assert_eq!(PublicKey::from_spki(spki.as_ref()), Some(a.public()));
        assert_eq!(signer.cert[0].as_ref(), spki.as_ref());
    }

    #[test]
    fn nothing_of_a_key_is_shown() {
        let text = Identity::new_key().unwrap();
        let id = Identity::read(&text).unwrap();
        assert!(format!("{id:?}").len() < 40, "{id:?}");
        for bad in ["", "zz", "abc", &text[2..], &text[..60], "é1"] {
            let e = Identity::read(bad).unwrap_err();
            assert!(!e.contains(&text[2..20]), "{e}");
        }
        assert_eq!(PublicKey::parse("00"), None);
        assert_eq!(PublicKey::from_spki(&[0; 44]), None);
    }
}
