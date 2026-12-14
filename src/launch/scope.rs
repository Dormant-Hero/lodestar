//! Every program Lodestar starts for the user (a game, a store client, a link's handler, an
//! emulator opened on its own, a web page's browser) runs in a systemd user scope of its own, as
//! a desktop's app launcher does: `app-lodestar-game-590-hollow-knight-12345.scope`, described as
//! "Hollow Knight, started by Lodestar" in `systemctl --user status` and the journal. What the
//! program uses and how it ends (its memory, a crash, an out-of-memory kill) is then its scope's,
//! never Lodestar's: when Lodestar runs as a unit itself (`app-lodestar@autostart.service` when
//! the desktop starts it at login), a game killed for using too much memory can't get that unit
//! stopped and Lodestar with it. Like a terminal's session, a scope keeps running when one of its
//! processes is killed for memory (`OOMPolicy=continue`): only that process goes, as before.
//!
//! The child is placed before it runs anything: between fork and exec it sends its pid and waits
//! (at most [`HOLD`]) until a helper thread has asked systemd for the scope
//! (`StartTransientUnit` on the session bus) and seen the child in it, so nothing the program
//! starts is left behind in Lodestar's unit. Nothing else changes: the process, its session, its
//! environment and its children are the same, so tracking through `/proc` works as before.
//! Where there is no systemd user manager (another init system, inside Flatpak or a container),
//! or `LODESTAR_NO_SCOPES` is set, programs start just as before, with one log line; a request
//! that fails starts that one program as before, with a warning.
//!
//! Either way the program starts without Lodestar's own environment variables
//! ([`super::strip_env_var`]), as it would from the desktop's launcher: above all without the
//! AppImage's `APPDIR`, by which the desktop's taskbar would show it as Lodestar.

use crate::model::GameId;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Longest a child waits to be placed before it runs anyway: two requests of at most
/// [`CALL_TIMEOUT`] and the wait of [`SEEN_WITHIN`] fit in it. systemd usually answers in a few
/// milliseconds.
const HOLD: Duration = Duration::from_secs(3);
/// Longest one systemd request may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(1);
/// Longest to wait for the child to show up in its scope once systemd took the request.
const SEEN_WITHIN: Duration = Duration::from_millis(500);

/// What a scope holds, for its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    /// A game started with Play.
    Game(GameId),
    /// A program opened on its own (an emulator, a firmware installer, a link in the browser).
    Open,
    /// A store action (opening a store client, an install or uninstall through it).
    Store,
    /// A store client started for a game, which outlives the game.
    Client,
}

/// The scope one program starts in.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    kind: Kind,
    /// What the user knows it as ("Hollow Knight", "RetroArch", "heroic").
    name: String,
}

/// One property of the scope, as systemd takes it.
#[derive(Debug, Clone, PartialEq)]
enum Prop {
    Str(String),
    Pids(Vec<u32>),
    /// Process fds (`pidfd_open`): systemd finds the process by them whatever pid namespace
    /// either side is in.
    PidFds(Vec<i32>),
}

/// The process going into the scope: by a pidfd (newer systemd), else by its pid.
#[derive(Debug, Clone, Copy)]
enum Target {
    PidFd(i32),
    Pid(u32),
}

impl Scope {
    pub(crate) fn new(kind: Kind, name: &str) -> Scope {
        Scope { kind, name: name.trim().to_string() }
    }

    /// `app-lodestar-<kind>[-<game id>][-<name>]-<pid>.scope`: the desktop convention for apps
    /// (`app-<launcher>-<app>-<random>.scope`), the pid keeping it unique.
    fn unit_name(&self, pid: u32) -> String {
        let mut parts = vec!["app-lodestar".to_string()];
        match self.kind {
            Kind::Game(id) => parts.extend(["game".to_string(), id.to_string()]),
            Kind::Open => parts.push("open".into()),
            Kind::Store => parts.push("store".into()),
            Kind::Client => parts.push("client".into()),
        }
        let slug = super::spawn::slug(&self.name);
        if !slug.is_empty() {
            parts.push(slug);
        }
        parts.push(pid.to_string());
        format!("{}.scope", parts.join("-"))
    }

    fn description(&self) -> String {
        let name = if self.name.is_empty() { "A program" } else { &self.name };
        format!("{name}, started by Lodestar")
    }

    /// The properties `StartTransientUnit` gets: the description, the process, the slice, and
    /// gone once it ended (also after it failed, so no failed unit is left behind). With
    /// `oom_policy`, one process killed for memory doesn't stop the others; a systemd too old
    /// for that property doesn't stop scopes on such a kill anyway.
    fn properties(&self, target: Target, slice: &str, oom_policy: bool) -> Vec<(&'static str, Prop)> {
        let mut props = vec![("Description", Prop::Str(self.description()))];
        props.push(match target {
            Target::PidFd(fd) => ("PIDFDs", Prop::PidFds(vec![fd])),
            Target::Pid(pid) => ("PIDs", Prop::Pids(vec![pid])),
        });
        if oom_policy {
            props.push(("OOMPolicy", Prop::Str("continue".into())));
        }
        props.push(("Slice", Prop::Str(slice.into())));
        props.push(("CollectMode", Prop::Str("inactive-or-failed".into())));
        props
    }
}

/// Puts a process into a new scope.
trait Placer: Send + Sync {
    fn place(&self, scope: &Scope, unit: &str, pid: u32) -> Result<(), String>;
}

/// Start `cmd` (spawned once: it is taken) in its own `scope`, without Lodestar's own variables;
/// like `cmd.spawn()` otherwise.
pub(crate) fn spawn(mut cmd: Command, scope: &Scope) -> std::io::Result<Child> {
    leave_ours_out(&mut cmd, std::env::vars_os().map(|(k, _)| k));
    match systemd() {
        Some(p) => spawn_placed(cmd, scope, p.clone(), HOLD),
        None => cmd.spawn(),
    }
}

/// Remove from `cmd` each of `vars` (Lodestar's environment) that is Lodestar's own, unless the
/// caller set it for the program (a game's tag, a helper's `LODESTAR_HOME`).
fn leave_ours_out(cmd: &mut Command, vars: impl Iterator<Item = std::ffi::OsString>) {
    let set: Vec<std::ffi::OsString> = cmd.get_envs().map(|(k, _)| k.to_owned()).collect();
    for k in vars {
        if k.to_str().is_some_and(super::strip_env_var) && !set.contains(&k) {
            cmd.env_remove(&k);
        }
    }
}

/// Connect to the user manager now, on a thread of its own, so the first Play doesn't wait for
/// it.
pub(crate) fn connect_early() {
    let _ = std::thread::Builder::new().name("launch-scope".into()).spawn(|| {
        systemd();
    });
}

/// [`spawn`] with `placer`, the child waiting at most `hold` for it.
fn spawn_placed(mut cmd: Command, scope: &Scope, placer: Arc<dyn Placer>, hold: Duration) -> std::io::Result<Child> {
    // One socket pair: the child sends its pid on its end and waits there for the go byte (or the
    // helper's end closing). Sockets, not pipes: a send to a side that stopped waiting fails with
    // EPIPE, never a SIGPIPE (MSG_NOSIGNAL).
    let (ours, theirs) = match UnixStream::pair() {
        Ok(p) => p,
        Err(e) => {
            log::warn!("{}: no scope of its own ({e})", scope.name);
            return cmd.spawn();
        }
    };
    let fds = [ours.as_raw_fd(), theirs.as_raw_fd()];
    let placed = scope.clone();
    // On its own thread, not waited for: a request that hangs keeps the child waiting only until
    // `hold` is up. It holds its end open until the child has sent its pid and is let go.
    let helper = std::thread::Builder::new().name("launch-scope".into()).spawn(move || {
        let mut b = [0u8; 4];
        // No pid: the child never got to run (spawn failed).
        if std::io::Read::read_exact(&mut &ours, &mut b).is_err() {
            return;
        }
        let pid = u32::from_ne_bytes(b);
        let unit = placed.unit_name(pid);
        match placer.place(&placed, &unit, pid) {
            Ok(()) => log::info!("{}: runs in {unit}", placed.name),
            Err(e) => log::warn!("{}: couldn't start it in a scope of its own, it runs as before ({e})", placed.name),
        }
        // MSG_NOSIGNAL: a `--play` run keeps SIGPIPE at its default, which would end it here.
        // SAFETY: plain syscall on our own open socket.
        unsafe { libc::send(ours.as_raw_fd(), [1u8].as_ptr().cast(), 1, libc::MSG_NOSIGNAL) };
    });
    if let Err(e) = helper {
        log::warn!("{}: no scope of its own ({e})", scope.name);
        return cmd.spawn();
    }
    let hold_ms = hold.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: only async-signal-safe calls on these two fds, both open at the fork: the parent
    // drops its end after spawn() returned, the helper keeps its end until the child is let go.
    unsafe {
        cmd.pre_exec(move || {
            wait_to_be_placed(fds, hold_ms);
            Ok(())
        });
    }
    let child = cmd.spawn();
    drop(theirs);
    child
}

/// In the child between fork and exec: send our pid, then wait (at most about `hold_ms`) until
/// the helper says go or closes its end.
fn wait_to_be_placed([ours, theirs]: [i32; 2], hold_ms: i32) {
    // SAFETY: close/getpid/send/poll/clock_gettime are async-signal-safe and touch no memory of the parent.
    unsafe {
        libc::close(ours);
        let pid = (libc::getpid() as u32).to_ne_bytes();
        let sent = libc::send(theirs, pid.as_ptr().cast(), pid.len(), libc::MSG_NOSIGNAL) == pid.len() as isize;
        if sent {
            let mut p = libc::pollfd { fd: theirs, events: libc::POLLIN, revents: 0 };
            let now_ms = || {
                let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
                libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t);
                t.tv_sec * 1000 + t.tv_nsec / 1_000_000
            };
            // A signal may cut the wait short: wait for the rest.
            let end = now_ms() + hold_ms as i64;
            loop {
                let left = (end - now_ms()).clamp(0, i32::MAX as i64) as i32;
                if libc::poll(&mut p, 1, left) >= 0 || *libc::__errno_location() != libc::EINTR || left == 0 {
                    break;
                }
            }
        }
        libc::close(theirs);
    }
}

/// Why programs don't get scopes here (None: they do, if the session bus has systemd).
#[derive(Debug, Default, Clone, Copy)]
struct Here {
    opted_out: bool,
    flatpak: bool,
    /// Process 1 in our pid namespace is systemd.
    systemd_pid1: bool,
}

impl Here {
    fn detect() -> Here {
        Here {
            opted_out: std::env::var_os("LODESTAR_NO_SCOPES").is_some_and(|v| !v.is_empty() && v != "0"),
            flatpak: Path::new("/.flatpak-info").exists(),
            systemd_pid1: std::fs::read_to_string("/proc/1/comm").is_ok_and(|c| c.trim() == "systemd"),
        }
    }

    fn skip(&self) -> Option<&'static str> {
        if self.opted_out {
            Some("LODESTAR_NO_SCOPES is set")
        } else if self.flatpak {
            Some("Lodestar runs inside Flatpak")
        } else if !self.systemd_pid1 {
            Some("systemd isn't the init system here, or Lodestar runs in a container")
        } else {
            None
        }
    }
}

/// The slice Lodestar itself is in under the user manager, for its programs to go in too
/// (`app.slice` when it is in none: started outside the user manager).
fn own_slice(cgroup: &str) -> String {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or_default();
    let below = path.split('/').skip_while(|p| !(p.starts_with("user@") && p.ends_with(".service")));
    below.filter(|p| p.ends_with(".slice")).last().unwrap_or("app.slice").to_string()
}

/// systemd's user manager on the session bus (None: programs start as before; said once).
fn systemd() -> Option<&'static Arc<dyn Placer>> {
    static SYSTEMD: OnceLock<Option<Arc<dyn Placer>>> = OnceLock::new();
    SYSTEMD
        .get_or_init(|| {
            let connected = match Here::detect().skip() {
                Some(why) => Err(why.to_string()),
                None => session_builder().and_then(Systemd::connect),
            };
            match connected {
                Ok(s) => Some(Arc::new(s) as Arc<dyn Placer>),
                Err(why) => {
                    log::info!("programs Lodestar starts get no scope of their own: {why}");
                    None
                }
            }
        })
        .as_ref()
}

#[cfg(not(test))]
fn session_builder() -> Result<zbus::blocking::connection::Builder<'static>, String> {
    zbus::blocking::connection::Builder::session().map_err(|e| format!("no session bus ({e})"))
}

/// Tests never ask the real user manager for scopes.
#[cfg(test)]
fn session_builder() -> Result<zbus::blocking::connection::Builder<'static>, String> {
    Err("tests never create real scopes".into())
}

struct Systemd {
    conn: zbus::blocking::Connection,
    slice: String,
}

const SYSTEMD_NAME: &str = "org.freedesktop.systemd1";

impl Systemd {
    fn connect(bus: zbus::blocking::connection::Builder<'static>) -> Result<Systemd, String> {
        let conn = bus.method_timeout(CALL_TIMEOUT).build().map_err(|e| format!("no session bus ({e})"))?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(|e| e.to_string())?;
        let name = zbus::names::BusName::try_from(SYSTEMD_NAME).map_err(|e| e.to_string())?;
        if !dbus.name_has_owner(name).unwrap_or(false) {
            return Err("no systemd user manager on the session bus".into());
        }
        let slice = own_slice(&std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default());
        Ok(Systemd { conn, slice })
    }

    /// Ask for `unit` holding `target`.
    fn request(&self, scope: &Scope, unit: &str, target: Target, oom_policy: bool) -> Result<(), Refusal> {
        use std::os::fd::BorrowedFd;
        use zbus::zvariant::{Fd, OwnedObjectPath, Value};
        let props = scope.properties(target, &self.slice, oom_policy);
        let props: Vec<(&str, Value)> = props
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Prop::Str(s) => Value::from(s.as_str()),
                    Prop::Pids(p) => Value::from(p.clone()),
                    // SAFETY: the pidfd stays open until this call returned (place() owns it).
                    Prop::PidFds(f) => Value::from(
                        f.iter().map(|&fd| Fd::from(unsafe { BorrowedFd::borrow_raw(fd) })).collect::<Vec<_>>(),
                    ),
                };
                (*k, v)
            })
            .collect();
        let aux: Vec<(&str, Vec<(&str, Value)>)> = Vec::new();
        let proxy = zbus::blocking::Proxy::new(
            &self.conn,
            SYSTEMD_NAME,
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
        )
        .map_err(Refusal::from)?;
        let _job: OwnedObjectPath =
            proxy.call("StartTransientUnit", &(unit, "fail", props, aux)).map_err(Refusal::from)?;
        Ok(())
    }
}

impl Placer for Systemd {
    fn place(&self, scope: &Scope, unit: &str, pid: u32) -> Result<(), String> {
        // SAFETY: plain syscall; the child is alive (it waits for us), so the pid is its own.
        let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        // SAFETY: a new fd of our own when not negative.
        let pidfd = (pidfd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(pidfd as i32) });
        // Older systemd versions take no pidfds, and older ones still no OOMPolicy for scopes:
        // each refusal tries the next, less exact request.
        let mut tries = vec![(Target::Pid(pid), true), (Target::Pid(pid), false)];
        if let Some(fd) = &pidfd {
            tries.insert(0, (Target::PidFd(fd.as_raw_fd()), true));
        }
        let mut refused = vec![];
        let asked = tries.into_iter().any(|(target, oom_policy)| match self.request(scope, unit, target, oom_policy) {
            Ok(()) => true,
            Err(Refusal::Refused(e)) => {
                refused.push(e);
                false
            }
            // A request that timed out may still be carried out: asking again would only clash,
            // so see whether it moves.
            Err(Refusal::NoAnswer(e)) => {
                log::debug!("{unit}: {e}");
                true
            }
        });
        if !asked {
            return Err(refused.join("; "));
        }
        // The job moves the child; wait until it has, so what the child starts lands there too.
        let t0 = Instant::now();
        let cgroup = Path::new("/proc").join(pid.to_string()).join("cgroup");
        while t0.elapsed() < SEEN_WITHIN {
            match std::fs::read_to_string(&cgroup) {
                Ok(c) if in_unit(&c, unit) => return Ok(()),
                Ok(_) => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => return Err(format!("it ended first ({e})")),
            }
        }
        Err(format!("systemd took the request but didn't move it within {SEEN_WITHIN:?}"))
    }
}

/// Why a request didn't go through.
#[derive(Debug)]
enum Refusal {
    /// systemd (or the bus) said no: a plainer request may do.
    Refused(String),
    /// No answer in time: systemd may still be doing it.
    NoAnswer(String),
}

impl From<zbus::Error> for Refusal {
    fn from(e: zbus::Error) -> Refusal {
        match &e {
            zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => {
                Refusal::NoAnswer(e.to_string())
            }
            _ => Refusal::Refused(e.to_string()),
        }
    }
}

/// `/proc/<pid>/cgroup` text says the process is in `unit`.
fn in_unit(cgroup: &str, unit: &str) -> bool {
    cgroup.lines().any(|l| l.rsplit('/').next() == Some(unit))
}

#[cfg(test)]
mod tests;
