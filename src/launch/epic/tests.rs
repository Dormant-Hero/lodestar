use super::*;
use crate::procfs::fake;
use crate::test_support::write_exe;

const S: Duration = Duration::from_secs(1);
const LINK: &str = "com.epicgames.launcher://apps/ns%3Aitem%3Aabc?action=launch&silent=true";

fn nothing() -> Seen {
    Seen { owner: None, bus: Bus::Ok, running: false }
}
fn starting() -> Seen {
    Seen { owner: None, bus: Bus::Ok, running: true }
}
fn held(by: &str) -> Seen {
    Seen { owner: Some(by.into()), bus: Bus::Ok, running: true }
}
fn unanswered() -> Seen {
    Seen { owner: None, bus: Bus::CallFailed, running: false }
}

/// A made-up machine: what each look sees over time, and what each call did when.
struct Fake {
    t: Duration,
    /// (from, seen): the last entry that has begun applies.
    script: Vec<(Duration, Seen)>,
    /// What a launcher started by `start` goes through, from the moment it is started.
    after_start: Vec<(Duration, Seen)>,
    start_fails: bool,
    /// How each D-Bus delivery goes, in turn (then: taken).
    deliveries: Vec<Delivery>,
    show_fails: bool,
    /// The game shows up this long after the first link (None: never).
    game_after_link: Option<Duration>,
    /// Lodestar quits at this time (None: never).
    parent_gone_at: Option<Duration>,
    /// (what, when): "start", "start-shown", "deliver <owner>", "show".
    calls: Vec<(String, Duration)>,
    notes: Vec<(Note, Duration)>,
}

impl Fake {
    fn new(script: Vec<(Duration, Seen)>) -> Fake {
        Fake {
            t: Duration::ZERO,
            script,
            after_start: vec![],
            start_fails: false,
            deliveries: vec![],
            show_fails: false,
            game_after_link: Some(3 * S),
            parent_gone_at: None,
            calls: vec![],
            notes: vec![],
        }
    }
    fn starts(mut self, after: Vec<(Duration, Seen)>) -> Fake {
        self.after_start = after;
        self
    }
    fn calls(&self) -> Vec<&str> {
        self.calls.iter().map(|(n, _)| n.as_str()).collect()
    }
    fn count(&self, prefix: &str) -> usize {
        self.calls.iter().filter(|(n, _)| n.starts_with(prefix)).count()
    }
    fn when(&self, prefix: &str) -> Duration {
        self.calls.iter().find(|(n, _)| n.starts_with(prefix)).map(|(_, t)| *t).expect(prefix)
    }
    fn nth(&self, prefix: &str, i: usize) -> Duration {
        self.calls.iter().filter(|(n, _)| n.starts_with(prefix)).nth(i).map(|(_, t)| *t).expect(prefix)
    }
    fn notes(&self) -> Vec<Note> {
        self.notes.iter().map(|(n, _)| *n).collect()
    }
}

impl Ops for Fake {
    fn look(&mut self) -> Seen {
        self.script.iter().rev().find(|(from, _)| *from <= self.t).map(|(_, s)| s.clone()).unwrap_or_default()
    }
    fn start(&mut self, hidden: bool) -> anyhow::Result<String> {
        self.calls.push((if hidden { "start" } else { "start-shown" }.into(), self.t));
        if self.start_fails {
            anyhow::bail!("no Epic Games Launcher program found");
        }
        let t = self.t;
        self.script = self.after_start.iter().map(|(at, s)| (t + *at, s.clone())).collect();
        Ok("EpicGamesLauncher.AppImage --autostart".into())
    }
    fn deliver(&mut self, link: &str, owner: &str) -> Delivery {
        assert_eq!(link, LINK);
        self.calls.push((format!("deliver {owner}"), self.t));
        if self.deliveries.is_empty() { Delivery::Done } else { self.deliveries.remove(0) }
    }
    fn show(&mut self) -> anyhow::Result<()> {
        self.calls.push(("show".into(), self.t));
        if self.show_fails {
            anyhow::bail!("no Epic Games Launcher program found");
        }
        Ok(())
    }
    fn game_seen(&mut self) -> bool {
        let Some(after) = self.game_after_link else { return false };
        let sent = self.calls.iter().find(|(n, _)| n.starts_with("deliver"));
        sent.is_some_and(|(_, at)| self.t >= *at + after)
    }
    fn parent_alive(&self) -> bool {
        self.parent_gone_at.is_none_or(|at| self.t < at)
    }
    fn note(&mut self, n: Note) {
        self.notes.push((n, self.t));
    }
    fn sleep(&mut self, d: Duration) {
        self.t += d;
    }
    fn now(&self) -> Duration {
        self.t
    }
}

fn ready(owner: &str, started: bool, waited: Duration) -> Route {
    Route::Ready { owner: owner.into(), started, waited }
}

// ----- getting the launcher ready

#[test]
fn a_running_launcher_gets_the_link_at_once_and_the_game_is_waited_for() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.40"))]);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.40"], "straight to the holder");
    assert_eq!(f.when("deliver"), Duration::ZERO);
    assert_eq!(f.notes(), [Note::Sent]);
    assert!(f.now() >= 3 * S && f.now() < 3 * S + 2 * POLL, "{:?}", f.now());
}

#[test]
fn a_closed_launcher_is_started_hidden_and_gets_the_link_once_it_holds_its_name() {
    let after = vec![(Duration::ZERO, starting()), (3 * S, held(":1.77"))];
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(after.clone());
    assert_eq!(prepare(&mut f, true), ready(":1.77", true, 3 * S + SETTLE));
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(after);
    assert_eq!(run(LINK, true, &mut f), 0);
    assert_eq!(f.calls(), ["start", "deliver :1.77"]);
    // Never before the name was held, and held for a while.
    let at = f.when("deliver");
    assert!(at >= 3 * S + SETTLE && at < 3 * S + SETTLE + 2 * POLL, "{at:?}");
    assert_eq!(f.notes(), [Note::Starting, Note::Sent]);
}

#[test]
fn a_launcher_still_starting_is_waited_for_not_started_again() {
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (2 * S, held(":1.9"))]);
    assert_eq!(prepare(&mut f, true), ready(":1.9", false, 2 * S + SETTLE));
    assert_eq!(f.count("start"), 0);
    assert_eq!(f.notes(), [Note::Starting]);
}

#[test]
fn a_name_that_changes_hands_while_starting_is_waited_for_again() {
    // Started, took its name, restarted at once to update itself, took it again.
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![
        (Duration::ZERO, starting()),
        (S, held(":1.10")),
        (S + S / 2, starting()),
        (2 * S, held(":1.11")),
    ]);
    assert_eq!(run(LINK, true, &mut f), 0);
    assert_eq!(f.calls(), ["start", "deliver :1.11"]);
    assert!(f.when("deliver") >= 2 * S + SETTLE, "{:?}", f.when("deliver"));
    // Taken by a new holder without a gap in between counts as a change too.
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![
        (Duration::ZERO, starting()),
        (S, held(":1.10")),
        (S + S / 2, held(":1.12")),
    ]);
    assert_eq!(prepare(&mut f, true), ready(":1.12", true, S + S / 2 + SETTLE));
}

#[test]
fn a_launcher_that_closes_while_starting_never_gets_the_link() {
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (2 * S, nothing())]);
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert_eq!(f.calls(), ["start"], "never handed a closed launcher");
    assert!(f.now() >= 2 * S + GONE_GRACE);
    assert_eq!(f.notes(), [Note::Starting, Note::Failed]);
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (2 * S, nothing())]);
    assert_eq!(prepare(&mut f, true), Route::GaveUp(CLOSED_STARTING.into()));
}

#[test]
fn a_launcher_closing_when_play_is_pressed_is_started_again_once() {
    // Quit from the tray just before Play: it has let go of its name but still runs a moment.
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (S, nothing())])
        .starts(vec![(Duration::ZERO, starting()), (2 * S, held(":1.3"))]);
    let r = prepare(&mut f, true);
    assert!(matches!(r, Route::Ready { started: true, .. }), "{r:?}");
    assert_eq!(f.calls(), ["start"]);
    assert!(f.when("start") >= S + GONE_GRACE);
}

#[test]
fn no_launcher_program_says_so_and_sends_nothing() {
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]);
    f.start_fails = true;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NO_LAUNCHER.into()));
    assert_eq!(f.calls(), ["start"]);
    assert_eq!(f.now(), Duration::ZERO);
}

#[test]
fn a_launcher_that_never_takes_its_name_never_gets_the_link() {
    // Running (or frozen) without its name, however long: waited for, then given up on with
    // a message, the Starting line saying meanwhile that it takes long. Never a copy of the
    // launcher that could keep the link.
    let mut f = Fake::new(vec![(Duration::ZERO, starting())]);
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_READY.into()));
    assert!(f.now() >= READY_TIMEOUT && f.now() < READY_TIMEOUT + 2 * POLL, "{:?}", f.now());
    assert!(f.calls().is_empty(), "{:?}", f.calls());
    assert_eq!(f.notes(), [Note::Starting, Note::Slow]);
    let slow = f.notes[1].1;
    assert!(slow >= SLOW_AFTER && slow < SLOW_AFTER + 2 * POLL, "{slow:?}");
    // One that keeps restarting (up 4 s, gone 1 s): never gone for long, never named.
    let script: Vec<(Duration, Seen)> =
        (0..60).flat_map(|i| [(i * 5 * S, starting()), (i * 5 * S + 4 * S, nothing())]).collect();
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(script);
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_READY.into()));
    assert_eq!(f.calls(), ["start"]);
}

#[test]
fn without_a_session_bus_the_launcher_is_shown_and_never_handed_the_link() {
    let no_bus = Seen { owner: None, bus: Bus::Unavailable, running: true };
    let mut f = Fake::new(vec![(Duration::ZERO, no_bus)]);
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert_eq!(f.calls(), ["show"]);
    assert_eq!(f.notes(), [Note::Failed]);
}

#[test]
fn an_unanswered_question_to_the_bus_decides_nothing() {
    // Busy bus: neither "closed" (no second launcher started) nor "held".
    let mut f = Fake::new(vec![(Duration::ZERO, unanswered()), (8 * S, held(":1.6"))]);
    assert_eq!(prepare(&mut f, true), ready(":1.6", false, 8 * S + SETTLE));
    assert_eq!(f.count("start"), 0);
    // While waiting for the game: not taken for a launcher that closed.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.6")), (S, unanswered()), (20 * S, held(":1.6"))]);
    f.game_after_link = Some(25 * S);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.6"]);
    // A bus that answers nothing for long: as if there were none (no endless "updating").
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (S, unanswered())]);
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NO_BUS.into()));
    assert!(f.now() >= S + NO_ANSWER_WAIT && f.now() < S + NO_ANSWER_WAIT + 2 * POLL, "{:?}", f.now());
    assert_eq!(f.calls(), ["show"]);
}

#[test]
fn a_holder_that_goes_away_as_the_link_goes_out_is_waited_for_again() {
    // Restarted (to update itself) just as the link went out: the next holder gets it.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (POLL / 2, starting()), (3 * S, held(":1.6"))]);
    f.deliveries = vec![Delivery::HolderGone];
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.5", "deliver :1.6"]);
    assert!(f.nth("deliver", 1) >= 3 * S + SETTLE);
    assert_eq!(f.count("start"), 0, "it was restarting, not closed");
    // Again and again: given up on.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.deliveries = vec![Delivery::HolderGone; MAX_TRIES as usize];
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_READY.into()));
    assert_eq!(f.count("deliver"), MAX_TRIES as usize);
}

#[test]
fn a_launcher_without_the_single_instance_call_is_shown_never_handed_the_link_another_way() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.deliveries = vec![Delivery::NoReceiver("org.freedesktop.DBus.Error.UnknownObject".into())];
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert_eq!(f.calls(), ["deliver :1.5", "show"]);
    assert_eq!(f.notes(), [Note::Failed]);
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.deliveries = vec![Delivery::NoReceiver("UnknownMethod".into())];
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NO_RECEIVER.into()));
}

#[test]
fn a_link_unanswered_in_time_counts_as_sent_once() {
    // A busy launcher that took it, or a frozen one: never sent to it again; the watch shows
    // the window if the game doesn't come.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.deliveries = vec![Delivery::Unsure("timed out".into())];
    f.game_after_link = Some(2 * SHOW_AFTER);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.5", "show"]);
    assert_eq!(f.notes(), [Note::Sent, Note::NeedsYou]);
}

#[test]
fn no_link_goes_out_too_late_to_wait_for_the_game() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.t = WATCH_LIMIT - SHOW_AFTER + S;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_READY.into()));
    assert!(f.calls().is_empty(), "{:?}", f.calls());
}

#[test]
fn a_launcher_that_doesnt_answer_ends_the_launch_with_why() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.deliveries = vec![Delivery::Failed("timed out".into())];
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_ANSWERING.into()));
    assert_eq!(f.calls(), ["deliver :1.5"], "no other way tried");
}

// ----- after the link

#[test]
fn a_launcher_that_needs_the_player_is_shown_and_said_so() {
    // Signed out, an update first, a question: the game doesn't come until the player acts.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(3 * SHOW_AFTER);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.5", "show"], "shown once");
    let shown = f.when("show");
    assert!(shown >= SHOW_AFTER && shown < SHOW_AFTER + 2 * POLL, "{shown:?}");
    assert_eq!(f.notes(), [Note::Sent, Note::NeedsYou]);
    // A game that comes in time: the launcher stays in the tray.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(SHOW_AFTER - S);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.count("show"), 0);
    // Couldn't be shown: the Starting line doesn't point at a window that isn't there.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(2 * SHOW_AFTER);
    f.show_fails = true;
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.notes(), [Note::Sent]);
}

#[test]
fn a_launcher_that_restarts_before_the_game_gets_the_link_again() {
    // Took the link, restarted to update itself (losing it), a new holder took the name.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (2 * S, starting()), (6 * S, held(":1.6"))]);
    f.game_after_link = Some(10 * S);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver :1.5", "deliver :1.6"]);
    let again = f.nth("deliver", 1);
    assert!(again >= 6 * S + SETTLE && again < 6 * S + SETTLE + 2 * POLL, "{again:?}");
    // The same holder all along: one link only, however long the game takes.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(2 * SHOW_AFTER);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.count("deliver"), 1);
    // A launcher that keeps changing hands: at most MAX_RESENDS more.
    let script: Vec<(Duration, Seen)> = (0..200).map(|i| (i * 5 * S, held(&format!(":1.{i}")))).collect();
    let mut f = Fake::new(script);
    f.game_after_link = None;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_STARTED.into()));
    assert_eq!(f.count("deliver"), 1 + MAX_RESENDS as usize);
}

#[test]
fn a_launcher_that_restarts_after_its_window_was_shown_is_shown_again_not_sent_the_link() {
    // The player was asked (sign-in, an update) and the launcher restarted, maybe back in the
    // tray: its window comes up again; the player starts the game there. A link this late
    // could start a game the player already played and quit.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (SHOW_AFTER + 10 * S, held(":1.6"))]);
    f.game_after_link = None;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_STARTED.into()));
    assert_eq!(f.calls(), ["deliver :1.5", "show", "show"]);
    let again = f.nth("show", 1);
    assert!(again >= SHOW_AFTER + 10 * S + SETTLE && again < SHOW_AFTER + 10 * S + SETTLE + 2 * POLL, "{again:?}");
    assert_eq!(f.notes(), [Note::Sent, Note::NeedsYou, Note::NeedsYou]);
}

#[test]
fn a_launcher_that_closes_before_the_game_ends_the_launch_with_why() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (4 * S, nothing())]);
    f.game_after_link = None;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(CLOSED_BEFORE_GAME.into()));
    assert_eq!(f.count("deliver"), 1, "never sent again");
    assert_eq!(f.count("start"), 0, "never started again");
    assert!(f.now() >= 4 * S + GONE_GRACE && f.now() < 4 * S + GONE_GRACE + 2 * POLL, "{:?}", f.now());
}

#[test]
fn the_helper_ends_within_its_limit_from_its_own_start() {
    // A long start (an update) and a game that never comes: the limit counts from the start
    // of the helper, as the monitor's does, so the reason still reaches the player.
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())])
        .starts(vec![(Duration::ZERO, starting()), (150 * S, held(":1.2"))]);
    f.game_after_link = None;
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert!(f.now() >= WATCH_LIMIT && f.now() < WATCH_LIMIT + 2 * POLL, "{:?}", f.now());
    assert_eq!(f.calls(), ["start", "deliver :1.2", "show"]);
    assert_eq!(f.notes().last(), Some(&Note::Failed));
    assert!(WATCH_LIMIT + 4 * CALL_TIMEOUT < track::CLIENT_GAME_WAIT, "under the monitor's own wait");
}

#[test]
fn without_a_followed_launch_the_launcher_starts_with_its_window() {
    // Nothing could tell the player the launcher needs them: it isn't hidden.
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (2 * S, held(":1.2"))]);
    assert_eq!(drive(LINK, false, &mut f), End::Sent);
    assert_eq!(f.calls(), ["start-shown", "deliver :1.2"]);
    // Running already: the link, and done.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    assert_eq!(drive(LINK, false, &mut f), End::Sent);
    assert_eq!(f.now(), Duration::ZERO);
}

#[test]
fn lodestar_quitting_or_stopping_before_the_link_means_no_link() {
    // While the launcher starts.
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (5 * S, held(":1.2"))]);
    f.parent_gone_at = Some(2 * S);
    assert_eq!(run(LINK, true, &mut f), 0);
    assert_eq!(f.calls(), ["start"]);
    // Before anything.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.2"))]);
    f.parent_gone_at = Some(Duration::ZERO);
    assert_eq!(drive(LINK, true, &mut f), End::Cancelled);
    assert!(f.calls().is_empty());
    // After the link: the watch stops (nothing is shown or sent again).
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.2")), (3 * S, held(":1.3"))]);
    f.game_after_link = None;
    f.parent_gone_at = Some(3 * S);
    assert_eq!(drive(LINK, true, &mut f), End::Cancelled);
    assert_eq!(f.calls(), ["deliver :1.2"]);
}

// ----- the launch side

#[test]
fn only_epic_launcher_links_go_through_the_helper() {
    let link = |url: &str| Resolved {
        program: "xdg-open".into(),
        args: vec![url.into()],
        env: vec![("MANGOHUD".into(), "1".into())],
        cwd: None,
        kind: ResolvedKind::OpenUrl,
        display: format!("xdg-open {url}"),
        notes: vec![],
        options: vec![],
        steam_string: None,
        make_dirs: vec![],
    };
    let note = Path::new("/home/u/.cache/lodestar/logs/7.epic-status");
    let folder = Path::new("/home/u/Games/SmorgeAVJH5");
    assert!(goes_through_helper(&link(LINK)));
    let r = through_helper(&link(LINK), Some(folder), note).expect("an Epic link goes through the helper");
    assert_eq!(r.program, self_exe().unwrap());
    let me = std::process::id().to_string();
    assert_eq!(
        r.args,
        [FLAG, LINK, "--note", note.to_str().unwrap(), "--parent", me.as_str(), "--folder", folder.to_str().unwrap()]
    );
    let parsed = parse_args(&mut r.args[1..].iter().cloned()).unwrap();
    let want = Args {
        link: LINK.into(),
        note: Some(note.into()),
        folder: Some(folder.into()),
        parent: Some(std::process::id() as i32),
    };
    assert_eq!(parsed, want);
    // The rest of the launch is the same: tracking, its variables, what is shown.
    let orig = link(LINK);
    assert_eq!((r.kind, &r.env, &r.display), (orig.kind, &orig.env, &orig.display));
    let plan = LaunchPlan { install_dir: Some(folder.into()), ..Default::default() };
    assert_eq!(launcher::via_of(&r, &plan), Via::EpicLauncher);
    assert_eq!(launcher::launch_mode(&r, &plan), launcher::launch_mode(&orig, &plan));
    // A launch Lodestar doesn't follow: no folder to watch; it still stops with this Lodestar.
    let r = through_helper(&link(LINK), None, note).unwrap();
    assert_eq!(r.args, [FLAG, LINK, "--note", note.to_str().unwrap(), "--parent", me.as_str()]);
    assert!(through_helper(&link("heroic://launch/legendary/Fortnite"), None, note).is_none());
    assert!(through_helper(&link("https://store.epicgames.com/p/fortnite"), None, note).is_none());
    let mut process = link(LINK);
    process.kind = ResolvedKind::Process;
    assert!(through_helper(&process, None, note).is_none());
    let mut direct = link(LINK);
    direct.program = "/home/u/Applications/EpicGamesLauncher-x86_64.AppImage".into();
    assert!(through_helper(&direct, None, note).is_none(), "already the launcher itself");
    assert!(!goes_through_helper(&direct));
}

#[test]
fn the_helper_refuses_anything_but_an_epic_link() {
    let cli_of = |v: &[&str]| cli(&mut v.iter().map(|s| s.to_string()));
    assert_eq!(cli_of(&[]), 2);
    assert_eq!(cli_of(&["heroic://launch/x"]), 2);
    assert_eq!(cli_of(&["--autostart"]), 2);
    assert_eq!(cli_of(&[LINK, "--bogus"]), 2);
    assert_eq!(cli_of(&[LINK, "--note"]), 2);
    assert_eq!(cli_of(&[LINK, "--parent", "x"]), 2);
    assert_eq!(cli_of(&[LINK, "--parent", "1"]), 2);
}

#[test]
fn notes_and_their_lines() {
    for n in [Note::Starting, Note::Slow, Note::Sent, Note::NeedsYou, Note::Failed] {
        assert_eq!(Note::parse(n.as_str()), Some(n));
        assert!(n.line("S'MORGE").contains("Epic Games Launcher"));
    }
    assert_eq!(Note::parse("sent\n"), Some(Note::Sent));
    assert_eq!(Note::parse("whatever"), None);
    assert!(Note::NeedsYou.line("S'MORGE").contains("check its window"));
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("7.epic-status");
    assert_eq!(read_note(&p), None);
    std::fs::write(&p, "needs-you").unwrap();
    assert_eq!(read_note(&p), Some(Note::NeedsYou));
}

// ----- the system

#[test]
fn names_and_processes_of_the_launcher() {
    assert!(is_single_instance_name("com.epicgames.eglv2.SingleInstance"));
    assert!(is_single_instance_name("com.epicgames.eglv2_0_134.SingleInstance"));
    assert!(!is_single_instance_name("com.epicgames.eglv2"));
    assert!(!is_single_instance_name("org.kde.StatusNotifierItem-1234-1"));
    assert!(!is_single_instance_name("com.heroicgameslauncher.hgl.SingleInstance"));
    assert_eq!(single_instance_path("com.epicgames.eglv2.SingleInstance"), "/com/epicgames/eglv2/SingleInstance");
    assert_eq!(single_instance_path("com.epic-games.x.SingleInstance"), "/com/epic_games/x/SingleInstance");
    assert!(is_launcher_program("EpicGamesLauncher"));
    assert!(is_launcher_program("EpicGamesLauncher (deleted)"), "its AppImage was updated meanwhile");
    // The AppImage's runtime can outlive the launcher: not the launcher.
    assert!(!is_launcher_program("EpicGamesLauncher-x86_64.AppImage"));
    assert!(!is_launcher_program("EpicGamesLauncher.exe"));
    assert!(!is_launcher_program("wine64-preloader"));
    assert!(!is_launcher_program("heroic"));
}

#[test]
fn what_a_failed_single_instance_call_means() {
    let err = |name: &str| {
        let msg = zbus::Message::method_call("/", "ExecuteCallback").unwrap().build(&()).unwrap();
        zbus::Error::MethodError(zbus::names::OwnedErrorName::try_from(name).unwrap(), Some("x".into()), msg)
    };
    assert_eq!(delivery_error(&err("org.freedesktop.DBus.Error.ServiceUnknown")), Delivery::HolderGone);
    assert_eq!(delivery_error(&err("org.freedesktop.DBus.Error.NameHasNoOwner")), Delivery::HolderGone);
    // It went away while the call was on its way (a restart).
    assert_eq!(delivery_error(&err("org.freedesktop.DBus.Error.NoReply")), Delivery::HolderGone);
    for n in ["UnknownObject", "UnknownInterface", "UnknownMethod"] {
        let d = delivery_error(&err(&format!("org.freedesktop.DBus.Error.{n}")));
        assert!(matches!(d, Delivery::NoReceiver(_)), "{n}: {d:?}");
    }
    assert!(matches!(delivery_error(&err("org.freedesktop.DBus.Error.AccessDenied")), Delivery::Failed(_)));
    assert!(matches!(delivery_error(&zbus::Error::Failure("x".into())), Delivery::Failed(_)));
    let timed_out = zbus::Error::InputOutput(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
    assert!(matches!(delivery_error(&timed_out), Delivery::Unsure(_)));
}

#[test]
fn where_the_single_instance_call_is_served() {
    // zbus (the launcher's own library) describes the whole subtree, nested.
    let zbus = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.freedesktop.DBus.Peer">
    <method name="Ping">
    </method>
  </interface>
  <node name="com">
    <node name="epicgames">
      <node name="eglv2">
        <node name="SingleInstance">
          <interface name="org.freedesktop.DBus.Introspectable">
          </interface>
          <interface name="org.SingleInstance.DBus">
            <method name="ExecuteCallback">
              <arg name="argv" type="as" direction="in"/>
              <arg name="cwd" type="s" direction="in"/>
            </method>
          </interface>
        </node>
      </node>
    </node>
  </node>
  <node name="org">
  </node>
</node>"#;
    let (at, children) = introspected(zbus);
    assert_eq!(at.as_deref(), Some("com/epicgames/eglv2/SingleInstance"));
    assert_eq!(children, ["com"], "found before the rest was read");
    // Others list only the direct children, self-closing, to be asked in turn.
    let flat = r#"<node>
  <interface name="org.freedesktop.DBus.Peer"><method name="Ping"/></interface>
  <node name="com"/>
  <node name="org"/>
</node>"#;
    assert_eq!(introspected(flat), (None, vec!["com".to_string(), "org".to_string()]));
    // Served by the object asked (its own path as its name).
    let leaf = r#"<node name="/com/epicgames/eglv2/SingleInstance">
  <interface name="org.SingleInstance.DBus">
    <method name="ExecuteCallback"><arg name="argv" type="as" direction="in"/><arg name="cwd" type="s" direction="in"/></method>
  </interface>
</node>"#;
    assert_eq!(introspected(leaf), (Some(String::new()), vec![]));
    // Served elsewhere than the plugin's usual path: found there.
    let other = zbus.replace("<node name=\"eglv2\">", "<node name=\"eglv3\">");
    assert_eq!(introspected(&other).0.as_deref(), Some("com/epicgames/eglv3/SingleInstance"));
    assert_eq!(introspected("<node/>"), (None, vec![]));
    assert_eq!(introspected("<node><interface name=\"org.SingleInstance.DBusX\"/></node>").0, None);
}

#[test]
fn the_launcher_is_found_running_by_its_own_program() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let add = |pid: &str, argv: &[&str], exe: &str| {
        let d = root.join(pid);
        std::fs::create_dir_all(&d).unwrap();
        let mut cmdline = argv.join("\0");
        if !cmdline.is_empty() {
            cmdline.push('\0');
        }
        std::fs::write(d.join("cmdline"), cmdline).unwrap();
        std::os::unix::fs::symlink(exe, d.join("exe")).unwrap();
    };
    add("10", &["/usr/bin/bash"], "/usr/bin/bash");
    add("11", &["wine", "C:\\Epic\\EpicGamesLauncher.exe"], "/opt/wine/bin/wine64-preloader");
    // An AppImage runtime left over after the launcher ended.
    let ai = "/home/u/.local/bin/EpicGamesLauncher-x86_64.AppImage";
    add("12", &[ai, "--autostart"], ai);
    // A launcher that has exited, not yet reaped.
    add("13", &[], "/tmp/.mount_EpicGaAbc/usr/bin/EpicGamesLauncher");
    std::fs::create_dir_all(root.join("self")).unwrap();
    assert!(!launcher_running(root));
    add(
        "14",
        &["/tmp/.mount_EpicGaAbc/AppRun.wrapped", "--autostart"],
        "/tmp/.mount_EpicGaAbc/usr/bin/EpicGamesLauncher",
    );
    assert!(launcher_running(root));
}

#[test]
fn the_game_is_seen_by_a_new_process_in_its_folder() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("proc");
    let game = t.path().join("Games/SmorgeAVJH5");
    std::fs::create_dir_all(&game).unwrap();
    fake::boot(&root, 1000);
    // The launcher (outside the folder), and an old process inside it (before the helper).
    fake::add(&root, fake::P::new(20, 500, &["/home/u/.local/bin/EpicGamesLauncher-x86_64.AppImage"]));
    fake::add(&root, fake::P::new(21, 100, &["/bin/sh"]).cwd(&game));
    assert!(!game_in_folder(&root, &game, 400));
    // The game through Proton: Wine's path in argv[0].
    let exe = format!("Z:{}\\S'MORGE.exe", game.display().to_string().replace('/', "\\"));
    fake::add(&root, fake::P::new(30, 900, &[exe.as_str()]));
    assert!(game_in_folder(&root, &game, 400));
    assert!(!game_in_folder(&root, &t.path().join("Games/Other"), 400));
}

#[test]
fn the_hidden_start_uses_the_link_handlers_own_command() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let ai = home.join(".local/bin/EpicGamesLauncher-x86_64.AppImage");
    write_exe(&ai, "#!/bin/sh\n");
    // An older copy lying in Downloads: the handler's copy wins.
    write_exe(&home.join("Downloads/EpicGamesLauncher-x86_64.AppImage"), "#!/bin/sh\n");
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(
        apps.join("epicgameslauncher-x86_64.desktop"),
        format!("[Desktop Entry]\nExec=\"{}\" %u\nMimeType=x-scheme-handler/com.epicgames.launcher;\n", ai.display()),
    )
    .unwrap();
    let (program, args) = hidden_command(home).unwrap();
    assert_eq!(program, ai.display().to_string());
    assert_eq!(args, [HIDDEN_SWITCH], "never the link");
    // Shown: the same program, plainly.
    assert_eq!(launcher_command(home), Some((ai.display().to_string(), vec![])));
}

#[test]
fn without_a_link_handler_the_appimage_on_disk_is_used() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path();
    let ai = home.join("Applications/EpicGamesLauncher-x86_64.AppImage");
    // This machine may have a handler or a running launcher of its own; only check the rest.
    let scheme = crate::scan::epic_launcher::SCHEME;
    if crate::app_locate::scheme_handled(home, scheme)
        || crate::app_locate::running_appimage("epicgameslauncher").is_some()
    {
        return;
    }
    // A handler whose AppImage was moved away, and nothing else: nothing to start.
    let apps = home.join(".local/share/applications");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(
        apps.join("epicgameslauncher-x86_64.desktop"),
        "[Desktop Entry]\nExec=\"/gone/EpicGamesLauncher-x86_64.AppImage\" %u\n\
         MimeType=x-scheme-handler/com.epicgames.launcher;\n",
    )
    .unwrap();
    assert_eq!(hidden_command(home), None);
    write_exe(&ai, "#!/bin/sh\n");
    let (program, args) = hidden_command(home).unwrap();
    assert_eq!((program.as_str(), args.as_slice()), (ai.to_str().unwrap(), [HIDDEN_SWITCH.to_string()].as_slice()));
}
