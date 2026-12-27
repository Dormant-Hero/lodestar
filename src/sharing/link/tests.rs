use super::*;
use crate::sharing::wire;
use std::net::TcpListener;

const SOON: Duration = Duration::from_secs(5);

fn id() -> Identity {
    Identity::read(&Identity::new_key().unwrap()).unwrap()
}

fn paired(keys: &[PublicKey]) -> Paired {
    Arc::new(RwLock::new(keys.iter().copied().collect()))
}

/// Who called, for what, and the connection's own value.
type Called = Result<(PublicKey, Purpose, [u8; 32]), Error>;

/// Answer one call on this computer with `me`, and say hello on it.
fn answering_once(me: &Identity, paired: Paired, pairing: bool) -> (SocketAddr, std::thread::JoinHandle<Called>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let me = me.clone();
    let t = std::thread::spawn(move || {
        let (mut link, purpose) = Link::answer(listener.accept().unwrap().0, &me, &paired, pairing, SOON)?;
        wire::send(&mut link, &"hello").map_err(|_| Error::Closed)?;
        Ok((link.peer(), purpose, link.binding()?))
    });
    (at, t)
}

/// The first message, or why there is none: a caller learns only then whether its key was taken.
fn first(link: &mut Link) -> Result<String, Error> {
    wire::receive(link, wire::SMALL).map_err(|e| match e {
        wire::Error::Io(e) => e.into(),
        _ => Error::Closed,
    })
}

#[test]
fn two_paired_pcs_talk_and_know_each_other() {
    let (a, b) = (id(), id());
    let (at, t) = answering_once(&a, paired(&[b.public()]), false);
    let mut link = Link::call(at, &b, a.public(), SOON).unwrap();
    assert_eq!(link.peer(), a.public());
    assert_eq!(first(&mut link).unwrap(), "hello");
    let binding = link.binding().unwrap();
    assert_eq!(t.join().unwrap().unwrap(), (b.public(), Purpose::Share, binding));
    // Another connection between the same two has another value.
    let (at, t) = answering_once(&a, paired(&[b.public()]), false);
    let link = Link::call(at, &b, a.public(), SOON).unwrap();
    assert_ne!(link.binding().unwrap(), binding);
    t.join().unwrap().unwrap();
}

#[test]
fn a_pc_that_isnt_paired_gets_nothing() {
    let (a, b, stranger) = (id(), id(), id());
    let known = paired(&[b.public()]);
    let (at, t) = answering_once(&a, known.clone(), false);
    let mut link = Link::call(at, &stranger, a.public(), SOON).unwrap();
    assert!(matches!(first(&mut link), Err(Error::Refused)));
    assert!(matches!(t.join().unwrap(), Err(Error::Unknown)));
    // Removed since: the next call is refused, though it was let in before.
    let (at, t) = answering_once(&a, known.clone(), false);
    assert_eq!(first(&mut Link::call(at, &b, a.public(), SOON).unwrap()).unwrap(), "hello");
    t.join().unwrap().unwrap();
    known.write().clear();
    let (at, t) = answering_once(&a, known, false);
    assert!(matches!(first(&mut Link::call(at, &b, a.public(), SOON).unwrap()), Err(Error::Refused)));
    assert!(matches!(t.join().unwrap(), Err(Error::Unknown)));
}

#[test]
fn another_pc_at_the_address_isnt_taken_for_the_one_called() {
    let (a, b, stranger) = (id(), id(), id());
    let (at, t) = answering_once(&stranger, paired(&[b.public()]), true);
    assert!(matches!(Link::call(at, &b, a.public(), SOON), Err(Error::Unknown)));
    assert!(t.join().unwrap().is_err());
}

#[test]
fn a_call_sent_back_to_its_caller_is_refused() {
    let a = id();
    let (at, t) = answering_once(&a, paired(&[a.public()]), true);
    assert!(matches!(Link::call(at, &a, a.public(), SOON), Err(Error::Own)));
    assert!(t.join().unwrap().is_err());
    let (at, t) = answering_once(&a, paired(&[]), true);
    assert!(matches!(Link::call_to_pair(at, &a, SOON), Err(Error::Own)));
    assert!(t.join().unwrap().is_err());
}

#[test]
fn an_unknown_pc_is_answered_only_while_pairing_and_only_to_pair() {
    let (a, b) = (id(), id());
    let (at, t) = answering_once(&a, paired(&[]), false);
    assert!(Link::call_to_pair(at, &b, SOON).is_err());
    assert!(matches!(t.join().unwrap(), Err(Error::Closed)));
    let (at, t) = answering_once(&a, paired(&[]), true);
    Link::call_to_pair(at, &b, SOON).unwrap();
    assert_eq!(t.join().unwrap().unwrap().1, Purpose::Pair);
    // Pairing lets nobody in for anything else.
    let (at, t) = answering_once(&a, paired(&[]), true);
    let mut link = Link::call(at, &b, a.public(), SOON).unwrap();
    assert!(matches!(first(&mut link), Err(Error::Refused)));
    assert!(matches!(t.join().unwrap(), Err(Error::Unknown)));
}

/// Nothing is kept that would let a PC back in without its key being checked again.
#[test]
fn no_session_is_kept() {
    let (a, b) = (id(), id());
    let s = answering(&a, Who::Paired(paired(&[b.public()])), Purpose::Share).unwrap();
    assert_eq!((s.send_tls13_tickets, s.max_early_data_size), (0, 0));
    assert!(!s.session_storage.can_cache() && !s.ticketer.enabled());
    let c = calling(&b, Who::Only(a.public()), Purpose::Share).unwrap();
    assert!(!c.enable_early_data && !c.enable_sni);
    assert_eq!(c.alpn_protocols, s.alpn_protocols);
}

#[test]
fn a_caller_that_dawdles_or_talks_nonsense_is_dropped() {
    let a = id();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let answer = |within| Link::answer(listener.accept().unwrap().0, &a, &paired(&[]), true, within);
    // One byte at a time: the time is for the whole handshake, not for each byte.
    let slow = std::thread::spawn(move || {
        let mut tcp = TcpStream::connect(at).unwrap();
        while tcp.write_all(&[0x16]).is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let started = Instant::now();
    assert!(answer(Duration::from_millis(200)).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
    slow.join().unwrap();
    let mut tcp = TcpStream::connect(at).unwrap();
    tcp.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    assert!(matches!(answer(SOON), Err(Error::Handshake(_))));
    let mut said = vec![];
    let _ = tcp.read_to_end(&mut said);
    assert!(said.len() < 32, "no more than an alert");
}

#[test]
fn a_connection_ends_when_its_time_is_over() {
    let (a, b) = (id(), id());
    let (at, t) = answering_once(&a, paired(&[b.public()]), false);
    let mut link = Link::call(at, &b, a.public(), SOON).unwrap();
    first(&mut link).unwrap();
    link.within(Duration::from_millis(100));
    t.join().unwrap().unwrap();
    let started = Instant::now();
    assert!(first(&mut link).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_waiting_connection_can_be_ended() {
    let (a, b) = (id(), id());
    let (at, t) = answering_once(&a, paired(&[b.public()]), false);
    let mut link = Link::call(at, &b, a.public(), SOON).unwrap();
    first(&mut link).unwrap();
    t.join().unwrap().unwrap();
    // (It said goodbye, or hung up: either way it is over.)
    while !link.ended() {}
    let end = link.hang_up().unwrap();
    let started = Instant::now();
    let waits = std::thread::spawn(move || first(&mut link).is_err());
    end.now();
    assert!(waits.join().unwrap());
    assert!(started.elapsed() < Duration::from_secs(2));
}
