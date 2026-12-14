use super::*;
use crate::test_support::PrivateBus;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::process::Stdio;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// Records what it was asked, after waiting `delay`; then makes `marker` (the child checks it).
struct Fake {
    delay: Duration,
    marker: Option<PathBuf>,
    fail: bool,
    asked: Mutex<Vec<(String, u32)>>,
}

impl Fake {
    fn new(delay: Duration, marker: Option<PathBuf>, fail: bool) -> Arc<Fake> {
        Arc::new(Fake { delay, marker, fail, asked: Mutex::new(vec![]) })
    }
}

impl Placer for Fake {
    fn place(&self, _: &Scope, unit: &str, pid: u32) -> Result<(), String> {
        std::thread::sleep(self.delay);
        self.asked.lock().push((unit.to_string(), pid));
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

/// Run by [`programs_start_without_lodestars_own_variables`] in a test binary of its own, whose
/// environment is Lodestar's as an AppImage: starts a program the way the app does and has it
/// write its environment to the file named.
#[test]
fn program_environment_helper() {
    let Some(out) = std::env::var_os("LODESTAR_TEST_ENV_OUT") else { return };
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg("env > \"$0\"").arg(&out).env("LODESTAR_HOME", "/set/for/the/helper");
    spawn(cmd, &Scope::new(Kind::Store, "env")).unwrap().wait().unwrap();
}

#[test]
fn programs_start_without_lodestars_own_variables() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("env.txt");
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "launch::scope::tests::program_environment_helper", "--test-threads=1"])
        .env("LODESTAR_TEST_ENV_OUT", &out)
        // What the AppImage runtime sets, Lodestar's own and the user's.
        .env("APPDIR", "/tmp/.mount_LodestXYZ")
        .env("APPIMAGE", "/home/u/Applications/Lodestar.AppImage")
        .env("ARGV0", "Lodestar.AppImage")
        .env("OWD", "/home/u")
        .env("LODESTAR_HOME", dir.path())
        .env("RUST_LOG", "debug")
        .env("MANGOHUD", "1")
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
    let env = std::fs::read_to_string(&out).unwrap();
    let names: Vec<&str> = env.lines().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
    for gone in ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "LODESTAR_TEST_ENV_OUT", "RUST_LOG"] {
        assert!(!names.contains(&gone), "{gone} reached the program:\n{env}");
    }
    // The user's own variables stay, and so does what the caller set for the program, with the
    // caller's value (Lodestar's own helper gets the app's root).
    assert!(env.lines().any(|l| l == "MANGOHUD=1"), "{env}");
    assert!(env.lines().any(|l| l == "LODESTAR_HOME=/set/for/the/helper"), "{env}");
}

#[test]
fn the_request_holds_the_child_a_description_and_the_slice() {
    let game = Scope::new(Kind::Game(590), " Hollow Knight ");
    assert_eq!(
        game.properties(Target::PidFd(9), "app.slice", true),
        vec![
            ("Description", Prop::Str("Hollow Knight, started by Lodestar".into())),
            ("PIDFDs", Prop::PidFds(vec![9])),
            ("OOMPolicy", Prop::Str("continue".into())),
            ("Slice", Prop::Str("app.slice".into())),
            ("CollectMode", Prop::Str("inactive-or-failed".into())),
        ]
    );
    // The plainest request, for the oldest systemd versions.
    assert_eq!(
        game.properties(Target::Pid(4242), "games.slice", false),
        vec![
            ("Description", Prop::Str("Hollow Knight, started by Lodestar".into())),
            ("PIDs", Prop::Pids(vec![4242])),
            ("Slice", Prop::Str("games.slice".into())),
            ("CollectMode", Prop::Str("inactive-or-failed".into())),
        ]
    );
    let nameless = Scope::new(Kind::Open, "").properties(Target::Pid(1), "app.slice", true);
    assert_eq!(nameless[0], ("Description", Prop::Str("A program, started by Lodestar".into())));
}

#[test]
fn programs_go_into_lodestars_own_slice() {
    let under = |path: &str| own_slice(&format!("0::{path}\n"));
    assert_eq!(
        under("/user.slice/user-1000.slice/user@1000.service/app.slice/app-lodestar@autostart.service"),
        "app.slice"
    );
    assert_eq!(
        under("/user.slice/user-1000.slice/user@1000.service/app.slice/app-games.slice/run-u12.scope"),
        "app-games.slice"
    );
    // Not under the user manager (a login session's scope), or a cgroup namespace: the apps' slice.
    assert_eq!(under("/user.slice/user-1000.slice/session-2.scope"), "app.slice");
    assert_eq!(under("/"), "app.slice");
    assert_eq!(own_slice(""), "app.slice");
    // cgroup v1 hybrid: the unified line counts.
    assert_eq!(
        own_slice("1:name=systemd:/user.slice/x.slice\n0::/user.slice/user@1000.service/background.slice/a.scope\n"),
        "background.slice"
    );
}

#[test]
fn scopes_only_where_systemd_sees_our_pids() {
    let host = Here { opted_out: false, flatpak: false, systemd_pid1: true };
    assert_eq!(host.skip(), None);
    assert!(Here { opted_out: true, ..host }.skip().unwrap().contains("LODESTAR_NO_SCOPES"));
    assert!(Here { flatpak: true, ..host }.skip().unwrap().contains("Flatpak"));
    assert!(Here { systemd_pid1: false, ..host }.skip().unwrap().contains("container"));
    // Tests never reach the real user manager, whatever this machine is.
    assert!(session_builder().is_err());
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
    assert_eq!(*asked, vec![(format!("app-lodestar-game-7-seven-{}.scope", child.id()), child.id())]);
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
fn the_program_inherits_nothing_of_the_handshake() {
    // The same command started plainly and placed: the same descriptors.
    let fds = |placed: bool| {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("fds");
        let mut cmd = sh(&format!("ls /proc/self/fd > '{}'", out.display()));
        let mut child = if placed {
            spawn_placed(cmd, &Scope::new(Kind::Open, "x"), Fake::new(Duration::ZERO, None, false), HOLD).unwrap()
        } else {
            cmd.spawn().unwrap()
        };
        assert!(child.wait().unwrap().success());
        std::fs::read_to_string(&out).unwrap()
    };
    assert_eq!(fds(true), fds(false));
}

/// What a stand-in user manager on a private bus was asked: unit, mode, property names, the
/// pid the pidfd or pid names, and whether it said yes.
type Asked = Arc<Mutex<Vec<(String, String, Vec<String>, u32, bool)>>>;

struct Manager {
    asked: Asked,
    /// Properties it doesn't know, like an older systemd.
    unknown: &'static [&'static str],
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl Manager {
    fn start_transient_unit(
        &self,
        name: String,
        mode: String,
        properties: Vec<(String, OwnedValue)>,
        aux: Vec<(String, Vec<(String, OwnedValue)>)>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        assert!(aux.is_empty());
        let keys: Vec<String> = properties.iter().map(|(k, _)| k.clone()).collect();
        let mut pid = 0;
        for (k, v) in &properties {
            match k.as_str() {
                "PIDFDs" => {
                    let Value::Array(fds) = &**v else { panic!("PIDFDs: {v:?}") };
                    let Some(Value::Fd(fd)) = fds.iter().next() else { panic!("PIDFDs: {v:?}") };
                    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd())).unwrap();
                    pid = info.lines().find_map(|l| l.strip_prefix("Pid:")).unwrap().trim().parse().unwrap();
                }
                "PIDs" => pid = Vec::<u32>::try_from(v.try_clone().unwrap()).unwrap()[0],
                _ => {}
            }
        }
        let unknown = keys.iter().find(|k| self.unknown.contains(&k.as_str())).cloned();
        self.asked.lock().push((name, mode, keys, pid, unknown.is_none()));
        match unknown {
            Some(k) => Err(zbus::fdo::Error::InvalidArgs(format!("Cannot set property {k}, or unknown property."))),
            None => Ok(OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap()),
        }
    }
}

/// Lodestar's side of a user manager stand-in that doesn't know `unknown`: what it was asked
/// when a child is placed (nothing really moves it, so placing ends with an error).
fn place_with(unknown: &'static [&'static str]) -> Option<(Result<(), String>, String, u32, Asked)> {
    let Some(bus) = PrivateBus::start() else {
        eprintln!("dbus-daemon not available; skipping");
        return None;
    };
    let asked = Asked::default();
    let _server = zbus::blocking::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .name(SYSTEMD_NAME)
        .unwrap()
        .serve_at("/org/freedesktop/systemd1", Manager { asked: asked.clone(), unknown })
        .unwrap()
        .build()
        .unwrap();
    let systemd =
        Systemd::connect(zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap()).unwrap();
    let mut child = Command::new("sleep").arg("5").spawn().unwrap();
    let scope = Scope::new(Kind::Game(5), "Five");
    let unit = scope.unit_name(child.id());
    let placed = systemd.place(&scope, &unit, child.id());
    child.kill().unwrap();
    child.wait().unwrap();
    Some((placed, unit, child.id(), asked))
}

fn keys(k: &[&str]) -> Vec<String> {
    k.iter().map(|k| k.to_string()).collect()
}

#[test]
fn the_user_manager_gets_the_child_by_its_pidfd() {
    let Some((placed, unit, pid, asked)) = place_with(&[]) else { return };
    assert!(placed.unwrap_err().contains("didn't move it"));
    let want = keys(&["Description", "PIDFDs", "OOMPolicy", "Slice", "CollectMode"]);
    assert_eq!(*asked.lock(), vec![(unit, "fail".to_string(), want, pid, true)]);
}

#[test]
fn a_user_manager_without_pidfds_still_keeps_the_scope_after_an_oom_kill() {
    let Some((placed, unit, pid, asked)) = place_with(&["PIDFDs"]) else { return };
    assert!(placed.unwrap_err().contains("didn't move it"));
    let asked = asked.lock();
    let tried: Vec<_> = asked.iter().map(|(u, _, k, p, ok)| (u == &unit, k.clone(), *p, *ok)).collect();
    assert_eq!(
        tried,
        vec![
            (true, keys(&["Description", "PIDFDs", "OOMPolicy", "Slice", "CollectMode"]), pid, false),
            (true, keys(&["Description", "PIDs", "OOMPolicy", "Slice", "CollectMode"]), pid, true),
        ]
    );
}

#[test]
fn the_oldest_user_managers_get_the_plainest_request() {
    let Some((placed, _, pid, asked)) = place_with(&["PIDFDs", "OOMPolicy"]) else { return };
    assert!(placed.unwrap_err().contains("didn't move it"));
    let asked = asked.lock();
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2].2, keys(&["Description", "PIDs", "Slice", "CollectMode"]));
    assert_eq!((asked[2].3, asked[2].4), (pid, true));
}

#[test]
fn a_user_manager_that_refuses_everything_leaves_the_program_as_before() {
    let Some((placed, _, _, asked)) = place_with(&["Description"]) else { return };
    let e = placed.unwrap_err();
    assert!(e.contains("Cannot set property Description"), "{e}");
    assert_eq!(asked.lock().len(), 3);
}
