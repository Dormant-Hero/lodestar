//! Keys, tokens and passwords (API keys for artwork and metadata, the Steam Web API key,
//! RetroAchievements, the RomM server, add-on secrets) are kept out of config.toml: in the
//! desktop's keyring (`service`, the Secret Service API that KDE Wallet and GNOME Keyring
//! provide) or, on a desktop without one, in a private keys file (`file`).
//!
//! In memory the values stay where the rest of Lodestar reads them (`Config`'s fields), so every
//! user works as before; they are never written to config.toml (`#[serde(skip_serializing)]`).
//! A [`Keeper`] thread does every keyring call (an unlock waits for the user), and reports back:
//!
//! - At start it reads what is stored, moves the keys a keys file still holds to a keyring it
//!   can use now, and moves the keys an older config.toml still holds. A key leaves config.toml
//!   only once the store has it and gave it back (`Report::moved`); until then `Config::save`
//!   writes it back where it was.
//! - After that the app hands it every secret the config has whenever the settings are saved
//!   (`Keeper::sync`), and it stores what changed and removes what was cleared.
//! - A keyring that can't be used now (left locked, not answering) never leaves a key without a
//!   place: the keys file takes it until the keyring can (see worker.rs). One that isn't there
//!   at start may only be starting: it is waited for a while, and read when it comes up.
//! - Keys config.toml says the keyring holds that it doesn't give back are never taken for
//!   deleted: Settings says the keyring didn't give them back ([`Missing`]), and nothing is
//!   written over them. The user may keep keys in the keys file instead ([`Place::OwnFile`]).
//! - A config.toml that can't be read as settings gives no key: none is taken from it, and when
//!   it mentions any ([`mentions`]), no copy of it is kept either. Settings names the keys it
//!   named to type again ([`KeysLost`]).

mod file;
mod service;
mod worker;

pub use service::{Bus, provider_named, provider_word};

use crate::config::Config;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Changed keys that no store can take (the keys file couldn't be read).
pub const NOT_KEPT: &str = "Lodestar can't save keys right now, so keys you change are used only until Lodestar closes";

/// One of Lodestar's own secrets: its name in the keyring and keys file, what the keyring shows
/// for it, and where it sat in config.toml before (the config field has the same name).
pub struct Known {
    pub name: &'static str,
    pub label: &'static str,
    pub path: [&'static str; 2],
    get: fn(&Config) -> &Option<String>,
    slot: fn(&mut Config) -> &mut Option<String>,
}

macro_rules! known {
    ($name:expr, $label:literal, $section:ident . $field:ident) => {
        Known {
            name: $name,
            label: $label,
            path: [stringify!($section), stringify!($field)],
            get: |c| &c.$section.$field,
            slot: |c| &mut c.$section.$field,
        }
    };
}

pub const KNOWN: &[Known] = &[
    known!("steamgriddb-key", "SteamGridDB API key", metadata.steamgriddb_key),
    known!("igdb-client-id", "IGDB client ID", metadata.igdb_client_id),
    known!("igdb-client-secret", "IGDB client secret", metadata.igdb_client_secret),
    known!("thegamesdb-key", "TheGamesDB API key", metadata.thegamesdb_key),
    known!("steam-web-api-key", "Steam Web API key", achievements.steam_web_api_key),
    known!("retroachievements-api-key", "RetroAchievements Web API key", achievements.ra_api_key),
    known!("romm-token", "RomM API token", romm.token),
    known!("romm-username", "RomM username", romm.username),
    known!("romm-password", "RomM password", romm.password),
    known!(SHARING_KEY, "key for sharing between your PCs", sharing.identity_key),
];

/// This Lodestar's own key for sharing (`sharing::identity`). Lodestar makes it itself, so nobody
/// can type it again: the page for sharing says so when it is missing, not the notices about keys.
pub const SHARING_KEY: &str = "sharing-key";

const ADDON_PREFIX: &str = "addon/";

/// The name of add-on `id`'s secret setting `key`.
pub fn addon_name(id: &str, key: &str) -> String {
    format!("{ADDON_PREFIX}{id}/{key}")
}

fn split_addon_name(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix(ADDON_PREFIX)?.split_once('/')
}

/// A name this Lodestar keeps (a newer version's secrets are left alone).
fn is_ours(name: &str) -> bool {
    KNOWN.iter().any(|k| k.name == name) || split_addon_name(name).is_some()
}

/// How a notice names secret `name`: "your Steam Web API key", "the foo add-on's token".
pub fn said(name: &str) -> String {
    match (KNOWN.iter().find(|k| k.name == name), split_addon_name(name)) {
        (Some(k), _) => format!("your {}", k.label),
        (None, Some((id, key))) => format!("the {id} add-on's {key}"),
        _ => name.to_string(),
    }
}

/// What the keyring shows for `name`.
pub fn label(name: &str) -> String {
    match (KNOWN.iter().find(|k| k.name == name), split_addon_name(name)) {
        (Some(k), _) => format!("Lodestar: {}", k.label),
        (None, Some((id, key))) => format!("Lodestar: {id} add-on, {key}"),
        _ => format!("Lodestar: {name}"),
    }
}

fn set(v: &str) -> bool {
    !v.trim().is_empty()
}

/// Every secret `c` holds, by name (blank ones left out).
pub fn in_config(c: &Config) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = KNOWN
        .iter()
        .filter_map(|k| (k.get)(c).as_ref().filter(|v| set(v)).map(|v| (k.name.to_string(), v.clone())))
        .collect();
    for (id, values) in &c.addons.secrets {
        for (key, v) in values.iter().filter(|(_, v)| set(v)) {
            out.insert(addon_name(id, key), v.clone());
        }
    }
    out
}

/// Put the stored `values` into `c` where it has nothing yet (a key typed in the meantime wins).
pub fn fill_config(c: &mut Config, values: &BTreeMap<String, String>) {
    for (name, v) in values {
        if let Some(k) = KNOWN.iter().find(|k| k.name == name) {
            let slot = (k.slot)(c);
            if slot.as_deref().is_none_or(|s| !set(s)) {
                *slot = Some(v.clone());
            }
        } else if let Some((id, key)) = split_addon_name(name) {
            let m = c.addons.secrets.entry(id.to_string()).or_default();
            if m.get(key).is_none_or(|s| !set(s)) {
                m.insert(key.to_string(), v.clone());
            }
        }
    }
}

/// Where secret `name` sat in config.toml.
fn toml_path(name: &str) -> Option<Vec<&str>> {
    if let Some(k) = KNOWN.iter().find(|k| k.name == name) {
        return Some(k.path.to_vec());
    }
    let (id, key) = split_addon_name(name)?;
    Some(vec!["addons", "settings", id, key])
}

/// Put `value` back at `name`'s place in a config table (a key not moved yet, `Config::save`).
pub fn put_in_table(t: &mut toml::Table, name: &str, value: &str) {
    let Some((last, parents)) = toml_path(name).and_then(|p| {
        let (l, ps) = p.split_last()?;
        Some((l.to_string(), ps.iter().map(|s| s.to_string()).collect::<Vec<_>>()))
    }) else {
        return;
    };
    let mut at = t;
    for p in parents {
        let entry = at.entry(p).or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let Some(next) = entry.as_table_mut() else { return };
        at = next;
    }
    at.insert(last, toml::Value::String(value.to_string()));
}

/// Remove the value at `path` (keys below `t`), also from every table of an array of tables
/// on the way (`[[romm]]`); true when it was there.
fn take_path(t: &mut toml::Table, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else { return false };
    if rest.is_empty() {
        return t.remove(*first).is_some();
    }
    match t.get_mut(*first) {
        Some(toml::Value::Table(inner)) => take_path(inner, rest),
        // Every one of them, not only up to the first that had it.
        Some(toml::Value::Array(items)) => items
            .iter_mut()
            .filter_map(toml::Value::as_table_mut)
            .fold(false, |took, inner| take_path(inner, rest) | took),
        _ => false,
    }
}

/// Remove `name` from a config table; true when it was there.
fn take_from_table(t: &mut toml::Table, name: &str) -> bool {
    toml_path(name).is_some_and(|path| take_path(t, &path))
}

/// Config `text` that is valid TOML, written out again without the secrets `names` (for an
/// older Lodestar's `config.toml.bak`). None when it holds none of them, or isn't valid TOML.
pub fn without_keys(text: &str, names: &[String]) -> Option<String> {
    let mut t = toml::from_str::<toml::Table>(text).ok()?;
    // Every one taken out (`any` would stop at the first).
    let took = names.iter().filter(|n| take_from_table(&mut t, n)).count();
    (took > 0).then(|| toml::to_string_pretty(&t).unwrap_or_default())
}

/// Config `text` holds any of the secrets `names`: when it is valid TOML, at their places, and
/// anywhere what is left mentions a key ([`mentions`]); when it isn't, anywhere it mentions one.
pub fn holds_any(text: &str, names: &[String]) -> bool {
    let without = without_keys(text, names);
    without.is_some() || mentions(without.as_deref().unwrap_or(text), names).any
}

/// What a credential is called, in any part of a word: "steam_web_api_key", "apiKey",
/// "authToken", "client_secret".
pub const CREDENTIAL_WORDS: &[&str] = &["key", "token", "secret", "password", "passwd", "credential", "auth"];

/// The settings config.toml keeps that are named like credentials but hold only the names of
/// keys, never a key: the guard test's allowlist. The scan of text that couldn't be read leaves
/// out only those that are lists or a table, and only at their places ([`names_only`]).
#[cfg(test)]
pub const NAMES_ONLY: &[&str] = &[
    // The names of the keys kept in the keyring.
    "keys_in_keyring",
    // The names of keys the user cleared while a copy stayed in the keyring.
    "keys_cleared",
    // The names of keys the keyring didn't give back that the user doesn't want asked for.
    "keys_dismissed",
    // The keys a config.toml Lodestar couldn't read named, for Settings to ask for.
    "keys_lost",
    "keys_lost.names",
    "keys_lost.no_copy",
    "keys_lost.stale_option",
    "keys_lost.old_copy_removed",
];

/// `name` (a setting's name or whole path) says it holds a credential.
pub fn looks_like_a_credential(name: &str) -> bool {
    let name = name.to_lowercase();
    CREDENTIAL_WORDS.iter().any(|w| name.contains(w))
}

/// What config text that couldn't be read as settings says about keys.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mentions {
    /// The secrets it names (of those looked for), by name.
    pub names: BTreeSet<String>,
    /// It names a key, token or password of any kind: one of `names`, or anything named like a
    /// credential.
    pub any: bool,
}

/// What config `text` that couldn't be read as settings says about keys. The text is read as
/// plain words, never as TOML, so no way of writing it (or breaking it) can hide a key's name.
/// A secret of `names` (Lodestar's own, the add-ons' secret settings) counts when its setting's
/// name is a word of the text, in any case (`password`, `"Password "`, `romm.password`, but not
/// `ra_username` for RomM's `username`); a credential word counts anywhere. The lists of key
/// names config.toml keeps are left out first, only as Lodestar writes them ([`names_only`]).
pub fn mentions(text: &str, names: &[String]) -> Mentions {
    // A character that shows as nothing may sit inside a name (`pass\u{200b}word`) or between
    // two (`x\u{200b}pin`): both readings count.
    let texts = [plain_words(text, false), plain_words(text, true)];
    let words: BTreeSet<&str> =
        texts.iter().flat_map(|t| t.split(|c: char| !is_word_char(c))).filter(|w| !w.is_empty()).collect();
    let names: BTreeSet<String> = names
        .iter()
        .filter(|n| setting_name(n).is_some_and(|key| words.contains(key.to_lowercase().as_str())))
        .cloned()
        .collect();
    let any = !names.is_empty() || texts.iter().any(|t| CREDENTIAL_WORDS.iter().any(|w| t.contains(w)));
    Mentions { names, any }
}

/// The name of secret `name`'s setting: "password" for "romm-password", "api_key" for
/// "addon/foo/api_key".
fn setting_name(name: &str) -> Option<&str> {
    match (KNOWN.iter().find(|k| k.name == name), split_addon_name(name)) {
        (Some(k), _) => Some(k.path[1]),
        (None, Some((_, key))) => Some(key),
        _ => None,
    }
}

/// A character of a key's name as it is written: a word's, and dots and slashes
/// ("addon/com.x/api_key", "keys_lost.names").
fn is_name_char(c: char) -> bool {
    is_word_char(c) || c == '.' || c == '/'
}

/// A character of a setting's name as words are split: letters, digits, `_` and `-`.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// `text` as plain words to search: in lower case, with escapes read (`pass\u0077ord`) and
/// characters that show as nothing left out (`pass\u{200b}word`, also the NUL bytes of a file
/// saved as UTF-16 or UTF-32), and without the lists of key names config.toml keeps, as Lodestar
/// writes them ([`names_only`]). `split`: those characters part words instead.
fn plain_words(text: &str, split: bool) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (c, len) = match c {
            // An escape is ASCII: as many bytes as characters.
            '\\' => unescape(&rest[1..]).map_or((c, 1), |(e, len)| (e, 1 + len)),
            _ => (c, c.len_utf8()),
        };
        match shows_as_nothing(c) {
            false => plain.push(c),
            true if split => plain.push(' '),
            true => {}
        }
        rest = &rest[len..];
    }
    let mut out = String::with_capacity(plain.len());
    let mut at = 0;
    while let Some(c) = plain[at..].chars().next() {
        if !is_name_char(c) {
            out.push(c);
            at += c.len_utf8();
            continue;
        }
        let end = plain[at..].find(|c: char| !is_name_char(c)).map_or(plain.len(), |n| at + n);
        let token = &plain[at..end];
        out.push_str(if names_only(&plain[..at], token, &plain[end..]) { " " } else { token });
        at = end;
    }
    out.to_lowercase()
}

/// The setting of the key names config.toml keeps that is a table (`[keys_lost]`); the others are
/// lists of names (`keys_in_keyring = [...]`).
const NAMES_ONLY_TABLE: &str = "keys_lost";

/// The lists of key names config.toml keeps outside any table, by their whole paths.
const NAMES_LISTS: &[&str] = &["keys_in_keyring", "keys_cleared", "keys_dismissed", "keys_lost.names"];

/// Word `token` of config text, between `before` and `after`, is part of a list of key names as
/// Lodestar writes it, at its own place: the setting of such a list (`keys_in_keyring = [` at
/// the start of a line outside any table), the table `[keys_lost]` on a line of its own, or a
/// secret's name as an item of one of those lists (`= ["romm-password",`). Only exactly so:
/// written any other way (`KEYS_LOST = "..."`, `romm-password = "..."`, `"addon/x/pin" = "..."`,
/// a table `["romm-password"]`, such a list under another table or as another list) it may hold
/// a key and counts.
fn names_only(before: &str, token: &str, after: &str) -> bool {
    fn blanks(s: &str) -> &str {
        s.trim_start_matches([' ', '\t'])
    }
    if let Some(q) = before.chars().next_back().filter(|q| matches!(q, '"' | '\'')) {
        let item = after.strip_prefix(q).map(|rest| rest.trim_start_matches(LIST_SPACE));
        return is_ours(token)
            && item.is_some_and(|rest| rest.starts_with([',', ']']))
            && in_names_list(&before[..before.len() - 1]);
    }
    if token == NAMES_ONLY_TABLE {
        let header = before.strip_suffix('[').is_some_and(at_line_start);
        return header && after.strip_prefix(']').is_some_and(|rest| at_line_end(blanks(rest)));
    }
    is_names_list(before, token) && blanks(after).strip_prefix('=').is_some_and(|value| blanks(value).starts_with('['))
}

/// What may part the items of a list: blanks and line ends.
const LIST_SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// Config text `before` ends inside one of the lists of key names, after its opening bracket and
/// the secrets' names before this one (`keys_in_keyring = [` or `keys_cleared = ["romm-token", `):
/// never a table's name (`["romm-password"]`, `[a."addon/x/key"]`), another list, nor anything
/// else.
fn in_names_list(before: &str) -> bool {
    let mut rest = before.trim_end_matches(LIST_SPACE);
    loop {
        if let Some(open) = rest.strip_suffix('[') {
            let Some(setting) = open.trim_end_matches([' ', '\t']).strip_suffix('=') else { return false };
            let setting = setting.trim_end_matches([' ', '\t']);
            let start = setting.trim_end_matches(is_name_char).len();
            return is_names_list(&setting[..start], &setting[start..]);
        }
        // The item before this one: `"name",`.
        let Some(item) = rest.strip_suffix(',').map(|r| r.trim_end_matches(LIST_SPACE)) else { return false };
        let Some(q) = item.chars().next_back().filter(|q| matches!(q, '"' | '\'')) else { return false };
        let item = &item[..item.len() - 1];
        let Some(start) = item.rfind(q) else { return false };
        if !is_ours(&item[start + 1..]) {
            return false;
        }
        rest = item[..start].trim_end_matches(LIST_SPACE);
    }
}

/// Setting `name`, written after config text `before`, is one of the lists of key names at its
/// own place, at the start of its line: `keys_in_keyring`, `keys_cleared`, `keys_dismissed` or `keys_lost.names`
/// outside any table, or `names` under `[keys_lost]`.
fn is_names_list(before: &str, name: &str) -> bool {
    // The names first: the table is looked for only for these.
    if !(NAMES_LISTS.contains(&name) || name == "names") || !at_line_start(before) {
        return false;
    }
    match table_line(before) {
        None => NAMES_LISTS.contains(&name),
        Some(header) => header == "[keys_lost]" && name == "names",
    }
}

/// Config text `before` ends at the start of a line, but for blanks.
fn at_line_start(before: &str) -> bool {
    let before = before.trim_end_matches([' ', '\t']);
    before.is_empty() || before.ends_with(['\n', '\r'])
}

/// Config text `after` starts at the end of a line (or of the text).
fn at_line_end(after: &str) -> bool {
    after.is_empty() || after.starts_with(['\n', '\r'])
}

/// The last line of config text `before` that starts a table (its first character but for
/// blanks is `[`), trimmed: what `before` is under. None outside any table. Any such line
/// counts, also one inside a string, so a list is never taken to be outside a table it is in.
fn table_line(before: &str) -> Option<&str> {
    before.split(['\n', '\r']).map(str::trim).rfind(|line| line.starts_with('['))
}

/// A character that shows as nothing (a zero-width space, a soft hyphen, a byte order mark, a
/// control character other than a tab or a line end) or stands for bytes that aren't text (the
/// replacement character): inside a name it would split it in two words. A file saved as UTF-16
/// or UTF-32 reads as its letters with NUL bytes between them (`p\0a\0s\0s\0...`).
fn shows_as_nothing(c: char) -> bool {
    matches!(c,
        '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{fffd}'
        | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Forget every secret config `c` was read with, and every add-on setting named like a
/// credential or like any add-on's secret setting of `names` (under whichever add-on: a
/// misspelt id or a removed add-on can't say which): settings read from a config.toml that
/// couldn't be read as a whole keep no key from it.
pub fn forget_all(c: &mut Config, names: &[String]) {
    for k in KNOWN {
        *(k.slot)(c) = None;
    }
    let secret: BTreeSet<String> =
        names.iter().filter_map(|n| split_addon_name(n)).map(|(_, k)| k.to_lowercase()).collect();
    for settings in c.addons.settings.values_mut() {
        settings.retain(|key, _| !looks_like_a_credential(key) && !secret.contains(&key.to_lowercase()));
    }
    c.addons.settings.retain(|_, settings| !settings.is_empty());
    c.secrets_in_file = Unmoved::default();
}

/// Every secret's name: Lodestar's own, and the secret settings of the add-ons `infos`.
pub fn names(infos: &[crate::addons::AddonInfo]) -> Vec<String> {
    KNOWN
        .iter()
        .map(|k| k.name.to_string())
        .chain(crate::addons::secret_fields(infos).map(|(id, key)| addon_name(id, key)))
        .collect()
}

/// What Settings and the log say about the settings files `lost` tells of, with the keys they
/// named (`keys`, as they are to be said) to type again.
pub fn lost_words(lost: &KeysLost, keys: &[String]) -> String {
    // (Nobody typed that one: see `SHARING_KEY`.)
    let keys: Vec<&str> = keys.iter().map(String::as_str).filter(|k| *k != SHARING_KEY).collect();
    let mut said = vec![];
    if lost.no_copy {
        said.push(
            "Your settings file couldn't be read. It mentioned keys, so Lodestar didn't keep a copy of it".into(),
        );
    }
    if lost.stale_option {
        said.push(
            "Lodestar couldn't read a game option in your settings file. The file mentioned keys, so Lodestar \
             didn't keep a copy of it"
                .into(),
        );
    }
    if lost.old_copy_removed {
        said.push("An old copy of your settings mentioned keys, so Lodestar removed it".into());
    }
    match &keys[..] {
        [] => {}
        [one] => said.push(format!("Type it again: {one}")),
        [init @ .., last] => said.push(format!("Type these again: {} and {last}", init.join(", "))),
    }
    said.join(". ")
}

/// The keys settings files Lodestar couldn't read mentioned, by name (never a value): a
/// config.toml it couldn't read, or an old copy of one it removed. Settings asks for each until
/// it is typed again or found in the store, or until the user dismisses it. config.toml keeps it
/// until then.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct KeysLost {
    /// config.toml couldn't be read and mentioned keys, so Lodestar kept no copy of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_copy: bool,
    /// config.toml was read but for a game option, and its text mentioned keys, so Lodestar
    /// kept no copy of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stale_option: bool,
    /// An old copy of config.toml (config.toml.bak) that couldn't be read mentioned keys, so
    /// Lodestar removed it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub old_copy_removed: bool,
    /// The keys they named, to type again.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub names: BTreeSet<String>,
}

impl KeysLost {
    pub fn is_empty(&self) -> bool {
        !self.tells_of_a_file() && self.names.is_empty()
    }

    /// It tells of a settings file Lodestar didn't keep: config.toml's copy, or an old copy.
    pub fn tells_of_a_file(&self) -> bool {
        self.no_copy || self.stale_option || self.old_copy_removed
    }
}

/// The character an escape in a basic string stands for (`after` follows the `\`), and how
/// many characters of `after` it takes: `\"`, `\n`, `w`.
fn unescape(after: &str) -> Option<(char, usize)> {
    let hex = |n: usize| {
        let digits = after.get(1..1 + n).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        Some((char::from_u32(u32::from_str_radix(digits, 16).ok()?)?, 1 + n))
    };
    let plain = match after.chars().next()? {
        'u' => return hex(4),
        'U' => return hex(8),
        'x' => return hex(2),
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'e' => '\u{1b}',
        e @ ('"' | '\\') => e,
        _ => return None,
    };
    Some((plain, 1))
}

/// Secrets config.toml still holds, by name, until the store has taken them over
/// (`Config::secrets_in_file`). `Debug` shows only the names.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Unmoved(BTreeMap<String, String>);

impl Unmoved {
    pub fn new(values: BTreeMap<String, String>) -> Unmoved {
        Unmoved(values)
    }

    pub fn add(&mut self, name: String, value: String) {
        self.0.insert(name, value);
    }

    /// The store has `name` now.
    pub fn moved(&mut self, name: &str) {
        self.0.remove(name);
    }

    pub fn values(&self) -> &BTreeMap<String, String> {
        &self.0
    }
}

impl std::fmt::Debug for Unmoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// Where the keys are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The desktop's keyring, by its everyday name when Lodestar knows it ("KDE Wallet").
    Keyring(Option<String>),
    /// The private keys file (the desktop has no keyring).
    File(PathBuf),
    /// The private keys file for now: the desktop's keyring can't be used at the moment
    /// (`why`). The keys move into it on a later start, or when Settings asks.
    FileForNow { path: PathBuf, why: Fallback },
    /// The private keys file, as the user chose in Settings: the keyring isn't looked for.
    OwnFile(PathBuf),
}

/// Why the desktop's keyring isn't used now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// The user said no to unlocking it.
    Locked,
    /// It has no default collection yet (never set up); Settings offers to set it up.
    NotSetUp,
    /// It didn't answer, or answered with an error.
    Failed,
}

/// Keys config.toml says the keyring holds (`Start::recorded`) that it didn't give back. They
/// may still be in it: nothing takes them for deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub names: BTreeSet<String>,
    pub why: MissingWhy,
}

/// What Lodestar saw of the keyring that didn't give keys back (never a guess at the cause).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingWhy {
    /// No keyring came up in the time Lodestar waited for one after its start.
    NeverCame,
    /// No keyring was on the bus when Lodestar looked, without a wait (after "Try the keyring
    /// again", or when the bus couldn't be watched).
    NotThere,
    /// The keyring didn't answer, or answered with an error.
    NoAnswer,
    /// The keyring answered, without them.
    WithoutThem,
}

/// What the keeper says after a step. `Debug` shows the keys' names only.
#[derive(Clone, Default)]
pub struct Report {
    /// Where keys go now (None only when the keeper couldn't start).
    pub place: Option<Place>,
    /// The desktop is asking the user to unlock the keyring; a later report has the answer.
    pub waiting: bool,
    /// Waiting for a keyring that wasn't there at start, or turned Lodestar away, to come up.
    pub watching: bool,
    /// No session bus could be asked for a keyring (there is none, or a test home has none).
    pub no_bus: bool,
    /// Keys the keyring should hold that it didn't give back (None: none).
    pub missing: Option<Missing>,
    /// A (re)load finished: `holds` is what was read.
    pub loaded: bool,
    /// What the store holds now (None: unknown).
    pub holds: Option<BTreeMap<String, String>>,
    /// Secrets the store now holds that config.toml still had.
    pub moved: Vec<String>,
    /// Lodestar's names in the keyring, when keys go there and it was read
    /// (`Config::keys_in_keyring` keeps them).
    pub in_keyring: Option<BTreeSet<String>>,
    /// Keys the user cleared that a copy of may still be in the keyring (`Config::keys_cleared`
    /// keeps them).
    pub cleared: Option<BTreeSet<String>>,
    /// Plain words about what didn't work, for the user.
    pub problems: Vec<String>,
    /// Something to tell the user once (a keyring that stopped answering).
    pub notice: Option<String>,
}

impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Report")
            .field("place", &self.place)
            .field("waiting", &self.waiting)
            .field("watching", &self.watching)
            .field("missing", &self.missing)
            .field("loaded", &self.loaded)
            .field("holds", &self.holds.as_ref().map(|v| v.keys().collect::<Vec<_>>()))
            .field("moved", &self.moved)
            .field("in_keyring", &self.in_keyring)
            .field("cleared", &self.cleared)
            .field("problems", &self.problems)
            .field("notice", &self.notice)
            .finish()
    }
}

enum Job {
    /// What the settings hold, and how many reads of the store (`Report::loaded`) the app had
    /// taken when it sent them.
    Sync(BTreeMap<String, String>, u64),
    /// Settings' button: unlock the keyring, set it up, or try it again.
    UseKeyring,
    /// Settings' button: keep keys in the keys file from now on.
    KeepInFile,
    /// Settings' "Dismiss": stop saying these keys weren't given back (they stay recorded).
    ForgetMissing(BTreeSet<String>),
}

/// How a keeper starts.
pub struct Start {
    /// Where to look for a keyring (None: use the keys file, as with no keyring).
    pub bus: Option<Bus>,
    pub config_dir: PathBuf,
    /// The `application` attribute of the items ("lodestar").
    pub application: String,
    /// Secrets config.toml still holds, to move.
    pub from_config: BTreeMap<String, String>,
    /// The names config.toml says the keyring holds (`Config::keys_in_keyring`).
    pub recorded: BTreeSet<String>,
    /// Keys the user cleared that a copy of may still be in the keyring (`Config::keys_cleared`).
    pub cleared: BTreeSet<String>,
    /// Recorded keys the user doesn't want asked for when the keyring doesn't give them back
    /// (`Config::keys_dismissed`).
    pub dismissed: BTreeSet<String>,
    /// How long to wait for a keyring that isn't there at start, or turns Lodestar away, to come up
    /// (zero: not at all).
    pub watch_for: Duration,
    /// The user keeps keys in the keys file (`Config::private_file_only`).
    pub own_file: bool,
    /// Called after each report (the app's repaint).
    pub wake: Box<dyn Fn() + Send>,
}

/// The secrets thread: every store call happens there, never on the UI thread.
pub struct Keeper {
    jobs: Sender<Job>,
    reports: Receiver<Report>,
    /// Closed when the thread ends.
    done: Receiver<()>,
    /// Set when quitting stops waiting: from then on the thread leaves the keys file alone.
    handed_over: Arc<AtomicBool>,
    /// Reads of the store (`Report::loaded`) handed to the caller, which fills the settings
    /// from each: a sync sent before the last one can't know the keys it read.
    loads_taken: AtomicU64,
}

impl Keeper {
    pub fn start(start: Start) -> Keeper {
        let (jobs, job_rx) = unbounded();
        let (report_tx, reports) = unbounded();
        let (done_tx, done) = crossbeam_channel::bounded::<()>(0);
        let failed = report_tx.clone();
        let handed_over = Arc::new(AtomicBool::new(false));
        let file = file::KeysFile::in_dir(&start.config_dir).until(handed_over.clone());
        let spawned = std::thread::Builder::new().name("secrets".into()).spawn(move || {
            let _done = done_tx;
            worker::run(start, file, &job_rx, &report_tx);
        });
        if let Err(e) = spawned {
            // Said like any other trouble, so nothing waits for a report that never comes.
            log::warn!("couldn't start the secrets thread: {e}");
            let _ = failed.send(Report { problems: vec![NOT_KEPT.into()], ..Default::default() });
        }
        Keeper { jobs, reports, done, handed_over, loads_taken: AtomicU64::new(0) }
    }

    /// Quitting: take no more jobs, and wait up to `timeout` for the ones handed over already.
    /// Returns whether they finished, and the reports not taken yet. From then on the keys file
    /// is the caller's: what the thread hadn't stored goes there (`keep_for_later`), and the
    /// thread, if it is still busy, changes the file no more.
    pub fn finish(self, timeout: Duration) -> (bool, Vec<Report>) {
        let Keeper { jobs, reports, done, handed_over, .. } = self;
        drop(jobs);
        let finished = !matches!(done.recv_timeout(timeout), Err(crossbeam_channel::RecvTimeoutError::Timeout));
        handed_over.store(true, Ordering::SeqCst);
        (finished, reports.try_iter().collect())
    }

    /// Store what changed in `wanted` (every secret the config holds) and remove the ones that
    /// were cleared. Keys read since the last report taken (a keyring unlocked or come up
    /// meanwhile) aren't in `wanted` yet: those are not removed.
    pub fn sync(&self, wanted: BTreeMap<String, String>) {
        let _ = self.jobs.send(Job::Sync(wanted, self.loads_taken.load(Ordering::SeqCst)));
    }

    /// Use the keyring again: unlock it or set it up (the desktop asks), or look for it again
    /// after it didn't answer; then read it and move into it the keys kept in the file meanwhile.
    pub fn use_keyring(&self) {
        let _ = self.jobs.send(Job::UseKeyring);
    }

    /// Keep keys in the keys file from now on (what the keyring gave back is copied there; its
    /// own copies stay).
    pub fn keep_in_file(&self) {
        let _ = self.jobs.send(Job::KeepInFile);
    }

    /// Stop saying the keys `names` weren't given back. They stay recorded, so clearing one later
    /// still removes its copy; any copy in the keyring stays.
    pub fn forget_missing(&self, names: BTreeSet<String>) {
        let _ = self.jobs.send(Job::ForgetMissing(names));
    }

    /// The next report, if one came. One at a time: a read is counted as taken (for
    /// [`Keeper::sync`]) only once the caller is done with the reports before it, so a save it
    /// makes while handling an earlier read doesn't count a later one it hasn't seen.
    pub fn next_report(&self) -> Option<Report> {
        self.reports.try_recv().ok().inspect(|r| self.taken(r))
    }

    /// Reports sent and not taken yet (tests).
    #[cfg(test)]
    pub fn reports_waiting(&self) -> usize {
        self.reports.len()
    }

    /// Wait for the next report (command-line runs and tests).
    pub fn wait(&self, timeout: Duration) -> Option<Report> {
        self.reports.recv_timeout(timeout).ok().inspect(|r| self.taken(r))
    }

    fn taken(&self, r: &Report) {
        if r.loaded {
            self.loads_taken.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Copies a crash left in the settings folder `config_dir`: temporary files of config.toml, its
/// backup and the keys file that were written but never renamed. They are private, but may
/// hold keys.
pub fn remove_leftovers(config_dir: &Path) {
    crate::fsutil::remove_stale_temp_files(config_dir, &["config.toml", "config.toml.bak", file::FILE_NAME]);
}

/// Put `keys` in the keys file of `config_dir` (quitting before the store took them); the next
/// start moves them into the keyring.
pub fn keep_for_later(config_dir: &Path, keys: &BTreeMap<String, String>) -> anyhow::Result<()> {
    file::KeysFile::in_dir(config_dir).put_all(keys)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod service_tests;

#[cfg(test)]
pub(crate) mod guard_tests;
