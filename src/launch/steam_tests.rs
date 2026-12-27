//! Launches through a Steam that is closing, with a stand-in for its command (it notes its
//! arguments and stays for a while, as the client it starts does) and for what Steam does.

use super::steam::State;
use super::steam::SteamPid;
use super::*;
use crate::test_support::{sv, write_exe};
use parking_lot::Mutex;
use std::time::Instant;

const CLIENT: SteamPid = SteamPid { pid: 7, start: 70 };

struct Stage {
    dir: tempfile::TempDir,
    l: Launcher,
    now: Arc<Mutex<State>>,
}

impl Stage {
    fn new(now: State) -> Stage {
        let dir = tempfile::tempdir().unwrap();
        write_exe(
            &dir.path().join("steam"),
            "#!/bin/sh\necho \"$*\" >> \"$0.asked\"\n[ \"$1\" != -silent ] || exec sleep 20\n",
        );
        let mut l = Launcher::with_log_dir(&egui::Context::default(), dir.path().join("logs"));
        l.poll_every = Duration::from_millis(50);
        let now = Arc::new(Mutex::new(now));
        let seen = now.clone();
        l.steam_eyes.look = Arc::new(move || seen.lock().clone());
        Stage { dir, l, now }
    }

    fn play(&mut self, id: GameId, plan: &LaunchPlan) {
        let args = vec![format!("steam://rungameid/{id}")];
        // Not a real Steam app: nothing that runs is taken for the game.
        let kind = ResolvedKind::Steam { appid: 3_999_990_000 + id as u32 };
        let program = self.dir.path().join("steam").to_string_lossy().into_owned();
        let r = finish(program, args, vec![], None, kind, vec![]);
        self.l.launch_planned(id, "Game", &r, plan).unwrap();
    }

    /// What Steam's command was given, one line for each time.
    fn asked(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.path().join("steam.asked")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    /// Poll until `done`; every event since.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Stage, &[LaunchEvent]) -> bool) -> Vec<LaunchEvent> {
        let t0 = Instant::now();
        let mut all = vec![];
        loop {
            all.extend(self.l.poll());
            if done(self, &all) {
                return all;
            }
            assert!(t0.elapsed() < Duration::from_secs(30), "{what}: {all:?} {:?}", self.asked());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn waits_for_steam(&mut self, id: GameId) {
        self.until("waiting for Steam", |s, _| s.l.steam_step(id) == Some(SteamStep::Closing));
    }
}

impl Drop for Stage {
    /// The Steam started here goes with the test.
    fn drop(&mut self) {
        if let Some((p, _)) = *self.l.steam_eyes.started.lock() {
            // SAFETY: kill(2) on the child this test started.
            unsafe { libc::kill(p.pid, libc::SIGKILL) };
        }
    }
}

fn closing() -> State {
    State::Closing(vec![CLIENT])
}

#[test]
fn a_play_while_steam_closes_waits_and_starts_it() {
    let mut s = Stage::new(closing());
    s.play(1, &LaunchPlan::default());
    s.waits_for_steam(1);
    assert_eq!((s.l.running(), s.l.started(), s.l.is_waiting(1)), (Some(1), None, true));
    std::thread::sleep(Duration::from_millis(600));
    assert!(s.asked().is_empty(), "the closing Steam would lose it");
    *s.now.lock() = State::Gone;
    s.until("Steam started", |s, _| !s.asked().is_empty());
    assert_eq!(s.asked(), sv(&["-silent steam://rungameid/1"]), "quietly, as when Steam doesn't run");
    s.until("the wait over", |s, _| s.l.steam_step(1).is_none() && !s.l.is_waiting(1));
    assert_eq!(s.l.running(), Some(1), "its game is waited for");
}

#[test]
fn a_play_waiting_for_steam_to_close_can_be_cancelled() {
    let mut s = Stage::new(closing());
    s.play(1, &LaunchPlan::default());
    s.waits_for_steam(1);
    s.l.stop_game(1);
    let ev = s.until("the end", |s, _| s.l.running().is_none());
    assert_eq!(ev.last(), Some(&LaunchEvent::Exited { id: 1, secs: 0 }));
    assert!(s.l.ended_unstarted(1));
    *s.now.lock() = State::Gone;
    std::thread::sleep(Duration::from_millis(600));
    assert!(s.asked().is_empty(), "nothing is started for it");
}

#[test]
fn several_games_waiting_start_one_steam() {
    let mut s = Stage::new(closing());
    s.play(1, &LaunchPlan::default());
    s.play(2, &LaunchPlan::default());
    s.waits_for_steam(1);
    s.waits_for_steam(2);
    // Still nothing of the new Steam to be seen when the second one looks.
    *s.now.lock() = State::Gone;
    s.until("both sent", |s, _| s.asked().len() == 2);
    let (quiet, plain): (Vec<String>, Vec<String>) = s.asked().into_iter().partition(|a| a.starts_with("-silent"));
    assert_eq!((quiet.len(), plain.len()), (1, 1), "{quiet:?} {plain:?}");
}

#[test]
fn a_running_or_closed_steam_isnt_waited_for() {
    let mut s = Stage::new(State::Runs(vec![CLIENT]));
    s.play(1, &LaunchPlan::default());
    assert!(!s.l.is_waiting(1));
    s.until("sent", |s, _| s.asked() == sv(&["steam://rungameid/1"]));
    let mut s = Stage::new(State::Gone);
    s.play(1, &LaunchPlan::default());
    s.until("started", |s, _| s.asked() == sv(&["-silent steam://rungameid/1"]));
}

/// The player's scripts can take a while: Steam may start to close, or close, meanwhile.
#[test]
fn steam_is_looked_at_again_after_the_scripts_before_a_game() {
    let mut s = Stage::new(State::Runs(vec![CLIENT]));
    let go = s.dir.path().join("go");
    let script = format!("while [ ! -e '{}' ]; do sleep 0.05; done", go.display());
    let scripts = SessionScripts {
        before_start: vec![scripts::Script { label: "before".into(), text: script }],
        ..Default::default()
    };
    s.play(1, &LaunchPlan { scripts, ..Default::default() });
    *s.now.lock() = closing();
    std::fs::write(&go, "").unwrap();
    s.waits_for_steam(1);
    *s.now.lock() = State::Gone;
    s.until("started", |s, _| s.asked() == sv(&["-silent steam://rungameid/1"]));
}

/// The player quit Steam from its own menu: nothing says so when Play is pressed.
#[test]
fn a_play_lost_in_a_closing_steam_goes_out_once_more() {
    let mut s = Stage::new(State::Runs(vec![CLIENT]));
    s.play(1, &LaunchPlan::default());
    s.until("sent", |s, _| s.asked().len() == 1);
    // That client (a made-up one) is gone when the monitor looks, and no other runs.
    *s.now.lock() = State::Gone;
    let ev = s.until("sent again", |s, _| s.asked().len() == 2);
    assert_eq!(s.asked(), sv(&["steam://rungameid/1", "-silent steam://rungameid/1"]));
    assert!(!ev.iter().any(|e| matches!(e, LaunchEvent::Exited { .. } | LaunchEvent::Failed { .. })), "{ev:?}");
    assert_eq!(s.l.running(), Some(1), "the same launch goes on");
}

#[test]
fn a_cancelled_play_doesnt_go_out_again() {
    let mut s = Stage::new(State::Runs(vec![CLIENT]));
    s.play(1, &LaunchPlan::default());
    s.until("sent", |s, _| s.asked().len() == 1);
    s.l.stop_game(1);
    s.until("the end", |s, _| s.l.running().is_none());
    *s.now.lock() = State::Gone;
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(s.asked().len(), 1);
}

/// Heroic, closed after the last game, would take the next game's link with it.
#[test]
fn a_play_while_heroic_closes_waits_for_it() {
    use std::sync::atomic::AtomicBool;
    static CLOSES: AtomicBool = AtomicBool::new(true);
    let mut s = Stage::new(State::Gone);
    s.l.set_hygiene(hygiene::HygieneConfig { hide: true, close: true, ..Default::default() });
    s.l.heroic_closes = || CLOSES.load(Ordering::SeqCst);
    s.l.heroic_runs = s.l.heroic_closes;
    // Not Steam's command: the same stand-in under another name.
    let opener = s.dir.path().join("opener");
    std::os::unix::fs::symlink(s.dir.path().join("steam"), &opener).unwrap();
    let program = opener.to_string_lossy().into_owned();
    let link = "heroic://launch?appName=a&runner=gog";
    let r = finish(program, vec![link.into()], vec![], None, ResolvedKind::OpenUrl, vec![]);
    let plan = LaunchPlan { install_dir: Some(s.dir.path().join("game")), via_client: true, ..Default::default() };
    s.l.launch_planned(1, "Game", &r, &plan).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(s.l.is_waiting(1) && s.asked().is_empty());
    CLOSES.store(false, Ordering::SeqCst);
    let got = s.dir.path().join("opener.asked");
    s.until("sent", |_, _| std::fs::read_to_string(&got).is_ok_and(|t| t.trim() == format!("{link}&gui=false")));
}

#[test]
fn a_heroic_asked_to_quit_is_closing_until_it_is_gone() {
    let mut old = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let pid = old.id() as i32;
    heroic::closes((pid, crate::procfs::read_stat(pid).unwrap().start));
    assert!(heroic::is_closing());
    old.kill().unwrap();
    old.wait().unwrap();
    assert!(!heroic::is_closing());
}
