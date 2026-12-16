//! The KWin scripts that put windows on a screen (KDE Plasma 6, Wayland and X11 alike), loaded
//! over D-Bus the way launcher hygiene's are (`winhide_wayland::run_kwin_script`).
//!
//! Names used (KWin 6 scripting API): `workspace.windowList()`, `workspace.screens` (outputs,
//! `name` = connector), `workspace.sendClientToScreen(window, output)`, the `windowAdded`
//! signal; a window's `pid`, `normalWindow`, `caption` and `output`. Values from the config are
//! written into the scripts as JSON strings, so a name can't break out of its quotes.
//!
//! Screenshot runs and tests never run a script (`set_off`, `cfg(test)`): the session bus there
//! may be the real desktop's.

use std::sync::atomic::{AtomicBool, Ordering};

/// No KWin script runs in this process (screenshot runs).
static OFF: AtomicBool = AtomicBool::new(false);

pub fn set_off() {
    OFF.store(true, Ordering::SeqCst);
}

/// Scripts may run here.
pub fn allowed() -> bool {
    !cfg!(test) && !OFF.load(Ordering::SeqCst)
}

/// Run `script` once (it is unloaded a few seconds later), on a thread of its own.
pub fn run_soon(tag: &'static str, script: String) {
    if !allowed() {
        return;
    }
    let spawned = std::thread::Builder::new().name("kwin-screens".into()).spawn(move || {
        if !crate::launch::winhide_wayland::run_kwin_script(tag, &script) {
            log::warn!("KWin refused the {tag} script");
        }
    });
    if spawned.is_err() {
        log::warn!("couldn't start a thread for the {tag} script");
    }
}

/// `s` as a JavaScript string literal.
pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// The title of Lodestar's main window (main.rs), which tells it from its other windows.
pub const MAIN_TITLE: &str = "Lodestar";

/// Send Lodestar's main window (`pid`, titled [`MAIN_TITLE`]) to the screen `output`: at once
/// when it is there, else as soon as KWin adds it. A window already on that screen stays put.
pub fn place_script(pid: u32, output: &str) -> String {
    format!(
        "const me = {pid};\n\
         const target = {target};\n\
         function screen() {{\n\
         \x20   for (const o of workspace.screens) {{\n\
         \x20       if (o.name === target) {{\n\
         \x20           return o;\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   return null;\n\
         }}\n\
         function place(w) {{\n\
         \x20   if (w.pid !== me || !w.normalWindow || w.caption !== {title}) {{\n\
         \x20       return false;\n\
         \x20   }}\n\
         \x20   const o = screen();\n\
         \x20   if (o !== null && (w.output === null || w.output.name !== target)) {{\n\
         \x20       workspace.sendClientToScreen(w, o);\n\
         \x20   }}\n\
         \x20   return true;\n\
         }}\n\
         function onAdded(w) {{\n\
         \x20   if (place(w)) {{\n\
         \x20       workspace.windowAdded.disconnect(onAdded);\n\
         \x20   }}\n\
         }}\n\
         let there = false;\n\
         for (const w of workspace.windowList()) {{\n\
         \x20   there = place(w) || there;\n\
         }}\n\
         if (!there) {{\n\
         \x20   workspace.windowAdded.connect(onAdded);\n\
         }}\n",
        target = js_str(output),
        title = js_str(MAIN_TITLE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_script_names_the_window_and_screen() {
        let s = place_script(4321, "HDMI-A-1");
        assert!(s.contains("const me = 4321;"), "{s}");
        assert!(s.contains("const target = \"HDMI-A-1\";"), "{s}");
        assert!(s.contains("w.pid !== me || !w.normalWindow || w.caption !== \"Lodestar\""), "{s}");
        assert!(s.contains("workspace.sendClientToScreen(w, o)"), "{s}");
        assert!(s.contains("workspace.windowAdded.connect(onAdded)"), "{s}");
        assert_eq!(s.matches('{').count(), s.matches('}').count(), "{s}");
    }

    #[test]
    fn names_cant_break_out_of_their_quotes() {
        let s = place_script(1, "DP-1\"; workspace.activeWindow.closeWindow(); \"");
        assert!(s.contains(r#"const target = "DP-1\"; workspace.activeWindow.closeWindow(); \"";"#), "{s}");
        assert_eq!(js_str("a\nb\\"), r#""a\nb\\""#);
    }

    #[test]
    fn tests_never_run_a_script() {
        assert!(!allowed());
    }
}
