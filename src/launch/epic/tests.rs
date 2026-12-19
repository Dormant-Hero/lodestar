use super::*;
use crate::procfs::fake;
use crate::test_support::write_exe;

const S: Duration = Duration::from_secs(1);
const LINK: &str = "com.epicgames.launcher://apps/ns%3Aitem%3Aabc?action=launch&silent=true";

fn nothing() -> Seen {
    Seen { owner: None, bus: true, running: false, age: Duration::ZERO }
}
fn starting() -> Seen {
    Seen { owner: None, bus: true, running: true, age: Duration::ZERO }
}
fn held(by: &str) -> Seen {
    Seen { owner: Some(by.into()), bus: true, running: true, age: Duration::ZERO }
}

/// A made-up machine: what each look sees over time, and what each call did when.
struct Fake {
    t: Duration,
    /// (from, seen): the last entry that has begun applies.
    script: Vec<(Duration, Seen)>,
    /// What a launcher started by `start_hidden` goes through, from the moment it is started.
    after_start: Vec<(Duration, Seen)>,
    start_fails: bool,
    deliver: anyhow::Result<Option<i32>>,
    /// The game shows up this long after the first link (None: never).
    game_after_link: Option<Duration>,
    /// Lodestar quits at this time (None: never).
    parent_gone_at: Option<Duration>,
    calls: Vec<(String, Duration)>,
    notes: Vec<(Note, Duration)>,
    /// Since when a launcher process has been seen (its age grows from there), and how old the
    /// one already running at the start was.
    running_since: Option<Duration>,
    age_before: Duration,
}

impl Fake {
    fn new(script: Vec<(Duration, Seen)>) -> Fake {
        Fake {
            t: Duration::ZERO,
            script,
            after_start: vec![],
            start_fails: false,
            deliver: Ok(Some(0)),
            game_after_link: Some(3 * S),
            parent_gone_at: None,
            calls: vec![],
            notes: vec![],
            running_since: None,
            age_before: Duration::ZERO,
        }
    }
    fn starts(mut self, after: Vec<(Duration, Seen)>) -> Fake {
        self.after_start = after;
        self
    }
    fn calls(&self) -> Vec<&str> {
        self.calls.iter().map(|(n, _)| n.as_str()).collect()
    }
    fn count(&self, name: &str) -> usize {
        self.calls.iter().filter(|(n, _)| n == name).count()
    }
    fn when(&self, name: &str) -> Duration {
        self.calls.iter().find(|(n, _)| n == name).map(|(_, t)| *t).expect(name)
    }
    fn notes(&self) -> Vec<Note> {
        self.notes.iter().map(|(n, _)| *n).collect()
    }
}

impl Ops for Fake {
    fn look(&mut self) -> Seen {
        let mut seen =
            self.script.iter().rev().find(|(from, _)| *from <= self.t).map(|(_, s)| s.clone()).unwrap_or_default();
        if seen.running {
            let since = *self.running_since.get_or_insert(self.t);
            seen.age = self.age_before + (self.t - since);
        } else {
            self.running_since = None;
            self.age_before = Duration::ZERO;
        }
        seen
    }
    fn start_hidden(&mut self) -> anyhow::Result<String> {
        self.calls.push(("start".into(), self.t));
        if self.start_fails {
            anyhow::bail!("no Epic Games Launcher program found");
        }
        let t = self.t;
        self.running_since = None;
        self.age_before = Duration::ZERO;
        self.script = self.after_start.iter().map(|(at, s)| (t + *at, s.clone())).collect();
        Ok("EpicGamesLauncher.AppImage --autostart".into())
    }
    fn deliver(&mut self, link: &str) -> anyhow::Result<Option<i32>> {
        assert_eq!(link, LINK);
        self.calls.push(("deliver".into(), self.t));
        match &self.deliver {
            Ok(c) => Ok(*c),
            Err(e) => Err(anyhow!("{e}")),
        }
    }
    fn show(&mut self) -> anyhow::Result<()> {
        self.calls.push(("show".into(), self.t));
        Ok(())
    }
    fn game_seen(&mut self) -> bool {
        let Some(after) = self.game_after_link else { return false };
        self.calls.iter().find(|(n, _)| n == "deliver").is_some_and(|(_, at)| self.t >= *at + after)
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

// ----- getting the launcher ready

#[test]
fn a_running_launcher_gets_the_link_at_once_and_the_game_is_waited_for() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.40"))]);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver"]);
    assert_eq!(f.when("deliver"), Duration::ZERO);
    assert_eq!(f.notes(), [Note::Sent]);
    assert!(f.now() >= 3 * S && f.now() < 3 * S + 2 * POLL, "{:?}", f.now());
}

#[test]
fn a_closed_launcher_is_started_hidden_and_gets_the_link_once_it_holds_its_name() {
    let after = vec![(Duration::ZERO, starting()), (3 * S, held(":1.77"))];
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(after.clone());
    assert_eq!(prepare(&mut f), Route::Ready { started: true, after: 3 * S + SETTLE });
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(after);
    assert_eq!(run(LINK, true, &mut f), 0);
    assert_eq!(f.calls(), ["start", "deliver"]);
    // Never before the name was held, and held for a while.
    let at = f.when("deliver");
    assert!(at >= 3 * S + SETTLE && at < 3 * S + SETTLE + 2 * POLL, "{at:?}");
    assert_eq!(f.notes(), [Note::Starting, Note::Sent]);
}

#[test]
fn a_launcher_still_starting_is_waited_for_not_started_again() {
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (2 * S, held(":1.9"))]);
    assert_eq!(prepare(&mut f), Route::Ready { started: false, after: 2 * S + SETTLE });
    assert_eq!(f.count("start"), 0);
    // Not Lodestar's: the Starting line doesn't claim it opened it.
    assert!(f.notes().is_empty());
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
    assert!(f.when("deliver") >= 2 * S + SETTLE, "{:?}", f.when("deliver"));
    assert_eq!(f.count("deliver"), 1);
    // Taken by a new holder without a gap in between counts as a change too.
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![
        (Duration::ZERO, starting()),
        (S, held(":1.10")),
        (S + S / 2, held(":1.12")),
    ]);
    assert_eq!(prepare(&mut f), Route::Ready { started: true, after: S + S / 2 + SETTLE });
}

#[test]
fn a_launcher_that_closes_while_starting_never_gets_the_link() {
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (2 * S, nothing())]);
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert_eq!(f.calls(), ["start"], "never handed a closed launcher (it would start with the link)");
    assert!(f.now() >= 2 * S + GONE_GRACE);
    assert_eq!(f.notes(), [Note::Starting, Note::Failed]);
    let mut f =
        Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting()), (2 * S, nothing())]);
    assert_eq!(prepare(&mut f), Route::GaveUp(CLOSED_STARTING.into()));
}

#[test]
fn a_launcher_closing_when_play_is_pressed_is_started_again_once() {
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (S, nothing())])
        .starts(vec![(Duration::ZERO, starting()), (2 * S, held(":1.3"))]);
    let r = prepare(&mut f);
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
fn a_launcher_that_never_takes_its_name_gets_the_link_once_it_has_run_a_while() {
    // A later launcher that names its lock differently: not held up for the whole timeout.
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(vec![(Duration::ZERO, starting())]);
    assert_eq!(run(LINK, true, &mut f), 0);
    let at = f.when("deliver");
    assert!(at >= NAMELESS_AFTER && at < NAMELESS_AFTER + 2 * POLL, "{at:?}");
    assert_eq!(f.count("start"), 1);
    // One already running that long without the name: at once.
    let mut f = Fake::new(vec![(Duration::ZERO, starting())]);
    f.age_before = 3 * NAMELESS_AFTER;
    assert_eq!(prepare(&mut f), Route::Nameless { started: false });
    assert_eq!(f.now(), Duration::ZERO);
    // One that started just before Play: waited for.
    let mut f = Fake::new(vec![(Duration::ZERO, starting()), (2 * S, held(":1.8"))]);
    f.age_before = 3 * S;
    assert_eq!(prepare(&mut f), Route::Ready { started: false, after: 2 * S + SETTLE });
}

#[test]
fn a_launcher_that_keeps_restarting_is_given_up_on_without_the_link() {
    // Up 4 s, gone 1 s, again and again: never gone for long, never old, never named.
    let script: Vec<(Duration, Seen)> =
        (0..60).flat_map(|i| [(i * 5 * S, starting()), (i * 5 * S + 4 * S, nothing())]).collect();
    let mut f = Fake::new(vec![(Duration::ZERO, nothing())]).starts(script);
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_READY.into()));
    assert!(f.now() >= READY_TIMEOUT && f.now() < READY_TIMEOUT + 2 * POLL, "{:?}", f.now());
    assert_eq!(f.calls(), ["start"]);
    // Said, while it lasted, that it takes long.
    assert_eq!(f.notes(), [Note::Starting, Note::Slow]);
    let slow = f.notes.iter().find(|(n, _)| *n == Note::Slow).unwrap().1;
    assert!(slow >= SLOW_AFTER && slow < SLOW_AFTER + 2 * POLL, "{slow:?}");
}

#[test]
fn without_a_session_bus_a_running_launcher_counts_as_ready_after_a_while() {
    let no_bus = |running| Seen { owner: None, bus: false, running, age: Duration::ZERO };
    let mut f = Fake::new(vec![(Duration::ZERO, no_bus(false))]).starts(vec![(Duration::ZERO, no_bus(true))]);
    assert_eq!(prepare(&mut f), Route::Nameless { started: true });
    assert!(f.now() >= NO_BUS_WAIT && f.now() < NO_BUS_WAIT + 2 * POLL, "{:?}", f.now());
}

// ----- after the link

#[test]
fn a_launcher_that_needs_the_player_is_shown_and_said_so() {
    // Signed out, an update first, a question: the game doesn't come until the player acts.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(3 * SHOW_AFTER);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.calls(), ["deliver", "show"], "shown once");
    let shown = f.when("show");
    assert!(shown >= SHOW_AFTER && shown < SHOW_AFTER + 2 * POLL, "{shown:?}");
    assert_eq!(f.notes(), [Note::Sent, Note::NeedsYou]);
    // A game that comes in time: the launcher stays in the tray.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(SHOW_AFTER - S);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.count("show"), 0);
}

#[test]
fn a_launcher_that_restarts_before_the_game_gets_the_link_again() {
    // Took the link, restarted to update itself (losing it), a new holder took the name.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (2 * S, starting()), (6 * S, held(":1.6"))]);
    f.game_after_link = Some(10 * S);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.count("deliver"), 2);
    let again = f.calls.iter().filter(|(n, _)| n == "deliver").nth(1).unwrap().1;
    assert!(again >= 6 * S + SETTLE && again < 6 * S + SETTLE + 2 * POLL, "{again:?}");
    // The same holder all along: one link only, however long the game takes.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = Some(2 * SHOW_AFTER);
    assert_eq!(drive(LINK, true, &mut f), End::Started);
    assert_eq!(f.count("deliver"), 1);
    // A launcher that keeps changing hands: at most MAX_RESENDS more.
    let script: Vec<(Duration, Seen)> = (0..60).map(|i| (i * 5 * S, held(&format!(":1.{i}")))).collect();
    let mut f = Fake::new(script);
    f.game_after_link = None;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(NOT_STARTED.into()));
    assert_eq!(f.count("deliver"), 1 + MAX_RESENDS as usize);
}

#[test]
fn a_launcher_that_closes_before_the_game_ends_the_launch_with_why() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5")), (4 * S, nothing())]);
    f.game_after_link = None;
    assert_eq!(drive(LINK, true, &mut f), End::GaveUp(CLOSED_BEFORE_GAME.into()));
    assert_eq!(f.count("deliver"), 1, "never sent again to a launcher it would start");
    assert!(f.now() >= 4 * S + GONE_GRACE && f.now() < 4 * S + GONE_GRACE + 2 * POLL, "{:?}", f.now());
}

#[test]
fn a_game_that_never_comes_ends_the_launch_after_the_watch() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.5"))]);
    f.game_after_link = None;
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    assert!(f.now() >= WATCH_LIMIT && f.now() < WATCH_LIMIT + 2 * POLL, "{:?}", f.now());
    assert_eq!(f.calls(), ["deliver", "show"]);
    assert_eq!(f.notes().last(), Some(&Note::Failed));
}

#[test]
fn without_the_games_folder_the_helper_ends_once_the_link_is_out() {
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
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.2"))]);
    f.game_after_link = None;
    f.parent_gone_at = Some(5 * S);
    assert_eq!(drive(LINK, true, &mut f), End::Cancelled);
    assert_eq!(f.calls(), ["deliver"]);
}

#[test]
fn a_link_that_cant_be_handed_over_ends_the_launch() {
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.4"))]);
    f.deliver = Ok(Some(4));
    assert_eq!(run(LINK, true, &mut f), track::EXIT_GAVE_UP);
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.4"))]);
    f.deliver = Err(anyhow!("xdg-open: not found"));
    assert!(matches!(drive(LINK, true, &mut f), End::GaveUp(_)));
    // Still running after a while (a launcher that doesn't answer): the watch goes on.
    let mut f = Fake::new(vec![(Duration::ZERO, held(":1.4"))]);
    f.deliver = Ok(None);
    assert_eq!(run(LINK, true, &mut f), 0);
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
    let r = through_helper(&link(LINK), Some(folder), note).expect("an Epic link goes through the helper");
    assert_eq!(r.program, self_exe().unwrap());
    assert_eq!(r.args, [FLAG, LINK, "--note", note.to_str().unwrap(), "--folder", folder.to_str().unwrap()]);
    let parsed = parse_args(&mut r.args[1..].iter().cloned()).unwrap();
    assert_eq!(parsed, Args { link: LINK.into(), note: Some(note.into()), folder: Some(folder.into()) });
    // The rest of the launch is the same: tracking, its variables, what is shown.
    let orig = link(LINK);
    assert_eq!((r.kind, &r.env, &r.display), (orig.kind, &orig.env, &orig.display));
    let plan = LaunchPlan { install_dir: Some(folder.into()), ..Default::default() };
    assert_eq!(launcher::via_of(&r, &plan), Via::EpicLauncher);
    assert_eq!(launcher::launch_mode(&r, &plan), launcher::launch_mode(&orig, &plan));
    // A folder too broad to stand for the game isn't watched.
    let home = dirs::home_dir().unwrap();
    let r = through_helper(&link(LINK), Some(&home), note).unwrap();
    assert!(!r.args.iter().any(|a| a == "--folder"), "{:?}", r.args);
    assert!(through_helper(&link("heroic://launch/legendary/Fortnite"), None, note).is_none());
    assert!(through_helper(&link("https://store.epicgames.com/p/fortnite"), None, note).is_none());
    let mut process = link(LINK);
    process.kind = ResolvedKind::Process;
    assert!(through_helper(&process, None, note).is_none());
    let mut direct = link(LINK);
    direct.program = "/home/u/Applications/EpicGamesLauncher-x86_64.AppImage".into();
    assert!(through_helper(&direct, None, note).is_none(), "already the launcher itself");
}

#[test]
fn the_helper_refuses_anything_but_an_epic_link() {
    let cli_of = |v: &[&str]| cli(&mut v.iter().map(|s| s.to_string()));
    assert_eq!(cli_of(&[]), 2);
    assert_eq!(cli_of(&["heroic://launch/x"]), 2);
    assert_eq!(cli_of(&["--autostart"]), 2);
    assert_eq!(cli_of(&[LINK, "--bogus"]), 2);
    assert_eq!(cli_of(&[LINK, "--note"]), 2);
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
    assert!(is_launcher_process("/home/u/.local/bin/EpicGamesLauncher-x86_64.AppImage", "runtime"));
    assert!(is_launcher_process("/tmp/.mount_EpicGaAbc/usr/bin/EpicGamesLauncher", "EpicGamesLauncher"));
    assert!(is_launcher_process("epic", "EpicGamesLauncher"), "a renamed AppImage's program");
    assert!(!is_launcher_process("C:\\Program Files\\Epic Games\\Launcher\\EpicGamesLauncher.exe", "wine64-preloader"));
    assert!(!is_launcher_process("/x/EpicGamesLauncher.exe", "wine-preloader"));
    assert!(!is_launcher_process("/usr/bin/heroic", "heroic"));
}

#[test]
fn launcher_processes_and_their_age_are_found_in_proc() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let add = |pid: &str, argv: &[&str], exe: &str| {
        let d = root.join(pid);
        std::fs::create_dir_all(&d).unwrap();
        let mut cmdline = argv.join("\0");
        cmdline.push('\0');
        std::fs::write(d.join("cmdline"), cmdline).unwrap();
        std::os::unix::fs::symlink(exe, d.join("exe")).unwrap();
    };
    add("10", &["/usr/bin/bash"], "/usr/bin/bash");
    add("11", &["wine", "C:\\Epic\\EpicGamesLauncher.exe"], "/opt/wine/bin/wine64-preloader");
    std::fs::create_dir_all(root.join("self")).unwrap();
    assert_eq!(launcher_age(root), None);
    add("12", &["/home/u/.local/bin/EpicGamesLauncher-x86_64.AppImage", "--autostart"], "/home/u/x.AppImage");
    // No readable start: counts as just started.
    assert_eq!(launcher_age(root), Some(Duration::ZERO));
    // Started at boot, which was 100 s ago.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    fake::boot(root, now - 100);
    std::fs::write(root.join("12/stat"), "12 (EpicGamesLaunch) S 1 12 12 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 0 0 0")
        .unwrap();
    let age = launcher_age(root).unwrap();
    assert!(age >= Duration::from_secs(99) && age <= Duration::from_secs(102), "{age:?}");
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
    // A registered handler: the link goes through the desktop, as before.
    assert_eq!(deliver_command(home, LINK), ("xdg-open".to_string(), vec![LINK.to_string()]));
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
    assert_eq!(deliver_command(home, LINK), (ai.display().to_string(), vec![LINK.to_string()]));
}
