//! Zips over a connection of this computer with itself, whole and cut off.

use super::super::tests::{at, connected, home, id, start, until};
use super::super::{Service, links};
use super::*;
use std::fs;

struct Two {
    t: tempfile::TempDir,
    /// It has the saves.
    desk: Service,
    lap: Service,
    asker: Asker,
}

fn two() -> Two {
    let (a, b) = (id(), id());
    let desk = start(&a, "Desktop", vec![(b.public(), None)], vec![home()]);
    let lap = start(&b, "Laptop", vec![(a.public(), Some(at(&desk)))], vec![home()]);
    assert!(until(|| connected(&lap, a.public()) && lap.inner.links.lock().has(&a.public(), links::Kind::Asking)));
    let asker = lap.asker(a.public());
    Two { t: tempfile::tempdir().unwrap(), desk, lap, asker }
}

fn made_of(zip: PathBuf, size: u64, sha: String) -> Made {
    let state = State { digest: "d".into(), files: 1, bytes: 5, ..Default::default() };
    Made { zip, size, sha, state, held: vec![(0, "video.cfg".into())], mine: Default::default() }
}

/// `bytes`, to be read from `zip`.
pub(in super::super) fn made(zip: PathBuf, bytes: &[u8]) -> Made {
    made_of(zip, bytes.len() as u64, crate::saves::archive::hex(&Sha256::digest(bytes)))
}

/// A file that gives what is written to it, as slowly as that comes.
pub(in super::super) fn fifo(at: &Path) {
    let name = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
    // SAFETY: `name` is a valid C string for the length of the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

impl Two {
    /// The laptop asks for a game's saves; the desktop's app answers with `made`.
    fn get(&self, made: Result<Option<Made>, No>) -> Result<Option<Got>, Not> {
        let got = self.asker.saves(7, Some("known".into()), self.t.path().join("from"), Progress::default());
        let asked = self.question();
        let Asked::Saves { game: 7, known: Some(k), reply } = asked else { panic!("another question") };
        assert_eq!(k, "known");
        reply.send(made).unwrap();
        got.recv_timeout(Duration::from_secs(8)).unwrap_or(Err(Not::Connected))
    }

    fn question(&self) -> Asked {
        let mut asked = None;
        assert!(until(|| {
            asked = self.desk.next_question().map(|q| q.what);
            asked.is_some()
        }));
        asked.unwrap()
    }

    fn zip(&self, bytes: &[u8]) -> Made {
        let p = self.t.path().join("to.zip");
        fs::write(&p, bytes).unwrap();
        made(p, bytes)
    }

    fn arrived(&self) -> Vec<PathBuf> {
        fs::read_dir(self.t.path().join("from")).into_iter().flatten().flatten().map(|e| e.path()).collect()
    }

    fn asks_again(&self) -> bool {
        until(|| {
            let games = self.asker.games();
            loop {
                if let Some(Question { what: Asked::Games { reply }, .. }) = self.desk.next_question() {
                    reply.send(vec![]).unwrap();
                }
                match games.try_recv() {
                    Ok(said) => return said.is_ok(),
                    Err(crossbeam_channel::TryRecvError::Disconnected) => return false,
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        })
    }
}

#[test]
fn a_zip_arrives_whole() {
    let t = two();
    let bytes: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
    let m = t.zip(&bytes);
    let got = t.get(Ok(Some(m.clone()))).unwrap().unwrap();
    assert_eq!(fs::read(&got.zip).unwrap(), bytes);
    assert_eq!((got.state, got.held), (m.state, m.held));
    assert_eq!(t.arrived(), [t.t.path().join("from").join(format!("{}.zip", m.sha))]);
    assert!(until(|| !m.zip.exists()), "the sender's copy goes");
    // The connection goes on after it, also after a no.
    assert_eq!(t.get(Ok(None)), Ok(None));
    assert_eq!(t.get(Err(No::Running)), Err(Not::No(No::Running)));
    assert_eq!(t.get(Ok(Some(t.zip(b"")))).unwrap().unwrap().zip.metadata().unwrap().len(), 0);
}

#[test]
fn what_isnt_what_was_sent_isnt_kept() {
    let t = two();
    let m = t.zip(b"saves");
    let bad = Made { sha: "0".repeat(64), ..m };
    assert!(matches!(t.get(Ok(Some(bad))), Err(Not::Failed(_))));
    assert!(t.arrived().is_empty() && t.asks_again());
    // A name that would lead elsewhere, or a size no drive has.
    for (size, sha) in [(5, "../../x".to_string()), (5, String::new()), (u64::MAX, "0".repeat(64))] {
        let bad = Made { size, sha, ..t.zip(b"saves") };
        assert!(matches!(t.get(Ok(Some(bad))), Err(Not::Failed(_))));
        assert!(t.arrived().is_empty() && t.asks_again());
    }
    // Shorter than was said.
    let short = Made { size: 9, ..t.zip(b"saves") };
    assert_eq!(t.get(Ok(Some(short))), Err(Not::Connected));
    assert!(t.arrived().is_empty() && t.asks_again());
    assert!(t.get(Ok(Some(t.zip(b"saves")))).is_ok());
}

/// The other PC goes in the middle of it.
#[test]
fn a_cut_off_transfer_leaves_nothing_behind() {
    let t = two();
    let fifo = t.t.path().join("fifo");
    self::fifo(&fifo);
    let progress = Progress::default();
    let got = t.asker.saves(7, None, t.t.path().join("from"), progress.clone());
    let Asked::Saves { reply, .. } = t.question() else { panic!("another question") };
    reply.send(Ok(Some(made_of(fifo.clone(), 1_000_000, "0".repeat(64))))).unwrap();
    let mut half = fs::File::options().write(true).open(&fifo).unwrap();
    half.write_all(&vec![1; 60_000]).unwrap();
    assert!(until(|| progress.now().1 == 1_000_000 && t.arrived().len() == 1));
    let Two { t: dir, desk, lap: _lap, .. } = t;
    drop(desk);
    assert_eq!(got.recv_timeout(Duration::from_secs(8)).unwrap(), Err(Not::Connected));
    assert_eq!(fs::read_dir(dir.path().join("from")).unwrap().count(), 0);
}

#[test]
fn a_long_list_of_games_comes_in_pieces_and_a_slow_answer_is_waited_for() {
    let t = two();
    let told = |n: i64| Told {
        id: n,
        name: format!("Game {n} {}", "x".repeat(300)),
        source: "steam".into(),
        store_id: Some(n.to_string()),
        installed: true,
        version: None,
        rom: None,
    };
    let games = t.asker.games();
    let Asked::Games { reply } = t.question() else { panic!("another question") };
    // (Longer than one "still at it".)
    std::thread::sleep(WAIT + Duration::from_millis(500));
    let all: Vec<Told> = (0..3000).map(told).collect();
    assert!(serde_json::to_vec(&all).unwrap().len() > LIST);
    reply.send(all.clone()).unwrap();
    assert_eq!(games.recv_timeout(Duration::from_secs(8)).unwrap(), Ok(all));
    // An app that doesn't answer is a no.
    let games = t.asker.offer(vec![1]);
    drop(t.question());
    assert_eq!(games.recv_timeout(Duration::from_secs(8)).unwrap(), Err(Not::No(No::Failed)));
}

/// Which saves are there, without the saves: told by the PC that has them, or asked for.
#[test]
fn a_pc_tells_of_new_saves_and_says_which_it_has() {
    let t = two();
    let games = vec![(7, "ab".repeat(32)), (8, "cd".repeat(32))];
    for said in [Ok(()), Err(No::ByHand)] {
        let told = t.asker.news(games.clone());
        let Asked::News { games: heard, reply } = t.question() else { panic!("another question") };
        assert_eq!(heard, games);
        reply.send(said).unwrap();
        assert_eq!(told.recv_timeout(Duration::from_secs(8)).unwrap(), said.map_err(Not::No));
    }
    let state = State { digest: "d".into(), files: 1, bytes: 5, ..Default::default() };
    for said in [Ok(Some(state)), Ok(None), Err(No::JustChanged)] {
        let newer = t.asker.newer(7, Some("known".into()));
        let Asked::Newer { game: 7, known: Some(k), reply } = t.question() else { panic!("another question") };
        assert_eq!(k, "known");
        reply.send(said.clone()).unwrap();
        assert_eq!(newer.recv_timeout(Duration::from_secs(8)).unwrap(), said.map_err(Not::No));
    }
}

/// Only what `Request` has can be asked for: none of the save backups' own jobs, by whatever name.
#[test]
fn what_only_this_pc_may_do_cant_be_asked_for() {
    let t = two();
    let game = serde_json::json!({ "game": 7, "card": 7, "ways": [], "launch": "x", "fetch": true, "backup": "x" });
    for name in ["onegame", "OneGame", "itchlook", "ItchLook", "itchcopy", "ItchCopy", "restore", "Restore", "forpc"] {
        let what = serde_json::json!({ name: game });
        let said = t.asker.ask(move |link| {
            wire::send(link, &what)?;
            yes(answer_of(link, STILL)?)
        });
        assert_eq!(said.recv_timeout(Duration::from_secs(8)).unwrap(), Err(Not::Older), "{name}");
        assert!(t.desk.next_question().is_none(), "{name}");
    }
}

#[test]
fn without_a_connection_the_answer_is_no() {
    let t = two();
    drop(t.desk);
    assert!(until(|| !connected(&t.lap, t.asker.key)));
    assert_eq!(t.asker.still(7, "d", &|| true), Err(Not::Connected));
    assert!(t.asker.games().recv().is_err());
}
