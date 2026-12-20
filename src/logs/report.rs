//! "Save logs…": one plain-text file a user can attach to a GitHub issue or a Discord message.
//!
//! In it: a header saying what it holds and what was left out; the system (Lodestar's version
//! and install, distro, desktop, session, CPU, memory, GPUs, screens, Proton builds, tools);
//! the library (games per source, add-ons); the settings that differ from the defaults; Lodestar's
//! log of its last starts; the end of the latest game's launch log.
//!
//! Privacy: everything passes [`Masker`] (mask.rs). Never read for it: the keyring, the keys
//! file, store login files, cookies, any process's environment (only the few variables named
//! here, by name). config.toml isn't copied: the settings come from [`Config`], which never holds
//! a key once serialized, and only true / false, numbers, folders and single words are shown
//! (see [`settings_lines`]).

use super::mask::Masker;
use crate::config::Config;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The most of Lodestar's own log the report takes (the newest lines).
const LOG_BUDGET: usize = 2_500_000;
/// Lines from the end of the latest game's log.
const GAME_LINES: usize = 300;
/// A game log line longer than this is cut.
const LINE_MAX: usize = 2000;
/// At most this many changed settings.
const SETTINGS_MAX: usize = 400;

/// Said before saving, and at the top of the file.
pub const WHAT_IS_IN_IT: &str = "Your system (Linux, desktop, graphics card, screens), the settings you changed, \
Lodestar's log of its last 3 starts and the end of the last game's log.";
pub const WHAT_IS_LEFT_OUT: &str = "Keys, tokens and passwords are replaced by ***, your home folder by ~, your \
user and computer names by <user> and <host>, and the account names Lodestar knows and e-mail addresses are \
hidden. Your keyring, store logins and cookies are never read. Games and add-ons write their own lines too: have a \
look before you share it.";

/// Both in one short sentence (controller mode's help panel).
pub const WHAT_IN_SHORT: &str =
    "Your system, the settings you changed and Lodestar's logs, with keys, passwords and personal details hidden.";

/// What the report is made of, gathered on the UI thread (the rest is read by [`save`]).
#[derive(Clone)]
pub struct Input {
    pub config: Config,
    /// Every key, token and password Lodestar holds now.
    pub secrets: Vec<String>,
    pub mode: &'static str,
    pub desktop_theme: String,
    pub controller_theme: String,
    /// Games per source key.
    pub counts: Vec<(String, usize)>,
    /// "id version (on|off)".
    pub addons: Vec<String>,
    /// Where lodestar.log and the game logs are.
    pub logs_dir: PathBuf,
    pub home: Option<PathBuf>,
    pub now: i64,
    pub offset: i64,
    /// Steam's login name from Lodestar's environment (`SteamUser`, `SteamAppUser`), if set.
    pub env_accounts: std::collections::BTreeMap<String, String>,
}

/// What [`System::probe`] found, as label / value lines.
#[derive(Clone, Debug, Default)]
pub struct System {
    pub lines: Vec<(String, String)>,
    pub user: Option<String>,
    pub host: Option<String>,
    /// Steam account ids on this machine (the folder names in `userdata`, and as SteamID64):
    /// a profile can be looked up from them, so they are masked.
    pub accounts: Vec<String>,
}

/// The report's file name: `lodestar-logs-2026-12-17-1530.txt` (local time).
pub fn file_name(now: i64, offset: i64) -> String {
    let s = super::stamp(now * 1000, offset);
    let (date, time) = s.split_once(' ').unwrap_or((&s, ""));
    format!("lodestar-logs-{date}-{}.txt", time.get(..5).unwrap_or("").replace(':', ""))
}

/// Make the report and write it to `dest`. Blocking: run it off the UI thread.
pub fn save(input: &Input, dest: &Path) -> Result<PathBuf, String> {
    let sys = System::probe(&input.config);
    let m = masker(input, &sys);
    let text = build(input, &sys, &m);
    std::fs::write(dest, text)
        .map_err(|e| format!("Couldn't save the logs to {}: {e}", m.mask(&dest.display().to_string())))?;
    log::info!("logs report saved to {}", dest.display());
    Ok(dest.to_path_buf())
}

/// Where the controller saves it (no file dialog there): Downloads, else home.
pub fn default_dir(home: Option<&Path>) -> Option<PathBuf> {
    dirs::download_dir().filter(|d| d.is_dir()).or_else(|| home.filter(|h| h.is_dir()).map(Path::to_path_buf))
}

/// The masker for `input` on this machine.
pub fn masker(input: &Input, sys: &System) -> Masker {
    let c = &input.config;
    let mut named: Vec<(String, &str)> = Vec::new();
    named.push((c.achievements.ra_username.clone(), "<ra-user>"));
    // The RetroAchievements account id, which requests send as `u=` once it is known.
    if let Some(id) = &c.achievements.ra_ulid {
        named.push((id.clone(), "<ra-user>"));
    }
    let url = c.romm.url.trim().trim_end_matches('/');
    if !url.is_empty() {
        named.push((url.to_string(), "<romm-server>"));
        let host = url.split_once("://").map_or(url, |(_, r)| r);
        let host = host.split(['/', '?', '#']).next().unwrap_or("");
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        named.push((host.to_string(), "<romm-server>"));
        named.push((host.split(':').next().unwrap_or("").to_string(), "<romm-server>"));
    }
    // Add-on settings: text the user typed for an add-on (a name, an address, an id) that the
    // add-on didn't mark secret. A setting named like an account or a place always; any other
    // only when it reads like a name or an address (a digit, a capital inside, `.`, `@`, `:`, `/`
    // or a space), so `steam` or `english` don't turn every such word in the file into a
    // placeholder. Numbers of 5 digits or more (an account id, a PIN) too.
    for values in c.addons.settings.values() {
        for (k, v) in values {
            let v = v.trim();
            let digits = v.bytes().all(|c| c.is_ascii_digit());
            let mask = if digits {
                v.len() >= 5
            } else if matches!(v, "true" | "false") || v.parse::<f64>().is_ok() {
                false
            } else if personal(k) || crate::secrets::looks_like_a_credential(k) {
                true
            } else {
                v.len() >= 4
                    && (v.bytes().any(|c| c.is_ascii_digit() || b".@:/ ".contains(&c))
                        || v.bytes().skip(1).any(|c| c.is_ascii_uppercase()))
            };
            if mask {
                named.push((v.to_string(), "<addon-setting>"));
            }
        }
    }
    // Steam's login name, set for Lodestar when Steam started it (game mode, a shortcut).
    for var in ["SteamUser", "SteamAppUser"] {
        if let Some(v) = input.env_accounts.get(var) {
            named.push((v.clone(), "<steam-account>"));
        }
    }
    named.extend(sys.accounts.iter().map(|a| (a.clone(), "<steam-account>")));
    Masker::new(&input.secrets, input.home.as_deref(), sys.user.as_deref(), sys.host.as_deref(), &named)
}

/// The whole report: its header, then everything else masked.
pub fn build(input: &Input, sys: &System, m: &Masker) -> String {
    let mut head = String::new();
    let made = super::stamp(input.now * 1000, input.offset);
    let _ = writeln!(head, "Lodestar logs report");
    let _ = writeln!(head, "====================");
    let _ = writeln!(head, "Made {} by Lodestar {}.", made.get(..16).unwrap_or(&made), env!("CARGO_PKG_VERSION"));
    let _ = writeln!(head, "In it: {WHAT_IS_IN_IT}");
    let _ = writeln!(head, "Left out: {WHAT_IS_LEFT_OUT}");
    let detailed = if input.config.troubleshooting.detailed_on(input.now) { "on" } else { "off" };
    let _ = writeln!(head, "Detailed logging: {detailed}.");
    let mut out = String::new();

    section(&mut out, "System");
    let mut lines = sys.lines.clone();
    lines.push(("Mode".into(), input.mode.into()));
    lines.push(("Desktop theme".into(), input.desktop_theme.clone()));
    lines.push(("Controller theme".into(), input.controller_theme.clone()));
    table(&mut out, &lines);

    section(&mut out, "Library");
    let total: usize = input.counts.iter().map(|(_, n)| n).sum();
    let mut lib: Vec<(String, String)> = vec![("Games".into(), total.to_string())];
    lib.extend(input.counts.iter().map(|(k, n)| (format!("  {k}"), n.to_string())));
    let addons = if input.addons.is_empty() { "none".to_string() } else { input.addons.join(", ") };
    lib.push(("Add-ons".into(), addons));
    let emus: Vec<String> = input.config.emulation.emulators.keys().map(|k| key_word(k)).collect();
    lib.push(("Emulators set up".into(), if emus.is_empty() { "none".into() } else { emus.join(", ") }));
    table(&mut out, &lib);

    section(&mut out, "Settings changed from the defaults");
    let settings = settings_lines(&input.config);
    if settings.is_empty() {
        out.push_str("none\n");
    }
    for l in settings {
        out.push_str(&l);
        out.push('\n');
    }

    section(&mut out, "Lodestar's log");
    let files = super::files(&input.logs_dir);
    if files.is_empty() {
        out.push_str("No log yet.\n");
    }
    let mut budget = LOG_BUDGET;
    let mut parts: Vec<String> = Vec::new();
    for (i, f) in files.iter().rev().enumerate() {
        let text = read_lossy(f);
        let when = match i {
            0 => "this start".to_string(),
            1 => "the start before".to_string(),
            n => format!("{n} starts ago"),
        };
        let (kept, cut) = tail_bytes(&text, budget);
        budget -= kept.len();
        let mut part = format!("----- {when} ({}) -----\n", f.file_name().and_then(|n| n.to_str()).unwrap_or(""));
        if cut > 0 {
            let _ = writeln!(part, "(… {cut} earlier lines left out)");
        }
        part.push_str(kept);
        if !kept.ends_with('\n') {
            part.push('\n');
        }
        parts.push(part);
        if budget == 0 {
            break;
        }
    }
    for p in parts.iter().rev() {
        out.push_str(p);
    }

    match latest_game_log(&input.logs_dir) {
        Some(f) => {
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            section(&mut out, &format!("The last game's log ({name})"));
            let text = read_lossy(&f);
            let lines: Vec<&str> = text.lines().collect();
            let from = lines.len().saturating_sub(GAME_LINES);
            // Each line masked before it is cut, so a cut can't leave half a key behind.
            let shown = |l: &str| cut_line(&m.mask(l)).to_string();
            if from > 0 {
                // Its first lines say what was started.
                for l in lines.iter().take(4.min(from)) {
                    let _ = writeln!(out, "{}", shown(l));
                }
                let _ = writeln!(out, "(… {from} lines left out)");
            }
            for l in &lines[from..] {
                let _ = writeln!(out, "{}", shown(l));
            }
        }
        None => {
            section(&mut out, "The last game's log");
            out.push_str("No game started yet.\n");
        }
    }
    head + &m.mask(&out)
}

fn section(out: &mut String, title: &str) {
    let _ = write!(out, "\n## {title}\n\n");
}

fn table(out: &mut String, lines: &[(String, String)]) {
    let w = lines.iter().map(|(l, _)| l.chars().count()).max().unwrap_or(0);
    for (l, v) in lines {
        let _ = writeln!(out, "{l:<w$}  {v}");
    }
}

fn read_lossy(p: &Path) -> String {
    std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn cut_line(l: &str) -> &str {
    // (Called on masked lines only.)
    if l.len() <= LINE_MAX {
        return l;
    }
    let mut e = LINE_MAX;
    while !l.is_char_boundary(e) {
        e -= 1;
    }
    &l[..e]
}

/// The last `budget` bytes of `text`, from a line's start, and how many lines were left out.
fn tail_bytes(text: &str, budget: usize) -> (&str, usize) {
    if text.len() <= budget {
        return (text, 0);
    }
    let mut start = text.len() - budget;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    // From the next line's start (unless this already is one).
    let start = if text.as_bytes()[start - 1] == b'\n' {
        start
    } else {
        text[start..].find('\n').map_or(text.len(), |n| start + n + 1)
    };
    (&text[start..], text[..start].lines().count())
}

/// The game log written last (not Lodestar's own).
fn latest_game_log(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.ends_with(".log") && !n.starts_with("lodestar.") && e.file_type().is_ok_and(|t| t.is_file())
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

// ------------------------------------------------------------------------------- settings

/// Settings left out whole (shown as `<set>` when changed): text of the user's own, or names
/// of keys.
const HIDDEN: &[&str] = &[
    "scripts",
    "addons.settings",
    "romm",
    "achievements.ra_username",
    "achievements.ra_ulid",
    "keys_in_keyring",
    "keys_cleared",
    "keys_dismissed",
    "keys_lost",
    "exclude",
    "skipped_update",
    "welcome_pending",
];

/// A setting's name that says it holds an account, an address or a name of the user's.
fn personal(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["user", "name", "url", "host", "server", "email", "mail", "account", "login", "address", "ulid", "uuid", "token"]
        .iter()
        .any(|w| n.contains(w))
}

/// "path = value" for every setting that differs from the defaults.
pub fn settings_lines(c: &Config) -> Vec<String> {
    let (Ok(cur), Ok(def)) = (toml::Value::try_from(c), toml::Value::try_from(Config::default())) else {
        return vec!["(couldn't read the settings)".into()];
    };
    let mut out = Vec::new();
    diff("", &cur, Some(&def), &mut out);
    if out.len() > SETTINGS_MAX {
        let more = out.len() - SETTINGS_MAX;
        out.truncate(SETTINGS_MAX);
        out.push(format!("(… {more} more)"));
    }
    out
}

/// Settings not shown at all: the report says them elsewhere, or they are only noise.
const SKIPPED: &[&str] = &["troubleshooting", "desktop.windows"];

fn diff(path: &str, cur: &toml::Value, def: Option<&toml::Value>, out: &mut Vec<String>) {
    if def == Some(cur) || SKIPPED.contains(&path) {
        return;
    }
    let hidden = HIDDEN.iter().any(|h| path == *h || path.starts_with(&format!("{h}.")));
    let last = path.rsplit('.').next().unwrap_or(path);
    if hidden || (!path.is_empty() && (personal(last) || crate::secrets::looks_like_a_credential(last))) {
        out.push(format!("{path} = <set>"));
        return;
    }
    match cur {
        toml::Value::Table(t) => {
            let d = def.and_then(toml::Value::as_table);
            for (k, v) in t {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{}", key_word(k)) };
                diff(&p, v, d.and_then(|d| d.get(k)), out);
            }
        }
        v => out.push(format!("{path} = {}", value_words(v))),
    }
}

/// A table key as shown: a key of the user's own text (a folder, a name) is hidden.
fn key_word(k: &str) -> String {
    if plain_word(k) { k.to_string() } else { "<key>".into() }
}

/// A short single word (an option's value such as `controller`, an id).
fn plain_word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-:/".contains(&b))
        && !s.contains("://")
}

fn value_words(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) if s.starts_with('/') || s.starts_with("~/") => format!("\"{s}\""),
        toml::Value::String(s) if plain_word(s) && !s.contains('/') => format!("\"{s}\""),
        toml::Value::String(s) if s.is_empty() => "\"\"".into(),
        toml::Value::String(_) => "<text>".into(),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::Datetime(d) => d.to_string(),
        toml::Value::Array(a) => {
            let shown: Vec<String> = a.iter().take(12).map(value_words).collect();
            let more = if a.len() > 12 { format!(", … {} more", a.len() - 12) } else { String::new() };
            format!("[{}{more}]", shown.join(", "))
        }
        toml::Value::Table(t) => format!("<{} settings>", t.len()),
    }
}

// --------------------------------------------------------------------------------- system

impl System {
    /// Read what the report says about this machine. Blocking (reads /proc, /sys, Steam's
    /// folders); never a process's environment beyond the variables named here.
    pub fn probe(config: &Config) -> System {
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut add = |l: &str, v: String| lines.push((l.to_string(), v));
        add("Lodestar", env!("CARGO_PKG_VERSION").to_string());
        add("Installed as", install_words());
        let os = std::fs::read_to_string("/etc/os-release")
            .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
            .unwrap_or_default();
        add("Linux", os_value(&os, "PRETTY_NAME").unwrap_or_else(|| "unknown".into()));
        add("Kernel", read_line("/proc/sys/kernel/osrelease").unwrap_or_default());
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        add("Desktop", var("XDG_CURRENT_DESKTOP").unwrap_or_else(|| "unknown".into()));
        add("Session", var("XDG_SESSION_TYPE").unwrap_or_else(|| "unknown".into()));
        let gamescope = var("GAMESCOPE_WAYLAND_DISPLAY").is_some()
            || var("XDG_CURRENT_DESKTOP").is_some_and(|d| d.to_ascii_lowercase().contains("gamescope"));
        add("Inside gamescope", if gamescope { "yes" } else { "no" }.into());
        add("CPU", cpu_model().unwrap_or_else(|| "unknown".into()));
        add("Memory", mem_total().unwrap_or_else(|| "unknown".into()));
        let ids = std::fs::read_to_string("/usr/share/hwdata/pci.ids")
            .or_else(|_| std::fs::read_to_string("/usr/share/misc/pci.ids"))
            .unwrap_or_default();
        let gpus = crate::game_options::caps::gpus();
        if gpus.is_empty() {
            add("Graphics", "none found".into());
        }
        for g in &gpus {
            let name = pci_name(&ids, g.vendor, g.device).unwrap_or_else(|| "unknown".into());
            add("Graphics", format!("{name} [{:04x}:{:04x}], driver {}", g.vendor, g.device, g.driver));
        }
        if let Some(v) = read_line("/sys/module/nvidia/version") {
            add("NVIDIA driver", v);
        }
        let screens = crate::screens::list::screens(&crate::game_options::caps::ProbeRoots::real(), &[]);
        if screens.is_empty() {
            add("Screens", "none found".into());
        }
        for s in &screens {
            let size = s.size.map(|(w, h)| format!(" {w}×{h}")).unwrap_or_default();
            let model = if s.model.is_empty() { String::new() } else { format!(" {}", s.model) };
            add("Screen", format!("{}{model}{size}", s.output));
        }
        let ctx = crate::scan::ScanContext::from_config(config);
        let protons = crate::addgame::proton_versions(&ctx);
        let names: Vec<&str> = protons.iter().map(|p| p.name.as_str()).collect();
        add("Proton builds", if names.is_empty() { "none found".into() } else { names.join(", ") });
        let tools = ["wine", "umu-run", "gamescope", "mangohud", "gamemoderun", "flatpak", "steam"];
        let found: Vec<&str> = tools.into_iter().filter(|t| crate::launch::find_in_path(t).is_some()).collect();
        add("Programs found", if found.is_empty() { "none".into() } else { found.join(", ") });
        let user = std::env::var("USER")
            .ok()
            .or_else(|| std::env::var("LOGNAME").ok())
            .or_else(|| dirs::home_dir().and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned())));
        let host = read_line("/proc/sys/kernel/hostname");
        let accounts = steam_accounts(&ctx);
        System { lines, user, host, accounts }
    }
}

/// Steam's account ids on this machine: the names of `userdata/<id>` folders (never a login
/// file), each also as a SteamID64.
fn steam_accounts(ctx: &crate::scan::ScanContext) -> Vec<String> {
    let mut out = Vec::new();
    for root in crate::scan::steam::find_roots(ctx) {
        let Ok(dir) = std::fs::read_dir(root.path.join("userdata")) else { continue };
        for e in dir.filter_map(Result::ok) {
            let Some(id) = e.file_name().to_str().and_then(|n| n.parse::<u64>().ok()).filter(|n| *n > 0) else {
                continue;
            };
            for v in [id.to_string(), (STEAM_ID64_BASE + id).to_string()] {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// SteamID64 = this + the 32-bit account id.
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;

fn install_words() -> String {
    let exe = std::env::current_exe().ok();
    if let crate::update::Install::AppImage { path, .. } = crate::update::Install::from_env() {
        return format!("AppImage ({})", path.display());
    }
    if std::env::var_os("FLATPAK_ID").is_some() {
        return "Flatpak".into();
    }
    let Some(exe) = exe else { return "unknown".into() };
    let s = exe.display().to_string();
    let how = if s.contains("/target/release/") || s.contains("/target/debug/") {
        "built from source"
    } else if s.ends_with("/.local/bin/lodestar") {
        "installed with install.sh"
    } else if s.starts_with("/usr/") {
        "a distro package"
    } else {
        "a program file"
    };
    format!("{how} ({s})")
}

fn read_line(p: &str) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn os_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        .map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
}

fn cpu_model() -> Option<String> {
    let t = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    let model =
        t.lines().find_map(|l| l.strip_prefix("model name")?.split_once(':').map(|(_, v)| v.trim().to_string()))?;
    let n = t.lines().filter(|l| l.starts_with("processor")).count();
    Some(if n > 0 { format!("{model} ({n} threads)") } else { model })
}

fn mem_total() -> Option<String> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 =
        t.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(format!("{:.1} GB", kb as f64 / 1024.0 / 1024.0))
}

/// A device's name from pci.ids ("Navi 31 [Radeon RX 7900 XT/7900 XTX/7900M]"), with the vendor's.
fn pci_name(ids: &str, vendor: u16, device: u16) -> Option<String> {
    let v = format!("{vendor:04x}  ");
    let d = format!("\t{device:04x}  ");
    let mut lines = ids.lines().skip_while(|l| !l.starts_with(&v));
    let vendor_name = lines.next()?.get(6..)?.trim().to_string();
    let dev = lines
        .take_while(|l| l.starts_with('\t') || l.starts_with('#') || l.is_empty())
        .find_map(|l| l.strip_prefix(&d));
    Some(match dev {
        Some(n) => format!("{vendor_name} {}", n.trim()),
        None => vendor_name,
    })
}

#[cfg(test)]
mod tests;
