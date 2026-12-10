use super::*;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::process::Stdio;

/// Records what it was asked, after waiting `delay`; then makes `marker` (the child checks it).
struct Fake {
    delay: Duration,
    marker: Option<PathBuf>,
    fail: bool,
    asked: Mutex<Vec<(String, Vec<(&'static str, Prop)>, u32)>>,
}

impl Fake {
    fn new(delay: Duration, marker: Option<PathBuf>, fail: bool) -> Arc<Fake> {
        Arc::new(Fake { delay, marker, fail, asked: Mutex::new(vec![]) })
    }
}

impl Placer for Fake {
    fn place(&self, unit: &str, props: &[(&'static str, Prop)], pid: u32) -> Result<(), String> {
        std::thread::sleep(self.delay);
        self.asked.lock().push((unit.to_string(), props.to_vec(), pid));
        if let Some(m) = &self.marker {
            std::fs::write(m, "placed").unwrap();
        }
        if self.fail { Err("the bus said no".into()) } else { Ok(()) }
    }
}

fn sh(script: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(script).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

#[test]
fn unit_names_say_what_runs() {
    let game = Scope::new(Kind::Game(590), "Hollow Knight: Silksong");
    assert_eq!(game.unit_name(12345), "app-lodestar-game-590-hollow-knight-silksong-12345.scope");
    assert_eq!(Scope::new(Kind::Open, "RetroArch").unit_name(7), "app-lodestar-open-retroarch-7.scope");
    assert_eq!(Scope::new(Kind::Store, "xdg-open").unit_name(8), "app-lodestar-store-xdg-open-8.scope");
    assert_eq!(Scope::new(Kind::Client, "EA app").unit_name(9), "app-lodestar-client-ea-app-9.scope");
    // Nothing usable in the name: the kind and the pid still make it unique.
    assert_eq!(Scope::new(Kind::Game(3), "東方").unit_name(10), "app-lodestar-game-3-10.scope");
    let long = Scope::new(Kind::Game(1), &"x".repeat(300)).unit_name(u32::MAX);
    assert!(long.len() < 100, "{long}");
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':');
    for s in [game.unit_name(1), Scope::new(Kind::Open, "a/b c$`'\"\\").unit_name(2)] {
        assert!(s.chars().all(ok), "{s}");
    }
}

#[test]
fn the_request_holds_the_child_a_description_and_the_app_slice() {
    let props = Scope::new(Kind::Game(590), " Hollow Knight ").properties(4242);
    assert_eq!(
        props,
        vec![
            ("Description", Prop::Str("Hollow Knight, started by Lodestar".into())),
            ("PIDs", Prop::Pids(vec![4242])),
            ("Slice", Prop::Str("app.slice".into())),
            ("CollectMode", Prop::Str("inactive-or-failed".into())),
        ]
    );
    let nameless = Scope::new(Kind::Open, "").properties(1);
    assert_eq!(nameless[0], ("Description", Prop::Str("A program, started by Lodestar".into())));
}

#[test]
fn scopes_only_where_systemd_sees_our_pids() {
    let host = Here { opted_out: false, flatpak: false, systemd_pid1: true };
    assert_eq!(host.skip(), None);
    assert!(Here { opted_out: true, ..host }.skip().unwrap().contains("LODESTAR_NO_SCOPES"));
    assert!(Here { flatpak: true, ..host }.skip().unwrap().contains("Flatpak"));
    assert!(Here { systemd_pid1: false, ..host }.skip().unwrap().contains("container"));
    // Tests never reach the real user manager, whatever this machine is.
    assert!(Systemd::connect(host).is_err());
    assert!(systemd().is_none());
}

#[test]
fn a_cgroup_line_names_its_unit() {
    let unit = "app-lodestar-game-1-x-5.scope";
    assert!(in_unit(
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-lodestar-game-1-x-5.scope\n",
        unit
    ));
    // cgroup v1 hybrid: several lines.
    assert!(in_unit("1:name=systemd:/user.slice/a.scope\n0::/app.slice/app-lodestar-game-1-x-5.scope\n", unit));
    assert!(!in_unit("0::/user.slice/user@1000.service/app.slice/app-lodestar@autostart.service\n", unit));
    assert!(!in_unit("0::/app.slice/app-lodestar-game-1-x-55.scope\n", unit));
}

#[test]
fn without_systemd_programs_start_as_before() {
    let mut child = spawn(sh("exit 3"), &Scope::new(Kind::Open, "x")).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(3));
}

#[test]
fn the_child_runs_only_once_it_is_placed() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("placed");
    let fake = Fake::new(Duration::from_millis(300), Some(marker.clone()), false);
    let script = format!("test -e '{}'", marker.display());
    let mut child = spawn_placed(sh(&script), &Scope::new(Kind::Game(7), "Seven"), fake.clone(), HOLD).unwrap();
    assert!(child.wait().unwrap().success(), "the program ran before it was placed");
    let asked = fake.asked.lock();
    assert_eq!(asked.len(), 1);
    let (unit, props, pid) = &asked[0];
    assert_eq!(*pid, child.id());
    assert_eq!(unit, &format!("app-lodestar-game-7-seven-{}.scope", child.id()));
    assert!(props.contains(&("PIDs", Prop::Pids(vec![child.id()]))));
}

#[test]
fn a_failed_request_still_starts_the_program() {
    let fake = Fake::new(Duration::ZERO, None, true);
    let mut child = spawn_placed(sh("exit 0"), &Scope::new(Kind::Store, "heroic"), fake.clone(), HOLD).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(fake.asked.lock().len(), 1);
}

#[test]
fn a_request_that_hangs_keeps_the_child_waiting_no_longer_than_the_hold() {
    let fake = Fake::new(Duration::from_secs(3), None, false);
    let t0 = Instant::now();
    let mut child = spawn_placed(sh("exit 0"), &Scope::new(Kind::Open, "x"), fake, Duration::from_millis(200)).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn a_program_that_cant_start_fails_as_before_without_hanging() {
    let fake = Fake::new(Duration::ZERO, None, false);
    let t0 = Instant::now();
    let cmd = Command::new("/nonexistent/lodestar-test-program");
    let err = spawn_placed(cmd, &Scope::new(Kind::Open, "x"), fake, HOLD).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
}

#[test]
fn what_the_child_starts_inherits_none_of_the_handshake() {
    // The game's own descriptors are only stdio: the pipes are gone by exec.
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("fds");
    let mut cmd = sh(&format!("ls /proc/$$/fd > '{}'", out.display()));
    cmd.stdout(Stdio::null());
    let fake = Fake::new(Duration::ZERO, None, false);
    let mut child = spawn_placed(cmd, &Scope::new(Kind::Open, "x"), fake, HOLD).unwrap();
    assert!(child.wait().unwrap().success());
    let fds: Vec<String> = std::fs::read_to_string(&out).unwrap().split_whitespace().map(String::from).collect();
    // 0-2, plus the one the shell opened for the redirection.
    assert!(fds.len() <= 4, "{fds:?}");
}
