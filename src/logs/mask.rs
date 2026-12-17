//! Masking for the logs report: every text that goes into it passes [`Masker::mask`] first.
//!
//! In this order:
//! 1. Every key, token and password Lodestar holds → `***`, in any case, as written,
//!    percent-encoded, form-encoded and JSON-escaped.
//! 2. Anything written like a credential, known or not → `***`: `Bearer …`, JWTs, `key=…`,
//!    `api_key = "…"`, `?y=…` / `?u=…`, `"token": "…"`, `password: Some("…")`, `Authorization: …`,
//!    `/password:…`, `--password …`, `+login user pass`, `X_API_TOKEN=…`, `DB_PASS=…`, and the
//!    `user:password@` of an address. Named accounts written the same way (`username=…`,
//!    `-epicuserid=…`) too.
//! 3. E-mail addresses → `<email>`; Steam account ids (`account 123…`, SteamID64, `[U:1:…]`) →
//!    `<steam-account>`; public IPv4 addresses → `<ip>`.
//! 4. The home folder → `~` (also encoded); the login name in user folders (`/run/media/x`,
//!    `C:\users\x`) → `<user>`.
//! 5. Named accounts (the RetroAchievements user and id, the RomM server, Steam accounts, add-on
//!    settings) → their placeholders, as whole words in any case.
//! 6. The login name → `<user>` and the machine's name → `<host>`, as whole words in any case.

use std::path::Path;

/// Shorter secrets aren't masked as plain text (they would eat ordinary words); the patterns
/// still catch them where they are written as credentials.
const MIN_SECRET: usize = 3;
/// User and host names this short, or this common, aren't masked as words (user folders are).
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
    /// Texts masked wherever they are (any case), longest first.
    exact: Vec<String>,
    /// Short or plain secrets (`hunter2`, `1234`), masked only as whole words so `game` doesn't
    /// turn `gamescope` into `***scope`.
    secret_words: Vec<String>,
    /// Folders and what replaces them, longest first.
    paths: Vec<(String, String)>,
    /// Whole words (any case) and what replaces them, longest first.
    words: Vec<(String, String)>,
}

impl Masker {
    /// `secrets`: every key Lodestar holds; `home`, `user`, `host`: this machine's; `named`:
    /// other account names with their placeholder (whole words).
    pub fn new(
        secrets: &[String],
        home: Option<&Path>,
        user: Option<&str>,
        host: Option<&str>,
        named: &[(String, &str)],
    ) -> Masker {
        let mut m = Masker::default();
        for s in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= MIN_SECRET) {
            let plain = s.bytes().all(|c| c.is_ascii_alphabetic()) || s.bytes().all(|c| c.is_ascii_digit());
            if s.len() < 12 || plain {
                let encoded = crate::art::net::encode(s);
                let json = s.replace('\\', "\\\\").replace('"', "\\\"").replace('/', "\\/").replace('&', "\\u0026");
                for v in [s.to_string(), encoded.replace("%20", "+"), encoded, json].map(|v| v.to_ascii_lowercase()) {
                    if !m.secret_words.contains(&v) {
                        m.secret_words.push(v);
                    }
                }
                continue;
            }
            let encoded = crate::art::net::encode(s);
            let json = s.replace('\\', "\\\\").replace('"', "\\\"").replace('/', "\\/").replace('&', "\\u0026");
            for v in [s.to_string(), encoded.replace("%20", "+"), encoded, json] {
                if !m.exact.contains(&v) {
                    m.exact.push(v);
                }
            }
        }
        m.exact.sort_by_key(|t| std::cmp::Reverse(t.len()));
        m.secret_words.sort_by_key(|t| std::cmp::Reverse(t.len()));
        let mut homes: Vec<String> = Vec::new();
        if let Some(h) = home.and_then(Path::to_str).map(|h| h.trim_end_matches('/')).filter(|h| h.len() > 1) {
            homes.push(h.to_string());
            if let Ok(c) = std::fs::canonicalize(h)
                && let Some(c) = c.to_str()
            {
                homes.push(c.to_string());
            }
        }
        let user = user.map(str::trim).filter(|u| !u.is_empty() && !u.contains(['/', '\\']));
        if let Some(u) = user {
            homes.push(format!("/home/{u}"));
        }
        for h in homes {
            for v in [h.clone(), h.replace('/', "%2F"), h.replace('/', "%2f"), h.replace('/', "\\/")] {
                m.add_path(v, "~");
            }
        }
        if let Some(u) = user {
            for pre in ["/run/media/", "/media/", "/var/home/", "/Users/", "/users/"] {
                m.add_path(format!("{pre}{u}"), &format!("{pre}<user>"));
            }
            for pre in [r"\users\", r"\Users\", r"\\users\\", r"\\Users\\", r"\home\", r"\\home\\"] {
                m.add_path(format!("{pre}{u}"), &format!("{pre}<user>"));
            }
        }
        m.paths.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        for (text, placeholder) in named {
            let t = text.trim();
            if t.len() >= MIN_SECRET {
                m.add_word(t, placeholder);
            }
        }
        let mut people: Vec<(&str, &str)> = Vec::new();
        if let Some(u) = user {
            people.push((u, "<user>"));
        }
        if let Some(h) = host.map(str::trim) {
            people.push((h, "<host>"));
            // A full domain name: its first label is the machine's own name.
            if let Some((short, _)) = h.split_once('.') {
                people.push((short, "<host>"));
            }
        }
        for (w, placeholder) in people {
            if w.chars().count() >= MIN_WORD && !COMMON_NAMES.contains(&w.to_lowercase().as_str()) {
                m.add_word(w, placeholder);
            }
        }
        m.words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        m
    }

    fn add_path(&mut self, p: String, with: &str) {
        if !self.paths.iter().any(|(q, _)| *q == p) {
            self.paths.push((p, with.to_string()));
        }
    }

    /// `w` as a whole word in any case (also the Unicode lower- and upper-case forms, which ASCII
    /// case folding doesn't reach).
    fn add_word(&mut self, w: &str, with: &str) {
        for v in [w.to_ascii_lowercase(), w.to_lowercase().to_ascii_lowercase(), w.to_uppercase().to_ascii_lowercase()]
        {
            if !self.words.iter().any(|(x, _)| *x == v) {
                self.words.push((v, with.to_string()));
            }
        }
    }

    /// `text` with everything private masked.
    pub fn mask(&self, text: &str) -> String {
        let mut s = text.to_string();
        for t in &self.exact {
            s = replace_ci(&s, t, "***");
        }
        for w in &self.secret_words {
            s = replace_word(&s, w, "***");
        }
        s = after_word(&s, &["bearer", "basic", "logging in user"]);
        s = jwts(&s);
        s = known_tokens(&s);
        s = xml_values(&s);
        s = vdf_values(&s);
        s = assignments(&s);
        s = flags(&s);
        s = userinfo(&s);
        s = emails(&s);
        s = steam_ids(&s);
        s = public_ips(&s);
        for (p, with) in &self.paths {
            s = replace_path(&s, p, with);
        }
        for (w, with) in &self.words {
            s = replace_word(&s, w, with);
        }
        s
    }
}

// ------------------------------------------------------------------------------- the rules

/// What ends a value that isn't quoted (`#`, `;`, `,` … may be part of a password: kept in).
fn is_delim(c: u8) -> bool {
    c.is_ascii_whitespace() || b"&\"'<>".contains(&c)
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.'
}

/// A name's parts: `X_API_TOKEN` → `x`, `api`, `token` (lower-case `n`).
fn parts(n: &str) -> Vec<&str> {
    n.split(['_', '-', '.', ' ']).filter(|p| !p.is_empty()).collect()
}

/// A name that says its value is an account name (`username`, `user_id`, `-epicusername`,
/// `player_name`, `PersonaName`), on whole parts: `autologin` and `LogInit` aren't.
fn account_name(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "user",
        "username",
        "userid",
        "login",
        "email",
        "nick",
        "nickname",
        "persona",
        "personaname",
        "playername",
        "displayname",
        "accountid",
        "accountname",
        "steamid",
        "epicusername",
        "epicuserid",
    ];
    let p = parts(n);
    let last_two = |w: &str, before: &[&str]| p.len() >= 2 && p[p.len() - 1] == w && before.contains(&p[p.len() - 2]);
    p.iter().any(|x| WORDS.contains(x))
        || last_two("name", &["player", "display", "user", "persona", "real", "full", "account", "nick", "login"])
        || last_two("id", &["user", "account", "player", "steam", "epic", "gog"])
}

/// A name that says its value is a credential (lower-case `n`, its leading `-` / `+` / `/`
/// taken off), on whole parts: `api_key` and `DB_PASS` are, `hotkey` and `bypass` aren't.
fn credential_name(n: &str) -> bool {
    const WORDS: &[&str] = &[
        "key",
        "apikey",
        "token",
        "secret",
        "password",
        "passwd",
        "pass",
        "pwd",
        "pw",
        "passphrase",
        "sshpass",
        "credential",
        "credentials",
        "auth",
        "authorization",
        "cookie",
        "session",
        "sessionid",
        "sid",
        "sig",
        "signature",
        "ticket",
        "otp",
        "bearer",
    ];
    const ENDS: &[&str] = &["password", "passwd", "token", "secret", "apikey", "sessionid", "cookie"];
    parts(n).iter().any(|x| WORDS.contains(x) || ENDS.iter().any(|e| x.ends_with(e)))
}

/// An environment variable whose value Lodestar masks wherever it shows (`DISCORD_TOKEN`,
/// `SERVER_PW`): its name says it's a credential, its value isn't a plain on/off, number or
/// folder, and it isn't the login name's own variable.
pub fn credential_var(name: &str, value: &str) -> bool {
    let v = value.trim();
    let n = name.to_ascii_lowercase();
    credential_name(&n)
        && !matches!(n.as_str(), "pwd" | "oldpwd")
        && v.len() >= 6
        && !v.starts_with('/')
        && !v.bytes().all(|c| c.is_ascii_digit())
        && !matches!(v.to_ascii_lowercase().as_str(), "true" | "false" | "yes" | "no" | "on" | "off")
}

/// `Name: value` with the name not quoted: a real header's whole value goes (to the end of the
/// line). Other names only when plainly a credential's (`api_key: x`, `password: x`), and then
/// one word: "SteamGridDB key: HTTP 401" and "start at login: desktop" stay as they are.
fn header_whole(n: &str) -> bool {
    matches!(n, "authorization" | "proxy-authorization" | "cookie" | "set-cookie")
        || (n.starts_with("x-") && credential_name(n))
}

fn header_one(n: &str) -> bool {
    let p = parts(n);
    let strict = ["password", "passwd", "pwd", "token", "secret", "apikey", "passphrase"];
    p.len() == 1 && strict.contains(&p[0])
        || p.len() >= 2 && ["password", "passwd", "pwd", "token", "secret", "key"].contains(&p[p.len() - 1])
}

/// `name` for the checks: lower-case, its leading `-` / `+` / `/` taken off.
fn bare(name: &str) -> String {
    name.trim_start_matches(['-', '+', '/']).to_ascii_lowercase()
}

/// The end of the value starting at `v`: up to the quote `q` (a backslash escapes it), to
/// `stop` when the whole word was quoted, else up to a delimiter.
fn value_end(b: &[u8], v: usize, q: Option<u8>, stop: Option<u8>) -> usize {
    let mut e = v;
    match q.or(stop) {
        Some(q) => {
            while e < b.len() && b[e] != b'\n' {
                if b[e] == q {
                    // A shell's `'\''` (a quote inside a quoted word) carries on.
                    if q == b'\'' && b[e..].starts_with(b"'\\''") {
                        e += 4;
                        continue;
                    }
                    break;
                }
                e += if b[e] == b'\\' && e + 1 < b.len() { 2 } else { 1 };
            }
            e.min(b.len())
        }
        None => {
            while e < b.len() && !is_delim(b[e]) {
                // `hunter\ two`: an escaped space is part of the word.
                e += if b[e] == b'\\' && e + 1 < b.len() { 2 } else { 1 };
            }
            let e = e.min(b.len());
            // Punctuation that closes the sentence around the value stays ("key=abc: HTTP 500").
            if e > v + 1 && b".,:;)]}".contains(&b[e - 1]) && (e == b.len() || b[e].is_ascii_whitespace()) {
                e - 1
            } else {
                e
            }
        }
    }
}

/// `name=value`, `name = "value"`, `name => "value"`, `"name": "value"`, `'name': 'value'`,
/// `name: Some("value")`, `Authorization: value`, `name%3Dvalue` with a credential's (or an
/// account's) name → value `***`. In an address, `user=`, `code=`, `ticket=`, and for
/// RetroAchievements `y=` (its key) and `u=` (its user), too.
fn assignments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let c = b[i];
        let encoded_eq = c == b'%' && b.get(i + 1) == Some(&b'3') && matches!(b.get(i + 2), Some(b'D' | b'd'));
        if c == b'=' || c == b':' || encoded_eq {
            let arrow = c == b'=' && b.get(i + 1) == Some(&b'>');
            let sep_len = if encoded_eq {
                3
            } else if arrow {
                2
            } else {
                1
            };
            let eq = c != b':';
            // Not a comparison (==, !=, <=, >=, :=, ::).
            let cmp = (c == b'=' && (b.get(i + 1) == Some(&b'=') || (i > 0 && b"=!<>:".contains(&b[i - 1]))))
                || (c == b':' && matches!(b.get(i + 1), Some(b'=' | b':')))
                || (c == b':' && i > 0 && b[i - 1] == b':');
            let mut end = i;
            while end > 0 && (b[end - 1] == b' ' || b[end - 1] == b'\t') {
                end -= 1;
            }
            let quoted = end > 0 && (b[end - 1] == b'"' || b[end - 1] == b'\'');
            if quoted {
                end -= 1;
            } else if !eq {
                // `name: value` only with the name right before the colon.
                end = i;
            }
            let mut j = end;
            while j > 0 && is_name(b[j - 1]) {
                j -= 1;
            }
            // `%3Fkey%3D…`: the name starts after the encoded `?` / `&`.
            if j > 0 && b[j - 1] == b'%' && end - j > 2 {
                j += 2;
            }
            // `--password=…` written inside quotes ('…' / "…"): the value runs to that quote.
            let stop = (!quoted && j > 0 && (b[j - 1] == b'\'' || b[j - 1] == b'"')).then(|| b[j - 1]);
            let name = bare(&s[j..end]);
            let query = j > 0 && (b[j - 1] == b'?' || b[j - 1] == b'&');
            let next = b.get(i + sep_len).copied();
            let whole_line = !eq && !quoted && header_whole(&name) && next == Some(b' ');
            let ok = !cmp
                && !name.is_empty()
                && if eq || quoted {
                    credential_name(&name)
                        || account_name(&name)
                        || (query && matches!(name.as_str(), "code" | "ticket"))
                        || (query && (name == "y" || name == "u") && near_ra(b, j))
                } else {
                    (header_whole(&name) || header_one(&name)) && next.is_some_and(|n| n != b'/' && n != b'\n')
                };
            if ok {
                let mut v = i + sep_len;
                while v < b.len() && (b[v] == b' ' || b[v] == b'\t') {
                    v += 1;
                }
                if s[v..].starts_with("Some(") {
                    v += 5;
                }
                let q = b.get(v).copied().filter(|q| *q == b'"' || *q == b'\'');
                if q.is_some() {
                    v += 1;
                }
                let e = if whole_line && q.is_none() && stop.is_none() {
                    // "Authorization: token abc": a header's whole value, to the end of the line.
                    let mut e = v;
                    while e < b.len() && b[e] != b'\n' && b[e] != b'\r' {
                        e += 1;
                    }
                    e
                } else {
                    value_end(b, v, q, stop)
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

/// Whether the address the query at `j` belongs to is RetroAchievements' (its line, before `j`).
fn near_ra(b: &[u8], j: usize) -> bool {
    let mut k = j;
    while k > 0 && b[k - 1] != b'\n' && j - k < 400 {
        k -= 1;
    }
    let lower = b[k..j].to_ascii_lowercase();
    lower.windows(17).any(|w| w == b"retroachievements")
}

/// `<password>value</password>` (and other credential or account names) → `<password>***</password>`.
fn xml_values(s: &str) -> String {
    if !s.contains("</") {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'<' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
            let mut k = i + 1;
            while k < b.len() && is_name(b[k]) {
                k += 1;
            }
            if b.get(k) == Some(&b'>') {
                let name = s[i + 1..k].to_ascii_lowercase();
                if credential_name(&name) || account_name(&name) {
                    let v = k + 1;
                    let mut e = v;
                    while e < b.len() && b[e] != b'<' && b[e] != b'\n' {
                        e += 1;
                    }
                    if e > v && &s[v..e] != "***" {
                        out.push_str(&s[last..v]);
                        out.push_str("***");
                        last = e;
                    }
                    i = e;
                    continue;
                }
            }
            i = k;
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// Steam's files: `"PersonaName"  "value"` (a quoted name, tabs, a quoted value) → `"***"`.
fn vdf_values(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'"' {
            let mut k = i + 1;
            while k < b.len() && is_name(b[k]) {
                k += 1;
            }
            if k > i + 1 && b.get(k) == Some(&b'"') {
                let mut v = k + 1;
                while v < b.len() && (b[v] == b'\t' || b[v] == b' ') {
                    v += 1;
                }
                let name = s[i + 1..k].to_ascii_lowercase();
                if v > k + 1 && b.get(v) == Some(&b'"') && (credential_name(&name) || account_name(&name)) {
                    let start = v + 1;
                    let e = value_end(b, start, Some(b'"'), None);
                    if e > start && &s[start..e] != "***" {
                        out.push_str(&s[last..start]);
                        out.push_str("***");
                        last = e;
                    }
                    i = e + 1;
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

/// Tokens that say what they are whatever is around them: GitHub's (`ghp_…`), GitLab's, Slack's,
/// `sk-…` keys, and the token in a Discord webhook's address → `***`.
fn known_tokens(s: &str) -> String {
    const PREFIXES: &[&str] =
        &["ghp_", "gho_", "ghs_", "ghu_", "ghr_", "github_pat_", "glpat-", "xoxa-", "xoxb-", "xoxp-", "sk-"];
    let b = s.as_bytes();
    let tok = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if tok(b[i]) && (i == 0 || !tok(b[i - 1])) {
            let mut e = i;
            while e < b.len() && tok(b[e]) {
                e += 1;
            }
            let w = &s[i..e];
            let prefixed = PREFIXES.iter().any(|p| w.starts_with(p) && w.len() >= p.len() + 16);
            let webhook = i >= 1 && b[i - 1] == b'/' && {
                // …/webhooks/<id>/<token>
                let before = &s[..i - 1];
                let id_start = before.rfind('/').map_or(0, |p| p + 1);
                before[..id_start].ends_with("webhooks/") && before[id_start..].bytes().all(|c| c.is_ascii_digit())
            };
            if (prefixed || webhook) && w != "***" {
                out.push_str(&s[last..i]);
                out.push_str("***");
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
            let q = b.get(v).copied().filter(|q| *q == b'"' || *q == b'\'');
            if q.is_some() {
                v += 1;
            }
            let e = value_end(b, v, q, None);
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

/// `--password value`, `-pass value`, `+password value`, and steamcmd's `+login user password`.
fn flags(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let starts = b[i] == b'-' || b[i] == b'+' || b[i] == b'/';
        if starts && (i == 0 || b[i - 1].is_ascii_whitespace() || b[i - 1] == b'"' || b[i - 1] == b'\'') {
            let mut j = i;
            while j < b.len() && (b[j] == b'-' || b[j] == b'+' || (j == i && b[j] == b'/')) {
                j += 1;
            }
            let mut k = j;
            while k < b.len() && is_name(b[k]) {
                k += 1;
            }
            let name = s[j..k].to_ascii_lowercase();
            let words = if name == "login" && b[i] == b'+' {
                2
            } else {
                usize::from(credential_name(&name) || account_name(&name))
            };
            if k > j && words > 0 && b.get(k) == Some(&b' ') {
                let mut at = k;
                let mut masked = 0;
                while masked < words {
                    let mut v = at;
                    while v < b.len() && b[v] == b' ' {
                        v += 1;
                    }
                    if v >= b.len() || b[v] == b'-' || b[v] == b'+' {
                        break;
                    }
                    let q = Some(b[v]).filter(|q| *q == b'"' || *q == b'\'');
                    let start = v + usize::from(q.is_some());
                    let e = value_end(b, start, q, None);
                    if e > start && &s[start..e] != "***" {
                        out.push_str(&s[last..start]);
                        out.push_str("***");
                        last = e;
                    }
                    at = e;
                    masked += 1;
                }
                i = at.max(k);
                continue;
            }
            i = k.max(i + 1);
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// A JSON Web Token (`eyJ….eyJ….sig`) → `***`.
fn jwts(s: &str) -> String {
    let b = s.as_bytes();
    let tok = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.';
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i + 3 <= b.len() {
        if &b[i..i + 3] == b"eyJ" && (i == 0 || !tok(b[i - 1])) {
            let mut e = i;
            while e < b.len() && tok(b[e]) {
                e += 1;
            }
            if e - i >= 20 && s[i..e].matches('.').count() >= 2 {
                out.push_str(&s[last..i]);
                out.push_str("***");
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

/// `someone@example.org` (also `someone%40example.org`) → `<email>`.
fn emails(s: &str) -> String {
    let b = s.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let at_len = if b[i] == b'@' {
            1
        } else if b[i] == b'%' && b.get(i + 1) == Some(&b'4') && b.get(i + 2) == Some(&b'0') {
            3
        } else {
            0
        };
        if at_len > 0 {
            // An address's parts are short: looking no further keeps a long line quick.
            let mut a = i;
            while a > 0 && local(b[a - 1]) && i - a < 64 {
                a -= 1;
            }
            let mut e = i + at_len;
            while e < b.len() && domain(b[e]) && e - i < 255 {
                e += 1;
            }
            let dom = s[i + at_len..e].trim_end_matches('.');
            let e = i + at_len + dom.len();
            let tld_ok = dom.rsplit_once('.').is_some_and(|(h, t)| {
                !h.is_empty()
                    && t.len() >= 2
                    && t.bytes().all(|c| c.is_ascii_alphabetic())
                    && !FILE_ENDINGS.contains(&t.to_ascii_lowercase().as_str())
            });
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

/// `icon@2x.png` is a file, not an address.
const FILE_ENDINGS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "bmp", "json", "txt", "xml", "ini", "cfg", "log", "so", "dll",
    "exe", "zip", "ttf", "otf", "wav", "ogg", "mp3", "mp4",
];

/// Steam accounts, wherever Lodestar found them: a SteamID64 (`7656119…`, 17 digits), a
/// SteamID3 (`[U:1:123]`) and "account 123456" → `<steam-account>`.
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
            let id3 = i >= 5 && &b[i - 5..i] == b"[U:1:";
            if whole && (id64 || after_account || id3) {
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

/// An IPv4 address on the internet (not a home network's, loopback or link-local) → `<ip>`.
fn public_ips(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.')) {
            let mut e = i;
            while e < b.len() && (b[e].is_ascii_digit() || b[e] == b'.') {
                e += 1;
            }
            let text = s[i..e].trim_end_matches('.');
            let e = i + text.len();
            let whole = e >= b.len() || !b[e].is_ascii_alphanumeric();
            let parts: Vec<Option<u8>> = text.split('.').map(|p| p.parse::<u8>().ok()).collect();
            let version = b[i.saturating_sub(9)..i].trim_ascii_end().to_ascii_lowercase().ends_with(b"version");
            if whole && !version && parts.len() == 4 && parts.iter().all(Option::is_some) {
                let o: Vec<u8> = parts.into_iter().flatten().collect();
                let private = o[0] == 10
                    || o[0] == 127
                    || o[0] == 0
                    || (o[0] == 169 && o[1] == 254)
                    || (o[0] == 192 && o[1] == 168)
                    || (o[0] == 172 && (16..32).contains(&o[1]))
                    || (o[0] == 100 && (64..128).contains(&o[1]))
                    || o[0] >= 224;
                if !private {
                    out.push_str(&s[last..i]);
                    out.push_str("<ip>");
                    last = e;
                }
            }
            i = e.max(i + 1);
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// Every `t` (any ASCII case) → `with`.
fn replace_ci(s: &str, t: &str, with: &str) -> String {
    let (lower, lt) = (s.to_ascii_lowercase(), t.to_ascii_lowercase());
    if !lower.contains(&lt) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let (mut last, mut from) = (0, 0);
    while let Some(p) = lower[from..].find(&lt) {
        let p = from + p;
        out.push_str(&s[last..p]);
        out.push_str(with);
        last = p + lt.len();
        from = last;
    }
    out.push_str(&s[last..]);
    out
}

/// Every `path` that is a whole folder name (not `/home/marko2` for `/home/marko`) → `with`.
fn replace_path(s: &str, path: &str, with: &str) -> String {
    if !s.contains(path) {
        return s.to_string();
    }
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

/// Every whole-word `word` (`word` ASCII lower-case; any case in `s`) → `with`.
fn replace_word(s: &str, word: &str, with: &str) -> String {
    // ASCII lower-casing keeps every byte where it was, so positions in `lower` are positions in `s`.
    let lower = s.to_ascii_lowercase();
    if word.is_empty() || !lower.contains(word) {
        return s.to_string();
    }
    let b = s.as_bytes();
    let wb = word.as_bytes();
    // A word's edge: not a letter or digit on either side (a non-ASCII letter counts as one).
    let edge = |c: u8| !(c.is_ascii_alphanumeric() || c >= 0x80);
    let mut out = String::with_capacity(s.len());
    let (mut last, mut from) = (0, 0);
    while let Some(p) = lower[from..].find(word) {
        let p = from + p;
        let e = p + word.len();
        let before = p == 0 || edge(b[p - 1]) || !wb[0].is_ascii_alphanumeric();
        let after = e >= b.len() || edge(b[e]) || !wb[wb.len() - 1].is_ascii_alphanumeric();
        // Never inside a placeholder the masker put in (`<steam-account>`).
        let placeholder = (p > 0 && b[p - 1] == b'<') || b.get(e) == Some(&b'>');
        if before && after && !placeholder {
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
mod tests;
