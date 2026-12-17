//! Masking for the logs report: every text that goes into it passes [`Masker::mask`] first.
//!
//! - Every key, token and password Lodestar holds → `***` (as written and percent-encoded).
//! - Anything written like a credential, known or not: `key=…`, `api_key=…`, `?y=…`,
//!   `"token": "…"`, `Authorization: …`, `Bearer …`, `--password …`, `X_API_TOKEN=…`, and the
//!   `user:password@` of an address → `***`.
//! - E-mail addresses → `<email>`.
//! - The home folder → `~`; the login name → `<user>` and the machine's name → `<host>` as
//!   whole words in any case; named accounts (the RetroAchievements user, the RomM server) →
//!   their own placeholders.

use std::path::Path;

/// Shorter secrets aren't masked as plain text (they would eat ordinary words); the patterns
/// still catch them where they are written as credentials.
const MIN_SECRET: usize = 3;
/// User and host names this short, or this common, aren't masked as words.
const MIN_WORD: usize = 3;
const COMMON_NAMES: &[&str] = &[
    "deck",
    "steamdeck",
    "user",
    "root",
    "admin",
    "game",
    "games",
    "gamer",
    "steam",
    "linux",
    "home",
    "test",
    "localhost",
    "archlinux",
    "fedora",
    "ubuntu",
    "debian",
    "cachyos",
    "bazzite",
    "nobara",
    "manjaro",
    "lodestar",
];

#[derive(Clone, Debug, Default)]
pub struct Masker {
    /// Exact texts and what replaces them, longest first.
    exact: Vec<(String, String)>,
    /// Home folders (as written) → `~`.
    homes: Vec<String>,
    /// Whole words, any case → placeholder.
    words: Vec<(String, String)>,
}

impl Masker {
    /// `secrets`: every key Lodestar holds; `home`, `user`, `host`: this machine's; `named`:
    /// other account names with their placeholder (exact text, also as whole words).
    pub fn new(
        secrets: &[String],
        home: Option<&Path>,
        user: Option<&str>,
        host: Option<&str>,
        named: &[(String, &str)],
    ) -> Masker {
        let mut m = Masker::default();
        for s in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= MIN_SECRET) {
            m.exact.push((s.to_string(), "***".into()));
            let encoded = crate::art::net::encode(s);
            if encoded != s {
                m.exact.push((encoded, "***".into()));
            }
        }
        for (text, placeholder) in named {
            let t = text.trim();
            if t.len() >= MIN_SECRET {
                m.exact.push((t.to_string(), placeholder.to_string()));
                m.words.push((t.to_ascii_lowercase(), placeholder.to_string()));
            }
        }
        m.exact.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        if let Some(h) = home.and_then(Path::to_str).map(|h| h.trim_end_matches('/')).filter(|h| h.len() > 1) {
            m.homes.push(h.to_string());
            if let Ok(c) = std::fs::canonicalize(h)
                && let Some(c) = c.to_str().filter(|c| *c != h)
            {
                m.homes.push(c.to_string());
            }
        }
        if let Some(u) = user.filter(|u| !u.is_empty()) {
            let h = format!("/home/{u}");
            if !m.homes.contains(&h) {
                m.homes.push(h);
            }
        }
        m.homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
        for (w, placeholder) in [(user, "<user>"), (host, "<host>")] {
            if let Some(w) = w.map(str::trim).filter(|w| w.len() >= MIN_WORD) {
                let lower = w.to_ascii_lowercase();
                if !COMMON_NAMES.contains(&lower.as_str()) {
                    m.words.push((lower, placeholder.into()));
                }
            }
        }
        m.words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        m
    }

    /// `text` with everything private masked.
    pub fn mask(&self, text: &str) -> String {
        let mut s = text.to_string();
        for (t, with) in &self.exact {
            if s.contains(t.as_str()) {
                s = s.replace(t.as_str(), with);
            }
        }
        s = after_word(&s, &["bearer", "basic"]);
        s = assignments(&s);
        s = flags(&s);
        s = userinfo(&s);
        s = emails(&s);
        s = steam_ids(&s);
        for h in &self.homes {
            s = replace_path(&s, h, "~");
        }
        for (w, with) in &self.words {
            s = replace_word(&s, w, with);
        }
        s
    }
}

// ------------------------------------------------------------------------------- the rules

/// Words around a value: what ends a value that isn't quoted.
fn is_delim(c: u8) -> bool {
    c.is_ascii_whitespace() || b"&\"',;)]}><#|".contains(&c)
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.'
}

/// A name that says its value is a credential when written `name=value`.
fn credential_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    crate::secrets::looks_like_a_credential(&n) || n.contains("cookie") || n == "pass" || n == "pwd"
}

/// A name that says so when written `name: value` (stricter: "keyring: …" is a log line).
fn credential_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["key", "token", "secret", "password", "passwd", "pwd", "credential", "credentials", "auth", "cookie"]
        .iter()
        .any(|w| n.ends_with(w))
        || n == "authorization"
        || n == "proxy-authorization"
}

/// The end of the value starting at `v` (quoted by `q`, or up to a delimiter).
fn value_end(b: &[u8], v: usize, q: Option<u8>) -> usize {
    let mut e = v;
    match q {
        Some(q) => {
            while e < b.len() && b[e] != q && b[e] != b'\n' {
                e += 1;
            }
        }
        None => {
            while e < b.len() && !is_delim(b[e]) {
                e += 1;
            }
        }
    }
    e
}

/// `name=value`, `"name": "value"`, `Name: value` with a credential's name → value `***`.
/// RetroAchievements' key is `y=` in an address (`?y=` / `&y=`).
fn assignments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let c = b[i];
        if c == b'=' || c == b':' {
            let quoted = i > 0 && b[i - 1] == b'"';
            let end = if quoted { i - 1 } else { i };
            let mut j = end;
            while j > 0 && is_name(b[j - 1]) {
                j -= 1;
            }
            let name = &s[j..end];
            let query = j > 0 && (b[j - 1] == b'?' || b[j - 1] == b'&');
            let ok = !name.is_empty()
                && if c == b'=' {
                    b.get(i + 1) != Some(&b'=') && (credential_name(name) || (query && name.eq_ignore_ascii_case("y")))
                } else {
                    credential_header(name) && (quoted || b.get(i + 1) == Some(&b' '))
                };
            if ok {
                let mut v = i + 1;
                while v < b.len() && b[v] == b' ' {
                    v += 1;
                }
                let q = b.get(v).copied().filter(|q| *q == b'"' || *q == b'\'');
                if q.is_some() {
                    v += 1;
                }
                // "Authorization: token abc": a header's whole value, to the end of the line.
                let e = if c == b':' && q.is_none() {
                    let mut e = v;
                    while e < b.len() && !b"\n\r\"',}".contains(&b[e]) {
                        e += 1;
                    }
                    e
                } else {
                    value_end(b, v, q)
                };
                if e > v && &s[v..e] != "***" {
                    out.push_str(&s[last..v]);
                    out.push_str("***");
                    last = e;
                    i = e;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// The word after each of `words` (any case, whole word, then spaces) → `***`.
fn after_word(s: &str, words: &[&str]) -> String {
    let lower = s.to_ascii_lowercase();
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let hit = words.iter().find(|w| {
            lower.as_bytes()[i..].starts_with(w.as_bytes())
                && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
                && b.get(i + w.len()) == Some(&b' ')
        });
        if let Some(w) = hit {
            let mut v = i + w.len();
            while v < b.len() && b[v] == b' ' {
                v += 1;
            }
            let e = value_end(b, v, None);
            if e > v && &s[v..e] != "***" {
                out.push_str(&s[last..v]);
                out.push_str("***");
                last = e;
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// `--password value`, `-api-key value` (a flag named like a credential, then its value).
fn flags(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'-' && (i == 0 || b[i - 1].is_ascii_whitespace() || b[i - 1] == b'"') {
            let mut j = i;
            while j < b.len() && b[j] == b'-' {
                j += 1;
            }
            let mut k = j;
            while k < b.len() && is_name(b[k]) {
                k += 1;
            }
            if k > j && credential_header(&s[j..k]) && b.get(k) == Some(&b' ') {
                let mut v = k;
                while v < b.len() && b[v] == b' ' {
                    v += 1;
                }
                let q = b.get(v).copied().filter(|q| *q == b'"' || *q == b'\'');
                if q.is_some() {
                    v += 1;
                }
                let e = value_end(b, v, q);
                if e > v && b[v] != b'-' && &s[v..e] != "***" {
                    out.push_str(&s[last..v]);
                    out.push_str("***");
                    last = e;
                    i = e;
                    continue;
                }
            }
            i = k.max(i + 1);
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// `scheme://user:password@host` → `scheme://***@host`.
fn userinfo(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("://") {
        let start = p + 3;
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(|c: char| c == '/' || c.is_whitespace() || "\"'<>?#".contains(c)).unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) if at > 0 && &tail[..at] != "***" => {
                out.push_str("***");
                out.push_str(&tail[at..end]);
            }
            _ => out.push_str(&tail[..end]),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Steam accounts, wherever Lodestar found them: a SteamID64 (`7656119…`, 17 digits) and
/// "account 123456" → `<steam-account>`.
fn steam_ids(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let mut e = i;
            while e < b.len() && b[e].is_ascii_digit() {
                e += 1;
            }
            let digits = &s[i..e];
            let whole = e >= b.len() || !b[e].is_ascii_alphanumeric();
            let id64 = digits.len() == 17 && digits.starts_with("7656119");
            let after_account = i >= 8 && b[i - 8..i].eq_ignore_ascii_case(b"account ") && digits.len() >= 5;
            if whole && (id64 || after_account) {
                out.push_str(&s[last..i]);
                out.push_str("<steam-account>");
                last = e;
            }
            i = e;
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// `someone@example.org` → `<email>`.
fn emails(s: &str) -> String {
    let b = s.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'@' {
            let mut a = i;
            while a > 0 && local(b[a - 1]) {
                a -= 1;
            }
            let mut e = i + 1;
            while e < b.len() && domain(b[e]) {
                e += 1;
            }
            let dom = s[i + 1..e].trim_end_matches('.');
            let e = i + 1 + dom.len();
            let tld_ok = dom
                .rsplit_once('.')
                .is_some_and(|(h, t)| !h.is_empty() && t.len() >= 2 && t.bytes().all(|c| c.is_ascii_alphabetic()));
            if a < i && a >= last && tld_ok {
                out.push_str(&s[last..a]);
                out.push_str("<email>");
                last = e;
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// Every `path` that is a whole folder name (not `/home/marko2` for `/home/marko`) → `with`.
fn replace_path(s: &str, path: &str, with: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find(path) {
        let after = rest.as_bytes().get(p + path.len()).copied();
        out.push_str(&rest[..p]);
        if after.is_none_or(|c| !is_name(c)) {
            out.push_str(with);
        } else {
            out.push_str(path);
        }
        rest = &rest[p + path.len()..];
    }
    out.push_str(rest);
    out
}

/// Every whole-word `word` (`word` lower-case; any case in `s`) → `with`.
fn replace_word(s: &str, word: &str, with: &str) -> String {
    // ASCII lower-casing keeps every byte where it was, so positions in `lower` are positions in `s`.
    let lower = s.to_ascii_lowercase();
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut from) = (0, 0);
    while let Some(p) = lower[from..].find(word) {
        let p = from + p;
        let e = p + word.len();
        let before = p == 0 || !b[p - 1].is_ascii_alphanumeric();
        let after = e >= b.len() || !b[e].is_ascii_alphanumeric();
        if before && after {
            out.push_str(&s[last..p]);
            out.push_str(with);
            last = e;
        }
        from = e;
    }
    out.push_str(&s[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Masker {
        Masker::new(&[], None, None, None, &[])
    }

    #[test]
    fn credentials_written_as_such_are_masked() {
        let m = plain();
        let cases = [
            ("GET https://x.org/api?key=abc123&fmt=json", "GET https://x.org/api?key=***&fmt=json"),
            ("https://ra.org/API_GetGame.php?u=me&y=SeCrEt&g=1", "https://ra.org/API_GetGame.php?u=me&y=***&g=1"),
            ("apikey=XYZ done", "apikey=*** done"),
            ("{\"access_token\": \"a b c\", \"n\": 1}", "{\"access_token\": \"***\", \"n\": 1}"),
            ("Authorization: Bearer tok-1", "Authorization: ***"),
            ("Authorization: token tok-4\nnext", "Authorization: ***\nnext"),
            ("header bearer tok-2 sent", "header bearer *** sent"),
            ("X_API_TOKEN=tok3 game.exe", "X_API_TOKEN=*** game.exe"),
            ("run --password hunter2 --x", "run --password *** --x"),
            ("run --api-key \"k k\" --x", "run --api-key \"***\" --x"),
            ("https://bob:pw@romm.lan/api", "https://***@romm.lan/api"),
            ("mail me at a.b+c@mail.example.com.", "mail me at <email>."),
            ("steam: library of account 141203195 (owns 75)", "steam: library of account <steam-account> (owns 75)"),
            ("profile 76561198101468923/games", "profile <steam-account>/games"),
        ];
        for (text, want) in cases {
            assert_eq!(m.mask(text), want, "{text}");
        }
    }

    #[test]
    fn ordinary_lines_are_left_alone() {
        let m = plain();
        for text in [
            "keyring: opening it, again: no answer",
            "window at x=10 y=20",
            "scan: 120 games in 0.4 s",
            "if a == b then",
            "steam: appid=570 started",
            "time 12:30:01",
            "cmake --build . -j8",
            "addon@1.2 loaded",
            "app 1086940 account 12 build 76561198101468923999",
        ] {
            assert_eq!(m.mask(text), text);
        }
    }

    /// A whole report's worth of log (3 MB) is masked quickly: every rule is one pass.
    #[test]
    fn a_big_log_is_masked_quickly() {
        let m = Masker::new(&["sekret".into()], Some(Path::new("/home/marko")), Some("marko"), Some("pc"), &[]);
        let line = "2026-12-17 15:30:00.000 INFO  lodestar::x: a=1 b: 2 id 76561198101468923 x@y.org /home/marko/x é\n";
        let text = line.repeat(3_000_000 / line.len());
        let t = std::time::Instant::now();
        let out = m.mask(&text);
        assert!(out.len() > 2_000_000);
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn home_user_and_host_are_masked() {
        let m = Masker::new(&[], Some(Path::new("/home/marko")), Some("marko"), Some("markos-pc"), &[]);
        assert_eq!(m.mask("/home/marko/Games/x.exe"), "~/Games/x.exe");
        assert_eq!(m.mask("/home/markov/x"), "/home/markov/x");
        assert_eq!(m.mask(r"C:\users\Marko\AppData"), r"C:\users\<user>\AppData");
        assert_eq!(m.mask("on markos-pc as marko_1"), "on <host> as <user>_1");
        assert_eq!(m.mask("Markov chains"), "Markov chains");
    }

    #[test]
    fn common_names_and_short_ones_stay_words() {
        let m = Masker::new(&[], Some(Path::new("/home/deck")), Some("deck"), Some("ab"), &[]);
        assert_eq!(m.mask("Steam Deck at /home/deck/x on ab"), "Steam Deck at ~/x on ab");
    }

    #[test]
    fn known_secrets_and_accounts_are_masked_everywhere() {
        let m =
            Masker::new(&["s3cr3t value".into(), "ab".into()], None, None, None, &[("RaPlayer".into(), "<ra-user>")]);
        assert_eq!(m.mask("got s3cr3t value and s3cr3t%20value"), "got *** and ***");
        assert_eq!(m.mask("user raplayer / RaPlayer"), "user <ra-user> / <ra-user>");
        assert_eq!(m.mask("ab stays"), "ab stays");
    }
}
