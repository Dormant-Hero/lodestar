use super::*;
use crate::sharing::home::loopback;
use crate::sharing::pair::{self, greet};
use saves::Asked;
use std::io::{Read, Write};
use std::net::TcpStream;

const SOON: Duration = Duration::from_secs(8);
/// A wait that ends as soon as what it waits for is there gives up after this: a computer may be busy.
const GIVE_UP: Duration = Duration::from_secs(60);

pub(super) fn id() -> Identity {
    Identity::read(&Identity::new_key().unwrap()).unwrap()
}

pub(super) fn home() -> SharedNetwork {
    let n = loopback();
    SharedNetwork { profile: n.profile, gateway: n.gateway, name: n.name, announced: "00".repeat(10) }
}

pub(super) fn start(
    me: &Identity,
    name: &str,
    paired: Vec<(PublicKey, Option<SocketAddr>)>,
    networks: Vec<SharedNetwork>,
) -> Service {
    Service::start(Start {
        me: me.clone(),
        name: name.into(),
        port: 0,
        paired,
        networks,
        network: Box::new(|| Ok(loopback())),
        wake: Box::new(|| ()),
    })
}

pub(super) fn until(mut what: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + GIVE_UP;
    while Instant::now() < end {
        if what() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    what()
}

/// Where `s` answers.
pub(super) fn at(s: &Service) -> SocketAddr {
    assert!(until(|| matches!(s.status().place, Place::On(..))), "{:?}", s.status().place);
    let Place::On(_, at) = s.status().place else { unreachable!() };
    at
}

fn step(s: &Service) -> Option<Step> {
    s.status().pairing.map(|p| p.step)
}

pub(super) fn connected(s: &Service, key: PublicKey) -> bool {
    s.status().pcs.get(&key).is_some_and(|p| p.connected)
}

fn digits(s: &Service) -> String {
    assert!(until(|| s.status().pairing.is_some_and(|p| p.digits.is_some())));
    s.status().pairing.unwrap().digits.unwrap()
}

#[test]
fn it_listens_only_on_a_network_the_player_chose_and_only_while_it_runs() {
    let s = start(&id(), "Desktop", vec![], vec![]);
    assert!(until(|| s.status().place == Place::Elsewhere(loopback())));
    assert_eq!(s.inner.port(), 0);
    // Known by both marks: the profile with another router isn't the home network.
    s.set_networks(vec![SharedNetwork { gateway: "aa".into(), ..home() }]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.status().place, Place::Elsewhere(loopback()));
    s.set_networks(vec![home()]);
    let at = at(&s);
    assert_eq!(at.ip(), loopback().address, "its own address, not all of them");
    assert!(TcpStream::connect(at).is_ok());
    s.set_networks(vec![]);
    assert!(until(|| s.status().place == Place::Elsewhere(loopback())));
    assert!(TcpStream::connect(at).is_err());
    s.set_networks(vec![home()]);
    let at = self::at(&s);
    drop(s);
    assert!(TcpStream::connect(at).is_err());
}

#[test]
fn a_change_of_network_ends_the_connections() {
    let on: Arc<Mutex<Result<Network, NoNetwork>>> = Arc::new(Mutex::new(Ok(loopback())));
    let (a, b) = (id(), id());
    let sa = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let now = on.clone();
    let sb = Service::start(Start {
        me: b.clone(),
        name: "Laptop".into(),
        port: 0,
        paired: vec![(a.public(), Some(at(&sa)))],
        networks: vec![home()],
        network: Box::new(move || now.lock().clone()),
        wake: Box::new(|| ()),
    });
    assert!(until(|| connected(&sa, b.public()) && connected(&sb, a.public())));
    // A router that is silent for a moment changes nothing.
    *on.lock() = Err(NoNetwork::NotYet);
    sb.set_networks(vec![home()]);
    std::thread::sleep(Duration::from_millis(200));
    assert!(connected(&sb, a.public()));
    let cafe = Network { gateway: "cafe".into(), ..loopback() };
    *on.lock() = Ok(cafe.clone());
    sb.set_networks(vec![home()]);
    assert!(until(|| sb.status().place == Place::Elsewhere(cafe.clone()) && !connected(&sb, a.public())));
    assert!(until(|| !connected(&sa, b.public())));
}

#[test]
fn two_pcs_are_paired_with_the_code_and_connect() {
    let (a, b) = (id(), id());
    let (sa, sb) = (start(&a, "Desktop", vec![], vec![home()]), start(&b, "Laptop", vec![], vec![home()]));
    let to = at(&sa);
    sa.pair(Side::Shows);
    sb.pair(Side::Types);
    let code = digits(&sa);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    sb.type_code(to, wrong.into());
    assert!(until(|| step(&sb) == Some(Step::Wrong(2)) && step(&sa) == Some(Step::Wrong(2))));
    // The next one goes over the connection that waits.
    assert_eq!(sb.status().pairing.unwrap().others, [Other { name: "Desktop".into(), ip: to.ip() }]);
    sb.type_code(to, code);
    assert!(until(|| step(&sb) == Some(Step::Done("Desktop".into()))), "{:?}", step(&sb));
    assert!(until(|| step(&sa) == Some(Step::Done("Laptop".into()))));
    assert!(until(|| connected(&sa, b.public()) && connected(&sb, a.public())));
    // The app hears of both: paired, and connected since, with where the other one answers.
    let events: Vec<Event> = std::iter::from_fn(|| sa.next_event()).collect();
    assert_eq!(events[0], Event::Paired { key: b.public(), name: "Laptop".into(), at: None });
    let seen = Event::Seen { key: b.public(), name: "Laptop".into(), at: Some(at(&sb)) };
    assert!(events[1..].contains(&seen), "{events:?}");
    // Both can ask the other, though only one of them may have been able to call.
    for (s, other) in [(&sa, b.public()), (&sb, a.public())] {
        assert!(until(|| s.inner.links.lock().has(&other, links::Kind::Asking)));
        let (said, heard) = unbounded();
        assert!(s.inner.links.lock().ask(
            &other,
            Box::new(move |link| {
                super::super::wire::send(link, &links::Request::Ping)?;
                let _ = said.send(super::super::wire::receive::<links::Answer>(link, 1000)?);
                super::super::wire::send(link, &serde_json::json!({ "from": "the future" }))?;
                let _ = said.send(super::super::wire::receive::<links::Answer>(link, 1000)?);
                Ok(())
            })
        ));
        assert!(matches!(heard.recv_timeout(GIVE_UP), Ok(links::Answer::Pong)));
        assert!(matches!(heard.recv_timeout(GIVE_UP), Ok(links::Answer::Unknown)));
    }
}

/// The PC that shows the code may be the only one that can call: its connection waits here until
/// the player types.
#[test]
fn a_pc_that_called_to_show_its_code_is_listed() {
    let (a, b) = (id(), id());
    let sb = start(&b, "Laptop", vec![], vec![home()]);
    sb.pair(Side::Types);
    assert!(until(|| sb.status().pairing.is_some()));
    let mut link = Link::call_to_pair(at(&sb), &a, SOON).unwrap();
    assert_eq!(greet(&mut link, Side::Shows, "Desk\ntop").unwrap(), "Laptop");
    let ip = loopback().address.into();
    assert!(until(|| sb.status().pairing.unwrap().others == [Other { name: "Desk top".into(), ip }]));
    let code = pair::ShownCode::new().unwrap();
    sb.type_code(SocketAddr::new(ip, 1), code.digits().into());
    assert_eq!(code.answer(&mut link, &a.public(), || true), Ok(()));
    assert!(until(|| step(&sb) == Some(Step::Done("Desk top".into()))));
}

/// The code is typed at once, before the call of the PC that shows it is there, and that PC's
/// firewall drops calls: its own call is used as soon as the one to it came to nothing.
#[test]
fn a_code_typed_before_the_other_pc_called_is_tried_on_its_call() {
    let (a, b) = (id(), id());
    let sb = start(&b, "Laptop", vec![], vec![home()]);
    sb.pair(Side::Types);
    assert!(until(|| sb.status().pairing.is_some()));
    // (Takes calls and never says a word.)
    let silent = std::net::TcpListener::bind((loopback().address, 0)).unwrap();
    let code = pair::ShownCode::new().unwrap();
    sb.type_code(silent.local_addr().unwrap(), code.digits().into());
    assert!(until(|| step(&sb) == Some(Step::Trying)));
    let mut link = Link::call_to_pair(at(&sb), &a, SOON).unwrap();
    greet(&mut link, Side::Shows, "Desktop").unwrap();
    link.within(2 * SOON);
    assert_eq!(code.answer(&mut link, &a.public(), || true), Ok(()));
    assert!(until(|| step(&sb) == Some(Step::Done("Desktop".into()))));
}

#[test]
fn a_typed_code_can_be_wrong_three_times_and_the_window_closes() {
    let (a, b) = (id(), id());
    let (sa, sb) = (start(&a, "Desktop", vec![], vec![home()]), start(&b, "Laptop", vec![], vec![home()]));
    let to = at(&sa);
    // Not pairing there: said so, and it costs no try.
    sb.pair(Side::Types);
    sb.type_code(to, "123456".into());
    assert!(until(|| step(&sb) == Some(Step::NoAnswer)));
    sa.pair(Side::Types);
    assert!(until(|| sa.status().pairing.is_some()));
    sb.type_code(to, "123456".into());
    assert!(until(|| step(&sb) == Some(Step::SameSide)));
    sa.pair(Side::Shows);
    let code = digits(&sa);
    let wrong = |n: u32| format!("{:06}", (code.parse::<u32>().unwrap() + n) % 1_000_000);
    for (n, end) in [(1, Step::Wrong(2)), (2, Step::Wrong(1)), (3, Step::Over)] {
        sb.type_code(to, wrong(n));
        assert!(until(|| step(&sb).as_ref() == Some(&end)), "{n}: {:?}", step(&sb));
    }
    assert!(until(|| step(&sa) == Some(Step::Over)));
    assert_eq!(sa.status().pairing.unwrap().digits, None);
    // Nobody gets in any more, whatever they know.
    assert!(Link::call_to_pair(to, &id(), SOON).is_err());
    sa.stop_pairing();
    assert!(until(|| sa.status().pairing.is_none()));
    assert!(sa.next_event().is_none() && sb.next_event().is_none());
}

#[test]
fn a_removed_pc_is_cut_off_at_once() {
    let (a, b) = (id(), id());
    let sa = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let sb = start(&b, "Laptop", vec![(a.public(), Some(at(&sa)))], vec![home()]);
    assert!(until(|| connected(&sa, b.public()) && connected(&sb, a.public())));
    sa.remove(b.public());
    assert_eq!(sa.status().pcs, BTreeMap::new());
    let cut_off = Pc { connected: false, trouble: Some(Trouble::NotKnown) };
    let calls = || format!("{:?} {:?}", sb.status().pcs, sb.inner.calls.lock());
    assert!(until(|| sb.status().pcs[&a.public()] == cut_off), "{}", calls());
    assert!(!sa.inner.links.lock().connected(&b.public()));
}

#[test]
fn a_stranger_cant_take_up_all_connections_or_get_in() {
    let (a, b) = (id(), id());
    let s = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let at = at(&s);
    let mut idle: Vec<TcpStream> = (0..20).map(|_| TcpStream::connect(at).unwrap()).collect();
    // The ones too many are dropped at once, the others when their time is over.
    let dropped = |tcp: &mut TcpStream, within| {
        tcp.set_read_timeout(Some(within)).unwrap();
        matches!(tcp.read(&mut [0]), Ok(0))
            || tcp.read(&mut [0]).is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
    };
    assert!(dropped(&mut idle[19], Duration::from_secs(1)));
    assert!(until(|| dropped(&mut idle[0], Duration::from_millis(500))));
    // The places kept for this PC's own calls stay free: it reaches the paired one meanwhile.
    let idle: Vec<TcpStream> = (0..20).map(|_| TcpStream::connect(at).unwrap()).collect();
    let sb = start(&b, "Laptop", vec![(a.public(), None)], vec![home()]);
    let to = self::at(&sb);
    s.inner.calls.lock().insert(b.public(), Calls { at: Some(to), ..Default::default() });
    s.set_networks(vec![home()]);
    assert!(until(|| connected(&sb, a.public())));
    drop(idle);
    let mut stranger = None;
    assert!(until(|| {
        stranger = Link::call(at, &id(), a.public(), SOON).ok();
        stranger.is_some()
    }));
    assert!(super::super::wire::receive::<String>(&mut stranger.unwrap(), 1000).is_err());
}

#[test]
fn a_copy_of_this_lodestar_is_noticed() {
    let a = id();
    let one = start(&a, "Desktop", vec![], vec![home()]);
    let two = start(&a, "Desktop", vec![], vec![home()]);
    one.pair(Side::Shows);
    digits(&one);
    two.pair(Side::Types);
    two.type_code(at(&one), "123456".into());
    assert!(until(|| step(&two) == Some(Step::Own)));
}

/// The router gave this PC the address the other one had: it doesn't call itself, and take that for a copy.
#[test]
fn a_pc_with_the_others_old_address_doesnt_call_itself() {
    let mine = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let other = id().public();
    let s = Service::start(Start {
        me: id(),
        name: "Desktop".into(),
        port: mine.port(),
        paired: vec![(other, Some(mine))],
        networks: vec![home()],
        network: Box::new(|| Ok(loopback())),
        wake: Box::new(|| ()),
    });
    assert_eq!(at(&s), mine);
    let trouble = || s.status().pcs.get(&other).and_then(|p| p.trouble);
    assert!(until(|| trouble().is_some()));
    assert_eq!((trouble(), s.status().copy), (Some(Trouble::NoAnswer), false));
}

#[test]
fn a_typed_address_is_one_of_this_network() {
    let net = Network { address: [192, 168, 1, 2].into(), mask: [255, 255, 255, 0].into(), ..loopback() };
    let read = |t: &str| typed_address(t, &net, PORT).map(|a| a.to_string());
    assert_eq!(read(" 192.168.1.20 "), Ok("192.168.1.20:28757".into()));
    assert_eq!(read("192.168.1.20:28758"), Ok("192.168.1.20:28758".into()));
    for bad in ["", "desktop", "8.8.8.8", "10.0.0.1", "127.0.0.1", "192.168.1.300", "::1"] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

/// A way to `to` on which everything takes `wait` longer: a bad Wi-Fi.
fn slow_way(to: SocketAddr, wait: Duration) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let pass = move |mut from: TcpStream, mut to: TcpStream| {
        let mut buf = [0; 8192];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            std::thread::sleep(wait);
            if to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(std::net::Shutdown::Both);
    };
    std::thread::spawn(move || {
        while let Ok((a, _)) = l.accept() {
            let Ok(b) = TcpStream::connect(to) else { continue };
            let (a2, b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
            std::thread::spawn(move || pass(a, b));
            std::thread::spawn(move || pass(b2, a2));
        }
    });
    at
}

/// The window opens and closes while PCs that show a code say hello: nothing may wait for ever.
#[test]
fn a_window_can_be_closed_at_any_moment() {
    let s = Arc::new(start(&id(), "Laptop", vec![], vec![home()]));
    let to = at(&s);
    let stop = Arc::new(AtomicBool::new(false));
    for _ in 0..6 {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let me = id();
            while !stop.load(Ordering::Relaxed) {
                if let Ok(mut l) = Link::call_to_pair(to, &me, SOON) {
                    let _ = greet(&mut l, Side::Shows, "x");
                }
            }
        });
    }
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        s.pair(Side::Types);
        std::thread::sleep(Duration::from_millis(7));
        s.stop_pairing();
        // What Remove does, on the thread that draws.
        let (s, (done, is_done)) = (s.clone(), unbounded());
        std::thread::spawn(move || {
            s.remove(id().public());
            let _ = done.send(());
        });
        assert!(is_done.recv_timeout(SOON).is_ok(), "it waits for ever");
    }
    stop.store(true, Ordering::Relaxed);
}

#[test]
fn a_silent_stranger_holds_up_nobody() {
    let s = start(&id(), "Desktop", vec![], vec![home()]);
    let to = at(&s);
    s.pair(Side::Shows);
    digits(&s);
    let _silent: Vec<Link> = (0..4).map(|_| Link::call_to_pair(to, &id(), SOON).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    s.set_name("PC".into());
    let mut link = Link::call_to_pair(to, &id(), SOON).unwrap();
    assert_eq!(greet(&mut link, Side::Types, "Laptop").as_deref(), Ok("PC"));
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
}

/// Only the paired PC itself can say that it doesn't know this one any more.
#[test]
fn a_stranger_cant_speak_for_a_paired_pc() {
    let (a, b) = (id(), id());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let fake = l.local_addr().unwrap();
    std::thread::spawn(move || {
        while let Ok((mut tcp, _)) = l.accept() {
            let _ = tcp.read(&mut [0; 2048]);
            // "Access denied", before any key was shown.
            let _ = tcp.write_all(&[0x15, 3, 3, 0, 2, 2, 49]);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let real = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let s = start(&b, "Laptop", vec![], vec![home()]);
    at(&s);
    s.inner.paired.write().insert(a.public());
    s.inner.calls.lock().insert(a.public(), Calls { running: true, ..Default::default() });
    // It is asked first, and the real one all the same.
    let round = s.inner.round();
    s.inner.call_at(round, a.public(), &[fake, at(&real)], &[Way::Ask, Way::Answer], &BTreeMap::new());
    assert_eq!(s.inner.calls.lock()[&a.public()].trouble, None);
    assert!(connected(&s, a.public()));
}

#[test]
fn cancel_stops_a_code_on_its_way() {
    let sa = start(&id(), "Desktop", vec![], vec![home()]);
    let sb = start(&id(), "Laptop", vec![], vec![home()]);
    let way = slow_way(at(&sa), Duration::from_millis(400));
    at(&sb);
    sa.pair(Side::Shows);
    sb.pair(Side::Types);
    sb.type_code(way, digits(&sa));
    assert!(until(|| step(&sb) == Some(Step::Trying)));
    // The next window isn't meant either.
    sb.pair(Side::Types);
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!((sb.next_event(), sb.status().pcs.len(), step(&sb)), (None, 0, Some(Step::Waiting)));
    assert_eq!(sa.next_event(), None);
}

/// The last try is right, on a bad Wi-Fi: it isn't cut off because no other is left.
#[test]
fn the_last_try_can_take_its_time() {
    let b = id();
    let s = start(&id(), "Desktop", vec![], vec![home()]);
    let to = at(&s);
    s.pair(Side::Shows);
    let code = digits(&s);
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let typed = Mutex::default();
    let mut link = Link::call_to_pair(slow_way(to, Duration::from_millis(300)), &b, SOON).unwrap();
    greet(&mut link, Side::Types, "Laptop").unwrap();
    for left in [2, 1] {
        assert_eq!(pair::try_code(&mut link, &b.public(), wrong, &typed), Err(pair::Error::Wrong(left)));
    }
    assert_eq!(pair::try_code(&mut link, &b.public(), &code, &typed), Ok(()));
    assert!(until(|| step(&s) == Some(Step::Done("Laptop".into()))));
}

#[test]
fn a_window_that_was_open_too_long_pairs_nobody() {
    let s = start(&id(), "Laptop", vec![], vec![home()]);
    let to = at(&s);
    s.pair(Side::Types);
    assert!(until(|| step(&s) == Some(Step::Waiting)));
    s.inner.window.lock().as_mut().unwrap().until = Instant::now();
    assert!(until(|| step(&s) == Some(Step::Over)));
    assert!(Link::call_to_pair(to, &id(), SOON).is_err());
    s.type_code(to, "123456".into());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(step(&s), Some(Step::Over));
}

/// A PC that hung up can't be picked any more.
#[test]
fn a_pc_that_left_is_no_longer_listed() {
    let s = start(&id(), "Laptop", vec![], vec![home()]);
    let to = at(&s);
    s.pair(Side::Types);
    let others = || s.status().pairing.map_or(0, |p| p.others.len());
    assert!(until(|| s.status().pairing.is_some()));
    let mut link = Link::call_to_pair(to, &id(), SOON).unwrap();
    greet(&mut link, Side::Shows, "Desktop").unwrap();
    assert!(until(|| others() == 1));
    link.close();
    assert!(until(|| others() == 0));
}

/// What was begun on the home network doesn't go on in the café.
#[test]
fn a_call_under_way_ends_with_the_network() {
    let (a, b) = (id(), id());
    let sa = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let s = start(&b, "Laptop", vec![], vec![home()]);
    at(&s);
    s.inner.paired.write().insert(a.public());
    s.inner.calls.lock().insert(a.public(), Calls { running: true, ..Default::default() });
    let round = s.inner.round();
    s.set_networks(vec![]);
    assert!(until(|| matches!(s.status().place, Place::Elsewhere(_))));
    s.inner.call_at(round, a.public(), &[at(&sa)], &[Way::Ask, Way::Answer], &BTreeMap::new());
    assert!(!connected(&s, a.public()));
}

/// Switched off while the system takes its time to tell of the network: over at once.
#[test]
fn switched_off_it_answers_nobody() {
    let (a, b) = (id(), id());
    let slow = Arc::new(AtomicBool::new(false));
    let is_slow = slow.clone();
    let sa = Service::start(Start {
        me: a.clone(),
        name: "Desktop".into(),
        port: 0,
        paired: vec![(b.public(), None)],
        networks: vec![home()],
        network: Box::new(move || {
            if is_slow.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(3));
            }
            Ok(loopback())
        }),
        wake: Box::new(|| ()),
    });
    let to = at(&sa);
    let sb = start(&b, "Laptop", vec![(a.public(), Some(to))], vec![home()]);
    assert!(until(|| connected(&sb, a.public()) && connected(&sa, b.public())));
    slow.store(true, Ordering::Relaxed);
    sa.set_networks(vec![home()]);
    std::thread::sleep(Duration::from_millis(200));
    let off = std::thread::spawn(move || drop(sa));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!off.is_finished(), "it had to wait");
    let mut link = Link::call(to, &b, a.public(), Duration::from_secs(1));
    assert!(link.as_mut().map_or(true, |l| super::super::wire::receive::<String>(l, 1000).is_err()));
    assert!(until(|| !connected(&sb, a.public())));
    off.join().unwrap();
}

/// One of two PCs on a network of their own, made up of network namespaces with a router and
/// cables between them: `tests/sharing-two-pcs.sh` starts both, blocks one's calls, and pulls the
/// cable and puts it back when this says so in its folder.
#[test]
#[ignore = "needs network namespaces: tests/sharing-two-pcs.sh"]
fn two_pcs_on_a_network_of_their_own() {
    let folder = std::path::PathBuf::from(std::env::var("TWO_PCS").expect("the script's folder"));
    let shows = std::env::var("TWO_PCS_SHOWS").is_ok();
    let say = |what: &str| std::fs::write(folder.join(format!("{what}-{shows}")), "").unwrap();
    let wait = |what: &str| {
        let end = Instant::now() + Duration::from_secs(60);
        while !folder.join(what).exists() {
            assert!(Instant::now() < end, "no {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let eventually = |s: &Service, what: &dyn Fn(&Status) -> bool| {
        let end = Instant::now() + Duration::from_secs(45);
        while !what(&s.status()) {
            assert!(Instant::now() < end, "{:?}", s.status());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // (The router isn't heard at once.)
    assert!(until(|| super::super::home::look().is_ok()), "{:?}", super::super::home::look());
    let here = super::super::home::look().unwrap();
    let announced = super::super::find::new_announced_name().unwrap();
    let network = SharedNetwork { profile: here.profile, gateway: here.gateway, name: here.name, announced };
    let s = Service::start(Start {
        me: id(),
        name: if shows { "Desktop" } else { "Laptop" }.into(),
        port: PORT,
        paired: vec![],
        networks: vec![network],
        network: Box::new(super::super::home::look),
        wake: Box::new(|| ()),
    });
    eventually(&s, &|now| matches!(now.place, Place::On(..)));
    let code = folder.join("code");
    if shows {
        s.pair(Side::Shows);
        std::fs::write(folder.join("code.part"), digits(&s)).unwrap();
        std::fs::rename(folder.join("code.part"), &code).unwrap();
    } else {
        s.pair(Side::Types);
        wait("code");
        let ip = match std::env::var("TWO_PCS_TYPED") {
            Ok(typed) => typed.parse().unwrap(),
            // Found by itself, no address is typed.
            Err(_) => {
                eventually(&s, &|now| now.pairing.as_ref().is_some_and(|p| p.others.len() == 1));
                let other = s.status().pairing.unwrap().others.remove(0);
                assert_eq!(other.name, "Desktop");
                other.ip
            }
        };
        s.type_code(SocketAddr::new(ip, PORT), std::fs::read_to_string(&code).unwrap());
    }
    eventually(&s, &|now| match now.pairing.as_ref().map(|p| &p.step) {
        Some(Step::Done(_)) => true,
        Some(Step::Waiting | Step::Trying) => false,
        other => panic!("{other:?}"),
    });
    s.stop_pairing();
    let together = |now: &Status| now.pcs.len() == 1 && now.pcs.values().all(|p| p.connected);
    eventually(&s, &together);
    if std::env::var("TWO_PCS_PAIR_ONLY").is_ok() {
        say("connected");
        wait(&format!("connected-{}", !shows));
        return;
    }
    // Saves are on their way when the cable is pulled: nothing of them stays. Then they come whole.
    let other = *s.status().pcs.keys().next().unwrap();
    let (zip, from) = (folder.join("saves.zip"), folder.join("from"));
    let bytes = vec![7u8; 3_000_000];
    let answer = |file: &std::path::Path| {
        let mut asked = None;
        assert!(until(|| {
            asked = s.next_question().map(|q| q.what);
            asked.is_some()
        }));
        let Some(Asked::Saves { game: 7, reply, .. }) = asked else { panic!("another question") };
        reply.send(Ok(Some(saves::tests::made(file.into(), &bytes)))).unwrap();
    };
    let get = |progress: &Progress| s.asker(other).saves(7, None, from.clone(), progress.clone());
    let mut half = None;
    let mut coming = None;
    if shows {
        let slow = folder.join("slow.zip");
        saves::tests::fifo(&slow);
        answer(&slow);
        let mut f = std::fs::File::options().write(true).open(&slow).unwrap();
        f.write_all(&bytes[..1_000_000]).unwrap();
        half = Some(f);
    } else {
        let progress = Progress::default();
        coming = Some(get(&progress));
        assert!(until(|| progress.now().0 > 500_000), "{:?}", progress.now());
    }
    say("connected");
    wait("pulled");
    if let Some(got) = coming {
        assert_eq!(got.recv_timeout(Duration::from_secs(45)).unwrap(), Err(Not::Connected));
        assert_eq!(std::fs::read_dir(&from).unwrap().count(), 0);
    }
    drop(half);
    eventually(&s, &|now| !together(now));
    say("alone");
    wait("plugged");
    eventually(&s, &together);
    if shows {
        std::fs::write(&zip, &bytes).unwrap();
        answer(&zip);
    } else {
        // (The way to ask may be back a moment after the way to be asked.)
        assert!(until(|| s.inner.links.lock().has(&other, links::Kind::Asking)));
        let got = get(&Progress::default()).recv_timeout(Duration::from_secs(30)).unwrap().unwrap().unwrap();
        assert!(std::fs::read(&got.zip).unwrap() == bytes);
    }
    // Word of new saves, and the question for them. (`TWO_PCS_WITH_OLDER`: the other PC runs an earlier Lodestar.)
    let games = vec![(7, "ab".repeat(32))];
    let older = std::env::var("TWO_PCS_WITH_OLDER").is_ok();
    if shows || older {
        assert!(until(|| s.inner.links.lock().has(&other, links::Kind::Asking)));
        let expected = if older { Err(Not::Older) } else { Ok(()) };
        let told = s.asker(other).news(games.clone());
        assert_eq!(told.recv_timeout(Duration::from_secs(30)).unwrap(), expected);
    } else {
        let mut asked = None;
        assert!(until(|| {
            asked = s.next_question().map(|q| q.what);
            asked.is_some()
        }));
        let Some(Asked::News { games: heard, reply }) = asked else { panic!("another question") };
        assert_eq!(heard, games);
        reply.send(Ok(())).unwrap();
    }
    if older {
        let newer = s.asker(other).newer(7, None);
        assert_eq!(newer.recv_timeout(Duration::from_secs(30)).unwrap(), Err(Not::Older));
    }
    say("again");
    wait("done");
}

#[test]
fn sleep_is_told_by_the_two_clocks() {
    let (ran, wall) = (Instant::now(), SystemTime::now());
    let secs = Duration::from_secs;
    // After so long on the clock that stands still in sleep, and on the one on the wall.
    let slept = |awake: u64, on_the_wall: u64| {
        let mut c = Clocks { ran, wall };
        c.slept(Clocks { ran: ran + secs(awake), wall: wall + secs(on_the_wall) })
    };
    assert!(!slept(3, 3) && !slept(0, 0), "awake");
    assert!(!slept(86_400, 86_400), "however long");
    assert!(!slept(3, 7), "a moment isn't worth it: the connections are still good");
    assert!(slept(3, 9) && slept(3, 8 * 3_600), "asleep");

    // The clock was set back: no sleep, and the next one is still seen.
    let mut c = Clocks { ran, wall };
    assert!(!c.slept(Clocks { ran: ran + secs(3), wall: wall - secs(3_600) }));
    assert!(c.slept(Clocks { ran: ran + secs(6), wall: wall - secs(3_000) }));
    // It is told once.
    assert!(!c.slept(Clocks { ran: ran + secs(9), wall: wall - secs(2_997) }));
}
