//! Minimising native Wayland windows (Heroic as a Wayland Electron app, Wine's Wayland driver …),
//! which X11 (winhide.rs) can't see. Wayland itself lets no program minimise another's windows,
//! so this asks the compositor through its own control interface:
//!
//! * KDE Plasma (KWin): a tiny KWin script loaded over D-Bus (`org.kde.KWin /Scripting`) that
//!   sets `minimized` on the windows of the given pids, then is unloaded again.
//! * Hyprland: `hyprctl dispatch movetoworkspacesilent special:lodestar,pid:N` (Hyprland has
//!   no minimise; the special workspace is its scratchpad).
//! * Sway: `swaymsg [pid=N] move scratchpad`.
//! * GNOME (Mutter) offers nothing for this: Wayland-native windows stay where they are there.
//!
//! The D-Bus calls go through `busctl` (systemd), else `gdbus`, else `qdbus6` / `qdbus`: whichever
//! the desktop has, no library needed. Pids: real ones (Wayland clients) and pid-namespace ones
//! (XWayland windows of containerised Wine carry those in `_NET_WM_PID`).
//!
//! CONTRACT: `minimise(pids) -> Option<&'static str>` — the route used (`"kwin"`, `"hyprland"`,
//! `"sway"`), None when no compositor route applies or it failed. `activate(pids)` the same way
//! brings the first normal window of `pids` to the front and focuses it (KWin: un-minimise +
//! `workspace.activeWindow`; Hyprland `focuswindow pid:N`; Sway `[pid=N] focus`). Never blocks
//! for long (each tool call is a short-lived process).

use std::process::{Command, Stdio};

fn has(program: &str) -> bool {
    crate::launch::find_in_path(program).is_some()
}

fn quiet(cmd: &mut Command) -> Option<std::process::Output> {
    cmd.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()
}

fn env_has(k: &str) -> bool {
    std::env::var_os(k).is_some_and(|v| !v.is_empty())
}

/// Which compositor runs this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compositor {
    Kwin,
    Hyprland,
    Sway,
    Other,
}

pub fn detect() -> Compositor {
    if env_has("HYPRLAND_INSTANCE_SIGNATURE") {
        return Compositor::Hyprland;
    }
    if env_has("SWAYSOCK") {
        return Compositor::Sway;
    }
    let desk = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
    if desk.split(':').any(|d| d == "kde") || std::env::var("KDE_FULL_SESSION").is_ok_and(|v| v == "true") {
        return Compositor::Kwin;
    }
    Compositor::Other
}

/// Minimise the windows of `pids` through the compositor (see the module docs).
pub fn minimise(pids: &[u32]) -> Option<&'static str> {
    if pids.is_empty() || !env_has("WAYLAND_DISPLAY") {
        return None;
    }
    match detect() {
        Compositor::Kwin => kwin(pids).then_some("kwin"),
        Compositor::Hyprland => hyprland(pids).then_some("hyprland"),
        Compositor::Sway => sway(pids).then_some("sway"),
        Compositor::Other => None,
    }
}

/// Bring the first normal window of `pids` to the front and focus it (see the module docs).
pub fn activate(pids: &[u32], store_too: bool) -> Option<&'static str> {
    if pids.is_empty() || !env_has("WAYLAND_DISPLAY") {
        return None;
    }
    match detect() {
        Compositor::Kwin => run_kwin_script("activate", &kwin_activate_script(pids, store_too)).then_some("kwin"),
        Compositor::Hyprland => has("hyprctl")
            .then(|| {
                pids.iter().any(|p| {
                    quiet(Command::new("hyprctl").args(hyprland_focus_args(*p)))
                        .is_some_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "ok")
                })
            })
            .filter(|ok| *ok)
            .map(|_| "hyprland"),
        Compositor::Sway => has("swaymsg")
            .then(|| {
                pids.iter()
                    .any(|p| quiet(Command::new("swaymsg").arg(sway_focus_arg(*p))).is_some_and(|o| o.status.success()))
            })
            .filter(|ok| *ok)
            .map(|_| "sway"),
        Compositor::Other => None,
    }
}

pub fn hyprland_focus_args(pid: u32) -> [String; 3] {
    ["dispatch".into(), "focuswindow".into(), format!("pid:{pid}")]
}

pub fn sway_focus_arg(pid: u32) -> String {
    format!("[pid={pid}] focus")
}

/// The largest normal window of `pids` un-minimised and given the focus, never a store client's
/// own ([`STORE_CLIENT_CLASSES`](crate::launch::winhide::STORE_CLIENT_CLASSES)) unless
/// `store_too`. With none, the
/// script throws: KWin unloads a script that threw as it started, which is how
/// [`run_kwin_script`] tells that none was found.
pub fn kwin_activate_script(pids: &[u32], store_too: bool) -> String {
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    let classes: &[&str] = if store_too { &[] } else { crate::launch::winhide::STORE_CLIENT_CLASSES };
    let store: Vec<String> = classes.iter().map(|c| format!("\"{c}\"")).collect();
    format!(
        "const pids = [{}];\n\
         const store = [{}];\n\
         const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         let best = null;\n\
         let most = -1;\n\
         for (const w of all) {{\n\
         \x20   if (pids.includes(w.pid) && w.normalWindow && !w.transient\n\
         \x20       && !store.includes(String(w.resourceClass).toLowerCase())) {{\n\
         \x20       const g = w.frameGeometry || w.geometry;\n\
         \x20       const area = g ? g.width * g.height : 0;\n\
         \x20       if (area > most) {{\n\
         \x20           most = area;\n\
         \x20           best = w;\n\
         \x20       }}\n\
         \x20   }}\n\
         }}\n\
         if (best) {{\n\
         \x20   best.minimized = false;\n\
         \x20   if (workspace.windowList) {{\n\
         \x20       workspace.activeWindow = best;\n\
         \x20   }} else {{\n\
         \x20       workspace.activeClient = best;\n\
         \x20   }}\n\
         }} else {{\n\
         \x20   throw new Error(\"none of the game's windows\");\n\
         }}\n",
        list.join(", "),
        store.join(", ")
    )
}

/// Every normal window of `pids` un-minimised and raised in KWin's order, the newest last (it
/// ends on top with the focus).
fn kwin_raise_script(pids: &[u32]) -> String {
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    format!(
        "const pids = [{}];\n\
         const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (const w of all) {{\n\
         \x20   if (pids.includes(w.pid) && w.normalWindow && !w.transient) {{\n\
         \x20       w.minimized = false;\n\
         \x20       if (workspace.windowList) {{\n\
         \x20           workspace.activeWindow = w;\n\
         \x20       }} else {{\n\
         \x20           workspace.activeClient = w;\n\
         \x20       }}\n\
         \x20   }}\n\
         }}\n",
        list.join(", ")
    )
}

/// Minimised windows of the Steam client's un-minimised, behind the window in front, which keeps
/// the focus: those with KWin's `ids`, and those titled one of `titles` (KWin doesn't give scripts
/// a window's X11 id).
fn kwin_restore_script(ids: &[String], titles: &[String]) -> String {
    let list = |l: &[String]| serde_json::to_string(l).unwrap_or_else(|_| "[]".into());
    format!(
        "const ids = {};\n\
         const titles = {};\n\
         const front = workspace.activeWindow;\n\
         for (const w of workspace.windowList()) {{\n\
         \x20   const title = String(w.caption).replace(/ <\\d+>\\u200e?$/, \"\");\n\
         \x20   const steams = /^steam(webhelper)?$/i.test(String(w.resourceClass)) && titles.includes(title);\n\
         \x20   if ((steams || ids.includes(String(w.internalId))) && w.minimized) {{\n\
         \x20       w.minimized = false;\n\
         \x20   }}\n\
         }}\n\
         if (front) {{\n\
         \x20   workspace.raiseWindow(front);\n\
         \x20   workspace.activeWindow = front;\n\
         }}\n",
        list(ids),
        list(titles)
    )
}

/// Bring those windows back up behind the window in front (KWin only).
pub(super) fn restore(ids: &[String], titles: &[String]) -> bool {
    if detect() != Compositor::Kwin {
        return false;
    }
    // Run by the time it is loaded; unloaded here, as Lodestar may be about to quit.
    let name = load_kwin_script("back", |_| kwin_restore_script(ids, titles));
    name.inspect(|n| unload_kwin_script(n)).is_some()
}

/// Bring every normal window of `pids` to the front through the compositor, the newest last
/// (KWin); Hyprland and Sway focus the first, as [`activate`].
pub fn show_all(pids: &[u32]) -> Option<&'static str> {
    if pids.is_empty() || !env_has("WAYLAND_DISPLAY") {
        return None;
    }
    match detect() {
        Compositor::Kwin => run_kwin_script("show", &kwin_raise_script(pids)).then_some("kwin"),
        _ => activate(pids, true),
    }
}

/// The KWin script: KWin 6 (`windowList`) and 5 (`clientList`); only normal, non-transient
/// windows (a WM minimises a window's dialogs with it; stray error dialogs stay visible).
pub fn kwin_script(pids: &[u32]) -> String {
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    format!(
        "const pids = [{}];\n\
         const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (const w of all) {{\n\
         \x20   if (pids.includes(w.pid) && w.normalWindow && !w.transient && !w.minimized) {{\n\
         \x20       w.minimized = true;\n\
         \x20   }}\n\
         }}\n",
        list.join(", ")
    )
}

/// How long one of the D-Bus tools may take. Their own limit is for KWin's answer; on a session
/// bus that takes the connection and never says a word they would wait for ever.
const TOOL_WITHIN: std::time::Duration = std::time::Duration::from_secs(6);

/// What `tool` printed, when it did its job in time (else it is ended).
fn answer(tool: Command, limit: std::time::Duration) -> Option<String> {
    let (status, out) = crate::limited::run(tool, &[], 64 * 1024, limit).ok()??;
    status.success().then(|| String::from_utf8_lossy(&out).into_owned())
}

/// One D-Bus method call on the session bus; returns its stdout. `args` are (D-Bus type, value).
fn dbus_call(dest: &str, path: &str, iface: &str, method: &str, args: &[(&str, &str)]) -> Option<String> {
    let tool = if has("busctl") {
        let sig: String = args.iter().map(|(t, _)| *t).collect();
        let mut c = Command::new("busctl");
        c.args(["--user", "--timeout=5", "call", dest, path, iface, method]);
        if !sig.is_empty() {
            c.arg(sig);
            c.args(args.iter().map(|(_, v)| *v));
        }
        c
    } else if has("gdbus") {
        let mut c = Command::new("gdbus");
        c.args(["call", "--session", "--timeout", "5", "--dest", dest, "--object-path", path, "--method"]);
        c.arg(format!("{iface}.{method}"));
        for (t, v) in args {
            // gdbus takes GVariant text: strings quoted, numbers bare.
            if *t == "s" {
                c.arg(format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'")));
            } else {
                c.arg(*v);
            }
        }
        c
    } else {
        let q = ["qdbus6", "qdbus"].into_iter().find(|q| has(q))?;
        let mut c = Command::new(q);
        c.args([dest, path, &format!("{iface}.{method}")]);
        c.args(args.iter().map(|(_, v)| *v));
        c
    };
    answer(tool, TOOL_WITHIN)
}

/// The script id in `loadScript`'s reply: busctl `i 3`, gdbus `(3,)`, qdbus `3`.
fn parse_id(reply: &str) -> Option<i64> {
    reply.split(|c: char| !(c.is_ascii_digit() || c == '-')).rfind(|w| !w.is_empty())?.parse().ok()
}

fn kwin(pids: &[u32]) -> bool {
    run_kwin_script("minimise", &kwin_script(pids))
}

/// Load `script` into KWin over D-Bus, run it, and unload it again a few seconds later. `tag`
/// names it (`lodestar-<tag>-<pid>-<n>`). False when KWin (or every D-Bus tool) is missing or
/// refused it. Blocks for the D-Bus calls (short-lived processes, tens of ms).
pub(crate) fn run_kwin_script(tag: &str, script: &str) -> bool {
    let Some((name, ran)) = load(tag, |_| script.to_string()) else { return false };
    // KWin reads and runs the file asynchronously: unload it a little later.
    let _ = std::thread::Builder::new().name("kwin-unload".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5));
        unload_kwin_script(&name);
    });
    ran
}

/// Load `script` into KWin and run it, and leave it loaded (its signal handlers keep working)
/// until [`unload_kwin_script`] with the name returned. Its file stays in Lodestar's cache
/// meanwhile, which is how [`unload_stale_kwin_scripts`] finds it after a crash. None when KWin
/// refused it or it threw as it started (nothing is left loaded then). `script` makes its text,
/// given that name.
pub(crate) fn load_kwin_script(tag: &str, script: impl FnOnce(&str) -> String) -> Option<String> {
    let (name, ran) = load(tag, script)?;
    if !ran {
        unload_kwin_script(&name);
        return None;
    }
    Some(name)
}

/// Unload a script `load_kwin_script` / `run_kwin_script` loaded, and remove its file.
pub(crate) fn unload_kwin_script(name: &str) {
    let _ = dbus_call("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", &[("s", name)]);
    let _ = std::fs::remove_file(kwin_dir().join(format!("{name}.js")));
}

/// Unload the scripts an earlier Lodestar left loaded when it ended without unloading them (a
/// crash): those whose files are still in the cache and whose process is gone.
pub(crate) fn unload_stale_kwin_scripts() {
    for name in stale_kwin_scripts(&kwin_dir(), std::path::Path::new("/proc")) {
        log::info!("unloading the KWin script {name} a Lodestar that ended left behind");
        unload_kwin_script(&name);
    }
}

/// The names of the scripts in `dir` (Lodestar's own, `lodestar-<tag>-<pid>-<n>.js`) whose
/// Lodestar is gone from `proc`, sorted. Other files and scripts of a running Lodestar are left.
fn stale_kwin_scripts(dir: &std::path::Path, proc: &std::path::Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".js").map(str::to_string))
        .filter(|name| script_pid(name).is_some_and(|pid| !proc.join(pid.to_string()).exists()))
        .collect();
    out.sort();
    out
}

/// The pid in a script name `lodestar-<tag>-<pid>-<n>` (the tag may hold dashes).
pub(crate) fn script_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("lodestar-")?;
    let mut parts = rest.rsplitn(3, '-');
    let _n: u32 = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    parts.next().filter(|tag| !tag.is_empty())?;
    Some(pid)
}

fn kwin_dir() -> std::path::PathBuf {
    crate::config::Paths::detect().cache_dir.join("kwin")
}

/// Write, load and run `script`: its name and whether it ran. None when it couldn't be loaded.
fn load(tag: &str, script: impl FnOnce(&str) -> String) -> Option<(String, bool)> {
    let dir = kwin_dir();
    std::fs::create_dir_all(&dir).ok()?;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("lodestar-{tag}-{}-{n}", std::process::id());
    let file = dir.join(format!("{name}.js"));
    std::fs::write(&file, script(&name)).ok()?;
    let path = file.to_string_lossy().into_owned();
    let id =
        dbus_call("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "loadScript", &[("s", &path), ("s", &name)])
            .and_then(|reply| parse_id(&reply))
            .filter(|id| *id >= 0);
    let Some(id) = id else {
        let _ = std::fs::remove_file(&file);
        return None;
    };
    // KWin 6 names script objects /Scripting/Script<id>; KWin 5 /<id>.
    let ran = dbus_call("org.kde.KWin", &format!("/Scripting/Script{id}"), "org.kde.kwin.Script", "run", &[]).is_some()
        || dbus_call("org.kde.KWin", &format!("/{id}"), "org.kde.kwin.Script", "run", &[]).is_some();
    // `run` answers success even when the script threw as it started (an older KWin without a
    // name it uses): KWin then deletes the script, so it is no longer loaded.
    let loaded = ran
        .then(|| dbus_call("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "isScriptLoaded", &[("s", &name)]))
        .flatten()
        .and_then(|reply| parse_bool(&reply));
    Some((name, still_loaded(ran, loaded)))
}

/// Whether a script that was `ran` is still loaded, by `isScriptLoaded`'s answer (None: no
/// answer, as from a KWin without the call: taken as loaded).
fn still_loaded(ran: bool, is_loaded: Option<bool>) -> bool {
    ran && is_loaded != Some(false)
}

/// A boolean D-Bus reply: busctl `b true`, gdbus `(true,)`, qdbus `true`.
fn parse_bool(reply: &str) -> Option<bool> {
    let words: Vec<&str> = reply.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).collect();
    match words.last() {
        Some(&"true") => Some(true),
        Some(&"false") => Some(false),
        _ => None,
    }
}

fn hyprland(pids: &[u32]) -> bool {
    if !has("hyprctl") {
        return false;
    }
    let mut any = false;
    for p in pids {
        let arg = format!("special:lodestar,pid:{p}");
        any |= quiet(Command::new("hyprctl").args(["dispatch", "movetoworkspacesilent", &arg]))
            .is_some_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "ok");
    }
    any
}

fn sway(pids: &[u32]) -> bool {
    if !has("swaymsg") {
        return false;
    }
    let mut any = false;
    for p in pids {
        any |= quiet(Command::new("swaymsg").arg(format!("[pid={p}] move scratchpad")))
            .is_some_and(|o| o.status.success());
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_and_reply_parsing() {
        let s = kwin_script(&[12, 345]);
        assert!(s.contains("const pids = [12, 345];"));
        assert!(s.contains("w.minimized = true"));
        assert_eq!(parse_id("i 3\n"), Some(3));
        assert_eq!(parse_id("(7,)\n"), Some(7));
        assert_eq!(parse_id("12\n"), Some(12));
        assert_eq!(parse_id("i -1"), Some(-1));
        assert_eq!(parse_id(""), None);
    }

    #[test]
    fn a_d_bus_tool_that_hangs_is_given_up() {
        let sh = |s: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", s]);
            c
        };
        let (short, long) = (std::time::Duration::from_millis(200), std::time::Duration::from_secs(20));
        assert_eq!(crate::test_support::within(10, move || answer(sh("exec sleep 60"), short)), None);
        assert_eq!(answer(sh("echo i 3"), long).as_deref(), Some("i 3\n"));
        assert_eq!(answer(sh("echo i 3; exit 1"), long), None);
    }

    #[test]
    fn a_script_that_threw_as_it_started_counts_as_refused() {
        // KWin answers `run` with success after a script threw at its start (on Plasma 5 the
        // screens script does: no `workspace.windowList` there) and deletes it.
        assert_eq!(parse_bool("b true\n"), Some(true));
        assert_eq!(parse_bool("b false\n"), Some(false));
        assert_eq!(parse_bool("(false,)\n"), Some(false));
        assert_eq!(parse_bool("true\n"), Some(true));
        assert_eq!(parse_bool(""), None);
        assert!(still_loaded(true, Some(true)));
        assert!(!still_loaded(true, Some(false)), "threw: gone");
        assert!(still_loaded(true, None), "no answer: as before");
        assert!(!still_loaded(false, None));
        assert!(!still_loaded(false, Some(true)));
    }

    #[test]
    fn a_crashed_lodestars_scripts_are_found_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let (kwin, proc) = (dir.path().join("kwin"), dir.path().join("proc"));
        std::fs::create_dir_all(proc.join("4321")).unwrap(); // a Lodestar still running
        std::fs::create_dir_all(&kwin).unwrap();
        for f in [
            "lodestar-screens-999999-3.js",       // its Lodestar crashed
            "lodestar-arrive-hidden-999999-0.js", // a one-off it never got to unload
            "lodestar-screens-4321-7.js",         // a running Lodestar's
            "lodestar-screens-x-1.js",            // not a name Lodestar gives
            "someone-elses-999999-1.js",
            "lodestar-screens-999999-4.txt",
        ] {
            std::fs::write(kwin.join(f), "").unwrap();
        }
        assert_eq!(stale_kwin_scripts(&kwin, &proc), ["lodestar-arrive-hidden-999999-0", "lodestar-screens-999999-3"]);
        assert!(stale_kwin_scripts(&dir.path().join("none"), &proc).is_empty(), "no folder: nothing");
    }

    #[test]
    fn script_names_give_their_pid() {
        assert_eq!(script_pid("lodestar-screens-4321-7"), Some(4321));
        assert_eq!(script_pid("lodestar-arrive-hidden-12-0"), Some(12));
        assert_eq!(script_pid("lodestar-4321-7"), None, "no tag");
        assert_eq!(script_pid("other-screens-4321-7"), None);
        assert_eq!(script_pid("lodestar-screens-x-7"), None);
    }

    #[test]
    fn activate_scripts_and_commands() {
        assert!(kwin_activate_script(&[42], true).contains("const store = [];"), "a launch on its way: Steam's too");
        let s = kwin_activate_script(&[42, 7], false);
        assert!(s.contains("const pids = [42, 7];"), "{s}");
        assert!(
            s.contains("best.minimized = false")
                && s.contains("workspace.activeWindow = best")
                && s.contains("workspace.activeClient = best")
        );
        assert!(s.contains("const store = [\"steam\", \"steamwebhelper\"];"), "never Steam's own: {s}");
        assert!(s.contains("area > most") && s.contains("best.minimized = false"), "only the largest: {s}");
        assert!(s.contains("throw new Error("), "none found is told: {s}");
        let all = kwin_raise_script(&[42, 7]);
        assert!(all.contains("w.minimized = false") && !all.contains("best"), "{all}");
        assert_eq!(all.matches('{').count(), all.matches('}').count(), "{all}");
        let back = kwin_restore_script(&["{a-b}".into()], &["Steam".into(), "a \"b\"".into()]);
        assert!(back.contains("const ids = [\"{a-b}\"];\nconst titles = [\"Steam\",\"a \\\"b\\\"\"];"), "{back}");
        assert!(
            back.contains(r"replace(/ <\d+>\u200e?$/") && back.contains("workspace.activeWindow = front"),
            "{back}"
        );
        assert_eq!(back.matches('{').count(), back.matches('}').count(), "{back}");
        assert_eq!(show_all(&[]), None);
        assert_eq!(s.matches('{').count(), s.matches('}').count(), "{s}");
        assert_eq!(hyprland_focus_args(42), ["dispatch", "focuswindow", "pid:42"]);
        assert_eq!(sway_focus_arg(42), "[pid=42] focus");
        assert_eq!(activate(&[], false), None);
    }
}
