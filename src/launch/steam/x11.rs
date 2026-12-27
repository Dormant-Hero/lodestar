//! Steam's harmless windows minimised as they open on an X11 display ([`super::windows::Rules`]),
//! wherever KWin's script (`super::quiet`) can't do it: other window managers, and XWayland under
//! other compositors. Woken by the X server's notices (the window manager's list of windows,
//! their titles and states), never by a timer.
//!
//! The window manager has already taken a window in when it says so, and minimises it only when
//! asked: the window can show for a moment. GNOME and the X11 window managers do minimise it.
//! Sway and Hyprland have no minimised windows and leave it where it is.

use super::quiet::Shared;
use super::windows::{Do, Kind, Rules};
use crate::launch::winhide::{self, Atoms};
use anyhow::Context as _;
use std::collections::HashSet;
use std::os::fd::{AsRawFd as _, RawFd};
use std::time::Instant;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window};

/// Follow the display's windows until `shared` says to stop; `wake` is readable when what
/// `shared` says changed.
pub(super) fn watch(display: Option<&str>, shared: &Shared, wake: RawFd) -> anyhow::Result<()> {
    let (conn, root, atoms) = winhide::open(display)?.context("no X display")?;
    let notices = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    conn.change_window_attributes(root, &notices)?.check()?;
    shared.works(true);
    let mut rules = Rules::default();
    let mut listed: HashSet<Window> = HashSet::new();
    let mut first = true;
    loop {
        // What is harmless now, before the windows are looked at.
        let Some(now) = shared.harmless() else { return Ok(()) };
        let acts = rules.set(now, Instant::now());
        act(&conn, root, &atoms, shared, acts, &mut rules)?;
        let list: HashSet<Window> = winhide::candidate_windows(&conn, root, &atoms)?.into_iter().collect();
        for w in listed.difference(&list) {
            rules.closed(*w);
            shared.back(&w.to_string());
        }
        for &w in &list {
            let new = !listed.contains(&w);
            if new {
                // Its later titles and states too (a window already gone: nothing to follow).
                conn.change_window_attributes(w, &notices)?.ignore_error();
            }
            if let Some(s) = winhide::steam_window(&conn, &atoms, w)? {
                // Those that were open before the launch are left to its hygiene; "Launching…" is
                // this launch's.
                let new = new && (!first || s.kind == Kind::Launching);
                let acts = rules.window(w, s.kind, s.minimised, new, Instant::now());
                act(&conn, root, &atoms, shared, acts, &mut rules)?;
            }
        }
        (listed, first) = (list, false);
        let acts = rules.due(Instant::now());
        act(&conn, root, &atoms, shared, acts, &mut rules)?;
        conn.flush()?;
        wait(&conn, &atoms, wake, rules.next())?;
    }
}

/// A change of property `atom` can matter: the list of windows, or a window's title, state or
/// class.
fn news_about(atoms: &Atoms, atom: Atom) -> bool {
    [atoms._NET_CLIENT_LIST, atoms._NET_WM_NAME, atoms.WM_STATE].contains(&atom)
        || [AtomEnum::WM_NAME, AtomEnum::WM_CLASS].iter().any(|a| u32::from(*a) == atom)
}

/// Until a title, a state or the list of windows changed, `wake` is readable, or `until`.
fn wait(conn: &impl WaitConn, atoms: &Atoms, wake: RawFd, until: Option<Instant>) -> anyhow::Result<()> {
    loop {
        let mut news = false;
        while let Some(e) = conn.poll_for_event()? {
            news |= matches!(e, Event::PropertyNotify(p) if news_about(atoms, p.atom));
        }
        let left = until.map(|t| t.saturating_duration_since(Instant::now()));
        if news || left.is_some_and(|l| l.is_zero()) {
            return Ok(());
        }
        let ms = left.map_or(-1, |l| i32::try_from(l.as_millis() + 1).unwrap_or(i32::MAX));
        let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = [fd(conn.fd()), fd(wake)];
        // SAFETY: two valid pollfds of descriptors that outlive the call.
        unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            anyhow::bail!("the X display closed");
        }
        if fds[1].revents != 0 {
            super::quiet::drain(wake);
            return Ok(());
        }
    }
}

trait WaitConn: Connection {
    fn fd(&self) -> RawFd;
}

impl WaitConn for x11rb::rust_connection::RustConnection {
    fn fd(&self) -> RawFd {
        self.stream().as_raw_fd()
    }
}

/// Do what `rules` decided, and note it.
fn act(
    conn: &impl Connection,
    root: Window,
    atoms: &Atoms,
    shared: &Shared,
    acts: Vec<Do>,
    rules: &mut Rules,
) -> anyhow::Result<()> {
    rules.notes().iter().for_each(|n| shared.note(n));
    for a in acts {
        match a {
            Do::Minimise(w) => {
                winhide::ask_iconify(conn, root, atoms, w)?;
                shared.hid(&w.to_string());
            }
            Do::Restore(w) => {
                conn.map_window(w)?;
                conn.flush()?;
                shared.back(&w.to_string());
            }
            Do::Back(w) => shared.back(&w.to_string()),
            Do::Opened => shared.opened(),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::logs::Tail;
    use super::super::quiet::Quiet;
    use super::*;
    use crate::launch::winhide::tests::{iconify_requests, window_with_pid, xvfb};
    use std::time::Duration;
    use x11rb::protocol::xproto::PropMode;
    use x11rb::wrapper::ConnectionExt as _;

    /// The test plays Steam and the window manager: only the harmless window is asked to go, as
    /// it is listed, and one the player brings back up ends the hiding.
    #[test]
    fn steams_windows_are_minimised_as_the_window_manager_lists_them() {
        let Some(x) = xvfb() else {
            eprintln!("Xvfb not available; skipping");
            return;
        };
        let (conn, root, atoms) = winhide::open(Some(&x.display)).unwrap().unwrap();
        let (obs, _, _) = winhide::open(Some(&x.display)).unwrap().unwrap();
        let mask = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        obs.change_window_attributes(root, &mask).unwrap().check().unwrap();
        let window = |class: &[u8], title: &str| {
            let w = window_with_pid(&conn, root, 4_000_031, &atoms);
            conn.change_property8(PropMode::REPLACE, w, AtomEnum::WM_CLASS, AtomEnum::STRING, class).unwrap();
            let t = title.as_bytes();
            conn.change_property8(PropMode::REPLACE, w, atoms._NET_WM_NAME, atoms.UTF8_STRING, t).unwrap();
            w
        };
        let list = |ws: &[Window]| {
            conn.change_property32(PropMode::REPLACE, root, atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, ws).unwrap();
            conn.flush().unwrap();
        };
        let state = |w: Window, s: u32| {
            conn.change_property32(PropMode::REPLACE, w, atoms.WM_STATE, atoms.WM_STATE, &[s, 0]).unwrap();
            conn.flush().unwrap();
        };
        const STEAM: &[u8] = b"steamwebhelper\0steam\0";
        let before = window(STEAM, "Friends List");
        list(&[before]);
        let display = x.display.clone();
        let q = Quiet::start_with(570, Tail::default(), Default::default(), move |shared, wake| {
            watch(Some(&display), shared, wake).unwrap();
        })
        .unwrap();
        while !q.works() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let requests = || iconify_requests(&obs, &atoms, Duration::from_millis(400));
        assert!(requests().is_empty(), "open before: left to the launch's own times");
        let sign_in = window(STEAM, "Sign in to Steam");
        let launching = window(STEAM, "Launching...");
        let other = window(b"game\0game\0", "Launching...");
        list(&[before, sign_in, launching, other]);
        assert_eq!(requests(), [launching]);
        assert_eq!(q.hid(), [launching.to_string()]);
        let short = window(STEAM, "Launching...");
        list(&[before, sign_in, launching, other, short]);
        assert_eq!(requests(), [short]);
        list(&[before, sign_in, launching, other]);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(q.hid(), [launching.to_string()], "a closed one isn't brought back");
        state(launching, 3);
        std::thread::sleep(Duration::from_millis(200));
        assert!(!q.opened());
        state(launching, 1);
        assert!(requests().is_empty());
        assert!(q.opened() && q.hid().is_empty(), "the player opened it");
        let later = window(STEAM, "Launching...");
        list(&[before, sign_in, launching, other, later]);
        assert!(requests().is_empty(), "nothing more is hidden");
        q.stop(super::super::quiet::Back::Nothing);
    }
}
