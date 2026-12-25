//! Dates and times as themes show them (helpers, not a namespace).

use crate::model::{civil_from_days, days_from_civil, format_last_played};
use std::fmt::Write as _;

/// Local broken-down time (year, month 1-12, day, hour, minute, weekday 0=Sunday).
pub fn local_time(ts: i64) -> (i64, u32, u32, u32, u32, u32) {
    // SAFETY: localtime_r only writes into the provided struct.
    unsafe {
        let t: libc::time_t = ts as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            let (y, m, d) = civil_from_days(ts.div_euclid(86400));
            let secs = ts.rem_euclid(86400);
            return (
                y,
                m,
                d,
                (secs / 3600) as u32,
                ((secs % 3600) / 60) as u32,
                ((ts.div_euclid(86400) + 4).rem_euclid(7)) as u32,
            );
        }
        (
            tm.tm_year as i64 + 1900,
            (tm.tm_mon + 1).clamp(1, 12) as u32,
            tm.tm_mday.max(1) as u32,
            tm.tm_hour.max(0) as u32,
            tm.tm_min.max(0) as u32,
            tm.tm_wday.clamp(0, 6) as u32,
        )
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// strftime subset: %Y %y %m %d %e %H %I %M %p %b %B %a %%. "relative" = "3 days ago".
pub fn format_date(ts: i64, fmt: &str) -> String {
    if fmt.trim().eq_ignore_ascii_case("relative") {
        return format_last_played(Some(ts));
    }
    write_time(local_time(ts), fmt)
}

/// A date written `2011-04-19`, or a year alone (`2011`), in `fmt`. A year is written as it is
/// where `fmt` asks for more than one. None when `date` is neither.
pub fn format_day(date: &str, fmt: &str) -> Option<String> {
    let digits = |s: &str, n: usize| (s.len() == n && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>());
    let mut parts = date.split('-');
    let y = i64::from(digits(parts.next()?, 4)?.ok()?);
    let Some(month) = parts.next() else {
        let year_alone = fmt.replace("%%", "").split('%').skip(1).all(|s| s.starts_with(['Y', 'y']));
        let named = fmt.contains('%') && year_alone;
        return Some(if named { write_time((y, 1, 1, 0, 0, 0), fmt) } else { date.to_string() });
    };
    let (m, d) = (digits(month, 2)?.ok()?, digits(parts.next()?, 2)?.ok()?);
    let days = days_from_civil(y, m, d);
    if parts.next().is_some() || !(1..=12).contains(&m) || civil_from_days(days) != (y, m, d) {
        return None;
    }
    if fmt.trim().eq_ignore_ascii_case("relative") {
        return Some(format_last_played(Some(days * 86_400)));
    }
    Some(write_time((y, m, d, 0, 0, (days + 4).rem_euclid(7) as u32), fmt))
}

/// The parts `local_time` gives, in `fmt`.
fn write_time((y, mo, d, h, mi, wd): (i64, u32, u32, u32, u32, u32), fmt: &str) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => {
                let _ = write!(out, "{y}");
            }
            Some('y') => {
                let _ = write!(out, "{:02}", y.rem_euclid(100));
            }
            Some('m') => {
                let _ = write!(out, "{mo:02}");
            }
            Some('d') => {
                let _ = write!(out, "{d:02}");
            }
            Some('e') => {
                let _ = write!(out, "{d}");
            }
            Some('H') => {
                let _ = write!(out, "{h:02}");
            }
            Some('I') => {
                let _ = write!(out, "{:02}", if h % 12 == 0 { 12 } else { h % 12 });
            }
            Some('M') => {
                let _ = write!(out, "{mi:02}");
            }
            Some('p') => out.push_str(if h < 12 { "AM" } else { "PM" }),
            Some('b') => out.push_str(MONTHS[(mo - 1) as usize]),
            Some('B') => out.push_str(MONTHS_LONG[(mo - 1) as usize]),
            Some('a') => out.push_str(DAYS[wd as usize]),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}
