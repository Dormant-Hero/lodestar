//! Minimise (iconify) the X11 windows of given processes: how Lodestar keeps store clients out of
//! sight once the game they started runs.
//!
//! Wine clients (Battle.net, EA app, Ubisoft Connect …) run under XWayland even on a Wayland
//! desktop, and Wine's X11 driver sets `_NET_WM_PID` on every window to the owning process' pid.
//! So: list the managed top-level windows (`_NET_CLIENT_LIST`, else the root's children), keep
//! those whose `_NET_WM_PID` is one of the given pids, and ask the window manager to iconify each
//! one the ICCCM way (a `WM_CHANGE_STATE` ClientMessage with IconicState sent to the root window,
//! which every window manager honours). One short-lived connection per call, nothing polled.
//! Native Wayland windows (Heroic as a Wayland Electron app) aren't reachable this way; for them
//! this simply finds nothing.
//!
//! CONTRACT: `iconify_windows_of(display, pids) -> anyhow::Result<usize>` (windows asked to
//! iconify). `display` None = `$DISPLAY`; no display at all → Ok(0). Never panics without a WM.
//! `activate_window_of(display, pids, store_too) -> anyhow::Result<bool>`: ask the window manager
//! to bring the largest normal window of `pids` (never one of a store client's classes, Steam's,
//! unless `store_too`) to the front and focus it (`_NET_ACTIVE_WINDOW`, sent as
//! a pager would, which focus-stealing prevention lets through) — un-minimising it too.
//! `activate_store_app(display, pids)`: the same for a store app the player opens, never its tray icon.
//! `show_windows_of(display, pids) -> anyhow::Result<usize>`: the same for every normal window of
//! `pids`, the newest last (Steam's windows the player asked to see while a game starts).
//! `keep_out_of_sight(display, pid, on) -> anyhow::Result<usize>`: Lodestar's own window, before
//! it first maps, is taken in minimised and out of the taskbar (`--tray`); off undoes it.
//! `wait_until_shown(display, pid, limit) -> anyhow::Result<bool>`: blocks until a main window
//! of `pid` is on screen (true) or `limit` has passed (false), woken by the X server's notices;
//! Err without a display or such a window.

use super::steam::windows::Kind as SteamKind;
use anyhow::Context as _;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmHintsState};
use x11rb::protocol::xproto::{
    AtomEnum, CLIENT_MESSAGE_EVENT, ChangeWindowAttributesAux, ClientMessageData, ClientMessageEvent,
    ConnectionExt as _, EventMask, MapState, PropMode, Window,
};
use x11rb::wrapper::ConnectionExt as _;

x11rb::atom_manager! {
    pub(super) Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        WM_STATE,
        WM_CHANGE_STATE,
        _NET_WM_NAME,
        UTF8_STRING,
        _NET_ACTIVE_WINDOW,
        _NET_WM_STATE,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
    }
}

/// ICCCM WM_STATE / WM_CHANGE_STATE values.
const ICONIC_STATE: u32 = 3;

/// Ask the window manager to iconify every normal top-level window owned by one of `pids` that
/// isn't iconified already. Transient windows (dialogs of a main window) and non-normal window
/// types (splash, tooltip, dock …) are left alone: a WM minimises a main window's transients
/// with it, and a stray error dialog of its own should stay visible.
pub fn iconify_windows_of(display: Option<&str>, pids: &[u32]) -> anyhow::Result<usize> {
    if pids.is_empty() {
        return Ok(0);
    }
    let env_display = std::env::var("DISPLAY").ok();
    let Some(name) = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()) else {
        return Ok(0);
    };
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let want: HashSet<u32> = pids.iter().copied().collect();
    let mut sent = 0;
    for w in candidate_windows(&conn, root, &atoms)? {
        if !wants_iconify(&conn, w, &atoms, &want)? {
            continue;
        }
        ask_iconify(&conn, root, &atoms, w)?;
        sent += 1;
    }
    if sent > 0 {
        // A round trip so the requests are processed before the connection closes.
        conn.get_input_focus()?.reply()?;
    }
    Ok(sent)
}

/// `_NET_ACTIVE_WINDOW` source indication: a pager / taskbar (the user asked for it).
const SOURCE_PAGER: u32 = 2;

/// Ask the window manager to activate (raise, focus, un-minimise) the first normal top-level
/// window owned by one of `pids`. Ok(false): none found.
pub fn activate_window_of(display: Option<&str>, pids: &[u32], store_too: bool) -> anyhow::Result<bool> {
    Ok(activate_windows_of(display, pids, if store_too { Pick::Largest } else { Pick::LargestOwn })? > 0)
}

/// The same for a store app the player opens: its largest window that is in the taskbar. The
/// others are Wine's stand-ins for its tray icon, all there is while the app is in the tray.
pub fn activate_store_app(display: Option<&str>, pids: &[u32]) -> anyhow::Result<bool> {
    Ok(activate_windows_of(display, pids, Pick::LargestInTaskbar)? > 0)
}

/// Which windows of the pids [`activate_windows_of`] brings forward.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// All of them, in the window manager's order.
    All,
    /// The largest.
    Largest,
    /// The largest that isn't a store client's ([`STORE_CLIENT_CLASSES`]).
    LargestOwn,
    /// The largest that doesn't ask to be left out of the taskbar.
    LargestInTaskbar,
}

/// Bring every normal window of `pids` to the front, in the window manager's order (the newest
/// last, so it ends on top with the focus), un-minimising them: a store client's own windows
/// the player asked to see. Returns how many were asked to.
pub fn show_windows_of(display: Option<&str>, pids: &[u32]) -> anyhow::Result<usize> {
    activate_windows_of(display, pids, Pick::All)
}

fn activate_windows_of(display: Option<&str>, pids: &[u32], pick: Pick) -> anyhow::Result<usize> {
    if pids.is_empty() {
        return Ok(0);
    }
    let env_display = std::env::var("DISPLAY").ok();
    let Some(name) = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()) else {
        return Ok(0);
    };
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let want: HashSet<u32> = pids.iter().copied().collect();
    let activate = |w: Window| -> anyhow::Result<()> {
        let ev = ClientMessageEvent {
            response_type: CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: w,
            type_: atoms._NET_ACTIVE_WINDOW,
            data: ClientMessageData::from([SOURCE_PAGER, 0, 0, 0, 0]),
        };
        conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
        conn.get_input_focus()?.reply()?;
        Ok(())
    };
    let mut n = 0;
    // One window: the largest of them, never a store client's (a pid in a sandbox can be the same
    // number as one of the game's).
    let mut best: Option<(u64, Window)> = None;
    for w in candidate_windows(&conn, root, &atoms)? {
        if !is_main_window_of(&conn, w, &atoms, &want, true)? {
            continue;
        }
        if pick == Pick::All {
            activate(w)?;
            n += 1;
            continue;
        }
        if pick == Pick::LargestOwn && store_client_class(&conn, w)? {
            continue;
        }
        if pick == Pick::LargestInTaskbar {
            let state = conn.get_property(false, w, atoms._NET_WM_STATE, AtomEnum::ATOM, 0, 64)?.reply().ok();
            let mut state = state.iter().flat_map(|r| r.value32()).flatten();
            if state.any(|s| s == atoms._NET_WM_STATE_SKIP_TASKBAR) {
                continue;
            }
        }
        let area = conn.get_geometry(w)?.reply().map_or(0, |g| u64::from(g.width) * u64::from(g.height));
        if best.is_none_or(|(a, _)| area > a) {
            best = Some((area, w));
        }
    }
    if let Some((_, w)) = best {
        activate(w)?;
        n += 1;
    }
    Ok(n)
}

/// The window classes of store clients' own windows (Steam's library, store and pop-ups).
pub const STORE_CLIENT_CLASSES: &[&str] = &["steam", "steamwebhelper"];

/// `w`'s WM_CLASS is a store client's ([`STORE_CLIENT_CLASSES`]).
fn store_client_class(conn: &impl Connection, w: Window) -> anyhow::Result<bool> {
    let Ok(r) = conn.get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)?.reply() else {
        return Ok(false);
    };
    Ok(r.value
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .any(|p| STORE_CLIENT_CLASSES.iter().any(|c| c.as_bytes().eq_ignore_ascii_case(p))))
}

/// A normal window of the Steam client's own ([`STORE_CLIENT_CLASSES`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamWindow {
    pub id: Window,
    pub kind: SteamKind,
    pub title: String,
    pub minimised: bool,
}

/// `w` as a normal window of the Steam client's (None: another program's, a dialog, gone).
pub(super) fn steam_window(conn: &impl Connection, atoms: &Atoms, w: Window) -> anyhow::Result<Option<SteamWindow>> {
    if !store_client_class(conn, w)? {
        return Ok(None);
    }
    let prop32 = |prop: u32, ty: u32| -> anyhow::Result<Vec<u32>> {
        let r = conn.get_property(false, w, prop, ty, 0, 16)?.reply().ok();
        Ok(r.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default())
    };
    let types = prop32(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into())?;
    let transient = prop32(AtomEnum::WM_TRANSIENT_FOR.into(), AtomEnum::WINDOW.into())?.iter().any(|&t| t != 0);
    if transient || !(types.is_empty() || types.contains(&atoms._NET_WM_WINDOW_TYPE_NORMAL)) {
        return Ok(None);
    }
    let text = |prop: u32, ty: u32| -> anyhow::Result<String> {
        let r = conn.get_property(false, w, prop, ty, 0, 64)?.reply().ok();
        Ok(r.map(|r| String::from_utf8_lossy(&r.value).into_owned()).unwrap_or_default())
    };
    let mut title = text(atoms._NET_WM_NAME, atoms.UTF8_STRING)?;
    if title.is_empty() {
        title = text(AtomEnum::WM_NAME.into(), AtomEnum::ANY.into())?;
    }
    let minimised = prop32(atoms.WM_STATE, atoms.WM_STATE)?.first() == Some(&ICONIC_STATE);
    Ok(Some(SteamWindow { id: w, kind: super::steam::windows::kind(&title), title, minimised }))
}

/// Every managed normal window of the Steam client's (no display: none).
pub fn steam_windows(display: Option<&str>) -> anyhow::Result<Vec<SteamWindow>> {
    let Some((conn, root, atoms)) = open(display)? else { return Ok(vec![]) };
    let mut out = vec![];
    for w in candidate_windows(&conn, root, &atoms)? {
        out.extend(steam_window(&conn, &atoms, w)?);
    }
    Ok(out)
}

/// Ask the window manager to minimise exactly these windows.
pub fn iconify(display: Option<&str>, windows: &[Window]) -> anyhow::Result<()> {
    if let Some((conn, root, atoms)) = open(display)? {
        for &w in windows {
            ask_iconify(&conn, root, &atoms, w)?;
        }
        conn.get_input_focus()?.reply()?;
    }
    Ok(())
}

/// Bring exactly these minimised windows back up, as they would themselves (ICCCM: mapped again).
pub fn restore(display: Option<&str>, windows: &[Window]) -> anyhow::Result<()> {
    if let Some((conn, _, _)) = open(display)? {
        for &w in windows {
            conn.map_window(w)?;
        }
        conn.get_input_focus()?.reply()?;
    }
    Ok(())
}

/// A connection to `display` (None: `$DISPLAY`), its root window and the atoms; None without one.
pub(super) fn open(
    display: Option<&str>,
) -> anyhow::Result<Option<(x11rb::rust_connection::RustConnection, Window, Atoms)>> {
    let env_display = std::env::var("DISPLAY").ok();
    let Some(name) = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()) else {
        return Ok(None);
    };
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    Ok(Some((conn, root, atoms)))
}

/// Send the window manager the request to minimise `w`.
pub(super) fn ask_iconify(conn: &impl Connection, root: Window, atoms: &Atoms, w: Window) -> anyhow::Result<()> {
    let ev = ClientMessageEvent {
        response_type: CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: w,
        type_: atoms.WM_CHANGE_STATE,
        data: ClientMessageData::from([ICONIC_STATE, 0, 0, 0, 0]),
    };
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    conn.flush()?;
    Ok(())
}

/// `_NET_WM_STATE` client message actions.
const NET_WM_STATE_REMOVE: u32 = 0;

/// Before Lodestar's own window maps for the first time (`--tray`): the window manager is asked
/// to take it in minimised (ICCCM initial state Iconic) and out of the taskbar and pager, so it
/// never shows before Lodestar hides it. `on = false` undoes that before the window is shown:
/// initial state Normal, and the two states taken out of the property (a hidden, unmapped
/// window) and asked off from the window manager (a window it already manages). Returns how
/// many windows of `pid` were changed; no display at all → Ok(0).
pub fn keep_out_of_sight(display: Option<&str>, pid: u32, on: bool) -> anyhow::Result<usize> {
    let env_display = std::env::var("DISPLAY").ok();
    let Some(name) = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()) else {
        return Ok(0);
    };
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let skip = [atoms._NET_WM_STATE_SKIP_TASKBAR, atoms._NET_WM_STATE_SKIP_PAGER];
    let want = HashSet::from([pid]);
    let mut changed = 0;
    for w in own_windows(&conn, root, &atoms)? {
        if !is_main_window_of(&conn, w, &atoms, &want, true)? {
            continue;
        }
        let mut hints = WmHints::get(&conn, w)?.reply().ok().flatten().unwrap_or_default();
        hints.initial_state = Some(if on { WmHintsState::Iconic } else { WmHintsState::Normal });
        hints.set(&conn, w)?;
        let state = conn.get_property(false, w, atoms._NET_WM_STATE, AtomEnum::ATOM, 0, 64)?.reply().ok();
        let state: Vec<u32> = state.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default();
        let kept = state.iter().copied().filter(|a| !skip.contains(a));
        let new: Vec<u32> = if on { kept.chain(skip).collect() } else { kept.collect() };
        conn.change_property32(PropMode::REPLACE, w, atoms._NET_WM_STATE, AtomEnum::ATOM, &new)?;
        if !on {
            let ev = ClientMessageEvent {
                response_type: CLIENT_MESSAGE_EVENT,
                format: 32,
                sequence: 0,
                window: w,
                type_: atoms._NET_WM_STATE,
                data: ClientMessageData::from([NET_WM_STATE_REMOVE, skip[0], skip[1], SOURCE_PAGER, 0]),
            };
            conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
        }
        changed += 1;
    }
    // A round trip: done before the window is mapped.
    conn.get_input_focus()?.reply()?;
    Ok(changed)
}

/// Wait until a main window of `pid` is on screen (viewable: mapped, in a mapped frame), for up to
/// `limit`. Ok(true) once it is, Ok(false) if not by then. Woken by the X server's notices about
/// those windows, never by a timer.
pub fn wait_until_shown(display: Option<&str>, pid: u32, limit: Duration) -> anyhow::Result<bool> {
    use std::os::fd::AsRawFd as _;
    let env_display = std::env::var("DISPLAY").ok();
    let name = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()).context("no X display")?;
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let want = HashSet::from([pid]);
    let mut windows = vec![];
    for w in own_windows(&conn, root, &atoms)? {
        if is_main_window_of(&conn, w, &atoms, &want, true)? {
            windows.push(w);
        }
    }
    anyhow::ensure!(!windows.is_empty(), "no window of process {pid}");
    let notices =
        ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::VISIBILITY_CHANGE);
    for &w in &windows {
        conn.change_window_attributes(w, &notices)?;
    }
    let until = Instant::now() + limit;
    loop {
        // Looked at after asking for the notices, so one mapped in between still counts.
        for &w in &windows {
            if conn.get_window_attributes(w)?.reply().is_ok_and(|a| a.map_state == MapState::VIEWABLE) {
                return Ok(true);
            }
        }
        if conn.poll_for_event()?.is_some() {
            while conn.poll_for_event()?.is_some() {}
            continue;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        let mut fd = libc::pollfd { fd: conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one valid pollfd for the connection's open socket, which outlives the call.
        unsafe { libc::poll(&mut fd, 1, ms) };
    }
}

/// Every top-level window, managed or not: the window manager's client list, the root's
/// children (an unmapped window isn't in that list) and their children (a frame's client).
fn own_windows(conn: &impl Connection, root: Window, atoms: &Atoms) -> anyhow::Result<Vec<Window>> {
    let mut out: Vec<Window> = vec![];
    let list = conn.get_property(false, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, 0, 1 << 16)?.reply()?;
    out.extend(list.value32().into_iter().flatten());
    for child in conn.query_tree(root)?.reply()?.children {
        out.push(child);
        if let Ok(t) = conn.query_tree(child)?.reply() {
            out.extend(t.children);
        }
    }
    let mut seen = HashSet::new();
    out.retain(|w| seen.insert(*w));
    Ok(out)
}

/// Diagnostics (`lodestar --list-windows`): every managed window as
/// `window pid state transient types class title` (the class: WM_CLASS, its parts joined by `/`).
pub fn list_windows(display: Option<&str>) -> anyhow::Result<Vec<String>> {
    let env_display = std::env::var("DISPLAY").ok();
    let name = display.or(env_display.as_deref()).filter(|d| !d.trim().is_empty()).context("no X display")?;
    let (conn, screen) = x11rb::connect(Some(name)).with_context(|| format!("X display {name}"))?;
    let root = conn.setup().roots.get(screen).map(|s| s.root).context("no X screen")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let mut out = vec![];
    for w in candidate_windows(&conn, root, &atoms)? {
        let prop32 = |prop: u32, ty: u32| -> Option<Vec<u32>> {
            conn.get_property(false, w, prop, ty, 0, 16)
                .ok()?
                .reply()
                .ok()
                .and_then(|r| r.value32().map(|v| v.collect()))
        };
        let pid = prop32(atoms._NET_WM_PID, AtomEnum::CARDINAL.into()).and_then(|v| v.first().copied());
        let state = prop32(atoms.WM_STATE, atoms.WM_STATE).and_then(|v| v.first().copied());
        let transient = prop32(AtomEnum::WM_TRANSIENT_FOR.into(), AtomEnum::WINDOW.into())
            .is_some_and(|v| v.iter().any(|&t| t != 0));
        let types = prop32(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into()).unwrap_or_default();
        let type_names: Vec<String> = types
            .iter()
            .filter_map(|&a| {
                conn.get_atom_name(a).ok()?.reply().ok().map(|r| String::from_utf8_lossy(&r.name).into_owned())
            })
            .collect();
        let class = conn
            .get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| {
                r.value
                    .split(|b| *b == 0)
                    .filter(|p| !p.is_empty())
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .filter(|c| !c.is_empty())
            .unwrap_or("-".into());
        let title = conn
            .get_property(false, w, atoms._NET_WM_NAME, atoms.UTF8_STRING, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            .unwrap_or_default();
        out.push(format!(
            "0x{w:08x} pid={} state={} transient={transient} types={} class={} {title:?}",
            pid.map(|p| p.to_string()).unwrap_or("-".into()),
            state.map(|p| p.to_string()).unwrap_or("-".into()),
            type_names.join(","),
            class
        ));
    }
    Ok(out)
}

/// Managed top-level windows: `_NET_CLIENT_LIST` when the WM keeps one, else the root's mapped
/// children and their children (frames of a reparenting WM hold the client window inside).
pub(super) fn candidate_windows(conn: &impl Connection, root: Window, atoms: &Atoms) -> anyhow::Result<Vec<Window>> {
    let list = conn.get_property(false, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, 0, 1 << 16)?.reply()?;
    if let Some(v) = list.value32() {
        let v: Vec<Window> = v.collect();
        if !v.is_empty() {
            return Ok(v);
        }
    }
    let mut out = vec![];
    for child in conn.query_tree(root)?.reply()?.children {
        let viewable = conn.get_window_attributes(child)?.reply().is_ok_and(|a| a.map_state == MapState::VIEWABLE);
        if !viewable {
            continue;
        }
        out.push(child);
        if let Ok(t) = conn.query_tree(child)?.reply() {
            out.extend(t.children);
        }
    }
    Ok(out)
}

fn wants_iconify(conn: &impl Connection, w: Window, atoms: &Atoms, pids: &HashSet<u32>) -> anyhow::Result<bool> {
    is_main_window_of(conn, w, atoms, pids, false)
}

/// `w` is a normal, non-transient window of one of `pids` (`iconic_ok`: also when minimised).
fn is_main_window_of(
    conn: &impl Connection,
    w: Window,
    atoms: &Atoms,
    pids: &HashSet<u32>,
    iconic_ok: bool,
) -> anyhow::Result<bool> {
    // A window may vanish between listing and asking: that's a "no", not an error.
    let prop32 = |prop: u32, ty: u32| -> anyhow::Result<Option<Vec<u32>>> {
        Ok(conn.get_property(false, w, prop, ty, 0, 16)?.reply().ok().and_then(|r| r.value32().map(|v| v.collect())))
    };
    let pid = prop32(atoms._NET_WM_PID, AtomEnum::CARDINAL.into())?.and_then(|v| v.first().copied());
    if !pid.is_some_and(|p| pids.contains(&p)) {
        return Ok(false);
    }
    if !iconic_ok && prop32(atoms.WM_STATE, atoms.WM_STATE)?.and_then(|v| v.first().copied()) == Some(ICONIC_STATE) {
        return Ok(false);
    }
    if prop32(AtomEnum::WM_TRANSIENT_FOR.into(), AtomEnum::WINDOW.into())?.is_some_and(|v| v.iter().any(|&t| t != 0)) {
        return Ok(false);
    }
    let types = prop32(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into())?.unwrap_or_default();
    Ok(types.is_empty() || types.contains(&atoms._NET_WM_WINDOW_TYPE_NORMAL))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::io::Read;
    use std::os::fd::FromRawFd;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{ConfigureWindowAux, CreateWindowAux, WindowClass};
    use x11rb::rust_connection::RustConnection;

    /// A private Xvfb (no window manager) for one test; killed on drop.
    pub(in crate::launch) struct Xvfb {
        child: std::process::Child,
        pub(in crate::launch) display: String,
    }

    impl Drop for Xvfb {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    pub(in crate::launch) fn xvfb() -> Option<Xvfb> {
        crate::launch::find_in_path("Xvfb")?;
        let mut fds = [0; 2];
        // SAFETY: plain pipe(2); both ends are owned below.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return None;
        }
        let child = std::process::Command::new("Xvfb")
            .args(["-displayfd", &fds[1].to_string(), "-nolisten", "tcp", "-screen", "0", "320x240x24"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
        // SAFETY: fds come from pipe(2) above and are closed / owned exactly once.
        unsafe { libc::close(fds[1]) };
        let mut r = unsafe { std::fs::File::from_raw_fd(fds[0]) };
        let child = child?;
        let mut s = String::new();
        let mut buf = [0u8; 16];
        while !s.contains('\n') {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => s.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        let n = s.trim();
        if n.is_empty() {
            let mut c = child;
            let _ = c.kill();
            let _ = c.wait();
            return None;
        }
        Some(Xvfb { child, display: format!(":{n}") })
    }

    pub(in crate::launch) fn window_with_pid(conn: &RustConnection, root: Window, pid: u32, atoms: &Atoms) -> Window {
        let w = conn.generate_id().unwrap();
        conn.create_window(0, w, root, 0, 0, 50, 50, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        conn.change_property32(PropMode::REPLACE, w, atoms._NET_WM_PID, AtomEnum::CARDINAL, &[pid]).unwrap();
        conn.map_window(w).unwrap();
        conn.flush().unwrap();
        w
    }

    /// Iconify requests (window ids) the observer saw on the root window within `wait`.
    pub(in crate::launch) fn iconify_requests(obs: &RustConnection, atoms: &Atoms, wait: Duration) -> Vec<Window> {
        let t = Instant::now();
        let mut out = vec![];
        while t.elapsed() < wait {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e))
                    if e.type_ == atoms.WM_CHANGE_STATE && e.data.as_data32()[0] == ICONIC_STATE =>
                {
                    out.push(e.window)
                }
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        out
    }

    #[test]
    fn waits_until_the_window_is_shown_under_xvfb() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, screen) = x11rb::connect(Some(&x.display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let pid = 4_000_011;
        let w = window_with_pid(&conn, root, pid, &atoms);
        assert!(wait_until_shown(Some(&x.display), pid, Duration::ZERO).unwrap(), "shown already");
        assert!(wait_until_shown(Some(&x.display), 4_000_012, Duration::ZERO).is_err(), "no such window");
        conn.unmap_window(w).unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert!(!wait_until_shown(Some(&x.display), pid, Duration::from_millis(200)).unwrap(), "not shown in time");
        let display = x.display.clone();
        let t = Instant::now();
        let waiting = std::thread::spawn(move || wait_until_shown(Some(&display), pid, Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished(), "returned before the window was shown");
        conn.map_window(w).unwrap();
        conn.flush().unwrap();
        assert!(waiting.join().unwrap().unwrap());
        assert!(t.elapsed() < Duration::from_secs(5), "woken by the map, not the limit");
    }

    #[test]
    fn iconifies_windows_of_the_given_pids_under_xvfb() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, screen) = x11rb::connect(Some(&x.display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        // The observer plays the window manager's part: it listens on the root window.
        let (obs, _) = x11rb::connect(Some(&x.display)).unwrap();
        obs.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
        )
        .unwrap();
        obs.flush().unwrap();
        let client = window_with_pid(&conn, root, 4_000_001, &atoms);
        let game = window_with_pid(&conn, root, 4_000_002, &atoms);
        let dialog = window_with_pid(&conn, root, 4_000_001, &atoms);
        conn.change_property32(PropMode::REPLACE, dialog, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[client])
            .unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();

        // No WM, no _NET_CLIENT_LIST: the root's mapped children are looked at.
        assert_eq!(iconify_windows_of(Some(&x.display), &[4_000_001]).unwrap(), 1);
        assert_eq!(iconify_requests(&obs, &atoms, Duration::from_millis(400)), vec![client]);
        // Nobody acts on the request (no WM): nothing breaks, the window just stays.
        assert_eq!(iconify_windows_of(Some(&x.display), &[]).unwrap(), 0);
        assert_eq!(iconify_windows_of(Some(&x.display), &[12345]).unwrap(), 0);

        // With a WM's client list, only listed windows count; iconic ones are skipped.
        conn.change_property32(
            PropMode::REPLACE,
            root,
            atoms._NET_CLIENT_LIST,
            AtomEnum::WINDOW,
            &[game, client, dialog],
        )
        .unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert_eq!(iconify_windows_of(Some(&x.display), &[4_000_001, 4_000_002]).unwrap(), 2);
        let mut got = iconify_requests(&obs, &atoms, Duration::from_millis(400));
        got.sort();
        let mut want = vec![client, game];
        want.sort();
        assert_eq!(got, want);
        conn.change_property32(PropMode::REPLACE, client, atoms.WM_STATE, atoms.WM_STATE, &[ICONIC_STATE, 0]).unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert_eq!(iconify_windows_of(Some(&x.display), &[4_000_001]).unwrap(), 0, "already iconic");
    }

    #[test]
    fn activates_the_main_window_of_the_given_pids_under_xvfb() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, screen) = x11rb::connect(Some(&x.display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let (obs, _) = x11rb::connect(Some(&x.display)).unwrap();
        obs.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
        )
        .unwrap();
        obs.flush().unwrap();
        let other = window_with_pid(&conn, root, 4_000_011, &atoms);
        let game = window_with_pid(&conn, root, 4_000_012, &atoms);
        // Minimised games are brought back too.
        conn.change_property32(PropMode::REPLACE, game, atoms.WM_STATE, atoms.WM_STATE, &[ICONIC_STATE, 0]).unwrap();
        conn.change_property32(PropMode::REPLACE, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &[other, game])
            .unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert!(activate_window_of(Some(&x.display), &[4_000_012], false).unwrap());
        let t = Instant::now();
        let mut got = vec![];
        while t.elapsed() < Duration::from_millis(400) {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e)) if e.type_ == atoms._NET_ACTIVE_WINDOW => {
                    got.push((e.window, e.data.as_data32()[0]))
                }
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(got, vec![(game, SOURCE_PAGER)]);
        assert!(!activate_window_of(Some(&x.display), &[12345], false).unwrap());
        assert!(!activate_window_of(Some(&x.display), &[], false).unwrap());
        // Every window of the pids, in the window manager's order.
        assert_eq!(show_windows_of(Some(&x.display), &[4_000_011, 4_000_012]).unwrap(), 2);
        let t = Instant::now();
        let mut got = vec![];
        while t.elapsed() < Duration::from_millis(400) {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e)) if e.type_ == atoms._NET_ACTIVE_WINDOW => got.push(e.window),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(got, vec![other, game]);
        assert_eq!(show_windows_of(Some(&x.display), &[]).unwrap(), 0);
        // Several windows of the game's pids: its largest, never a Steam window (a pid in Steam's
        // sandbox can be the same number as one in the game's), even a larger one.
        let small = window_with_pid(&conn, root, 4_000_013, &atoms);
        let big = window_with_pid(&conn, root, 4_000_013, &atoms);
        conn.configure_window(big, &ConfigureWindowAux::new().width(640).height(360)).unwrap();
        let steam = window_with_pid(&conn, root, 4_000_013, &atoms);
        conn.configure_window(steam, &ConfigureWindowAux::new().width(1280).height(800)).unwrap();
        conn.change_property8(
            PropMode::REPLACE,
            steam,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"steamwebhelper\0steam\0",
        )
        .unwrap();
        conn.change_property32(PropMode::REPLACE, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &[steam, small, big])
            .unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert!(activate_window_of(Some(&x.display), &[4_000_013], false).unwrap());
        let t = Instant::now();
        let mut got = vec![];
        while t.elapsed() < Duration::from_millis(400) {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e)) if e.type_ == atoms._NET_ACTIVE_WINDOW => got.push(e.window),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(got, vec![big], "small {small}, steam {steam}");
        // The diagnostics name each window's class.
        let listed = list_windows(Some(&x.display)).unwrap();
        assert!(
            listed
                .iter()
                .any(|l| l.starts_with(&format!("0x{steam:08x} ")) && l.contains(" class=steamwebhelper/steam ")),
            "{listed:?}"
        );
        assert!(
            listed.iter().any(|l| l.starts_with(&format!("0x{big:08x} ")) && l.contains(" class=- ")),
            "{listed:?}"
        );
        // Only Steam's window there: none of the game's; a launch on its way takes it.
        conn.change_property32(PropMode::REPLACE, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &[steam]).unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        assert!(!activate_window_of(Some(&x.display), &[4_000_013], false).unwrap());
        assert!(activate_window_of(Some(&x.display), &[4_000_013], true).unwrap());
    }

    #[test]
    fn a_store_apps_tray_window_isnt_taken_for_the_app_under_xvfb() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, screen) = x11rb::connect(Some(&x.display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let (obs, _) = x11rb::connect(Some(&x.display)).unwrap();
        let notices = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        obs.change_window_attributes(root, &notices).unwrap();
        obs.flush().unwrap();
        // Larger than the app's window here: its size isn't what tells it apart.
        let tray = window_with_pid(&conn, root, 4_000_031, &atoms);
        conn.configure_window(tray, &ConfigureWindowAux::new().width(640).height(360)).unwrap();
        let skip = [atoms._NET_WM_STATE_SKIP_PAGER, atoms._NET_WM_STATE_SKIP_TASKBAR];
        conn.change_property32(PropMode::REPLACE, tray, atoms._NET_WM_STATE, AtomEnum::ATOM, &skip).unwrap();
        let managed = |all: &[Window]| {
            conn.change_property32(PropMode::REPLACE, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, all).unwrap();
            conn.get_input_focus().unwrap().reply().unwrap();
        };
        managed(&[tray]);
        assert!(!activate_store_app(Some(&x.display), &[4_000_031]).unwrap(), "it is in the tray");
        let app = window_with_pid(&conn, root, 4_000_031, &atoms);
        managed(&[app, tray]);
        assert!(activate_store_app(Some(&x.display), &[4_000_031]).unwrap());
        let t = Instant::now();
        let mut got = vec![];
        while t.elapsed() < Duration::from_millis(400) {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e)) if e.type_ == atoms._NET_ACTIVE_WINDOW => {
                    got.push((e.window, e.data.as_data32()[0]))
                }
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(got, vec![(app, SOURCE_PAGER)]);
    }

    #[test]
    fn keeps_its_own_window_out_of_sight_until_shown_under_xvfb() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, screen) = x11rb::connect(Some(&x.display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let (obs, _) = x11rb::connect(Some(&x.display)).unwrap();
        obs.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
        )
        .unwrap();
        obs.flush().unwrap();
        // Not mapped yet, as eframe creates it; already maximised (a state that must stay).
        let me = conn.generate_id().unwrap();
        conn.create_window(0, me, root, 0, 0, 50, 50, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new())
            .unwrap();
        conn.change_property32(PropMode::REPLACE, me, atoms._NET_WM_PID, AtomEnum::CARDINAL, &[4_000_021]).unwrap();
        let maxed = conn.intern_atom(false, b"_NET_WM_STATE_MAXIMIZED_VERT").unwrap().reply().unwrap().atom;
        conn.change_property32(PropMode::REPLACE, me, atoms._NET_WM_STATE, AtomEnum::ATOM, &[maxed]).unwrap();
        let input = WmHints { input: Some(true), ..WmHints::new() };
        input.set(&conn, me).unwrap();
        let other = window_with_pid(&conn, root, 4_000_022, &atoms);
        conn.get_input_focus().unwrap().reply().unwrap();
        let state = |w: Window| -> Vec<u32> {
            let r = conn.get_property(false, w, atoms._NET_WM_STATE, AtomEnum::ATOM, 0, 64).unwrap().reply().unwrap();
            r.value32().map(|v| v.collect()).unwrap_or_default()
        };
        let hints = |w: Window| WmHints::get(&conn, w).unwrap().reply().unwrap().unwrap_or_default();

        assert_eq!(keep_out_of_sight(Some(&x.display), 4_000_021, true).unwrap(), 1);
        assert!(matches!(hints(me).initial_state, Some(WmHintsState::Iconic)));
        assert_eq!(hints(me).input, Some(true), "winit's own hints kept");
        let skip = [atoms._NET_WM_STATE_SKIP_TASKBAR, atoms._NET_WM_STATE_SKIP_PAGER];
        assert_eq!(state(me), vec![maxed, skip[0], skip[1]]);
        assert_eq!(keep_out_of_sight(Some(&x.display), 4_000_021, true).unwrap(), 1);
        assert_eq!(state(me), vec![maxed, skip[0], skip[1]], "not added twice");
        assert!(state(other).is_empty() && hints(other).initial_state.is_none(), "other programs' windows untouched");

        // Shown: back to normal, and the window manager is asked to drop the two states too.
        while obs.poll_for_event().unwrap().is_some() {}
        assert_eq!(keep_out_of_sight(Some(&x.display), 4_000_021, false).unwrap(), 1);
        assert!(matches!(hints(me).initial_state, Some(WmHintsState::Normal)));
        assert_eq!(state(me), vec![maxed]);
        let t = Instant::now();
        let mut asked = vec![];
        while t.elapsed() < Duration::from_millis(400) {
            match obs.poll_for_event().unwrap() {
                Some(Event::ClientMessage(e)) if e.type_ == atoms._NET_WM_STATE => {
                    asked.push((e.window, e.data.as_data32()[..3].to_vec()))
                }
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert_eq!(asked, vec![(me, vec![NET_WM_STATE_REMOVE, skip[0], skip[1]])]);
        assert_eq!(keep_out_of_sight(Some(""), 4_000_021, true).unwrap(), 0, "no display");
    }

    #[test]
    fn no_display_is_a_no_op() {
        assert_eq!(iconify_windows_of(Some(""), &[1]).unwrap(), 0);
        // A display that isn't there: an error to log, never a panic.
        assert!(iconify_windows_of(Some(":597"), &[1]).is_err());
    }
}
