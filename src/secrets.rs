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
//!   place: the keys file takes it until the keyring can (see worker.rs).

mod file;
mod service;
mod worker;

pub use service::Bus;

use crate::config::Config;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    ($name:literal, $label:literal, $section:ident . $field:ident) => {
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
];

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

/// One entry of config text: a line, or a line and the lines its value runs on to (a
/// multi-line string or array), with the full key it sets, if any ("achievements",
/// "steam_web_api_key").
struct KeyLine<'a> {
    /// The entry's text, line endings included.
    text: &'a str,
    key: Option<Vec<String>>,
    /// Inside a hand-written inline table over several lines: the key under the `[section]`
    /// alone, in case the table above it was never closed.
    alt_key: Option<Vec<String>>,
    /// Where the value after the key's `=` is in `text`: up to the end of the entry, or to a `}`
    /// that closes a table opened on an earlier line.
    value: std::ops::Range<usize>,
    /// Inline tables the value opens and leaves open (the first line of one over several lines).
    opens: usize,
    /// A multi-line string or array opens here and never closes: the entry is read as one line, but
    /// nothing after it can be told apart from its value.
    unclosed: bool,
    /// When the entry sets more than one setting at its own level (`url = "u", password = "…",`
    /// in an inline table over several lines, or a key after a `}` that closes one): its runs of
    /// settings, each read as a table of its own. Empty otherwise.
    runs: Vec<Run>,
}

/// Settings an entry sets one after another at one level, with commas between them: the text
/// between two `}` that close a table opened before the entry (or its start and end).
struct Run {
    /// Where it is in the entry's text.
    span: std::ops::Range<usize>,
    /// The key of the table it is in (None: one that can't be named), and the `[section]`
    /// alone when that is an inline table (as `KeyLine::alt_key`).
    table: Option<Vec<String>>,
    alt: Option<Vec<String>>,
    /// The keys it sets, below `table`.
    keys: Vec<Vec<String>>,
    /// Inline tables it opens and leaves open (the last run of a table's first line).
    opens: usize,
}

impl Run {
    /// Its settings, read as one inline table.
    fn read(&self, text: &str) -> Option<toml::Table> {
        let body = text[self.span.clone()].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        match value_of(&format!("{{\n{body}\n{}}}", "}\n".repeat(self.opens)))? {
            toml::Value::Table(t) => Some(t),
            _ => None,
        }
    }

    /// The secrets below its table (or the section), by name, with their paths below it.
    fn inside<'a, 'b>(&self, secrets: &[(&'a str, Vec<&'b str>)]) -> Vec<(&'a str, Vec<&'b str>)> {
        let mut out = vec![];
        for base in [&self.table, &self.alt].into_iter().flatten() {
            out.extend(
                secrets
                    .iter()
                    .filter(|(_, p)| p.len() > base.len() && p.iter().zip(base).all(|(a, b)| a == b))
                    .map(|(name, p)| (*name, p[base.len()..].to_vec())),
            );
        }
        out
    }

    /// A key it sets is the secret at `rest` (below its table), or a table holding it.
    fn sets(&self, rest: &[&str]) -> bool {
        self.keys.iter().any(|k| k.len() <= rest.len() && k.iter().zip(rest).all(|(a, b)| a == b))
    }

    /// It sets the secret at `rest`, or a table that names it (as [`KeyLine::names`]).
    fn names(&self, text: &str, rest: &[&str]) -> bool {
        self.keys.iter().any(|k| k.iter().eq(rest.iter()))
            || (self.sets(rest) && rest.last().is_some_and(|field| text[self.span.clone()].contains(field)))
    }
}

impl KeyLine<'_> {
    fn value(&self) -> &str {
        &self.text[self.value.clone()]
    }

    fn in_table(&self) -> bool {
        self.alt_key.is_some()
    }

    /// The entry sets the setting at `path`, or holds an inline table that names it.
    fn names(&self, path: &[&str]) -> bool {
        let Some(key) = &self.key else { return false };
        if path.iter().eq(key.iter()) {
            return true;
        }
        path.len() > key.len()
            && path.iter().zip(key).all(|(a, b)| a == b)
            && path.last().is_some_and(|field| self.value().contains(field))
    }

    /// The value, read as TOML; for the first line of an inline table over several lines,
    /// what that line holds of it.
    fn read(&self) -> Option<toml::Value> {
        value_of(self.value()).or_else(|| {
            (self.opens > 0).then(|| value_of(&format!("{}\n{}", self.value(), "}".repeat(self.opens)))).flatten()
        })
    }
}

/// Config `text` entry by entry. Works on text that isn't valid TOML too: an entry belongs to
/// the `[section]` above it, and to the inline table it is in when one runs over several lines
/// (TOML 1.1). A multi-line string or an array over several lines that is never closed is read
/// as one line, and what follows it as entries of their own; so is a multi-line string that a
/// later key's own opening quotes would close (`reopens`).
fn key_lines(text: &str) -> Vec<KeyLine<'_>> {
    let mut unclosed = BTreeSet::new();
    loop {
        match read_entries(text, &unclosed) {
            Ok(lines) => return lines,
            Err(at) => {
                unclosed.insert(at);
            }
        }
    }
}

/// A string being read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    Basic,
    Literal,
    MultiBasic,
    MultiLiteral,
}

/// What reading config text carries from one line to the next.
#[derive(Default)]
struct Reader {
    section: Vec<String>,
    /// A multi-line string open at the end of the last line.
    quote: Option<Quote>,
    /// Arrays open at the end of the last line (an array may run over several lines).
    arrays: usize,
    /// The inline tables open here, by the full key each sets (None: one that can't be named).
    tables: Vec<Option<Vec<String>>>,
    /// What [`Reader::follow`] saw since the entry being read started.
    marks: Vec<Mark>,
}

/// A place in an entry that tells which settings it sets.
enum Mark {
    /// A `key =` with `depth` inline tables open: its full key (None: in a table that can't be
    /// named), and how many parts of it were written here.
    Set { depth: usize, key: Option<Vec<String>>, parts: usize },
    /// A `}` at `at` (in the whole text), leaving `depth` inline tables open.
    Close { at: usize, depth: usize },
    /// A comment starts at `at`.
    Comment { at: usize },
}

impl Reader {
    /// The key a `key = value` here is below: the innermost open table, or the section.
    fn prefix(&self) -> Option<Vec<String>> {
        match self.tables.last() {
            Some(table) => table.clone(),
            None => Some(self.section.clone()),
        }
    }

    /// Follow `text`, a part of one line that starts at `base` in the whole text: its strings,
    /// comment, arrays, inline tables and the keys set in it (`marks`). `own` is the key of the
    /// value `text` starts with, for a table it opens; `multi` lets a multi-line string or array
    /// open (else what is open ends with the line). Returns where a `}` closes a table opened
    /// on an earlier line, if one does.
    fn follow(&mut self, text: &str, base: usize, mut own: Option<Vec<String>>, multi: bool) -> Option<usize> {
        let b = text.as_bytes();
        let (mut i, mut part, mut opened, mut closes) = (0, 0, 0, None);
        while i < b.len() {
            let c = b[i];
            let three = |q: u8| b[i..].starts_with(&[q, q, q]);
            match self.quote {
                Some(Quote::Basic | Quote::MultiBasic) if c == b'\\' => i += 1,
                Some(Quote::MultiBasic) if three(b'"') => {
                    i += quotes(&b[i..], b'"') - 1;
                    self.quote = None;
                }
                Some(Quote::MultiLiteral) if three(b'\'') => {
                    i += quotes(&b[i..], b'\'') - 1;
                    self.quote = None;
                }
                Some(Quote::Basic) if c == b'"' => self.quote = None,
                Some(Quote::Literal) if c == b'\'' => self.quote = None,
                Some(_) => {}
                None => match c {
                    b'#' => {
                        self.marks.push(Mark::Comment { at: base + i });
                        break;
                    }
                    b'"' if multi && three(c) => {
                        self.quote = Some(Quote::MultiBasic);
                        i += 2;
                    }
                    b'\'' if multi && three(c) => {
                        self.quote = Some(Quote::MultiLiteral);
                        i += 2;
                    }
                    b'"' => self.quote = Some(Quote::Basic),
                    b'\'' => self.quote = Some(Quote::Literal),
                    b'=' => {
                        let parts = key_parts(&text[part..i], '=').0;
                        let n = parts.len();
                        own = self.prefix().map(|p| p.into_iter().chain(parts).collect());
                        self.marks.push(Mark::Set { depth: self.tables.len(), key: own.clone(), parts: n });
                    }
                    b'{' => {
                        self.tables.push(own.take());
                        opened += 1;
                        part = i + 1;
                    }
                    b'}' => {
                        if opened > 0 {
                            opened -= 1;
                        } else if closes.is_none() {
                            closes = Some(i);
                        }
                        self.tables.pop();
                        self.marks.push(Mark::Close { at: base + i, depth: self.tables.len() });
                        own = None;
                        part = i + 1;
                    }
                    b'[' => {
                        self.arrays += 1;
                        own = None;
                        part = i + 1;
                    }
                    b']' => self.arrays = self.arrays.saturating_sub(1),
                    b',' => {
                        own = None;
                        part = i + 1;
                    }
                    _ => {}
                },
            }
            i += 1;
        }
        // A string on one line ends with it.
        if matches!(self.quote, Some(Quote::Basic | Quote::Literal)) {
            self.quote = None;
        }
        if !multi {
            self.arrays = 0;
        }
        closes
    }
}

/// The key a line without `=` names when it starts like a setting, as a slip of the hand
/// (`password: "…"`, `password "…"`): what it would set if the `=` were there. Bare keys only.
fn slipped_key(t: &str) -> Option<Vec<String>> {
    let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))?;
    let (key, after) = t.split_at(end);
    let value = after.strip_prefix(':').or_else(|| after.starts_with([' ', '\t']).then_some(after))?;
    (!key.is_empty() && !value.trim().is_empty()).then(|| key.split('.').map(str::to_string).collect())
}

/// `line`, inside an open multi-line string, sets a key to a new string of the same kind
/// (`other = """`): the string above was most likely never closed, and its `"""` here opens
/// another. TOML would read the lines between as part of the first string, keys and all.
fn reopens(line: &str, quote: Option<Quote>) -> bool {
    let opener = match quote {
        Some(Quote::MultiBasic) => "\"\"\"",
        Some(Quote::MultiLiteral) => "'''",
        _ => return false,
    };
    let (key, rest) = key_parts(line.trim(), '=');
    rest.is_some_and(|r| r.trim_start().starts_with(opener)) && key.iter().all(|p| !p.is_empty())
}

/// How many `q` `b` starts with, up to five: a multi-line string may end in two of its own
/// quotes before the closing three.
fn quotes(b: &[u8], q: u8) -> usize {
    b.iter().take(5).take_while(|&&c| c == q).count()
}

/// An entry being read (see [`KeyLine`]); places are in the whole text.
struct Entry {
    start: usize,
    end: usize,
    /// Where its first key (or `}`) starts, after the indent.
    body: usize,
    key: Option<Vec<String>>,
    alt_key: Option<Vec<String>>,
    value: usize,
    closes: Option<usize>,
    /// Inline tables open when it starts, and when it ends.
    depth: usize,
    after: usize,
    section: Vec<String>,
    /// What [`Reader::follow`] saw in it; for a `key = value`, its own key first.
    marks: Vec<Mark>,
}

impl Entry {
    /// Its [`Run`]s, when it sets more than one setting at its own level, or one after a `}`
    /// that closes a table opened above it; else none.
    fn runs(&self, whole: &str) -> Vec<Run> {
        let run = |from: usize, depth: usize| Run {
            span: from..from,
            table: None,
            alt: (depth > 0).then(|| self.section.clone()),
            keys: vec![],
            opens: 0,
        };
        let mut level = self.depth;
        let mut runs = vec![run(self.body - self.start, level)];
        // Runs with a key in a table that can't be named.
        let mut blind = BTreeSet::new();
        let mut end = whole.trim_end().len();
        let mut set = 0;
        for m in &self.marks {
            let n = runs.len() - 1;
            match m {
                Mark::Close { at, depth } if *depth < level => {
                    let at = at - self.start;
                    runs[n].span.end = at;
                    level = *depth;
                    runs.push(run(at + 1, level));
                }
                Mark::Set { depth, key, parts } if *depth == level => {
                    set += 1;
                    match key {
                        Some(k) => {
                            let (table, own) = k.split_at(k.len().saturating_sub(*parts));
                            runs[n].table.get_or_insert_with(|| table.to_vec());
                            runs[n].keys.push(own.to_vec());
                        }
                        None => {
                            blind.insert(n);
                        }
                    }
                }
                // A comment at the end of the entry's last line.
                Mark::Comment { at } if !whole[at - self.start..end].contains('\n') => end = at - self.start,
                _ => {}
            }
        }
        let led_by_close = whole.trim_start().starts_with('}');
        if set < 2 && !(led_by_close && set == 1) {
            return vec![];
        }
        if let Some(last) = runs.last_mut() {
            last.span.end = end.max(last.span.start);
            last.opens = self.after.saturating_sub(level);
        }
        for n in blind {
            runs[n].table = None;
        }
        runs
    }
}

/// [`key_lines`] in one go. `unclosed`: where entries start whose multi-line string or array
/// never closes (read as one line). Err: where another such entry starts, or one whose string
/// [`reopens`].
fn read_entries<'a>(text: &'a str, unclosed: &BTreeSet<usize>) -> Result<Vec<KeyLine<'a>>, usize> {
    let mut r = Reader::default();
    let mut entries: Vec<Entry> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let line_at = at;
        at += line.len();
        if (r.quote.is_some() || r.arrays > 0)
            && let Some(e) = entries.last_mut()
        {
            // The multi-line string or array of the entry above runs on.
            if reopens(line, r.quote) {
                return Err(e.start);
            }
            let closes = r.follow(line, line_at, None, true).map(|c| line_at + c);
            e.end = at;
            e.closes = e.closes.or(closes);
            e.after = r.tables.len();
            e.marks.append(&mut r.marks);
            continue;
        }
        let trimmed = line.trim();
        // In an inline table over several lines, a line may start with the comma before its key.
        let t = if r.tables.is_empty() {
            trimmed
        } else {
            trimmed.trim_start_matches(|c: char| c == ',' || c.is_whitespace())
        };
        let lead = line.len() - line.trim_start().len() + trimmed.len() - t.len();
        let mut e = Entry {
            start: line_at,
            end: at,
            body: line_at + lead,
            key: None,
            alt_key: None,
            value: at,
            closes: None,
            depth: r.tables.len(),
            after: r.tables.len(),
            section: r.section.clone(),
            marks: vec![],
        };
        r.marks.clear();
        let multi = !unclosed.contains(&line_at);
        if let Some(h) = t.strip_prefix('[') {
            // A header ends any inline table left open above it.
            r.tables.clear();
            r.section = key_parts(h.strip_prefix('[').unwrap_or(h), ']').0;
        } else if t.starts_with('}') {
            // The end of an inline table over several lines, and what follows it.
            r.follow(line, line_at, None, multi);
        } else if let (k, Some(rest)) = key_parts(t, '=')
            && !t.starts_with('#')
        {
            let in_table = !r.tables.is_empty();
            e.key = r.prefix().map(|p| p.into_iter().chain(k.iter().cloned()).collect());
            e.alt_key = in_table.then(|| r.section.iter().cloned().chain(k.iter().cloned()).collect());
            e.value = line_at + lead + t.len() - rest.len();
            r.marks.push(Mark::Set { depth: e.depth, key: e.key.clone(), parts: k.len() });
            e.closes = r.follow(rest, e.value, e.key.clone(), multi).map(|c| e.value + c);
        } else if let Some(k) = slipped_key(t)
            && !t.starts_with('#')
        {
            // Read as the key it names, with no value to read: a secret's line is left out.
            e.key = r.prefix().map(|p| p.into_iter().chain(k.iter().cloned()).collect());
            e.alt_key = (!r.tables.is_empty()).then(|| r.section.iter().cloned().chain(k).collect());
            e.value = line_at + lead + t.len();
            r.follow(line, line_at, None, false);
        } else {
            r.follow(line, line_at, None, false);
        }
        e.after = r.tables.len();
        e.marks.append(&mut r.marks);
        entries.push(e);
    }
    if (r.quote.is_some() || r.arrays > 0)
        && let Some(e) = entries.last()
    {
        return Err(e.start);
    }
    Ok(entries
        .into_iter()
        .map(|e| {
            let whole = &text[e.start..e.end];
            let end = e.closes.unwrap_or(e.start + whole.trim_end().len()).max(e.value);
            let runs = e.runs(whole);
            KeyLine {
                text: whole,
                value: e.value.min(end) - e.start..end - e.start,
                unclosed: (e.key.is_some() || !runs.is_empty()) && unclosed.contains(&e.start),
                opens: e.after.saturating_sub(e.depth),
                key: e.key,
                alt_key: e.alt_key,
                runs,
            }
        })
        .collect())
}

/// One entry of config text without the secrets it sets (None: drop it all). `secrets` are
/// the secrets' names and paths. An entry that sets one is dropped; a hand-written inline
/// table (`romm = { url = "…", password = "…" }`) is written back without the secret fields.
/// An entry whose secret can't be read is dropped too, and its secret's name added to
/// `unreadable`: the value can't be told apart from the rest.
fn without_secrets<'a>(
    kl: &KeyLine<'a>,
    secrets: &[(&'a str, Vec<&str>)],
    unreadable: &mut BTreeSet<&'a str>,
) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    if !kl.runs.is_empty() {
        return runs_without_secrets(kl, secrets, unreadable);
    }
    let below = |key: &[String]| -> Vec<(&'a str, Vec<&str>)> {
        secrets
            .iter()
            .filter(|(_, p)| p.len() >= key.len() && p.iter().zip(key).all(|(a, b)| a == b))
            .map(|(name, p)| (*name, p[key.len()..].to_vec()))
            .collect()
    };
    // A `}` after the value closes a table opened above: kept when the rest goes.
    let closing = || {
        let rest = kl.text[kl.value.end..].trim_start();
        rest.starts_with('}').then_some(Cow::Borrowed(rest))
    };
    let set_here: Vec<&str> = [&kl.key, &kl.alt_key]
        .into_iter()
        .flatten()
        .flat_map(|k| below(k))
        .filter(|(_, rest)| rest.is_empty())
        .map(|(name, _)| name)
        .collect();
    if !set_here.is_empty() {
        if kl.read().is_none() {
            unreadable.extend(set_here);
        }
        return closing();
    }
    let keep = Some(Cow::Borrowed(kl.text));
    let Some(key) = &kl.key else { return keep };
    let inside = below(key);
    if inside.is_empty() || !kl.value().trim_start().starts_with('{') {
        return keep;
    }
    let Some(toml::Value::Table(mut table)) = kl.read() else {
        let named: Vec<&str> = secrets.iter().filter(|(_, path)| kl.names(path)).map(|(name, _)| *name).collect();
        if named.is_empty() {
            return keep;
        }
        unreadable.extend(named);
        return closing();
    };
    let removed = inside.iter().filter(|(_, rest)| take_path(&mut table, rest)).count();
    if removed == 0 {
        return keep;
    }
    let shown = toml::Value::Table(table).to_string();
    let value = match kl.opens {
        0 if kl.in_table() => format!("{shown},"),
        0 => shown,
        // The first line of a table over several lines: what is left of it, still open.
        1 => match shown.strip_suffix('}').map(str::trim_end) {
            Some(open) if open.ends_with('{') => open.to_string(),
            Some(open) => format!("{open},"),
            None => return closing(),
        },
        // Tables inside it left open too: can't be written back as they were.
        _ => return closing(),
    };
    let head = &kl.text[..kl.value.start];
    let tail = &kl.text[kl.value.end..];
    Some(Cow::Owned(format!("{head} {value}{tail}")))
}

/// [`without_secrets`] for an entry that sets more than one setting at its own level: each
/// [`Run`] that sets a secret, or a table holding one, is read as a table and written back
/// without it. A run whose secret can't be read is left out (its commas kept), and the secret's
/// name added to `unreadable`.
fn runs_without_secrets<'a>(
    kl: &KeyLine<'a>,
    secrets: &[(&'a str, Vec<&str>)],
    unreadable: &mut BTreeSet<&'a str>,
) -> Option<std::borrow::Cow<'a, str>> {
    let mut out = String::new();
    let mut at = 0;
    for run in &kl.runs {
        let text = &kl.text[run.span.clone()];
        out.push_str(&kl.text[at..run.span.start]);
        at = run.span.end;
        let inside: Vec<_> = run.inside(secrets).into_iter().filter(|(_, rest)| run.sets(rest)).collect();
        if inside.is_empty() || run.table.is_none() {
            out.push_str(text);
            continue;
        }
        let body = text.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let lead = &text[..text.len() - body.len()];
        let trail = &body[body.trim_end().len()..];
        // The secrets left out unread.
        let unread: Vec<&str> = match run.read(kl.text) {
            Some(mut t) => {
                let taken: Vec<&str> =
                    inside.iter().filter(|(_, rest)| take_path(&mut t, rest)).map(|(name, _)| *name).collect();
                if taken.is_empty() {
                    out.push_str(text);
                    continue;
                }
                if run.opens == 0 {
                    let shown = toml::Value::Table(t).to_string();
                    let shown = shown.trim().strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or("").trim();
                    let comma = if body.trim_end().ends_with(',') { "," } else { "" };
                    if !shown.is_empty() {
                        out.push_str(&format!("{lead}{shown}{comma}{trail}"));
                        continue;
                    }
                    vec![]
                } else {
                    // A table it opens is left open: it can't be written back as it was.
                    taken
                }
            }
            None => {
                let named: Vec<&str> =
                    inside.iter().filter(|(_, rest)| run.names(kl.text, rest)).map(|(name, _)| *name).collect();
                if named.is_empty() {
                    out.push_str(text);
                    continue;
                }
                named
            }
        };
        unreadable.extend(unread);
        // Left out: the comma before it still parts what is around it.
        if lead.contains(',') {
            out.push_str(lead.trim_end());
        } else {
            out.push_str(lead);
        }
    }
    out.push_str(&kl.text[at..]);
    if out == kl.text {
        return Some(std::borrow::Cow::Borrowed(kl.text));
    }
    (!out.trim().is_empty()).then_some(std::borrow::Cow::Owned(out))
}

/// A value as written after a key's `=`, read as TOML: a string, an inline table (also over
/// several lines), a multi-line string. A comment and a comma after it are allowed, as inside
/// an inline table. None when it can't be read.
fn value_of(value: &str) -> Option<toml::Value> {
    let mut t = toml::from_str::<toml::Table>(&format!("v = [\n{value}\n]")).ok()?;
    match t.remove("v")? {
        toml::Value::Array(mut one) if one.len() == 1 => one.pop(),
        _ => None,
    }
}

/// The string values in `t` and the tables in it, with their keys below it.
fn string_leaves(t: &toml::Table) -> Vec<(Vec<String>, String)> {
    let mut out = vec![];
    for (k, v) in t {
        match v {
            toml::Value::String(s) => out.push((vec![k.clone()], s.clone())),
            toml::Value::Table(inner) => out.extend(string_leaves(inner).into_iter().map(|(mut p, s)| {
                p.insert(0, k.clone());
                (p, s)
            })),
            _ => {}
        }
    }
    out
}

/// Remove the value at `path` (keys below `t`); true when it was there.
fn take_path(t: &mut toml::Table, path: &[&str]) -> bool {
    let Some((last, parents)) = path.split_last() else { return false };
    let mut at = t;
    for p in parents {
        let Some(next) = at.get_mut(*p).and_then(toml::Value::as_table_mut) else { return false };
        at = next;
    }
    at.remove(*last).is_some()
}

/// config.toml `text` with the secrets `names` taken out (for `config.toml.bak`). Works on text
/// that isn't valid TOML too, entry by entry (`without_secrets`); for valid TOML that still
/// holds one in another shape, the table is written out without it. A secret whose value can't
/// be read is left out with the whole entry it is in, and its name logged (never the value).
pub fn strip_from_text(text: &str, names: &[String]) -> String {
    let (out, unreadable) = strip(without_bom(text), names);
    for name in unreadable {
        log::warn!("left {name} out of the copy of config.toml: its value couldn't be read");
    }
    out
}

/// Config `text` holds any of the secrets `names`, in any shape [`strip_from_text`] takes out.
pub fn holds_any(text: &str, names: &[String]) -> bool {
    let text = without_bom(text);
    strip(text, names).0 != text
}

/// [`strip_from_text`] without the log: the text, and the secrets left out unread.
fn strip<'a>(text: &'a str, names: &'a [String]) -> (String, BTreeSet<&'a str>) {
    let secrets: Vec<(&str, Vec<&str>)> = names.iter().filter_map(|n| Some((n.as_str(), toml_path(n)?))).collect();
    let mut unreadable = BTreeSet::new();
    let mut out = String::new();
    for kl in key_lines(text) {
        let kept = without_secrets(&kl, &secrets, &mut unreadable);
        if kl.unclosed && kept.as_deref() != Some(kl.text) {
            // Nothing after an open string can be told apart from the secret's value.
            break;
        }
        out.extend(kept);
    }
    let out = match toml::from_str::<toml::Table>(&out) {
        Ok(mut t) => {
            let removed = names.iter().filter(|n| take_from_table(&mut t, n)).count();
            if removed > 0 { toml::to_string_pretty(&t).unwrap_or(out) } else { out }
        }
        Err(_) => out,
    };
    (out, unreadable)
}

/// Secrets config.toml `text` holds that its settings didn't give (text that isn't valid TOML,
/// read as defaults): found line by line, put in `c` and counted as not moved yet, so they move
/// to the store like any others instead of being lost with the rest of the file. A
/// hand-written inline table's fields count as lines of their own.
///
/// Add-on settings are recovered the same way into `addons.settings`: which of them are secret
/// is known only once the add-ons are (`AddonsConfig::split_secrets` at start), and until then
/// saving writes them back like any add-on setting.
pub fn recover_from_text(c: &mut Config, text: &str) {
    for kl in key_lines(without_bom(text)) {
        if !kl.runs.is_empty() {
            for run in &kl.runs {
                recover_run(c, kl.text, run);
            }
            continue;
        }
        let Some(key) = &kl.key else { continue };
        let found: Vec<(Vec<String>, String)> = match kl.read() {
            Some(toml::Value::Table(t)) => string_leaves(&t).into_iter().filter(|(_, v)| set(v)).collect(),
            Some(toml::Value::String(v)) if set(&v) => vec![(vec![], v)],
            Some(_) => vec![],
            None => {
                for k in KNOWN.iter().filter(|k| kl.names(&k.path) && crate::config::secret((k.get)(c)).is_none()) {
                    log_unmovable(k.name);
                }
                vec![]
            }
        };
        for (rest, v) in found {
            recover_at(c, key, kl.alt_key.as_deref(), &rest, v);
        }
    }
}

/// [`recover_from_text`] for one [`Run`] of an entry's `text`.
fn recover_run(c: &mut Config, text: &str, run: &Run) {
    let Some(table) = &run.table else { return };
    match run.read(text) {
        Some(t) => {
            for (rest, v) in string_leaves(&t).into_iter().filter(|(_, v)| set(v)) {
                recover_at(c, table, run.alt.as_deref(), &rest, v);
            }
        }
        None => {
            let known: Vec<(&str, Vec<&str>)> = KNOWN.iter().map(|k| (k.name, k.path.to_vec())).collect();
            for (name, _) in run.inside(&known).into_iter().filter(|(_, rest)| run.names(text, rest)) {
                if KNOWN.iter().any(|k| k.name == name && crate::config::secret((k.get)(c)).is_none()) {
                    log_unmovable(name);
                }
            }
        }
    }
}

fn log_unmovable(name: &str) {
    log::warn!("couldn't read {name} in config.toml, so it can't move: type it again in Settings");
}

/// `text` without the byte order mark some editors put at the start of a UTF-8 file ("UTF-8
/// with BOM"). TOML allows one, and the first line is read without it.
fn without_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// [`recover`] at `key` + `rest`, or, when that is no setting of Lodestar's, at `alt` + `rest`
/// (the key under its `[section]` alone: an inline table above it may never have been closed).
fn recover_at(c: &mut Config, key: &[String], alt: Option<&[String]>, rest: &[String], v: String) {
    let at = |base: &[String]| base.iter().chain(rest).cloned().collect::<Vec<_>>();
    if !recover(c, &at(key), v.clone())
        && let Some(alt) = alt
    {
        recover(c, &at(alt), v);
    }
}

/// [`recover_from_text`] for one `key = "v"`; false when `key` is none of Lodestar's secrets
/// or add-on settings.
fn recover(c: &mut Config, key: &[String], v: String) -> bool {
    if let Some(k) = KNOWN.iter().find(|k| k.path.iter().eq(key.iter())) {
        if crate::config::secret((k.get)(c)).is_none() {
            *(k.slot)(c) = Some(v.clone());
            c.secrets_in_file.add(k.name.to_string(), v);
        }
        true
    } else if let [addons, settings, id, field] = key
        && addons == "addons"
        && settings == "settings"
    {
        use crate::addons::manifest::{valid_id, valid_setting_key};
        // Broken text can make a name no add-on could have (`api_key:` from `api_key := …`):
        // kept, it would be an ordinary setting holding whatever was there.
        if !valid_id(id) || !valid_setting_key(field) {
            return false;
        }
        c.addons.settings.entry(id.clone()).or_default().entry(field.clone()).or_insert(v);
        true
    } else {
        false
    }
}

/// The parts of the TOML key at the start of `k`, up to `end` (`=` after a key, `]` after a
/// table header), and the text after `end` if it was found: `a. "b.c" .d = 1` → ["a", "b.c",
/// "d"] and " 1". Dots and `end` inside quotes are part of the name (an add-on id has dots).
fn key_parts(k: &str, end: char) -> (Vec<String>, Option<&str>) {
    let mut parts = vec![];
    let mut part = String::new();
    let mut quote = None;
    let mut chars = k.char_indices();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (Some('"'), '\\') => match unescape(&k[i + 1..]) {
                Some((e, len)) => {
                    part.push(e);
                    chars.nth(len - 1);
                }
                None => part.extend(std::iter::once(c).chain(chars.next().map(|(_, e)| e))),
            },
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => part.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, '.') => parts.push(std::mem::take(&mut part)),
            (None, _) if c == end => {
                parts.push(part);
                return (parts, Some(&k[i + c.len_utf8()..]));
            }
            (None, _) if c.is_whitespace() => {}
            (None, _) => part.push(c),
        }
    }
    parts.push(part);
    (parts, None)
}

/// The character an escape in a basic string stands for (`after` follows the `\`), and how
/// many characters of `after` it takes: `\"`, `\n`, `\u0077`.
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

/// Remove `name` from a config table; true when it was there.
fn take_from_table(t: &mut toml::Table, name: &str) -> bool {
    toml_path(name).is_some_and(|path| take_path(t, &path))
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

/// What the keeper says after a step. `Debug` shows the keys' names only.
#[derive(Clone, Default)]
pub struct Report {
    /// Where keys go now (None only when the keeper couldn't start).
    pub place: Option<Place>,
    /// The desktop is asking the user to unlock the keyring; a later report has the answer.
    pub waiting: bool,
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
    Sync(BTreeMap<String, String>),
    /// Settings' button: unlock the keyring, set it up, or try it again.
    UseKeyring,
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
        Keeper { jobs, reports, done, handed_over }
    }

    /// Quitting: take no more jobs, and wait up to `timeout` for the ones handed over already.
    /// Returns whether they finished, and the reports not taken yet. From then on the keys file
    /// is the caller's: what the thread hadn't stored goes there (`keep_for_later`), and the
    /// thread, if it is still busy, changes the file no more.
    pub fn finish(self, timeout: Duration) -> (bool, Vec<Report>) {
        let Keeper { jobs, reports, done, handed_over } = self;
        drop(jobs);
        let finished = !matches!(done.recv_timeout(timeout), Err(crossbeam_channel::RecvTimeoutError::Timeout));
        handed_over.store(true, Ordering::SeqCst);
        (finished, reports.try_iter().collect())
    }

    /// Store what changed in `wanted` (every secret the config holds) and remove the ones that
    /// were cleared.
    pub fn sync(&self, wanted: BTreeMap<String, String>) {
        let _ = self.jobs.send(Job::Sync(wanted));
    }

    /// Use the keyring again: unlock it or set it up (the desktop asks), or look for it again
    /// after it didn't answer; then read it and move into it the keys kept in the file meanwhile.
    pub fn use_keyring(&self) {
        let _ = self.jobs.send(Job::UseKeyring);
    }

    /// Reports since the last call.
    pub fn reports(&self) -> Vec<Report> {
        self.reports.try_iter().collect()
    }

    /// Wait for the next report (command-line runs and tests).
    pub fn wait(&self, timeout: Duration) -> Option<Report> {
        self.reports.recv_timeout(timeout).ok()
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
mod guard_tests;
