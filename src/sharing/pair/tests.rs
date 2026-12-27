use super::*;
use crate::sharing::identity::Identity;
use crate::sharing::link::Paired;
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::thread::{JoinHandle, spawn};

const SOON: Duration = Duration::from_secs(5);

fn id() -> Identity {
    Identity::read(&Identity::new_key().unwrap()).unwrap()
}

fn code(digits: &str) -> Arc<ShownCode> {
    Arc::new(ShownCode::with(digits.into(), WINDOW))
}

/// The PC that shows `code`, answering `calls` calls on this computer: how each ended, and whose
/// key it was. As the app does it: a wrong code may be tried again on the same connection.
#[allow(clippy::type_complexity)]
fn showing(
    me: &Identity,
    code: &Arc<ShownCode>,
    calls: usize,
) -> (SocketAddr, JoinHandle<Vec<(PublicKey, Result<(), Error>)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let (me, code) = (me.clone(), code.clone());
    let t = spawn(move || {
        let mut ended = vec![];
        let mut running = vec![];
        for _ in 0..calls {
            let tcp = listener.accept().unwrap().0;
            let (me, code) = (me.clone(), code.clone());
            running.push(spawn(move || {
                let (mut link, _) = Link::answer(tcp, &me, &Paired::default(), true, SOON).unwrap();
                let end = greet(&mut link, Side::Shows, "Desktop").and_then(|_| {
                    loop {
                        match code.answer(&mut link, &me.public(), || true) {
                            Err(Error::Wrong(_)) => {}
                            end => break end,
                        }
                    }
                });
                (link.peer(), end)
            }));
        }
        for r in running {
            ended.push(r.join().unwrap());
        }
        ended
    });
    (at, t)
}

fn calling(at: SocketAddr, me: &Identity) -> Link {
    let mut link = Link::call_to_pair(at, me, SOON).unwrap();
    assert_eq!(greet(&mut link, Side::Types, "Laptop").unwrap(), "Desktop");
    link
}

fn typed() -> Mutex<TypedCodes> {
    Mutex::default()
}

#[test]
fn the_right_code_pairs_both() {
    let (a, b) = (id(), id());
    let shown = code("004217");
    let (at, t) = showing(&a, &shown, 1);
    let mut link = calling(at, &b);
    assert_eq!(try_code(&mut link, &b.public(), "004217", &typed()), Ok(()));
    assert_eq!(link.peer(), a.public());
    assert_eq!(t.join().unwrap(), [(b.public(), Ok(()))]);
    // One code pairs one PC.
    assert!(!shown.open());
    let (at, t) = showing(&a, &shown, 1);
    let c = id();
    assert_eq!(try_code(&mut calling(at, &c), &c.public(), "004217", &typed()), Err(Error::Over));
    assert_eq!(t.join().unwrap()[0].1, Err(Error::Over));
}

/// It doesn't matter who called whom: a firewall may let only one way through.
#[test]
fn the_pc_that_shows_the_code_may_be_the_one_that_calls() {
    let (a, b) = (id(), id());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let types = {
        let b = b.clone();
        spawn(move || {
            let (mut link, _) = Link::answer(listener.accept().unwrap().0, &b, &Paired::default(), true, SOON).unwrap();
            greet(&mut link, Side::Types, "Laptop").unwrap();
            try_code(&mut link, &b.public(), "123456", &typed())
        })
    };
    let mut link = Link::call_to_pair(at, &a, SOON).unwrap();
    assert_eq!(greet(&mut link, Side::Shows, "Desktop").unwrap(), "Laptop");
    assert_eq!(code("123456").answer(&mut link, &a.public(), || true), Ok(()));
    assert_eq!(types.join().unwrap(), Ok(()));
}

#[test]
fn a_wrong_code_can_be_typed_again_three_times_in_all() {
    let (a, b) = (id(), id());
    let shown = code("111111");
    let (at, t) = showing(&a, &shown, 1);
    let mut link = calling(at, &b);
    let typed = typed();
    assert_eq!(try_code(&mut link, &b.public(), "111112", &typed), Err(Error::Wrong(2)));
    assert_eq!(try_code(&mut link, &b.public(), "111113", &typed), Err(Error::Wrong(1)));
    assert_eq!(try_code(&mut link, &b.public(), "111111", &typed), Ok(()));
    assert_eq!(t.join().unwrap()[0].1, Ok(()));

    let shown = code("111111");
    let (at, t) = showing(&a, &shown, 2);
    let mut link = calling(at, &b);
    for left in [Error::Wrong(2), Error::Wrong(1), Error::Over] {
        assert_eq!(try_code(&mut link, &b.public(), "222222", &self::typed()), Err(left));
    }
    // The right one comes too late, whoever sends it.
    let c = id();
    assert_eq!(try_code(&mut calling(at, &c), &c.public(), "111111", &self::typed()), Err(Error::Over));
    assert!(t.join().unwrap().iter().all(|(_, end)| *end == Err(Error::Over)));
    assert!(!shown.open());
}

/// A guess that hangs up before it is told "wrong" still costs a try.
#[test]
fn guessing_and_hanging_up_uses_up_the_tries() {
    let a = id();
    let shown = code("111111");
    let (at, t) = showing(&a, &shown, 3);
    for _ in 0..3 {
        let c = id();
        let mut link = calling(at, &c);
        let (_, m) = Spake2::<Ed25519Group>::start_b(&Password::new("999999"), &Name::new(b""), &Name::new(b""));
        wire::send(&mut link, &Message::Exchange(hex(&m))).unwrap();
        assert!(matches!(wire::receive(&mut link, wire::SMALL).unwrap(), Message::Exchange(_)));
        link.close();
    }
    assert!(t.join().unwrap().iter().all(|(_, end)| *end == Err(Error::Lost)));
    assert!(!shown.open());
}

/// Broken SPAKE2 messages are tries as well, and a try is gone before the answer is sent.
#[test]
fn a_broken_attempt_costs_a_try() {
    let a = id();
    let shown = code("111111");
    let (at, t) = showing(&a, &shown, 3);
    for (n, bad) in [String::new(), "42".into(), format!("41{}", "02".repeat(32))].iter().enumerate() {
        let mut link = calling(at, &id());
        wire::send(&mut link, &Message::Exchange(bad.clone())).unwrap();
        assert!(wire::receive::<Message>(&mut link, wire::SMALL).is_err(), "{n}");
    }
    assert!(t.join().unwrap().iter().all(|(_, end)| *end == Err(Error::Nonsense)));
    assert!(!shown.open());
}

/// Someone between the two, with a connection to each: every message is passed on as it is, and
/// the code typed is right. The proofs name the connection and the keys, so neither side is taken in.
#[test]
fn a_relay_in_the_middle_pairs_with_nobody() {
    let (a, b, middle) = (id(), id(), id());
    let shown = code("123456");
    let (at, showing) = showing(&a, &shown, 1);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let fake = listener.local_addr().unwrap();
    let relay = spawn(move || {
        let (mut to_b, _) =
            Link::answer(listener.accept().unwrap().0, &middle, &Paired::default(), true, SOON).unwrap();
        let mut to_a = calling(at, &middle);
        greet(&mut to_b, Side::Shows, "Desktop").unwrap();
        loop {
            let Ok(m) = wire::receive::<Message>(&mut to_b, wire::SMALL) else { return };
            wire::send(&mut to_a, &m).unwrap();
            let Ok(m) = wire::receive::<Message>(&mut to_a, wire::SMALL) else { return };
            wire::send(&mut to_b, &m).unwrap();
            if !matches!(m, Message::Exchange(_)) {
                return;
            }
        }
    });
    let mut link = calling(fake, &b);
    assert_eq!(try_code(&mut link, &b.public(), "123456", &typed()), Err(Error::Wrong(2)));
    relay.join().unwrap();
    assert_eq!(showing.join().unwrap()[0].1, Err(Error::Lost));
    assert_eq!(*shown.left.lock(), Some(2));
}

/// A PC that says it shows the code but doesn't know it: it answers the exchange with a guess,
/// and then sends back the proof it was sent, or makes one up, or says the code was wrong.
#[test]
fn a_faked_pc_gets_one_guess_each_time_a_code_is_typed() {
    let (fake, b) = (id(), id());
    let typed = typed();
    let ways: [fn(String) -> Message; 4] =
        [Message::Proof, |_| Message::Proof("00".repeat(32)), |_| Message::Wrong(200), |_| Message::Wrong(3)];
    let ends = [Error::Faked, Error::Faked, Error::Wrong(3), Error::Over];
    for (way, end) in ways.into_iter().zip(ends) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let fake = fake.clone();
        let t = spawn(move || {
            let (mut link, _) =
                Link::answer(listener.accept().unwrap().0, &fake, &Paired::default(), true, SOON).unwrap();
            greet(&mut link, Side::Shows, "Desktop").unwrap();
            let Ok(Message::Exchange(_)) = wire::receive(&mut link, wire::SMALL) else { return false };
            let (_, m) = Spake2::<Ed25519Group>::start_a(&Password::new("000000"), &Name::new(b""), &Name::new(b""));
            wire::send(&mut link, &Message::Exchange(hex(&m))).unwrap();
            let Ok(Message::Proof(p)) = wire::receive(&mut link, wire::SMALL) else { panic!() };
            wire::send(&mut link, &way(p)).unwrap();
            true
        });
        let mut link = calling(at, &b);
        // The fourth time nothing is sent at all.
        assert_eq!(try_code(&mut link, &b.public(), "123456", &typed), Err(end.clone()));
        link.close();
        assert_eq!(t.join().unwrap(), end != Error::Over);
    }
}

/// Another connection's messages, sent again: the proof is for the connection it was made on.
#[test]
fn a_proof_is_good_on_its_own_connection_only() {
    let (a, b) = (id(), id());
    let (ka, kb) = (a.public(), b.public());
    let on = |binding| Both { shows: &ka, types: &kb, binding };
    let sign = |both: &Both, side| {
        hmac::sign(&both.proof_key(b"secret", side).unwrap(), &both.text(side, b"m1", b"m2")).as_ref().to_vec()
    };
    let one = sign(&on([1; 32]), Side::Types);
    assert_eq!(one, sign(&on([1; 32]), Side::Types));
    assert_ne!(one, sign(&on([2; 32]), Side::Types));
    assert_ne!(one, sign(&on([1; 32]), Side::Shows));
    assert_ne!(one, sign(&Both { shows: &kb, types: &ka, binding: [1; 32] }, Side::Types));
    // Parts can't be moved across their borders.
    let both = on([0; 32]);
    assert_ne!(both.text(Side::Types, b"ab", b"c"), both.text(Side::Types, b"a", b"bc"));
}

/// While one PC's attempt runs another one waits its turn; it doesn't get a try of its own free.
#[test]
fn two_at_once_take_turns() {
    let (a, b, c) = (id(), id(), id());
    let shown = code("123456");
    let (at, t) = showing(&a, &shown, 2);
    let both: Vec<_> = [(b, "123456"), (c, "654321")]
        .into_iter()
        .map(|(me, digits)| spawn(move || try_code(&mut calling(at, &me), &me.public(), digits, &typed())))
        .collect();
    let ends: Vec<_> = both.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(ends[0], Ok(()));
    assert!(matches!(ends[1], Err(Error::Wrong(2) | Error::Over)), "{ends:?}");
    assert_eq!(t.join().unwrap().iter().filter(|(_, end)| end.is_ok()).count(), 1);
}

#[test]
fn a_code_is_over_after_its_time() {
    let (a, b) = (id(), id());
    let shown = Arc::new(ShownCode::with("123456".into(), Duration::from_millis(300)));
    let (at, t) = showing(&a, &shown, 1);
    let mut link = calling(at, &b);
    std::thread::sleep(Duration::from_millis(400));
    assert!(try_code(&mut link, &b.public(), "123456", &typed()).is_err());
    assert_eq!(t.join().unwrap()[0].1, Err(Error::Lost));
    assert!(!shown.open() && shown.take_try().is_none());
}

#[test]
fn both_must_have_different_parts_and_the_same_version() {
    let (a, b) = (id(), id());
    let shown = code("123456");
    let (at, t) = showing(&a, &shown, 2);
    let mut link = Link::call_to_pair(at, &b, SOON).unwrap();
    assert_eq!(greet(&mut link, Side::Shows, "Laptop"), Err(Error::SameSide));
    let mut link = Link::call_to_pair(at, &b, SOON).unwrap();
    wire::send(&mut link, &Hello { version: 9, side: Side::Types, name: String::new() }).unwrap();
    let ends: Vec<_> = t.join().unwrap().into_iter().map(|(_, end)| end).collect();
    assert_eq!(ends, [Err(Error::SameSide), Err(Error::Version(9))]);
    assert_eq!(*shown.left.lock(), Some(TRIES));
}

#[test]
fn codes_are_six_digits_and_names_are_plain() {
    let codes: std::collections::BTreeSet<String> = (0..50).map(|_| random_digits().unwrap()).collect();
    assert!(codes.len() > 45 && codes.iter().all(|c| digits_of(c).as_ref() == Some(c)));
    assert_eq!(digits_of(" 123-456 ").as_deref(), Some("123456"));
    for bad in ["", "12345", "1234567", "12345a", "١٢٣٤٥٦"] {
        assert_eq!(digits_of(bad), None, "{bad}");
    }
    assert_eq!(clean_name("  Living\nroom\u{202e}  PC\u{0}\u{200b} ").as_deref(), Some("Living room PC"));
    assert_eq!(clean_name(&"x".repeat(500)).unwrap().len(), NAME);
    assert_eq!(clean_name(" \u{200b}\n"), None);
    assert!(!format!("{:?}", code("123456")).contains("123456"));
}
