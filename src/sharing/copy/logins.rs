//! What may hold a login or a key, and so stays on its PC when a PC game is copied.
//!
//! By the name, and in settings files by what is in them: a name that ends in one of a few words, and after it a value
//! that looks like a login. Games keep maps, texts and tables in the same kinds of files ("secret": "door_3"), so the
//! rule was counted on 68 installed games before it was fixed. A login a game hides elsewhere isn't seen.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

/// Settings files up to this size are read. None of those counted was larger.
const MOST: u64 = 256 << 20;
/// A file up to this size is small: whatever is beside the word "password" counts.
const SMALL: u64 = 64 << 10;
/// So much is read at a time, and so much of it once more with the next piece, which a name and its value fit in.
const PIECE: usize = if cfg!(test) { 32 << 10 } else { 4 << 20 };
const OVERLAP: usize = 16 << 10;
/// The longest name and value that are looked at.
const NAME: usize = 200;
const VALUE: usize = 4096;
/// A login is at least so long, and so long is the piece of it with letters and digits mixed.
const LOGIN: usize = 16;
const MIXED: usize = 12;

const SETTINGS: &[&str] = &[
    "ini",
    "cfg",
    "conf",
    "config",
    "json",
    "xml",
    "yaml",
    "yml",
    "toml",
    "properties",
    "env",
    "vdf",
    "plist",
    "prefs",
    "settings",
    "reg",
];
/// What keys are in, besides settings files and those without an ending.
const KEYS: &[&str] = &["pem", "key", "ppk", "asc", "gpg", "p8", "pk8", "txt", "crt", "cer"];

/// Files with logins whatever is in them (lower case) …
const NAMES: &[&str] = &[
    ".netrc",
    "_netrc",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    "cookies",
    "cookies.txt",
    "cookies.sqlite",
    "cookies.sqlite-wal",
    "cookies.sqlite-shm",
    "cookies-journal",
    "login data",
    "login data-journal",
    "logins.json",
    "key3.db",
    "key4.db",
    "loginusers.vdf",
    "local.vdf",
    "registry.vdf",
    "launcher_accounts.json",
    "launcher_accounts_microsoft_store.json",
    "launcher_msa_credentials.bin",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
];
/// … and folders of such.
const FOLDERS: &[&str] = &[".ssh", ".gnupg", ".aws", ".docker", ".kube", ".password-store"];

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, e)| e)
}

/// Whether the file at `path` (its place in the game) stays, by its name alone.
pub fn by_name(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    // (Steam's old sign of a PC it knows: `ssfn` and a number.)
    let steams = name.strip_prefix("ssfn").is_some_and(|n| n.len() > 8 && n.bytes().all(|b| b.is_ascii_digit()));
    NAMES.contains(&name)
        || steams
        || name == ".env"
        || name.starts_with(".env.")
        || ending(name) == "token"
        || parts.any(is_a_folder)
}

/// Whether a folder of this name holds logins.
pub fn is_a_folder(name: &str) -> bool {
    FOLDERS.iter().any(|f| name.eq_ignore_ascii_case(f))
}

/// Engine files that are the same in every game, with .NET's own words in them.
fn is_monos(path: &str) -> bool {
    let path = path.to_lowercase();
    let its = |end: &str| path == end || path.strip_suffix(end).is_some_and(|p| p.ends_with('/'));
    let versions = path.rsplit('/').nth(1).unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    ["machine.config", "web.config"].contains(&name)
        && !versions.is_empty()
        && its(&format!("etc/mono/{versions}/{name}"))
}

/// Whether what is in the file at `path` is to be looked at.
pub fn is_read(path: &str, size: u64) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let ending = ending(&name);
    if SETTINGS.contains(&ending) {
        return !is_monos(path);
    }
    // (A name without one, also of those that don't show: `config` in a `.git`.)
    size <= SMALL && (KEYS.contains(&ending) || ending.is_empty() || name.rfind('.') == Some(0))
}

/// Whether a file that [`is_read`] says yes to holds a login or a private key. One that is too large to be
/// read counts as one.
pub fn holds_one(f: &File, size: u64) -> io::Result<bool> {
    if size > MOST {
        return Ok(true);
    }
    let mut buf: Vec<u8> = vec![];
    let mut at = 0;
    loop {
        // (What was read before goes to the front.)
        let kept = buf.len();
        buf.resize(kept + PIECE, 0);
        let mut n = kept;
        while n < buf.len() {
            match f.read_at(&mut buf[n..], at) {
                Ok(0) => break,
                Ok(more) => {
                    n += more;
                    at += more as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let last = n < buf.len();
        buf.truncate(n);
        // (Text of Windows has a zero after each letter.)
        let text: Vec<u8> = buf.iter().copied().filter(|b| *b != 0).collect();
        if found(&text, Part { first: at == n as u64, last, small: size <= SMALL }) {
            return Ok(true);
        }
        if last {
            return Ok(false);
        }
        buf.drain(..n - OVERLAP);
    }
}

/// Which part of a file is looked at.
#[derive(Clone, Copy)]
struct Part {
    first: bool,
    last: bool,
    small: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    Password,
    Other,
    /// Only as the end of one of [`KEY_NAMES`]: games call very much a key.
    Key,
}

const KEY_NAMES: &[&[u8]] = &[b"apikey", b"accesskey", b"privatekey"];

const WORDS: &[(&[u8], Word)] = &[
    (b"password", Word::Password),
    (b"passwd", Word::Password),
    (b"token", Word::Other),
    (b"secret", Word::Other),
    (b"session", Word::Other),
    (b"key", Word::Key),
];

fn found(text: &[u8], part: Part) -> bool {
    if has(text, b"PRIVATE KEY-----") || has(text, b"PRIVATE KEY BLOCK-----") || has(text, b"PuTTY-User-Key-File-") {
        return true;
    }
    let mut i = 0;
    while i < text.len() {
        // (Each word begins with one of these.)
        if !matches!(text[i] | 0x20, b'p' | b't' | b's' | b'k' | b':') {
            i += 1;
            continue;
        }
        if text[i] == b':' {
            if is_in_an_address(&text[i..]) {
                return true;
            }
            i += 1;
            continue;
        }
        let is = |(w, _): &&(&[u8], Word)| text[i..].get(..w.len()).is_some_and(|t| t.eq_ignore_ascii_case(w));
        let Some((word, kind)) = WORDS.iter().find(is) else {
            i += 1;
            continue;
        };
        let mut end = i + word.len();
        if *word == b"session" {
            end += session_more(&text[end..]);
        }
        if one_at(text, i, end, *kind, part) {
            return true;
        }
        i = end;
    }
    false
}

/// `session_id`, `sessionKey`.
fn session_more(rest: &[u8]) -> usize {
    let between = usize::from(rest.first().is_some_and(|b| b"_-.".contains(b)));
    let ends = |w: &&[u8]| rest[between..].get(..w.len()).is_some_and(|t| t.eq_ignore_ascii_case(w));
    [&b"id"[..], b"key"].iter().find(|w| ends(w)).map_or(0, |w| between + w.len())
}

fn has(text: &[u8], what: &[u8]) -> bool {
    text.windows(what.len()).any(|w| w == what)
}

fn in_a_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_-.".contains(&b)
}

/// The word at `from..end` ends a name, and what comes after it is a login.
fn one_at(text: &[u8], from: usize, end: usize, kind: Word, part: Part) -> bool {
    if text.get(end).is_some_and(|b| in_a_name(*b)) {
        return false;
    }
    let mut begin = from;
    while begin > 0 && from - begin < NAME && in_a_name(text[begin - 1]) {
        begin -= 1;
    }
    // (It was seen whole in the piece before this one.)
    if begin == 0 && !part.first {
        return false;
    }
    let name: Vec<u8> = text[begin..end].iter().filter(|b| b.is_ascii_alphanumeric()).copied().collect();
    let name = name.to_ascii_lowercase();
    // .NET's sign of who made a library.
    if name.ends_with(b"publickeytoken") || (kind == Word::Key && !KEY_NAMES.iter().any(|k| name.ends_with(k))) {
        return false;
    }
    let tag = begin.checked_sub(1).is_some_and(|b| text[b] == b'<');
    let Some((value, whole)) = value_after(&text[end..], tag) else { return false };
    // (Cut off: the next piece has all of it.)
    if !whole && !part.last {
        return false;
    }
    let value = String::from_utf8_lossy(value);
    let value = value.trim().trim_end_matches('\\');
    let plain = ["true", "false", "yes", "no", "none", "null", "0", "1"];
    if value.is_empty() || plain.iter().any(|p| value.eq_ignore_ascii_case(p)) {
        return false;
    }
    looks_like_one(value) || (kind == Word::Password && part.small)
}

fn blank(text: &[u8], lines: bool) -> usize {
    text.iter().take_while(|b| matches!(b, b' ' | b'\t') || (lines && matches!(b, b'\r' | b'\n'))).count()
}

/// The value after a name, and whether all of it is there. `tag`: the name is one of XML's.
fn value_after(rest: &[u8], tag: bool) -> Option<(&[u8], bool)> {
    let mut at = 0;
    let quote = |at: usize| {
        let slashes = rest[at..].iter().take_while(|b| **b == b'\\').count();
        let quoted = rest.get(at + slashes).is_some_and(|b| matches!(b, b'"' | b'\''));
        if quoted { slashes + 1 } else { 0 }
    };
    let after = |at: usize, what: &[u8]| rest[at..].get(..what.len()).is_some_and(|t| t.eq_ignore_ascii_case(what));
    let mut lines = false;
    if tag && rest.first().is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        // `<token kind="x">value<`
        let close = rest.iter().take(500).position(|b| *b == b'>')?;
        if rest[close - 1] == b'/' {
            return None;
        }
        at = close + 1;
        lines = true;
    } else {
        let quoted = quote(at);
        at += quoted;
        at += blank(&rest[at..], quoted > 0);
        if after(at, b"</key>") {
            // `<key>token</key> <string>value<`
            at += 6;
            at += blank(&rest[at..], true);
            if !after(at, b"<string>") {
                return None;
            }
            at += 8;
            lines = true;
        } else if after(at, b"value") {
            // `key="token" value="value"`
            at += 5;
            at += blank(&rest[at..], true);
            if rest.get(at) != Some(&b'=') {
                return None;
            }
            at += 1;
        } else {
            match rest.get(at)? {
                b'=' => at += 1 + usize::from(rest.get(at + 1) == Some(&b'>')),
                b':' => {
                    at += 1;
                    // (In JSON; in a list of settings an empty one ends with its line.)
                    lines = quoted > 0;
                }
                b'>' => {
                    at += 1;
                    lines = true;
                }
                // `"token"  "value"`
                b'"' if quoted > 0 => {}
                _ => return None,
            }
        }
    }
    at += blank(&rest[at..], lines);
    // (A list: its first one.)
    if rest.get(at) == Some(&b'[') {
        at += 1;
        at += blank(&rest[at..], true);
    }
    at += quote(at);
    for scheme in [&b"bearer "[..], b"basic "] {
        if after(at, scheme) {
            at += scheme.len();
        }
    }
    let value = &rest[at..];
    let ends = |b: &u8| b"\"'\r\n<>,;}]&".contains(b);
    let len = value.iter().take(VALUE).position(ends);
    Some((&value[..len.unwrap_or(value.len().min(VALUE))], len.is_some() || value.len() >= VALUE))
}

/// `://someone:password@somewhere`
fn is_in_an_address(text: &[u8]) -> bool {
    let Some(rest) = text.strip_prefix(b"://") else { return false };
    let part = |b: &u8| b.is_ascii_graphic() && !b"/\"'<>?#".contains(b);
    let who = &rest[..rest.iter().take(NAME).take_while(|b| part(b)).count()];
    let Some(end) = who.iter().rposition(|b| *b == b'@') else { return false };
    let Some(colon) = who[..end].iter().position(|b| *b == b':') else { return false };
    // (`http://user:{password}@host` is a pattern.)
    let password = &who[colon + 1..end];
    // (… and `user:password@host` is what a manual says.)
    let named = password.eq_ignore_ascii_case(b"password");
    !password.is_empty() && !named && !password.iter().any(|b| b"{}$%*".contains(b)) && end + 1 < who.len()
}

/// Whether it is like what a store or a server gives out: not a word, a number, a path or a file's name.
fn looks_like_one(v: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"+/=_-.~:%|".contains(&b);
    if !(LOGIN..=VALUE).contains(&v.len()) || !v.bytes().all(fits) {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    let is_path = ["/", "./", "../", "http:", "https:"].iter().any(|p| lower.starts_with(p))
        || (v.as_bytes()[1] == b':' && v.as_bytes()[0].is_ascii_alphabetic());
    let is_a_file = lower.rsplit_once('.').is_some_and(|(before, e)| {
        !before.contains('.')
            && (2..=6).contains(&e.len())
            && e.starts_with(|c: char| c.is_ascii_alphabetic())
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    if is_path || is_a_file {
        return false;
    }
    // (A number in hexadecimal digits, with dashes in it or not.)
    let digits = v.bytes().filter(u8::is_ascii_hexdigit).count();
    (digits >= 32 && v.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
        || v.as_bytes().split(|b| b"_-./:%|".contains(b)).any(is_random)
}

/// Whether these letters and digits are no words put together, with a number at most: `openTheDoor3`.
fn is_random(piece: &[u8]) -> bool {
    if piece.len() < MIXED {
        return false;
    }
    // A word: letters with a capital at most in front, or capitals, or digits.
    let kind = |b: u8| match b {
        b'a'..=b'z' => 0,
        b'A'..=b'Z' => 1,
        b'0'..=b'9' => 2,
        _ => 3,
    };
    let mut words = 1;
    for two in piece.windows(2) {
        let (before, now) = (kind(two[0]), kind(two[1]));
        words += usize::from(before != now && (before, now) != (1, 0));
    }
    // (In one case capitals don't show where words begin, so there digits among the letters are enough.)
    let has = |what: fn(&u8) -> bool| piece.iter().any(what);
    let one_case = has(u8::is_ascii_lowercase) != has(u8::is_ascii_uppercase);
    // Words are longer than what chance puts together. (Below three on average: of 20 random letters and digits 94 in a
    // hundred are, of 43 more than 97; of 1,300 names of files of this length none.)
    words * 3 > piece.len() || (one_case && has(u8::is_ascii_digit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(path: &str, text: &[u8]) -> bool {
        let t = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(t.path(), text).unwrap();
        is_read(path, text.len() as u64) && holds_one(&File::open(t.path()).unwrap(), text.len() as u64).unwrap()
    }

    /// Made up, in the shapes stores give out.
    const TOKEN: &str = "a8f3Kd93jfLs02mXq7Zt";
    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N";
    const UUID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn logins_are_found_in_every_form() {
        for v in [TOKEN, JWT, UUID, "0123456789abcdef0123456789abcdef", "AQEfMWkBcxKzQmTuRvNs+Yw="] {
            for (path, text) in [
                ("a.ini", format!("[x]\nToken={v}\n")),
                ("a.ini", format!("access_token = {v}")),
                ("a.cfg", format!("client.secret: {v}\r\n")),
                ("a.json", format!("{{\"accessToken\":\"{v}\"}}")),
                ("a.json", format!("{{\"session_id\" :\n \"{v}\", \"x\": 1}}")),
                ("a.json", format!("{{\"tokens\": 1, \"refresh-token\": [\n \"{v}\"]}}")),
                ("a.json", format!("{{\"data\": \"{{\\\"token\\\":\\\"{v}\\\"}}\"}}")),
                ("a.xml", format!("<a><Token>{v}</Token></a>")),
                ("a.xml", format!("<a><token kind=\"x\">\n  {v}\n</token></a>")),
                ("a.xml", format!("<a sessionKey=\"{v}\"/>")),
                ("a.config", format!("<add key=\"UserToken\" value=\"{v}\"/>")),
                ("a.plist", format!("<key>token</key>\n\t<string>{v}</string>")),
                ("a.vdf", format!("\"token\"\t\t\"{v}\"")),
                ("a.reg", format!("\"SessionToken\"=\"{v}\"")),
                ("a.yaml", format!("auth_token: '{v}'")),
                ("a.toml", format!("url = \"https://x.example/?token={v}&b=1\"")),
                ("a.properties", format!("header.token=Bearer {v}")),
                ("config", format!("token={v}")),
                ("a.ini", format!("apikey={v}")),
                ("a.json", format!("{{\"myApiKey\": \"{v}\"}}")),
                ("a.yml", format!("api_key: {v}")),
                ("a.cfg", format!("aws.access-key = {v}")),
                ("a.xml", format!("<PrivateKey>{v}</PrivateKey>")),
            ] {
                assert!(holds(path, text.as_bytes()), "{text}");
                // … and as Windows writes text.
                let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain(text.bytes().flat_map(|b| [b, 0])).collect();
                assert!(holds(path, &wide), "{text}");
            }
        }
    }

    #[test]
    fn data_of_games_isnt_a_login() {
        for text in [
            "{\"secret\": \"door_3\", \"token\": 5, \"session\": true}",
            "{\"token\": \"\", \"secret\": null, \"other\": \"a8f3Kd93jfLs02mXq7Zt\"}",
            "{\"secret\": \"Behind the third door you find 100 coins\"}",
            "token=\nid=a8f3Kd93jfLs02mXq7Zt",
            "token = textures/items/token_gold_128x128",
            "token = C:/Games/Quest1234/token12345678",
            "secret=token_gold_shiny_01.texture",
            "secret=1234567890123456789",
            "secret=TheSecretOfTheOldLighthouse2",
            "secret=x1_y2_z3_x4_y5_z6_x7_y8",
            "secret=QUEST_DOOR_12_OPEN_LEFT_3",
            "token=MainQuest02Step03GoToTheTower",
            "<assembly name=\"x\" publicKeyToken=\"b77a5c561934e089\"/>",
            "PublicKeyToken=b77a5c561934e089",
            "tokenizer=a8f3Kd93jfLs02mXq7Zt",
            "secrets_found: a8f3Kd93jfLs02mXq7Zt",
            "<token/><id>a8f3Kd93jfLs02mXq7Zt</id>",
            "password=\nuser=me",
            "key=a8f3Kd93jfLs02mXq7Zt",
            "door_key = a8f3Kd93jfLs02mXq7Zt",
            "public_key: a8f3Kd93jfLs02mXq7Zt",
            "api_key = your_key_goes_here",
            "accessKey=KeyboardLeftShift",
            "password: false\npasswd = 0",
            "http://x.example:80/a@b",
            "http://user:{password}@x.example",
            "http://username:password@x.example",
        ] {
            assert!(!holds("a.ini", text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn a_password_may_be_short_in_a_small_file() {
        for text in ["password=cat", "\"Password\" : \"my cat\"", "<passwd>x</passwd>", "db.password: 12"] {
            assert!(holds("a.cfg", text.as_bytes()), "{text}");
            let long = [text.as_bytes(), &vec![b'\n'; SMALL as usize]].concat();
            assert!(!holds("a.cfg", &long), "{text}: in a large file it has to look like one");
        }
        let long = [format!("password={TOKEN}").as_bytes(), &vec![b'\n'; SMALL as usize]].concat();
        assert!(holds("a.cfg", &long));
        assert!(holds(".git/config", b"url = https://me:cat@code.example/x.git"));
    }

    /// Wherever the pieces of a large file end, and with nothing taken for the end of a name or a value.
    #[test]
    fn a_large_file_is_read_whole() {
        let login = format!("\"token\": \"{JWT}\"");
        let key = "publicKeyToken=b77a5c561934e089;";
        for cut in [PIECE, PIECE + PIECE - OVERLAP] {
            for before in (0..login.len() + 4).step_by(3) {
                let mut text = vec![b' '; cut - before];
                text.extend(login.as_bytes());
                text.extend([b' '; 100]);
                assert!(holds("a.json", &text), "{cut} {before}");
            }
        }
        for start in (PIECE - OVERLAP - key.len() - 2)..(PIECE - OVERLAP + 2) {
            let mut text = vec![b' '; start];
            text.extend(key.as_bytes());
            text.extend(vec![b' '; PIECE]);
            assert!(!holds("a.config", &text), "{start}");
        }
        let words = format!("secret=The{}Door1", "Secret".repeat(4));
        let text = [vec![b' '; PIECE - 20], words.into_bytes(), vec![b' '; 50]].concat();
        assert!(!holds("a.ini", &text));
        let f = File::open("/dev/null").unwrap();
        assert!(holds_one(&f, MOST + 1).unwrap(), "too large to be read");
    }

    #[test]
    fn a_private_key_is_found_and_a_public_one_isnt() {
        let key = "x\n-----BEGIN RSA PRIVATE KEY-----\nabc";
        for path in ["server.key", "a/b.pem", "deploy", "notes.txt", ".hidden", "settings.json"] {
            assert!(holds(path, key.as_bytes()), "{path}");
        }
        assert!(holds("a.ppk", b"PuTTY-User-Key-File-3: ssh-ed25519"));
        assert!(!holds("chitin.key", b"KEY V1  \0\0\0"));
        assert!(!holds("ca.pem", b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"));
        // (What isn't read goes.)
        assert!(!is_read("data.pak", 10) && !is_read("start.sh", 10) && !is_read("game", SMALL + 1));
    }

    #[test]
    fn names_of_logins() {
        for path in [
            "Q/.env",
            "Q/.ENV.local",
            "Q/.netrc",
            "Q/Cookies",
            "Q/cef/cookies.sqlite",
            "Q/steam.token",
            "Q/ssfn1234567890123",
            "Q/id_ed25519",
            "Q/.ssh/config",
            "Q/.gnupg/x",
            "Q/config/loginusers.vdf",
        ] {
            assert!(by_name(path), "{path}");
        }
        for path in ["Q/cookies.png", "Q/id_rsa.pub", "Q/environment.json", "Q/token.png", "Q/ssfn", "Q/tokens/a.dat"] {
            assert!(!by_name(path), "{path}");
        }
    }

    #[test]
    fn the_engines_own_files_go() {
        for path in ["Q/x_Data/Mono/etc/mono/2.0/machine.config", "etc/mono/4.5/web.config"] {
            assert!(!is_read(path, 10), "{path}");
        }
        for path in
            ["Q/web.config", "Q/etc/mono/web.config", "Q/etc/mono/4.5/own.config", "Q/notetc/mono/4.5/web.config"]
        {
            assert!(is_read(path, 10), "{path}");
        }
    }
}
