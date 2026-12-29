//! What may hold a login or a key, and so stays on its PC when a PC game is copied.
//!
//! By the name, and in settings files by what is in them: a name that ends in one of a few words, and after it a value
//! that looks like a login. Games keep maps, texts and tables in the same kinds of files ("secret": "door_3"), so the
//! rule was counted on 72 installed games: of 5,795 files that are read, 2 stay. A login a game hides elsewhere isn't
//! seen.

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
const VALUE: usize = 512;
/// A login is at least so long, and so long is the piece of it with letters and digits mixed.
const LOGIN: usize = 16;
const MIXED: usize = 12;

const SETTINGS: &[&str] = &[
    "ini",
    "cfg",
    "conf",
    "config",
    "json",
    "jsonc",
    "json5",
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
    "log",
];
/// What a copy of a file is called, after its own ending.
const COPIES: &[&str] = &["bak", "old", "orig", "backup", "tmp", "save"];
/// Folders and files with a game's texts in many languages …
const TEXTS: &[&str] = &[
    "lang",
    "langs",
    "language",
    "languages",
    "locale",
    "locales",
    "localization",
    "localisation",
    "localizations",
    "i18n",
    "l10n",
    "nls",
    "translation",
    "translations",
    "translate",
    "strings",
    "messages",
    "text",
    "texts",
];
/// … also when they are only called by the language: `de.json`, `pt-BR.yml`. (Without those that are words: `id`, `it`.)
const LANGUAGES: &[&str] = &[
    "ar", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "he", "hr", "hu", "ja", "ko", "lt", "lv", "nb",
    "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sr", "sv", "th", "tr", "uk", "vi", "zh",
];
/// What a file with texts ends in, when only its own name says that it is one.
const TEXTS_IN: &[&str] = &["json", "xml", "yml", "yaml", "properties", "ini", "plist", "strings"];
/// A password in other languages: a field of a menu, not somebody's.
const PASSWORDS: &[&str] = &[
    "password",
    "passwort",
    "kennwort",
    "contraseña",
    "clave",
    "mot de passe",
    "senha",
    "palavra-passe",
    "parola",
    "wachtwoord",
    "lösenord",
    "adgangskode",
    "passord",
    "salasana",
    "hasło",
    "heslo",
    "jelszó",
    "lozinka",
    "geslo",
    "şifre",
    "пароль",
    "парола",
    "лозинка",
    "κωδικός",
    "パスワード",
    "暗証番号",
    "密码",
    "密碼",
    "口令",
    "비밀번호",
    "암호",
    "mật khẩu",
    "รหัสผ่าน",
    "סיסמה",
    "كلمة",
];
/// The first word of a name that says something of a password, and doesn't hold it: `wrongPassword`.
const SAYS: &[&str] = &[
    "label",
    "lbl",
    "title",
    "hint",
    "error",
    "err",
    "wrong",
    "forgot",
    "invalid",
    "incorrect",
    "enter",
    "reset",
    "change",
    "show",
    "hide",
    "missing",
];
/// What the field of a login's object is called that has it, when it isn't the first.
const FIELDS: &[&[u8]] = &[b"access", b"refresh", b"value", b"secret", b"string", b"jwt", b"raw", b"content"];
/// What keys are in, besides settings files and those without an ending.
const KEYS: &[&str] =
    &["pem", "key", "ppk", "asc", "gpg", "p8", "pk8", "txt", "crt", "cer", "der", "pfx", "p12", "kdbx"];
/// … up to this size.
const KEYS_MOST: u64 = 1 << 20;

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

/// A file's name (lower case) without what a copy of it has behind: `game.log.1`, `settings.json.bak`.
fn without_copies(name: &str) -> &str {
    let mut name = name.trim_end_matches('~');
    while let Some((before, last)) = name.rsplit_once('.')
        && !before.is_empty()
        && (COPIES.contains(&last)
            || (last.starts_with(|c: char| c.is_ascii_digit())
                && last.bytes().all(|b| b.is_ascii_digit() || b"-_".contains(&b))))
    {
        name = before;
    }
    name
}

/// Whether the file at `path` (its place in the game) stays, by its name alone.
pub fn by_name(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts = path.rsplit('/');
    let name = without_copies(parts.next().unwrap_or_default());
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

/// Whether the file at `path` (its place in the game, whose folder comes first) has the game's texts, in which a
/// password is only ever spoken of.
pub fn has_texts(path: &str) -> bool {
    let path = path.to_lowercase();
    // (A game may be called `Lost in Translation` itself.)
    let Some((_, path)) = path.split_once('/') else { return false };
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    let words = |n: &str| n.split(|c: char| !c.is_alphanumeric()).map(str::to_string).collect::<Vec<_>>();
    let is_one = |w: &String| TEXTS.contains(&w.as_str());
    let by_its_name = name.rsplit_once('.').is_some_and(|(stem, ending)| {
        let w = words(stem);
        let of_a_language = LANGUAGES.contains(&w[0].as_str()) && w[1..].iter().all(|w| w.len() == 2) && w.len() <= 2;
        TEXTS_IN.contains(&ending) && (of_a_language || w.iter().any(is_one))
    });
    by_its_name || parts.take(3).any(|f| words(f).iter().any(is_one))
}

/// Whether what is in the file at `path` is to be looked at.
pub fn is_read(path: &str, size: u64) -> bool {
    let lower = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let name = without_copies(&lower);
    // (Epic's part of a game reads it: what is in there is the game's own, the same for everybody who has it.)
    if name == "epiconlineservicesconfig.json" {
        return false;
    }
    let ending = ending(name);
    if SETTINGS.contains(&ending) {
        return !is_monos(path);
    }
    // (A name without one, also of those that don't show: `config` in a `.git`.)
    (size <= KEYS_MOST && KEYS.contains(&ending))
        || (size <= SMALL && (ending.is_empty() || name.rfind('.') == Some(0)))
}

/// Whether a file that [`is_read`] says yes to holds a login or a private key. One that is too large to be
/// read counts as one. `texts`: see [`has_texts`].
pub fn holds_one(f: &File, size: u64, texts: bool) -> io::Result<bool> {
    if size > MOST {
        return Ok(true);
    }
    let mut buf: Vec<u8> = vec![];
    let mut at = 0;
    // (Most are small.)
    let mut piece = PIECE.min(size as usize + 1);
    loop {
        // (What was read before goes to the front.)
        let kept = buf.len();
        buf.resize(kept + piece, 0);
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
        if kept == 0 {
            if buf.starts_with(b"\x7fELF") || buf.starts_with(b"MZ") {
                return Ok(false);
            }
            if is_a_container(&buf) {
                return Ok(true);
            }
        }
        // (Text of Windows has a zero after each letter.)
        let text: Vec<u8> = buf.iter().copied().filter(|b| *b != 0).collect();
        if found(&text, Part { first: at == n as u64, last, small: size <= SMALL, texts }) {
            return Ok(true);
        }
        if last {
            return Ok(false);
        }
        buf.drain(..n.saturating_sub(OVERLAP));
        piece = PIECE;
    }
}

/// Whether a file that begins so is a private key, or a store of keys or passwords. (A certificate begins with a list
/// where a key has its version.)
fn is_a_container(head: &[u8]) -> bool {
    let key = |b: &[u8]| b.starts_with(&[0x02, 0x01]) && matches!(b.get(2), Some(0 | 1 | 3));
    head.starts_with(&[0x03, 0xd9, 0xa2, 0x9a])
        || (head.starts_with(&[0x30, 0x82]) && head.get(4..).is_some_and(key))
        || (head.starts_with(&[0x30, 0x81]) && head.get(3..).is_some_and(key))
        // (Those of elliptic curves are short.)
        || (head.first() == Some(&0x30)
            && [&[2, 1, 1, 4][..], &[2, 1, 0, 0x30]].iter().any(|k| head.get(2..6) == Some(*k)))
}

/// Which part of a file is looked at.
#[derive(Clone, Copy)]
struct Part {
    first: bool,
    last: bool,
    small: bool,
    texts: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    Password,
    Other,
    /// Only as the end of one of [`KEY_NAMES`]: games call very much a key.
    Key,
}

const KEY_NAMES: &[&[u8]] = &[b"apikey", b"accesskey", b"privatekey", b"secretkey", b"authkey", b"streamkey"];

const WORDS: &[(&[u8], Word)] = &[
    (b"password", Word::Password),
    (b"passwd", Word::Password),
    (b"pwd", Word::Password),
    (b"passphrase", Word::Password),
    (b"pass", Word::Other),
    (b"authorization", Word::Other),
    (b"token", Word::Other),
    (b"secret", Word::Other),
    (b"session", Word::Other),
    (b"auth", Word::Other),
    (b"jwt", Word::Other),
    (b"bearer", Word::Other),
    (b"ticket", Word::Other),
    (b"credential", Word::Other),
    (b"cookie", Word::Other),
    (b"steamaccount", Word::Other),
    (b"key", Word::Key),
];

fn found(text: &[u8], part: Part) -> bool {
    if has(text, b"PRIVATE KEY-----") || has(text, b"PRIVATE KEY BLOCK-----") || has(text, b"PuTTY-User-Key-File-") {
        return true;
    }
    let mut i = 0;
    while i < text.len() {
        // (Each word begins with one of these.)
        if !matches!(text[i] | 0x20, b'p' | b't' | b's' | b'k' | b'a' | b'j' | b'b' | b'c' | b':') {
            i += 1;
            continue;
        }
        if text[i] == b':' {
            if is_in_an_address(&text[i..]) || is_a_webhook(&text[i..]) {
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
        end += match *word {
            b"session" => more(&text[end..], &[b"id", b"key"]),
            b"secret" => more(&text[end..], &[b"key"]).max(one_more(&text[end..])),
            b"token" | b"ticket" | b"credential" | b"cookie" => one_more(&text[end..]),
            _ => 0,
        };
        let behind = a_number(&text[end..]);
        if one_at(text, i..end, behind, *kind, part) {
            return true;
        }
        // (`cookieSecret`: the word that comes next may begin with what was taken for the end of this one.)
        i += word.len();
    }
    false
}

/// `tokens`, a list of them.
fn one_more(rest: &[u8]) -> usize {
    usize::from(rest.first().is_some_and(|b| b.eq_ignore_ascii_case(&b's')))
}

/// `token2`, and what Unity puts behind a name in the registry: `token_h41252`.
fn a_number(rest: &[u8]) -> usize {
    let digits = |r: &[u8]| r.iter().take_while(|b| b.is_ascii_digit()).count();
    let own = Some(digits(rest)).filter(|n| *n <= 2).unwrap_or(0);
    own + match rest[own..].strip_prefix(b"_h").map(digits) {
        Some(n @ 3..) => n + 2,
        _ => 0,
    }
}

/// `session_id`, `sessionKey`.
fn more(rest: &[u8], words: &[&[u8]]) -> usize {
    let between = usize::from(rest.first().is_some_and(|b| b"_-.".contains(b)));
    let ends = |w: &&[u8]| rest[between..].get(..w.len()).is_some_and(|t| t.eq_ignore_ascii_case(w));
    words.iter().find(|w| ends(w)).map_or(0, |w| between + w.len())
}

fn has(text: &[u8], what: &[u8]) -> bool {
    text.windows(what.len()).any(|w| w == what)
}

fn in_a_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_-.".contains(&b)
}

/// The word at `word` ends a name, but for a number so long as `behind`, and what comes after it is a login.
fn one_at(text: &[u8], word: std::ops::Range<usize>, behind: usize, kind: Word, part: Part) -> bool {
    let (from, end) = (word.start, word.end + behind);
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
    let name: Vec<u8> = text[begin..word.end].iter().filter(|b| b.is_ascii_alphanumeric()).copied().collect();
    let name = name.to_ascii_lowercase();
    // .NET's sign of who made a library.
    if name.ends_with(b"publickeytoken") || (kind == Word::Key && !KEY_NAMES.iter().any(|k| name.ends_with(k))) {
        return false;
    }
    let before = &text[..begin];
    let tag = before.ends_with(b"<");
    let attribute = before.ends_with(b"=\"") || before.ends_with(b"='");
    let line = command_of(before);
    // (`rcon_password x`: with no sign between them only where a name can't be a word of a text.)
    let of_a_server = |n: &[u8]| n.starts_with(b"rcon") || n.starts_with(b"sv");
    let by_blank = line == Some(true) || (line.is_some() && (of_a_server(&name) || text[begin..end].contains(&b'_')));
    if value_before(before).is_some_and(|v| looks_like_one(&without_escapes(&String::from_utf8_lossy(v)))) {
        return true;
    }
    let Some((value, whole)) = value_after(&text[end..], tag, attribute, by_blank, line.is_some()) else {
        return false;
    };
    // (Cut off: the next piece has all of it.)
    if !whole && !part.last {
        return false;
    }
    // (In an address, as a log has them, a blank ends it.)
    let blank = |b: &u8| b.is_ascii_whitespace() && (before.ends_with(b"?") || before.ends_with(b"&"));
    let value = &value[..value.iter().position(blank).unwrap_or(value.len())];
    let value = without_escapes(&String::from_utf8_lossy(value));
    let value = value.trim().trim_end_matches('\\');
    let plain = ["true", "false", "yes", "no", "none", "null", "0", "1"];
    let lower = value.to_lowercase();
    if value.is_empty() || plain.contains(&&*lower) || lower.starts_with("dword:") {
        return false;
    }
    // (The registry's way to write what is no text.)
    if (lower.starts_with("hex:") || lower.starts_with("hex("))
        && lower.split_once(':').is_some_and(|(_, bytes)| bytes.len() >= 2)
    {
        return kind == Word::Password || rest_of_line(&text[end..]).len() > 3 * LOGIN;
    }
    // (What a field of a menu is called: `"password": "Your password:"`, and in other languages.)
    let bare = lower.trim_matches(|c: char| !c.is_alphanumeric());
    let speaks =
        PASSWORDS.contains(&bare) || (lower.contains("password") && !lower.contains(|c: char| c.is_ascii_digit()));
    let says = SAYS.contains(&&*first_word(&text[begin..word.end]));
    // (An object there is a form's, or where something is drawn, unless it has the field for one.)
    let sign = text[end..].iter().position(|b| !b"\"':= \t\r\n".contains(b)).map_or(text.len(), |n| end + n);
    let opens = text.get(sign) == Some(&b'{') && field_of(text, sign + 1).is_none();
    let is_text = part.texts || speaks || says || opens;
    // (In a large file only a setting that has its line for itself.)
    let own_line = || line.is_some() && text[end..].trim_ascii_start().starts_with(b"=");
    // (With nothing around it a remark may follow, or another setting.)
    let first = value.split_ascii_whitespace().next().unwrap_or_default();
    looks_like_one(value) || looks_like_one(first) || (kind == Word::Password && !is_text && (part.small || own_line()))
}

/// The first word of a name, lower case: `wrongPassword`, `reset_password`.
fn first_word(name: &[u8]) -> String {
    let rest = name.iter().skip(1).take_while(|b| b.is_ascii_lowercase());
    String::from_utf8_lossy(&name[..name.len().min(1 + rest.count())]).to_lowercase()
}

/// The value of a pair whose name comes behind it: `<add value="…" key="token"/>`.
fn value_before(before: &[u8]) -> Option<&[u8]> {
    let quoted = before.strip_suffix(b"\"").or_else(|| before.strip_suffix(b"'"))?;
    let named = quoted.trim_ascii_end();
    if !named.ends_with(b"=") && !named.ends_with(b":") {
        return None;
    }
    let near = &named[named.len().saturating_sub(VALUE + 100)..];
    let own = &near[near.iter().rposition(|b| b"<{".contains(b))? + 1..];
    let at = own.windows(5).position(|w| w.eq_ignore_ascii_case(b"value"))? + 5;
    let sign = own[at..].iter().position(|b| !b"\"' \t\r\n".contains(b))? + at;
    if !b":=".contains(&own[sign]) {
        return None;
    }
    let value = own[sign + 1..].trim_ascii_start();
    let quote = *value.first().filter(|b| b"\"'".contains(b))?;
    let value = &value[1..];
    Some(&value[..value.iter().position(|b| *b == quote)?])
}

/// Whether the name that comes after `before` begins its line: Some(true) after a game's own word for setting it
/// (`seta rconPassword "x"`), Some(false) with nothing in front.
fn command_of(before: &[u8]) -> Option<bool> {
    let from = before.len().saturating_sub(20);
    let line = before[from..].iter().rposition(|b| matches!(b, b'\r' | b'\n' | b';'));
    if line.is_none() && from > 0 {
        return None;
    }
    let word = before[line.map_or(0, |l| from + l + 1)..].trim_ascii();
    let sets = [&b"set"[..], b"seta", b"sets", b"setu", b"setenv", b"export"];
    // (Or a sign of how the text is written.)
    if word.is_empty() || word == [0xef, 0xbb, 0xbf] || word == [0xff, 0xfe] {
        return Some(false);
    }
    sets.iter().any(|s| word.eq_ignore_ascii_case(s)).then_some(true)
}

fn rest_of_line(text: &[u8]) -> &[u8] {
    &text[..text.iter().take(VALUE).position(|b| *b == b'\n').unwrap_or(text.len().min(VALUE))]
}

/// JSON may write any letter as `\u002b`, and `/` as `\/`.
fn without_escapes(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let code = rest.strip_prefix('u').and_then(|r| r.get(..4)).and_then(|c| u32::from_str_radix(c, 16).ok());
        if let Some(c) = code.and_then(char::from_u32) {
            out.push(c);
            rest = &rest[5..];
        } else if !rest.starts_with('/') {
            out.push('\\');
        }
    }
    out + rest
}

fn blank(text: &[u8], lines: bool) -> usize {
    text.iter().take_while(|b| matches!(b, b' ' | b'\t') || (lines && matches!(b, b'\r' | b'\n'))).count()
}

/// The value after a name, and whether all of it is there. `tag`: the name is one of XML's; `attribute`: it is in
/// one (`<setting name="token" …>`); `by_blank`: a blank may be all there is between them; `line`: it begins its line.
fn value_after(rest: &[u8], tag: bool, attribute: bool, by_blank: bool, line: bool) -> Option<(&[u8], bool)> {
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
        } else if attribute && let Some(inside) = after_attributes(&rest[at..]) {
            at += inside;
            lines = true;
        } else if quoted > 0 && rest.get(at) == Some(&b',') {
            // `"name": "token", "value": "value"`, with a word or two between them
            let own = &rest[at..rest.len().min(at + 200)];
            let own = &own[..own.iter().position(|b| matches!(b, b'{' | b'}')).unwrap_or(own.len())];
            at += own.windows(6).position(|w| b"\"'".contains(&w[0]) && w[1..].eq_ignore_ascii_case(b"value"))? + 6;
            at += quote(at);
            at += blank(&rest[at..], true);
            if rest.get(at) != Some(&b':') {
                return None;
            }
            at += 1;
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
                    // `token: >-`, with the value below
                    let sign = at + blank(&rest[at..], false);
                    if quoted == 0 && matches!(rest.get(sign), Some(b'>' | b'|')) {
                        let end = sign + 1 + usize::from(matches!(rest.get(sign + 1), Some(b'-' | b'+')));
                        if matches!(rest.get(end), Some(b'\r' | b'\n')) {
                            at = end;
                            lines = true;
                        }
                    }
                }
                b'>' => {
                    at += 1;
                    lines = true;
                }
                // `"token"  "value"`
                b'"' if quoted > 0 => {}
                // `password "value"`, `rcon_password value`
                b if quoted == 0 && at > 0 && line && (*b == b'"' || (by_blank && is_one_word(&rest[at..]))) => {}
                _ => return None,
            }
        }
    }
    at += blank(&rest[at..], lines);
    // (A list: its first one, also when each has a name.)
    if let Some(open @ (b'[' | b'{')) = rest.get(at) {
        at += 1;
        at += blank(&rest[at..], true);
        if *open == b'{' {
            let quoted = quote(at);
            let name = rest[at..].iter().take(NAME).position(|b| *b == b':');
            let first = at + name.filter(|_| quoted > 0)? + 1;
            // (The first one, when it looks like a login, else the one that is called so.)
            let own = &rest[first + blank(&rest[first..], true)..];
            let own = own.strip_prefix(b"\"").unwrap_or(own);
            let len = own.iter().take(VALUE).take_while(|b| !b"\"\\,}".contains(b)).count();
            let is_it = looks_like_one(&String::from_utf8_lossy(&own[..len]));
            at = field_of(rest, at).filter(|_| !is_it).unwrap_or(first);
            at += blank(&rest[at..], true);
        }
    }
    if after(at, b"\"\"\"") || after(at, b"'''") {
        at += 3;
        at += blank(&rest[at..], true);
    } else {
        at += quote(at);
    }
    let bytes = after(at, b"@ByteArray(");
    for scheme in [&b"<![CDATA["[..], b"@ByteArray(", b"bearer ", b"basic ", b"token ", b"oauth ", b"bot "] {
        if after(at, scheme) {
            at += scheme.len();
        }
    }
    let value = &rest[at..];
    let ends = |b: &u8| b"\"'\r\n<>,;}]&".contains(b) || (bytes && *b == b')');
    let len = value.iter().take(VALUE).position(ends);
    Some((&value[..len.unwrap_or(value.len().min(VALUE))], len.is_some() || value.len() >= VALUE))
}

/// Where the value of the field begins that has the login, in an object that begins at `at`: `{"expires": 1, "access": "…"}`.
fn field_of(rest: &[u8], at: usize) -> Option<usize> {
    let own = &rest[at..rest.len().min(at + VALUE)];
    let own = &own[..own.iter().position(|b| *b == b'}').unwrap_or(own.len())];
    (0..own.len()).filter(|i| own[*i] == b'"').find_map(|i| {
        let name = own[i + 1..].split(|b| !b.is_ascii_alphabetic()).next().unwrap_or_default();
        let behind = i + 1 + name.len();
        let sign = own[behind..].iter().position(|b| !b"\\\" \t\r\n".contains(b))? + behind;
        let is = own[sign] == b':' && FIELDS.iter().any(|f| name.eq_ignore_ascii_case(f));
        is.then_some(at + sign + 1)
    })
}

/// Where a tag's content begins, from inside of it on: after its other attributes, and after a tag that only says that
/// this is the value. None: it has no content, or its value is an attribute that comes next.
fn after_attributes(rest: &[u8]) -> Option<usize> {
    let end = rest.iter().take(500).position(|b| matches!(b, b'<' | b'>'))?;
    if rest[end] == b'<' || rest[..end].ends_with(b"/") || rest.trim_ascii_start().starts_with(b"value") {
        return None;
    }
    let mut at = end + 1;
    at += blank(&rest[at..], true);
    let tags = [&b"<value>"[..], b"<string>"];
    let is = |t: &&&[u8]| rest[at..].get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t));
    at += tags.iter().find(is).map_or(0, |t| t.len());
    Some(at)
}

/// Whether there is one word to the end of the line, or to a remark.
fn is_one_word(rest: &[u8]) -> bool {
    let line = rest_of_line(rest).trim_ascii();
    let end = line.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(line.len());
    let more = line[end..].trim_ascii_start();
    end > 0
        && (more.is_empty()
            || line[..end].ends_with(b";")
            || more.starts_with(b"//")
            || more.starts_with(b"#")
            || more.starts_with(b";"))
}

/// `://someone:password@somewhere`, `://token@somewhere`
fn is_in_an_address(text: &[u8]) -> bool {
    let Some(rest) = text.strip_prefix(b"://") else { return false };
    let part = |b: &u8| b.is_ascii_graphic() && !b"/\"'<>?#".contains(b);
    let who = &rest[..rest.iter().take(NAME).take_while(|b| part(b)).count()];
    let Some(end) = who.iter().rposition(|b| *b == b'@') else { return false };
    let Some(colon) = who[..end].iter().position(|b| *b == b':') else {
        return end + 1 < who.len() && looks_like_one(&String::from_utf8_lossy(&who[..end]));
    };
    let password = &who[colon + 1..end];
    if looks_like_one(&String::from_utf8_lossy(&who[..colon])) {
        return end + 1 < who.len();
    }
    // (`http://user:{password}@host` is a pattern, `%40` a letter.)
    let filled_in = password.starts_with(b"$")
        || password.iter().any(|b| b"{}".contains(b))
        || password.iter().all(|b| *b == b'*')
        || (password.starts_with(b"%") && password.ends_with(b"s") && password.len() <= 4);
    // (… and `user:password@host` is what a manual says.)
    let named = password.eq_ignore_ascii_case(b"password");
    !password.is_empty() && !named && !filled_in && end + 1 < who.len()
}

/// `://discord.com/api/webhooks/123/…`: whoever has the address may write there.
fn is_a_webhook(text: &[u8]) -> bool {
    let Some(rest) = text.strip_prefix(b"://") else { return false };
    let address = &rest[..rest.iter().take(NAME).take_while(|b| b.is_ascii_graphic() && !b"\"'<>".contains(b)).count()];
    let after = |what: &[u8]| address.windows(what.len()).position(|w| w == what).map(|i| &address[i + what.len()..]);
    let key = after(b"/api/webhooks/").or_else(|| after(b"hooks.slack.com/services/"));
    key.is_some_and(|k| k.split(|b| *b == b'/').any(|p| looks_like_one(&String::from_utf8_lossy(p))))
}

/// Whether it is like what a store or a server gives out: not a word, a number, a path or a file's name.
fn looks_like_one(v: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"+/=_-.~:%|!$#@*^?".contains(&b);
    if !(LOGIN..=VALUE).contains(&v.len()) || !v.bytes().all(fits) {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    // (What is written in 64 letters may begin with a `/` too.)
    let from_the_top = lower.starts_with('/') && !lower.ends_with('=') && lower[1..].contains(['/', '.']);
    let is_path = from_the_top
        || ["./", "../", "http:", "https:"].iter().any(|p| lower.starts_with(p))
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
    let a_number = |p: &[u8]| p.iter().filter(|b| b.is_ascii_hexdigit()).count() >= 32;
    v.as_bytes().split(|b| !b.is_ascii_hexdigit() && *b != b'-').any(a_number)
        || v.as_bytes().split(|b| !b.is_ascii_alphanumeric() && !b"+/=".contains(b)).any(is_random)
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
    // (In one case capitals don't show where words begin, so there digits in more than one place are enough: words put
    // together have a number at most.)
    let has = |what: fn(&u8) -> bool| piece.iter().any(what);
    let one_case = has(u8::is_ascii_lowercase) != has(u8::is_ascii_uppercase);
    let numbers = piece.split(|b| !b.is_ascii_digit()).filter(|n| !n.is_empty()).count();
    // (Only letters: a language has more vowels than chance.)
    let vowels = piece.iter().filter(|b| b"aeiouAEIOU".contains(b)).count();
    let letters = piece.iter().filter(|b| b.is_ascii_alphabetic()).count();
    let few = vowels * 100 < letters * 27;
    let no_words = few && (piece.len() >= 24 || (numbers == 1 && piece.len() >= LOGIN));
    // Words are longer than what chance puts together. (Below three on average: of 20 random letters and digits 94 in a
    // hundred are, of 43 more than 97; of 1,300 names of files of this length none.)
    words * 3 > piece.len() || (one_case && (numbers > 1 || no_words))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(path: &str, text: &[u8]) -> bool {
        let t = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(t.path(), text).unwrap();
        is_read(path, text.len() as u64)
            && holds_one(&File::open(t.path()).unwrap(), text.len() as u64, has_texts(path)).unwrap()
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
                ("a.cfg", format!("cl_token \"{v}\"\n")),
                ("user.config", format!("<setting name=\"Token\" serializeAs=\"String\">\n <value>{v}</value>")),
                ("a.prefs", format!("<pref name=\"token\" type=\"string\">{v}</pref>")),
                ("a.json", format!("{{\"name\":\"token\",\"value\":\"{v}\"}}")),
                ("a.json", format!("[{{ \"Key\": \"token\",\n \"Value\": \"{v}\" }}]")),
                ("a.json", format!("{{\"tokens\": {{\"me\": \"{v}\"}}}}")),
                ("a.json", format!("{{\"tokens\": [\"{v}\"]}}")),
                ("a.json", format!("{{\"token\": \"{}\"}}", v.replace('=', "\\u003d").replace('+', "\\u002B"))),
                ("a.ini", format!("secret_key={v}")),
                ("a.ini", format!("AuthKey={v}")),
                ("a.ini", format!("pass={v}")),
                ("a.json", format!("{{\"Authorization\": \"Bearer {v}\"}}")),
                ("a.yml", format!("token: >-\n  {v}\n")),
                ("a.toml", format!("token = \"\"\"\n{v}\"\"\"")),
                (".git/config", format!("url = https://{v}@code.example/x.git")),
                ("a.ini", format!("token={v}!$")),
                ("settings.json.bak", format!("{{\"token\":\"{v}\"}}")),
                ("a.ini.old~", format!("token={v}")),
                ("game.log", format!("GET /x?token={v} 200")),
                ("game.log.1", format!("GET /x?token={v} 200")),
                ("config.json.20240101", format!("{{\"token\":\"{v}\"}}")),
                ("a.jsonc", format!("{{\"token\":\"{v}\"}}")),
                ("a.ini", format!("token = {v}   # mine")),
                ("a.yml", format!("token: {v} # mine")),
                ("game.log", format!("access_token={v} expires=3600")),
                ("a.cfg", format!("sv_setsteamaccount {v}")),
                ("a.ini", format!("twitch_stream_key={v}\nx=1")),
                ("a.json", format!("{{\"oauth\": \"{v}\"}}")),
                ("a.json", format!("{{\"sessionTicket\": \"{v}\"}}")),
                ("a.json", format!("{{\"cookieSecret\": \"{v}\"}}")),
                ("a.json", format!("{{\"ticketSession\": \"{v}\"}}")),
                ("a.json", format!("{{\"accessTokenSecret\": \"{v}\"}}")),
                ("a.json", format!("{{\"session\": {{\"id\": \"{v}\", \"value\": 1}}}}")),
                ("a.ini", format!("# token={v}")),
                ("a.json", format!("{{\"credentials\": \"{v}\"}}")),
                ("a.ini", format!("jwt={v}")),
                ("a.json", format!("{{\"Authorization\": \"token {v}\"}}")),
                ("a.json", format!("{{\"token\": {{\"expires\": 1, \"access\": \"{v}\"}}}}")),
                ("a.json", format!("{{\"key\": \"token\", \"type\": \"string\", \"value\": \"{v}\"}}")),
                ("a.json", format!("{{\"value\": \"{v}\", \"key\": \"token\"}}")),
                ("a.config", format!("<add value=\"{v}\" key=\"token\"/>")),
                ("a.xml", format!("<token><![CDATA[{v}]]></token>")),
                ("a.conf", format!("token=@ByteArray({v})")),
                ("a.reg", format!("\"auth_token_h41252\"=\"{v}\"")),
                ("a.ini", format!("token2={v}")),
                ("a.ini", format!("url=https://{v}:@code.example/x.git")),
                ("Q/lang/de.json", format!("{{\"token\": \"{v}\"}}")),
            ] {
                assert!(holds(path, text.as_bytes()), "{text}");
                // … and as Windows writes text.
                let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain(text.bytes().flat_map(|b| [b, 0])).collect();
                assert!(holds(path, &wide), "{text}");
            }
        }
    }

    #[test]
    fn a_login_isnt_taken_for_a_path() {
        assert!(holds("a.ini", format!("token=/{TOKEN}").as_bytes()));
        assert!(holds("a.ini", format!("token=/{TOKEN}/ab=").as_bytes()));
        assert!(!holds("a.ini", b"token=/usr/share/quest/a8f3Kd93jfLs02mXq7Zt"));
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
            "http://someone@x.example",
            "{\"menu.password\": \"Password:\", \"a.password\": \"Enter your password\"}",
            "\"SavePassword\"=dword:00000001",
            "Token of the old king\nSecret doors open at night\nPassword reset",
            "The password is under the stone",
            "{\"pass\": \"shadow\", \"passes\": [\"a8f3Kd93jfLs02mXq7Zt\"]}",
            "<item name=\"token\" icon=\"token_gold.png\"/><id>a8f3Kd93jfLs02mXq7Zt</id>",
            "<item name=\"secret\" kind=\"door\">Behind the stairs</item>",
            "{\"name\": \"token\", \"id\": \"a8f3Kd93jfLs02mXq7Zt\"}",
            "{\"tokens\": {\"gold\": 5, \"id\": \"a8f3Kd93jfLs02mXq7Zt\"}}",
            "http://username:password@x.example",
            "http://%s:%s@x.example",
            "{\"token\": \"item_ancientsword02\", \"secret\": \"questitemgolden01\"}",
            "secret=level3hiddenpassage",
            "token=textures/items/ancientsword02",
            "secret=loc.weapon.ancientsword02.name",
            "{\"pass\": \"shadowcasterpass2x\"}",
            "secret=thehiddenpassagebelowthelighthouse",
            "{\"password\": {\"x\": 10, \"y\": 4}}",
            "{\"password\": {\"type\": \"string\"}}",
            "# password: your password",
            "; password =",
            "mypassword reset",
            "password=Passwort",
            "UI_servers_password = \"Kennwort\"",
            "forgotPassword=Forgot it?",
            "{\"wrongPassword\": \"That is wrong\"}",
            "{\"password\": \"Contraseña\", \"a.password\": \"Mot de passe\"}",
            "https://discord.com/api/webhooks/about",
            "auth=none\ncookie=chocolate\nticket=ticket_gold_01",
        ] {
            assert!(!holds("a.ini", text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn a_password_may_be_short_in_a_small_file() {
        for text in [
            "\"Password\" : \"my cat\"",
            "<passwd>x</passwd>",
            "db.password: 12",
            "rcon_password \"cat\"",
            "seta rconPassword \"cat\"",
            "  sv_password cat // for friends",
            "password \"cat\"",
            "pwd=cat",
            "mypassword=password1",
            "<setting name=\"Password\" serializeAs=\"String\"><value>cat</value></setting>",
            "{\"name\":\"password\",\"value\":\"cat\"}",
            "\"Password\"=hex:63,61,74",
            "rconpassword cat",
            "exec x; rcon_password \"cat\"",
            "rcon_password cat; exec x",
            "passphrase: my cat",
            "stream_password: cat",
            "StreamPassword: cat",
            "txtPassword: cat",
            "confirm_password: cat",
            "ui.server.password: cat",
            "password: enclave",
            "password: )cat",
            "{\"password\": {\"value\": \"cat\"}}",
            "{\"password\": {\"expires\": 1, \"value\": \"cat\"}}",
            "#password: cat",
            "; password: cat",
            "password2: cat",
        ] {
            assert!(holds("a.cfg", text.as_bytes()), "{text}");
            let long = [text.as_bytes(), &vec![b'\n'; SMALL as usize]].concat();
            if !text.contains('=') {
                assert!(!holds("a.cfg", &long), "{text}: in a large file it has to look like one");
            }
        }
        // … or have its line for itself, as in an emulator's settings.
        let long = [&vec![b'\n'; SMALL as usize][..], b"cheevos_password = \"cat\"\nx = y\n"].concat();
        assert!(holds("retroarch.cfg", &long));
        let long = [format!("password={TOKEN}").as_bytes(), &vec![b'\n'; SMALL as usize]].concat();
        assert!(holds("a.cfg", &long));
        for password in ["cat", "p%40ssw0rd", "p$ss*"] {
            assert!(holds(".git/config", format!("url = https://me:{password}@code.example/x.git").as_bytes()));
        }
    }

    /// A game's texts speak of passwords in every language.
    #[test]
    fn a_translation_isnt_a_password() {
        for path in [
            "Q/lang/de.json",
            "Q/data/locales/fr/ui.yml",
            "Q/strings.xml",
            "Q/values-es/strings.xml",
            "Q/messages_ru.properties",
            "Q/ja.json",
            "Q/pt-BR.ini",
        ] {
            assert!(has_texts(path) && !holds(path, b"{\"password\": \"Bitte eingeben\"}\npassword=Geheim"), "{path}");
        }
        for path in [
            "Text Adventure/server.cfg",
            "Lost in Translation/a.ini",
            "Q/id.json",
            "Q/it.ini",
            "Q/no_steam.ini",
            "Q/messages.cfg",
            "Q/text.txt",
            "de.json",
        ] {
            assert!(!has_texts(path), "{path}");
        }
        for path in ["Q/server.cfg", "Q/config/context.json", "Q/it_works/settings.json", "Q/user.config", "Q/de"] {
            assert!(!has_texts(path), "{path}");
        }
    }

    #[test]
    fn the_address_of_a_webhook_is_a_login() {
        let key = "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5bC7dE9fG1hJ3kL5mN7pQ9rS1tU3v";
        let text = format!("{{\"report\": \"https://discord.com/api/webhooks/123456789012345678/{key}\"}}");
        assert!(holds("a.json", text.as_bytes()));
    }

    /// Chance puts letters together otherwise than a language does.
    #[test]
    fn a_long_login_may_be_all_letters() {
        assert!(holds("a.ini", b"token=qzxkvbtrwpmsdhfgjlcnytrbvkxwqzpdmsfghtrw"));
        // (A number in one place only.)
        assert!(holds("a.ini", b"secret=JBSWY3DPEHPKXTQM") && holds("a.ini", b"token=kqzxwtr7bnmplvdc"));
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
        assert!(holds_one(&f, MOST + 1, false).unwrap(), "too large to be read");
    }

    #[test]
    fn a_private_key_is_found_and_a_public_one_isnt() {
        let key = "x\n-----BEGIN RSA PRIVATE KEY-----\nabc";
        for path in ["server.key", "a/b.pem", "deploy", "notes.txt", ".hidden", "settings.json"] {
            assert!(holds(path, key.as_bytes()), "{path}");
        }
        assert!(holds("a.ppk", b"PuTTY-User-Key-File-3: ssh-ed25519"));
        assert!(!holds("chitin.key", b"KEY V1  \0\0\0"));
        // Without letters: PKCS #8, #1 and #12, a password store. A certificate isn't private, nor a game's effects.
        for (path, head) in [
            ("a.der", &[0x30, 0x82, 4, 0xbd, 2, 1, 0, 0x30, 0x0d][..]),
            ("a.key", &[0x30, 0x82, 4, 0xa4, 2, 1, 0, 2, 0x82]),
            ("a.pfx", &[0x30, 0x82, 9, 0xc1, 2, 1, 3, 0x30]),
            ("a.kdbx", &[3, 0xd9, 0xa2, 0x9a, 0x67]),
            ("a.der", &[0x30, 0x77, 2, 1, 1, 4, 0x20, 1]),
            ("b.der", &[0x30, 0x2e, 2, 1, 0, 0x30, 5, 6]),
        ] {
            assert!(holds(path, head), "{path}");
        }
        assert!(!holds("a.cer", &[0x30, 0x82, 3, 0x55, 0x30, 0x82, 2, 0x3d]) && !holds("fire.pfx", b"(\nParticleFX"));
        // A program asks for one, and has none.
        assert!(!holds("game", b"\x7fELF\0Password=x\0") && !holds("tool", b"MZ\0Password=x\0"));
        assert!(!holds("ca.pem", b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"));
        // (What isn't read goes.)
        assert!(!is_read("data.pak", 10) && !is_read("start.sh", 10) && !is_read("game", SMALL + 1));
        assert!(is_read("ca.pem", SMALL + 1) && !is_read("ca.pem", KEYS_MOST + 1));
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
            "Q/cookies.sqlite.bak",
            "Q/id_rsa.1",
        ] {
            assert!(by_name(path), "{path}");
        }
        for path in ["Q/cookies.png", "Q/id_rsa.pub", "Q/environment.json", "Q/token.png", "Q/ssfn", "Q/tokens/a.dat"] {
            assert!(!by_name(path), "{path}");
        }
    }

    #[test]
    fn the_engines_own_files_go() {
        for path in [
            "Q/x_Data/Mono/etc/mono/2.0/machine.config",
            "etc/mono/4.5/web.config",
            "Q/x_Data/StreamingAssets/EOS/EpicOnlineServicesConfig.json",
        ] {
            assert!(!is_read(path, 10), "{path}");
        }
        for path in
            ["Q/web.config", "Q/etc/mono/web.config", "Q/etc/mono/4.5/own.config", "Q/notetc/mono/4.5/web.config"]
        {
            assert!(is_read(path, 10), "{path}");
        }
    }
}
