//! Hiding Lodestar's own window to the system tray and bringing it back.
//!
//! "Hidden" means gone from the taskbar (and Alt+Tab), not just minimised. How depends on the
//! session, chosen once by [`platform`]:
//! * X11 (also Lodestar under XWayland): winit unmaps the window (`ViewportCommand::Visible`);
//!   showing maps it again and asks the window manager to activate it.
//! * KDE Plasma on Wayland: Wayland lets no program hide its own window from the taskbar, so a
//!   tiny KWin script (loaded over D-Bus like the one launcher hygiene uses, winhide_wayland.rs)
//!   sets `skipTaskbar` / `skipSwitcher` / `minimized` on the windows of Lodestar's pid; showing
//!   clears them and makes the window the active one.
//! * Other Wayland compositors: minimise (the window stays in the taskbar); showing can only ask
//!   for attention (winit can't un-minimise or focus a window there).
//!
//! eframe keeps running the app's `logic` while the window is hidden or minimised (a few times a
//! second), so the UI thread still sees tray and second-instance requests.
//!
//! Showing also raises and focuses: X11 additionally sends `_NET_ACTIVE_WINDOW` for our own
//! window as a pager would (window managers' focus-stealing prevention ignores winit's plain
//! focus request from a background program, e.g. when the Guide button summons Lodestar);
//! Hyprland / Sway are asked to focus our pid; other Wayland compositors only get a request
//! for attention.
//!
//! `activate_pids(p, pids, store_too, on_fail)` brings another program's window (the running
//! game, the in-game menu's Resume) to the front the same ways; `on_fail` runs when no route
//! worked. `show_all_pids(p, pids)` brings every window of `pids` (the player asked for them all).
//!
//! `--tray` starts hidden: `start_out_of_sight(p)` runs before the window first shows (else it
//! would show until Lodestar hides it in that first frame).
//! * X11: the window manager takes the window in minimised and out of the taskbar and pager;
//!   the next `show` undoes that first.
//! * KDE Plasma on Wayland: a KWin script hides the window (as `hide` does) the moment KWin
//!   adds it, before it is drawn; `show` clears that as always.
//! * Other Wayland compositors: nothing to do before; the first frame minimises it.
//!
//! CONTRACT: `platform(wayland, compositor) -> Platform` (pure); `hide(ctx, p)` / `show(ctx, p)`
//! / `watch_shown(ctx, p) -> Shown` / `activate_pids` never block the caller (KWin / X11 / tool
//! calls run on a short-lived thread), except `show` undoing `start_out_of_sight` on X11 (one
//! quick X round trip, which must be done before the window maps). `out_of_sight()`: whether
//! that is still to undo.

use crate::launch::winhide_wayland::{self, Compositor};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The window was kept out of sight before it first mapped, and not shown since (X11).
static OUT_OF_SIGHT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// X11 or XWayland: unmap / map.
    X11,
    /// KDE Plasma Wayland: a KWin script.
    Kwin,
    /// Another Wayland compositor: minimise only.
    Wayland,
}

/// How this session hides the window (`wayland`: winit runs on Wayland).
pub fn platform(wayland: bool, compositor: Compositor) -> Platform {
    match (wayland, compositor) {
        (false, _) => Platform::X11,
        (true, Compositor::Kwin) => Platform::Kwin,
        (true, _) => Platform::Wayland,
    }
}

impl Platform {
    /// This session's platform.
    pub fn detect() -> Platform {
        platform(crate::app::is_wayland(|k| std::env::var_os(k)), winhide_wayland::detect())
    }

    /// Hiding takes the window out of the taskbar (else it only minimises).
    pub fn hides_from_taskbar(self) -> bool {
        self != Platform::Wayland
    }
}

/// The KWin script that hides (`hide`) or shows the normal windows of `pid`. KWin 6
/// (`windowList`, `activeWindow`) and 5 (`clientList`, `activeClient`).
pub fn kwin_script(pid: u32, hide: bool) -> String {
    let body = if hide {
        "w.skipTaskbar = true;\n        w.skipSwitcher = true;\n        w.minimized = true;\n"
    } else {
        "w.minimized = false;\n        w.skipTaskbar = false;\n        w.skipSwitcher = false;\n        \
         if (workspace.windowList) {\n            workspace.activeWindow = w;\n        } else {\n            \
         workspace.activeClient = w;\n        }\n"
    };
    format!(
        "const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (const w of all) {{\n\
         \x20   if (w.pid === {pid} && w.normalWindow) {{\n\
         \x20       {body}\
         \x20   }}\n\
         }}\n"
    )
}

/// Hide the window (see the module docs).
pub fn hide(ctx: &egui::Context, p: Platform) {
    match p {
        Platform::X11 => ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false)),
        Platform::Kwin => {
            // Minimised at once by the compositor; out of the taskbar once the script ran (if it
            // can't run, the window just stays minimised).
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            kwin_async(false, ctx.clone());
        }
        Platform::Wayland => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
    }
}

/// The KWin script that hides the window of `pid` as soon as KWin adds it (or at once, when it
/// is there already), like [`kwin_script`] does: KWin 6 (`windowAdded`) and 5 (`clientAdded`).
pub fn kwin_arrival_script(pid: u32) -> String {
    format!(
        "const added = workspace.windowAdded || workspace.clientAdded;\n\
         function hide(w) {{\n\
         \x20   if (w.pid !== {pid} || !w.normalWindow) {{\n\
         \x20       return false;\n\
         \x20   }}\n\
         \x20   w.skipTaskbar = true;\n\
         \x20   w.skipSwitcher = true;\n\
         \x20   w.minimized = true;\n\
         \x20   return true;\n\
         }}\n\
         function onAdded(w) {{\n\
         \x20   if (hide(w)) {{\n\
         \x20       added.disconnect(onAdded);\n\
         \x20   }}\n\
         }}\n\
         let there = false;\n\
         const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (const w of all) {{\n\
         \x20   there = hide(w) || there;\n\
         }}\n\
         if (!there) {{\n\
         \x20   added.connect(onAdded);\n\
         }}\n"
    )
}

/// `--tray`, before the window first shows: keep it out of sight from the start (see the
/// module docs). Blocks for the X round trip or the KWin D-Bus calls (tens of ms).
pub fn start_out_of_sight(p: Platform) {
    if p == Platform::Kwin {
        // KWin unloads it a few seconds later; the window arrives well before.
        let ok = winhide_wayland::run_kwin_script("arrive-hidden", &kwin_arrival_script(std::process::id()));
        log::info!(
            "starting out of sight: KWin script {}",
            if ok { "loaded" } else { "refused (hidden in the first frame instead)" }
        );
        return;
    }
    if p != Platform::X11 {
        return;
    }
    match crate::launch::winhide::keep_out_of_sight(None, std::process::id(), true) {
        Ok(n) => {
            log::info!("starting out of sight: {n} window(s) taken in minimised, out of the taskbar");
            OUT_OF_SIGHT.store(n > 0, Ordering::SeqCst);
        }
        Err(e) => log::warn!("couldn't keep the window out of sight at the start: {e:#}"),
    }
}

/// The window is still kept out of sight from the start (X11).
pub fn out_of_sight() -> bool {
    OUT_OF_SIGHT.load(Ordering::SeqCst)
}

/// Show the window again and bring it to the front (see the module docs).
pub fn show(ctx: &egui::Context, p: Platform) {
    match p {
        Platform::X11 => {
            // Before it maps again: else the window manager would take it in minimised.
            if OUT_OF_SIGHT.swap(false, Ordering::SeqCst)
                && let Err(e) = crate::launch::winhide::keep_out_of_sight(None, std::process::id(), false)
            {
                log::warn!("couldn't undo keeping the window out of sight: {e:#}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            // Once mapped: ask the window manager as a pager would (beats focus-stealing
            // prevention for a program in the background).
            let me = std::process::id();
            spawn("x11-activate", move || {
                std::thread::sleep(std::time::Duration::from_millis(120));
                let _ = crate::launch::winhide::activate_window_of(None, &[me], false);
            });
        }
        Platform::Kwin => kwin_async(true, ctx.clone()),
        Platform::Wayland => {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            let me = std::process::id();
            let c = ctx.clone();
            spawn("wl-activate", move || {
                if winhide_wayland::activate(&[me], false).is_none() {
                    attention(&c);
                }
            });
        }
    }
    ctx.request_repaint();
}

/// Whether the main window, shown again, is on screen yet: dialog windows can't be made before
/// that (own_window.rs).
#[derive(Clone, Debug)]
pub struct Shown(Arc<AtomicBool>);

impl Shown {
    /// On screen already (nothing to wait for).
    pub fn now() -> Shown {
        Shown(Arc::new(AtomicBool::new(true)))
    }

    /// Not on screen yet; [`Shown::set`] says when it is.
    pub fn waiting() -> Shown {
        Shown(Arc::new(AtomicBool::new(false)))
    }

    pub fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// After [`show`]: when the main window is on screen. On X11 the window manager maps it when it
/// gets round to it, which can take a while on a busy system; a thread waits for the X server
/// to say so, then wakes the UI. Elsewhere there is nothing to wait for. When the X server
/// can't be asked, it counts as on screen.
pub fn watch_shown(ctx: &egui::Context, p: Platform) -> Shown {
    if p != Platform::X11 {
        return Shown::now();
    }
    let shown = Shown::waiting();
    let (flag, ctx) = (shown.clone(), ctx.clone());
    spawn("x11-shown", move || {
        let limit = std::time::Duration::from_secs(60);
        match crate::launch::winhide::wait_until_shown(None, std::process::id(), limit) {
            Ok(true) => flag.set(),
            Ok(false) => log::warn!("the window wasn't on screen a minute after it was shown"),
            Err(e) => {
                log::info!("can't tell when the window is on screen: {e:#}");
                flag.set();
            }
        }
        ctx.request_repaint();
    });
    shown
}

/// Bring the largest normal window of `pids` to the front (X11 / XWayland first, then the
/// compositor): never a store client's own unless `store_too` (a launch on its way: a store
/// client's sign-in or update is what it shows). `on_fail` runs (on that thread) when neither
/// found one.
pub fn activate_pids(p: Platform, pids: Vec<u32>, store_too: bool, on_fail: impl FnOnce() + Send + 'static) {
    spawn("activate-game", move || {
        let x11 = std::panic::catch_unwind(|| crate::launch::winhide::activate_window_of(None, &pids, store_too))
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);
        let ok = x11 || (p != Platform::X11 && winhide_wayland::activate(&pids, store_too).is_some());
        log::info!("activating the windows of {pids:?}: {}", if ok { "done" } else { "none found" });
        if !ok {
            on_fail();
        }
    });
}

/// Every normal window of `pids` to the front, the store client's too (the player asked for
/// them all): X11 / XWayland first, then the compositor. Blocks: call it off the UI thread.
pub fn show_all_pids(p: Platform, pids: Vec<u32>) {
    let x11 = std::panic::catch_unwind(|| crate::launch::winhide::show_windows_of(None, &pids))
        .ok()
        .and_then(Result::ok)
        .unwrap_or(0);
    let route = if x11 > 0 {
        Some("x11")
    } else if p != Platform::X11 {
        winhide_wayland::show_all(&pids)
    } else {
        None
    };
    log::info!("showing every window of {} processes: {}", pids.len(), route.unwrap_or("none found"));
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if std::thread::Builder::new().name(name.into()).spawn(f).is_err() {
        log::warn!("couldn't start a thread for {name}");
    }
}

fn attention(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
}

/// Run the KWin script on a thread of its own; showing falls back to asking for attention.
fn kwin_async(show: bool, ctx: egui::Context) {
    let script = kwin_script(std::process::id(), !show);
    let spawned = std::thread::Builder::new().name("kwin-window".into()).spawn(move || {
        let ok = winhide_wayland::run_kwin_script(if show { "show" } else { "hide" }, &script);
        if !ok {
            log::warn!("KWin script to {} the window failed", if show { "show" } else { "hide" });
            if show {
                attention(&ctx);
            }
        }
        ctx.request_repaint();
    });
    if spawned.is_err() {
        log::warn!("couldn't start a thread for the KWin script");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_choice() {
        for c in [Compositor::Kwin, Compositor::Hyprland, Compositor::Sway, Compositor::Other] {
            assert_eq!(platform(false, c), Platform::X11, "X11 / XWayland always unmaps");
        }
        assert_eq!(platform(true, Compositor::Kwin), Platform::Kwin);
        assert_eq!(platform(true, Compositor::Hyprland), Platform::Wayland);
        assert_eq!(platform(true, Compositor::Sway), Platform::Wayland);
        assert_eq!(platform(true, Compositor::Other), Platform::Wayland);
        assert!(Platform::X11.hides_from_taskbar() && Platform::Kwin.hides_from_taskbar());
        assert!(!Platform::Wayland.hides_from_taskbar());
    }

    #[test]
    fn kwin_scripts() {
        let h = kwin_script(4321, true);
        assert!(h.contains("w.pid === 4321 && w.normalWindow"), "{h}");
        assert!(
            h.contains("w.skipTaskbar = true")
                && h.contains("w.skipSwitcher = true")
                && h.contains("w.minimized = true")
        );
        assert!(!h.contains("activeWindow"));
        let s = kwin_script(4321, false);
        assert!(s.contains("w.skipTaskbar = false") && s.contains("w.minimized = false"));
        assert!(s.contains("workspace.activeWindow = w") && s.contains("workspace.activeClient = w"));
        let a = kwin_arrival_script(4321);
        assert!(a.contains("if (w.pid !== 4321 || !w.normalWindow)"), "{a}");
        assert!(
            a.contains("w.skipTaskbar = true")
                && a.contains("w.skipSwitcher = true")
                && a.contains("w.minimized = true")
        );
        assert!(a.contains("workspace.windowAdded || workspace.clientAdded"));
        assert!(a.contains("added.connect(onAdded)") && a.contains("added.disconnect(onAdded)"));
        // Balanced braces: a syntax error would make KWin refuse the whole script.
        for t in [&h, &s, &a] {
            assert_eq!(t.matches('{').count(), t.matches('}').count(), "{t}");
        }
    }
}
