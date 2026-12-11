//! `system.*`: the machine's battery.

use super::*;
use std::fmt::Write as _;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        // "82%" on machines with a battery (handhelds, laptops), "" otherwise.
        "battery" => |_, _, _, out| {
            if let Some((pct, _)) = battery() {
                let _ = write!(out, "{pct}%");
            }
        },
        "charging" => |_, _, _, out| {
            if battery().is_some_and(|(_, c)| c) {
                out.push_str("true");
            }
        },
        _ => return None,
    };
    Some((Field::new(write), ""))
}

/// Battery charge (percent, charging) of the first system battery, read from
/// /sys/class/power_supply at most every 30 s. None = no battery (desktop PCs).
/// Screenshot checks of the battery corner on a machine without one:
/// `LODESTAR_FAKE_BATTERY=82` (or `82+` for charging). `None` = not set.
pub fn fake_battery() -> Option<Option<(u8, bool)>> {
    let v = std::env::var("LODESTAR_FAKE_BATTERY").ok()?;
    let charging = v.ends_with('+');
    Some(v.trim_end_matches('+').trim().parse::<u8>().ok().map(|p| (p.min(100), charging)))
}

pub fn battery() -> Option<(u8, bool)> {
    use std::sync::Mutex;
    if let Some(fake) = fake_battery() {
        return fake;
    }
    use std::time::{Duration, Instant};
    type Reading = Option<(Instant, Option<(u8, bool)>)>;
    static CACHE: Mutex<Reading> = Mutex::new(None);
    let mut c = CACHE.lock().ok()?;
    if let Some((t, v)) = *c
        && t.elapsed() < Duration::from_secs(30)
    {
        return v;
    }
    // Later readings on a helper thread (laptop firmware can take tens of milliseconds to
    // answer); the last reading stays meanwhile.
    if let Some((_, v)) = *c {
        static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        use std::sync::atomic::Ordering;
        if !BUSY.swap(true, Ordering::AcqRel) {
            let spawned = std::thread::Builder::new().name("battery".into()).spawn(|| {
                let v = read_battery(Path::new("/sys/class/power_supply"));
                if let Ok(mut c) = CACHE.lock() {
                    *c = Some((Instant::now(), v));
                }
                BUSY.store(false, Ordering::Release);
            });
            if spawned.is_err() {
                BUSY.store(false, Ordering::Release);
            }
        }
        return v;
    }
    let v = read_battery(Path::new("/sys/class/power_supply"));
    *c = Some((Instant::now(), v));
    v
}

pub(crate) fn read_battery(root: &Path) -> Option<(u8, bool)> {
    let mut dirs: Vec<_> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().find_map(|d| {
        let kind = std::fs::read_to_string(d.join("type")).ok()?;
        if kind.trim() != "Battery" {
            return None;
        }
        // Peripheral batteries (pads, mice) report scope "Device": not the machine's.
        if std::fs::read_to_string(d.join("scope")).is_ok_and(|s| s.trim() == "Device") {
            return None;
        }
        let pct: u8 = std::fs::read_to_string(d.join("capacity")).ok()?.trim().parse().ok()?;
        let status = std::fs::read_to_string(d.join("status")).unwrap_or_default();
        Some((pct.min(100), matches!(status.trim(), "Charging" | "Full")))
    })
}
