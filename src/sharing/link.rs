//! An encrypted connection between two Lodestars: TLS 1.3, where each side shows its own key and
//! checks the other's before a byte of a message is read. There are no certificates: the keys
//! are sent as they are (RFC 7250) and are known from pairing (`pair`).
//!
//! Two kinds of connection never mix, told apart by the protocol named in the handshake:
//! [`Purpose::Share`] takes only the keys of paired PCs, [`Purpose::Pair`] takes a key that isn't
//! known yet and is answered only while the player pairs a PC.
//!
//! No session is ever resumed: that would let a PC in that was removed since.

use super::identity::{Identity, PublicKey};
use parking_lot::RwLock;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{AlwaysResolvesClientRawPublicKeys, Resumption};
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{Acceptor, AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage};
use rustls::{
    AlertDescription, CertificateError, ClientConfig, ClientConnection, Connection, DigitallySignedStruct,
    DistinguishedName, ServerConfig, SignatureScheme, version::TLS13,
};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The keys of the paired PCs, as they are now.
pub type Paired = Arc<RwLock<BTreeSet<PublicKey>>>;

/// What a connection is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Share,
    Pair,
}

impl Purpose {
    fn protocol(self) -> &'static [u8] {
        match self {
            Purpose::Share => b"lodestar/1",
            Purpose::Pair => b"lodestar-pair/1",
        }
    }
}

#[derive(Debug)]
pub enum Error {
    /// It failed or took too long.
    Io(io::Error),
    /// The other side isn't a Lodestar, or a different one than was called.
    Handshake(rustls::Error),
    /// A key this PC doesn't know, or not the one that was called.
    Unknown,
    /// The other side has this PC's own key: a copy of it, or its own call sent back to it.
    Own,
    /// The other PC doesn't know this one's key (any more).
    Refused,
    /// It wants something this PC doesn't do now (pairing, while the player doesn't pair).
    Closed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "the connection failed: {e}"),
            Error::Handshake(e) => write!(f, "no safe connection: {e}"),
            Error::Unknown => write!(f, "the other PC isn't paired with this one"),
            Error::Own => write!(f, "the other PC has this PC's own key"),
            Error::Refused => write!(f, "the other PC doesn't know this one"),
            Error::Closed => write!(f, "nothing to connect to now"),
        }
    }
}

impl From<io::Error> for Error {
    /// What rustls says comes inside an I/O error.
    fn from(e: io::Error) -> Self {
        match e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()) {
            Some(tls) => tls.clone().into(),
            None => Error::Io(e),
        }
    }
}

impl From<rustls::Error> for Error {
    fn from(e: rustls::Error) -> Self {
        match &e {
            rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure) => Error::Unknown,
            rustls::Error::InvalidCertificate(CertificateError::Other(o)) if o.0.is::<OwnKey>() => Error::Own,
            rustls::Error::AlertReceived(AlertDescription::AccessDenied) => Error::Refused,
            _ => Error::Handshake(e),
        }
    }
}

#[derive(Debug)]
struct OwnKey;

impl std::fmt::Display for OwnKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("this PC's own key")
    }
}

impl std::error::Error for OwnKey {}

/// Whose key is taken.
#[derive(Clone, Debug)]
enum Who {
    /// The PC that is called.
    Only(PublicKey),
    /// Any paired one.
    Paired(Paired),
    /// Anyone's: only to pair.
    Anyone,
}

/// Checks the other side's key, for both ends of a connection.
#[derive(Debug)]
struct Check {
    own: PublicKey,
    who: Who,
    provider: Arc<CryptoProvider>,
}

impl Check {
    fn key(&self, sent: &CertificateDer) -> Result<(), rustls::Error> {
        let key = PublicKey::from_spki(sent).ok_or(CertificateError::BadEncoding)?;
        if key == self.own {
            // (Refused once it is proved, in `signature`: everyone can show the public half.)
            return Ok(());
        }
        let taken = match &self.who {
            Who::Only(k) => *k == key,
            Who::Paired(all) => all.read().contains(&key),
            Who::Anyone => true,
        };
        if taken { Ok(()) } else { Err(CertificateError::ApplicationVerificationFailure.into()) }
    }

    /// The other side has the private half of the key it showed.
    fn signature(
        &self,
        message: &[u8],
        key: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let spki = SubjectPublicKeyInfoDer::from(key.as_ref());
        let good = verify_tls13_signature_with_raw_key(
            message,
            &spki,
            signed,
            &self.provider.signature_verification_algorithms,
        )?;
        if PublicKey::from_spki(key) == Some(self.own) {
            return Err(CertificateError::Other(rustls::OtherError(Arc::new(OwnKey))).into());
        }
        Ok(good)
    }
}

const NO_TLS12: &str = "only TLS 1.3 is used";

impl ServerCertVerifier for Check {
    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.key(key).map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(NO_TLS12.into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, key, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for Check {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        self.key(key).map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(NO_TLS12.into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signature(message, key, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

fn check(me: &Identity, who: Who) -> Arc<Check> {
    // (Marked deprecated only because ring has no key exchange made against quantum computers; the
    // one that has needs a second cryptography library in the binary.)
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(Check { own: me.public(), who, provider })
}

fn calling(me: &Identity, who: Who, purpose: Purpose) -> Result<ClientConfig, rustls::Error> {
    let check = check(me, who);
    let mut c = ClientConfig::builder_with_provider(check.provider.clone())
        .with_protocol_versions(&[&TLS13])?
        .dangerous() // (rustls' word for a check of one's own: here, that the key is the paired PC's.)
        .with_custom_certificate_verifier(check)
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(me.signer())));
    c.alpn_protocols = vec![purpose.protocol().to_vec()];
    c.resumption = Resumption::disabled();
    c.enable_early_data = false;
    c.enable_sni = false;
    Ok(c)
}

fn answering(me: &Identity, who: Who, purpose: Purpose) -> Result<ServerConfig, rustls::Error> {
    let check = check(me, who);
    let mut c = ServerConfig::builder_with_provider(check.provider.clone())
        .with_protocol_versions(&[&TLS13])?
        .with_client_cert_verifier(check)
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(me.signer())));
    c.alpn_protocols = vec![purpose.protocol().to_vec()];
    c.session_storage = Arc::new(NoServerSessionStorage {});
    c.send_tls13_tickets = 0;
    c.max_early_data_size = 0;
    Ok(c)
}

/// The socket, with an end to all waiting: the other side can't hold a thread by sending a byte
/// now and then.
struct Timed {
    tcp: TcpStream,
    until: Instant,
}

impl Timed {
    fn left(&self) -> io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
    }
}

/// (A socket's own time limit reads as "would block", which rustls would take for "try again".)
fn timed_out(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::WouldBlock { io::ErrorKind::TimedOut.into() } else { e }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.left()?))?;
        self.tcp.read(buf).map_err(timed_out)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.left()?))?;
        self.tcp.write(buf).map_err(timed_out)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// A connection whose other end has shown its key. Reading and writing fail once the time given
/// is over ([`Link::within`]).
pub struct Link {
    sock: Timed,
    tls: Connection,
    peer: PublicKey,
}

impl Link {
    /// Call `to`, which has to be the PC with the key `peer`.
    pub fn call(to: SocketAddr, me: &Identity, peer: PublicKey, within: Duration) -> Result<Link, Error> {
        Link::connect(to, me, Who::Only(peer), Purpose::Share, within)
    }

    /// Call `to` to pair with it, whoever it is.
    pub fn call_to_pair(to: SocketAddr, me: &Identity, within: Duration) -> Result<Link, Error> {
        Link::connect(to, me, Who::Anyone, Purpose::Pair, within)
    }

    fn connect(to: SocketAddr, me: &Identity, who: Who, purpose: Purpose, within: Duration) -> Result<Link, Error> {
        let until = Instant::now() + within;
        let config = Arc::new(calling(me, who, purpose)?);
        // (Never sent: a name has to be given.)
        let name = ServerName::try_from("lodestar").map_err(|_| Error::Closed)?;
        let tls = ClientConnection::new(config, name)?;
        let sock = Timed { tcp: TcpStream::connect_timeout(&to, within)?, until };
        Link::shake(sock, tls.into(), purpose)
    }

    /// Answer a call. `pairing`: the player is pairing a PC now.
    pub fn answer(
        tcp: TcpStream,
        me: &Identity,
        paired: &Paired,
        pairing: bool,
        within: Duration,
    ) -> Result<(Link, Purpose), Error> {
        let mut sock = Timed { tcp, until: Instant::now() + within };
        let mut acceptor = Acceptor::default();
        let accepted = loop {
            match acceptor.accept() {
                Ok(Some(a)) => break a,
                Ok(None) => {}
                Err((e, mut alert)) => {
                    let _ = alert.write_all(&mut sock);
                    return Err(e.into());
                }
            }
            if acceptor.read_tls(&mut sock)? == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
        };
        let wants = |p: Purpose| accepted.client_hello().alpn().is_some_and(|mut all| all.any(|a| a == p.protocol()));
        let (who, purpose) = match () {
            () if wants(Purpose::Share) => (Who::Paired(paired.clone()), Purpose::Share),
            () if wants(Purpose::Pair) && pairing => (Who::Anyone, Purpose::Pair),
            () => return Err(Error::Closed),
        };
        let config = Arc::new(answering(me, who, purpose)?);
        let tls = accepted.into_connection(config).map_err(|(e, mut alert)| {
            let _ = alert.write_all(&mut sock);
            Error::from(e)
        })?;
        Link::shake(sock, tls.into(), purpose).map(|l| (l, purpose))
    }

    fn shake(mut sock: Timed, mut tls: Connection, purpose: Purpose) -> Result<Link, Error> {
        let _ = sock.tcp.set_nodelay(true);
        while tls.is_handshaking() {
            if let Err(e) = tls.complete_io(&mut sock) {
                hear_out(&mut sock);
                // Before the other side has shown its key anyone can say that. The PC that is
                // meant says it afterwards: it knows the caller's key only then.
                return Err(match e.into() {
                    Error::Refused => Error::Closed,
                    e => e,
                });
            }
        }
        // (Both are sure after the handshake; said again rather than assumed.)
        let peer = tls.peer_certificates().and_then(|c| PublicKey::from_spki(c.first()?)).ok_or(Error::Unknown)?;
        if tls.alpn_protocol() != Some(purpose.protocol()) {
            return Err(Error::Closed);
        }
        Ok(Link { sock, tls, peer })
    }

    /// The other PC's key.
    pub fn peer(&self) -> PublicKey {
        self.peer
    }

    /// From now on, `time` is left for everything read and written.
    pub fn within(&mut self, time: Duration) {
        self.sock.until = Instant::now() + time;
    }

    /// A value only the two ends of this very connection know (RFC 9266, `tls-exporter`). It says
    /// nothing of the caller's key, so what is tied to it must name both keys too.
    pub fn binding(&self) -> Result<[u8; 32], Error> {
        Ok(self.tls.export_keying_material([0; 32], b"EXPORTER-Channel-Binding", Some(b""))?)
    }

    /// Nothing is under way, and the other side ended it or says something unasked.
    pub fn ended(&self) -> bool {
        let tcp = &self.sock.tcp;
        let quiet = tcp.set_nonblocking(true).is_ok()
            && tcp.peek(&mut [0]).is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock);
        tcp.set_nonblocking(false).is_err() || !quiet
    }

    /// A way to end this connection from another thread, also while it waits for something.
    pub fn hang_up(&self) -> io::Result<HangUp> {
        Ok(HangUp(self.sock.tcp.try_clone()?))
    }

    /// Say that nothing more comes, and hang up.
    pub fn close(mut self) {
        self.end();
    }

    /// The same for one that is still held by someone: whatever is read or written next fails.
    pub fn end(&mut self) {
        self.within(Duration::from_millis(500));
        self.tls.send_close_notify();
        let _ = self.tls.write_tls(&mut self.sock);
        let _ = self.sock.tcp.shutdown(Shutdown::Both);
    }
}

/// Ends the [`Link`] it came from.
pub struct HangUp(TcpStream);

impl HangUp {
    /// For a connection that is only being made.
    pub fn of(tcp: TcpStream) -> HangUp {
        HangUp(tcp)
    }

    pub fn now(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// After an error was told to the other side: take what it still sends for a moment. A socket
/// closed with something unread drops what was just sent, and the other side would never learn why.
fn hear_out(sock: &mut Timed) {
    let _ = sock.tcp.shutdown(Shutdown::Write);
    sock.until = Instant::now() + Duration::from_millis(300);
    let mut buf = [0; 4096];
    for _ in 0..16 {
        if !matches!(sock.read(&mut buf), Ok(n) if n > 0) {
            break;
        }
    }
}

impl Read for Link {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.tls.reader().read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                done => return done,
            }
            if self.tls.read_tls(&mut self.sock)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if let Err(e) = self.tls.process_new_packets() {
                let _ = self.tls.write_tls(&mut self.sock);
                return Err(io::Error::new(io::ErrorKind::InvalidData, e));
            }
            // (An answer TLS itself has to give.)
            while self.tls.wants_write() {
                self.tls.write_tls(&mut self.sock)?;
            }
        }
    }
}

impl Write for Link {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.tls.writer().write(buf)?;
        self.flush()?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.tls.wants_write() {
            self.tls.write_tls(&mut self.sock)?;
        }
        self.sock.flush()
    }
}

#[cfg(test)]
mod tests;
