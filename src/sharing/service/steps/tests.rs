use super::super::tests::{at, connected, home, id, start, until};
use super::super::{Not, PublicKey, Question, Service, links};
use super::*;
use crate::sharing::games::Told;
use crate::sharing::in_step::OfGame;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::time::Duration;

/// More than go in one message.
const MANY: usize = 3_000;

fn all() -> Vec<Part> {
    let told = |n: usize| Told {
        id: n as i64,
        name: format!("{n:0200}"),
        source: "steam".into(),
        store_id: None,
        installed: true,
        version: None,
        rom: None,
    };
    let sofa = Part::Collection { ids: vec!["a".into()], name: "Sofa".into(), at: 1 };
    let games = (0..MANY)
        .map(|n| Part::Game(OfGame { told: told(n), yours: None, values: vec![], within: vec![], played: None }));
    std::iter::once(sofa).chain(games).collect()
}

struct Two {
    desk: Arc<Service>,
    lap: Service,
    keys: (PublicKey, PublicKey),
    asked: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
}

impl Two {
    /// The desktop's app has it `on`, as its service does.
    fn new(on: bool) -> Two {
        let (a, b) = (id(), id());
        let desk = Arc::new(start(&a, "Desktop", vec![(b.public(), None)], vec![home()]));
        let lap = start(&b, "Laptop", vec![(a.public(), Some(at(&desk)))], vec![home()]);
        let keys = (b.public(), a.public());
        let t = Two { desk, lap, keys, asked: Arc::default(), over: Arc::default() };
        let asking = || t.lap.inner.links.lock().has(&t.keys.1, links::Kind::Asking);
        assert!(until(|| connected(&t.lap, t.keys.1) && asking()));
        t.on(on);
        let (desk, asked, over) = (t.desk.clone(), t.asked.clone(), t.over.clone());
        std::thread::spawn(move || {
            let said = Arc::new(Said::new(all()));
            while !over.load(Ordering::Relaxed) {
                match desk.next_question() {
                    Some(Question { what: Asked::InStep { reply }, .. }) => {
                        asked.fetch_add(1, Ordering::Relaxed);
                        drop(reply.send(if on { Ok(said.clone()) } else { Err(No::Off) }));
                    }
                    _ => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        t
    }

    fn on(&self, on: bool) {
        self.desk.set_in_step(on.then_some(self.keys.0).into_iter().collect());
    }

    fn ask(&self, known: Option<&str>) -> Result<Option<Said>, Not> {
        let asked = self.lap.asker(self.keys.1).in_step(known.map(Into::into));
        asked.recv().unwrap_or(Err(Not::Connected))
    }
}

impl Drop for Two {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

#[test]
fn all_is_told_once() {
    let t = Two::new(true);
    let first = t.ask(None).unwrap().unwrap();
    assert_eq!(first, Said::new(all()));
    assert_eq!(t.ask(Some(&first.tag)), Ok(None), "known");
    assert_eq!(t.ask(Some("another")).unwrap(), Some(first));
    assert_eq!(t.asked.load(Ordering::Relaxed), 3);
}

/// Switched off there: that PC's app hears that this one asked, and nothing is told, also half way.
#[test]
fn a_pc_that_has_it_off_tells_nothing() {
    let t = Two::new(false);
    assert_eq!(t.ask(None), Err(Not::No(No::Off)));
    assert_eq!(t.asked.load(Ordering::Relaxed), 1);
    // (The app says yes, but the service was told no.)
    let t = Two::new(true);
    t.on(false);
    assert_eq!(t.ask(None), Err(Not::No(No::Off)));
    t.on(true);
    let first = t.ask(None).unwrap().unwrap();
    // Nobody gets the rest of a list without its beginning.
    let rest = t.lap.asker(t.keys.1).ask(|link| {
        super::super::saves::send(link, &Request::Step { from: 5, known: None })?;
        super::super::saves::answer_of(link, Duration::from_secs(20))
    });
    assert!(matches!(rest.recv().unwrap(), Err(Not::No(No::Failed))));
    assert_eq!(first.parts.len(), MANY + 1);
}

#[test]
fn nothing_is_told_beside_a_game() {
    let t = Two::new(true);
    t.desk.set_playing(true);
    assert_eq!(t.ask(None), Err(Not::No(No::Running)));
    assert_eq!(t.asked.load(Ordering::Relaxed), 0);
    t.desk.set_playing(false);
    assert!(t.ask(None).unwrap().is_some());
}
