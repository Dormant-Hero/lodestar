//! Every program Lodestar starts for the user (a game, a store client, a link's handler, an
//! emulator opened on its own, a web page's browser) runs in a systemd user scope of its own, as
//! a desktop's app launcher does: `app-lodestar-game-590-hollow-knight-12345.scope`, described as
//! "Hollow Knight, started by Lodestar" in `systemctl --user status` and the journal. What the
//! program uses and how it ends (its memory, a crash, an out-of-memory kill) is then its scope's,
//! never Lodestar's: when Lodestar runs as a unit itself (`app-lodestar@autostart.service` when
//! the desktop starts it at login), a game killed for using too much memory can't get that unit
//! stopped and Lodestar with it.
//!
//! The child is placed before it runs anything: between fork and exec it sends its pid and waits
//! (at most [`HOLD`]) until a helper thread has asked systemd for the scope
//! (`StartTransientUnit` on the session bus) and seen the child in it, so nothing the program
//! starts is left behind in Lodestar's unit. Nothing else changes: the process, its session, its
//! environment and its children are the same, so tracking through `/proc` works as before.
//! Where there is no systemd user manager (another init system, inside Flatpak or a container),
//! or `LODESTAR_NO_SCOPES` is set, programs start just as before, with one log line; a request
//! that fails starts that one program as before, with a warning.

use crate::model::GameId;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Longest a child waits to be placed before it runs anyway (systemd usually answers in a few
/// milliseconds; [`CALL_TIMEOUT`] + [`SEEN_WITHIN`] are well inside this).
const HOLD: Duration = Duration::from_secs(5);
/// Longest the systemd request may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest to wait for the child to show up in its scope once systemd took the request.
const SEEN_WITHIN: Duration = Duration::from_secs(1);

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
pub(crate) enum Prop {
    Str(String),
    Pids(Vec<u32>),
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

    /// The properties `StartTransientUnit` gets: the child, the description, the desktop's app
    /// slice, and gone once it ended (also after it failed, so an out-of-memory kill leaves no
    /// failed unit behind).
    fn properties(&self, pid: u32) -> Vec<(&'static str, Prop)> {
        vec![
            ("Description", Prop::Str(self.description())),
            ("PIDs", Prop::Pids(vec![pid])),
            ("Slice", Prop::Str("app.slice".into())),
            ("CollectMode", Prop::Str("inactive-or-failed".into())),
        ]
    }
}

/// Puts a process into a new scope.
trait Placer: Send + Sync {
    fn place(&self, unit: &str, props: &[(&'static str, Prop)], pid: u32) -> Result<(), String>;
}

/// Start `cmd` (spawned once: it is taken) in its own `scope`; like `cmd.spawn()` otherwise.
pub(crate) fn spawn(cmd: Command, scope: &Scope) -> std::io::Result<Child> {
    match systemd() {
        Some(p) => spawn_placed(cmd, scope, p.clone(), HOLD),
        None => {
            let mut cmd = cmd;
            cmd.spawn()
        }
    }
}

/// [`spawn`] with `placer`, the child waiting at most `hold` for it.
fn spawn_placed(mut cmd: Command, scope: &Scope, placer: Arc<dyn Placer>, hold: Duration) -> std::io::Result<Child> {
    let (Ok((pid_r, pid_w)), Ok((go_r, go_w))) = (std::io::pipe(), std::io::pipe()) else {
        return cmd.spawn();
    };
    let fds = [pid_r.as_raw_fd(), pid_w.as_raw_fd(), go_r.as_raw_fd(), go_w.as_raw_fd()];
    let scope = scope.clone();
    // On its own thread, not waited for: a request that hangs keeps the child waiting only until
    // `hold` is up. It holds its two ends open until the child has its pid sent and is let go.
    let helper = std::thread::Builder::new().name("launch-scope".into()).spawn(move || {
        let mut pid_r = pid_r;
        let mut b = [0u8; 4];
        // No pid: the child never got to run (spawn failed).
        if pid_r.read_exact(&mut b).is_err() {
            return;
        }
        let pid = u32::from_ne_bytes(b);
        let unit = scope.unit_name(pid);
        match placer.place(&unit, &scope.properties(pid), pid) {
            Ok(()) => log::info!("{}: runs in {unit}", scope.name),
            Err(e) => log::warn!("{}: couldn't start it in a scope of its own, it runs as before ({e})", scope.name),
        }
        // The child may have stopped waiting already (then this write fails, which is fine).
        let mut go_w = go_w;
        let _ = go_w.write_all(&[1]);
    });
    if helper.is_err() {
        return cmd.spawn();
    }
    let hold_ms = hold.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: only async-signal-safe calls on these four fds, all open at the fork: the parent
    // drops its two after spawn() returned, the helper keeps its two until the child is let go.
    unsafe {
        cmd.pre_exec(move || {
            wait_to_be_placed(fds, hold_ms);
            Ok(())
        });
    }
    let child = cmd.spawn();
    drop(pid_w);
    drop(go_r);
    child
}

/// In the child between fork and exec: send our pid, then wait (at most `hold_ms`) until the
/// helper says go or closes its end.
fn wait_to_be_placed([pid_r, pid_w, go_r, go_w]: [i32; 4], hold_ms: i32) {
    // SAFETY: close/getpid/write/poll are async-signal-safe and touch no memory of the parent.
    unsafe {
        libc::close(pid_r);
        libc::close(go_w);
        let pid = (libc::getpid() as u32).to_ne_bytes();
        let sent = libc::write(pid_w, pid.as_ptr().cast(), pid.len()) == pid.len() as isize;
        libc::close(pid_w);
        if sent {
            let mut p = libc::pollfd { fd: go_r, events: libc::POLLIN, revents: 0 };
            libc::poll(&mut p, 1, hold_ms);
        }
        libc::close(go_r);
    }
}

/// Why programs don't get scopes here (None: they do, if the session bus has systemd).
#[derive(Debug, Default, Clone, Copy)]
struct Here {
    opted_out: bool,
    flatpak: bool,
    /// Process 1 in our pid namespace is systemd: the user manager sees the same pids we do.
    systemd_pid1: bool,
}

impl Here {
    fn detect() -> Here {
        let root = Path::new("/");
        Here {
            opted_out: std::env::var_os("LODESTAR_NO_SCOPES").is_some_and(|v| !v.is_empty() && v != "0"),
            flatpak: root.join(".flatpak-info").exists(),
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

/// systemd's user manager on the session bus (None: programs start as before; said once).
fn systemd() -> Option<&'static Arc<dyn Placer>> {
    static SYSTEMD: OnceLock<Option<Arc<dyn Placer>>> = OnceLock::new();
    SYSTEMD
        .get_or_init(|| match Systemd::connect(Here::detect()) {
            Ok(s) => Some(Arc::new(s) as Arc<dyn Placer>),
            Err(why) => {
                log::info!("programs Lodestar starts get no scope of their own: {why}");
                None
            }
        })
        .as_ref()
}

struct Systemd {
    conn: zbus::blocking::Connection,
}

const SYSTEMD_NAME: &str = "org.freedesktop.systemd1";

impl Systemd {
    fn connect(here: Here) -> Result<Systemd, String> {
        if let Some(why) = here.skip() {
            return Err(why.into());
        }
        let conn =
            session_builder()?.method_timeout(CALL_TIMEOUT).build().map_err(|e| format!("no session bus ({e})"))?;
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(|e| e.to_string())?;
        let name = zbus::names::BusName::try_from(SYSTEMD_NAME).map_err(|e| e.to_string())?;
        if !dbus.name_has_owner(name).unwrap_or(false) {
            return Err("no systemd user manager on the session bus".into());
        }
        Ok(Systemd { conn })
    }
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

impl Placer for Systemd {
    fn place(&self, unit: &str, props: &[(&'static str, Prop)], pid: u32) -> Result<(), String> {
        use zbus::zvariant::{OwnedObjectPath, Value};
        let props: Vec<(&str, Value)> = props
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Prop::Str(s) => Value::from(s.as_str()),
                    Prop::Pids(p) => Value::from(p.clone()),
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
        .map_err(|e| e.to_string())?;
        let _job: OwnedObjectPath =
            proxy.call("StartTransientUnit", &(unit, "fail", props, aux)).map_err(|e| e.to_string())?;
        // The job moves the child; wait until it has, so what the child starts lands there too.
        let t0 = Instant::now();
        let cgroup = Path::new("/proc").join(pid.to_string()).join("cgroup");
        while t0.elapsed() < SEEN_WITHIN {
            match std::fs::read_to_string(&cgroup) {
                Ok(c) if in_unit(&c, unit) => return Ok(()),
                Ok(_) => std::thread::sleep(Duration::from_millis(2)),
                Err(_) => return Ok(()),
            }
        }
        Err(format!("systemd took the request but didn't move it within {SEEN_WITHIN:?}"))
    }
}

/// `/proc/<pid>/cgroup` text says the process is in `unit`.
fn in_unit(cgroup: &str, unit: &str) -> bool {
    cgroup.lines().any(|l| l.rsplit('/').next() == Some(unit))
}

#[cfg(test)]
mod tests;
