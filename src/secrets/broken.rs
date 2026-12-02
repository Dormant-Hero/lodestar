//! The copy of a config.toml that isn't valid TOML (`config.toml.bak`). Nothing in broken text
//! can be trusted to say where a value ends, so the copy never tries to read one: every line that
//! names a key, token or password is left out whole, with the lines its value runs on to, and
//! every other line is kept as it was. The keys that can still be read move as before
//! (`recover_from_text`); the ones left out are named, so the user can type them again.

use super::{Quote, quotes, toml_path, unescape};
use std::collections::BTreeSet;
use std::ops::Range;

/// The start of a word that makes a setting's name a credential's, and how the log says it.
const STARTS: &[(&str, &str)] = &[
    ("key", "key"),
    ("token", "token"),
    ("secret", "secret"),
    ("passw", "password"),
    ("credential", "credential"),
    ("auth", "login"),
];

/// The same at the end of a word written without a break (`apikey`, `authtoken`). A word that
/// only ends in "key" isn't one: "monkey", "hockey" (game names are settings' names too).
const ENDS: &[(&str, &str)] = &[
    ("apikey", "key"),
    ("apikeys", "key"),
    ("token", "token"),
    ("tokens", "token"),
    ("secret", "secret"),
    ("secrets", "secret"),
    ("password", "password"),
    ("passwords", "password"),
    ("passwd", "password"),
    ("credential", "credential"),
    ("credentials", "credential"),
];

/// Settings named like credentials that hold only the names of keys (config.rs).
const ONLY_NAMES: &[&str] = &["keys_in_keyring", "keys_cleared", "keys_lost"];

/// What [`guard`] left out of the text.
pub(super) struct Guarded<'a> {
    pub text: String,
    /// Lodestar's secrets (of the `names` given) a line left out may have set.
    pub names: BTreeSet<&'a str>,
    /// What the other lines left out were named like ("password"), or the secret's setting name.
    pub like: BTreeSet<&'a str>,
    /// A line left out was in an add-on's settings.
    pub addons: bool,
}

/// One of the secrets looked for: its setting's name and the table it sits in, lowercase.
struct Field<'a> {
    name: &'a str,
    field: String,
    table: String,
}

/// `text` without every line that names one of the secrets `names` (their setting's name) or,
/// with `credentials`, any setting named like a credential: as a key, quoted or bare, anywhere
/// on the line, also a slip where the `=` goes (`password: "…"`, `password "…"`). The lines a
/// left-out value runs on to go with it (a multi-line string, an array or inline table, a value
/// on the next line), and a `[table]` named like a credential goes with all it holds. When
/// unsure, a line is left out.
pub(super) fn guard<'a>(text: &str, names: &'a [String], credentials: bool) -> Guarded<'a> {
    let fields: Vec<Field<'a>> = names
        .iter()
        .filter_map(|name| {
            let path = toml_path(name)?;
            let (field, parents) = path.split_last()?;
            Some(Field { name, field: field.to_ascii_lowercase(), table: parents.last()?.to_lowercase() })
        })
        .collect();
    let mut g = Guarded { text: String::new(), names: BTreeSet::new(), like: BTreeSet::new(), addons: false };
    // The lines since the last `[header]`: which table a key is in, near enough.
    let mut context = String::new();
    let mut region: Option<Region> = None;
    for line in lines(text) {
        let header = header_end(line);
        if let Some(r) = &mut region {
            if r.ends_at(header.is_some()) {
                region = None;
            } else {
                context.push_str(&view(line).to_lowercase());
                let found = hits(line, &fields, credentials);
                note(&mut g, &fields, &context, &found);
                r.follow(line);
                // A name with its value still to come takes the next line too, and a header
                // named like a credential all it holds.
                r.pending |= found.iter().any(|h| h.alone);
                r.table |= header.is_some_and(|end| found.iter().any(|h| h.at < end));
                if r.done() {
                    region = None;
                }
                continue;
            }
        }
        if header.is_some() {
            context.clear();
        }
        context.push_str(&view(line).to_lowercase());
        let found = hits(line, &fields, credentials);
        // Without `credentials` (a valid config.toml), only the secrets' own lines.
        if found.is_empty() || !(credentials || names_one(&fields, &context, &found)) {
            g.text.push_str(line);
            continue;
        }
        note(&mut g, &fields, &context, &found);
        let names_table = header.is_some_and(|end| found.iter().any(|h| h.at < end));
        let r = Region::after(line, &found, names_table);
        region = (!r.done()).then_some(r);
    }
    g
}

/// `text`'s lines, each with its line end: `\n`, `\r\n`, or a `\r` alone (old Mac files).
pub(super) fn lines(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut start = 0;
    for i in 0..b.len() {
        if b[i] == b'\n' || (b[i] == b'\r' && b.get(i + 1) != Some(&b'\n')) {
            out.push(&text[start..=i]);
            start = i + 1;
        }
    }
    if start < b.len() {
        out.push(&text[start..]);
    }
    out
}

/// Characters that show as nothing, which can split a name in two (`pass\u{200b}word`).
const INVISIBLE: &[char] = &['\u{ad}', '\u{180e}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}'];

/// `line` as it reads: with the escapes that can spell a name (`\u0077`, `\U00000077`, `\x77`)
/// read, and without the characters that show as nothing.
fn view(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('\\') && !line.contains(INVISIBLE) {
        return line.into();
    }
    let mut out = String::new();
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        if INVISIBLE.contains(&c) {
            continue;
        }
        let after = &line[i + c.len_utf8()..];
        if c == '\\'
            && after.starts_with(['u', 'U', 'x'])
            && let Some((e, len)) = unescape(after)
        {
            out.push(e);
            chars.nth(len - 1);
            continue;
        }
        out.push(c);
    }
    out.into()
}

/// A word on a line that names a secret or a credential.
struct Hit {
    /// Where it is on the line, or in its [`view`] when `in_view`.
    at: usize,
    in_view: bool,
    what: What,
    /// Nothing but its quotes, blanks or a comment after it: its value is on the next line.
    alone: bool,
}

enum What {
    /// The setting's name of one or more of the secrets (lowercase).
    Field(String),
    /// Named like a credential (the word the log uses).
    Like(&'static str),
}

/// The words on `line` that name a secret's setting or (with `credentials`) a credential, where
/// a name can be: outside strings, a string written as a key, or anywhere followed by `=` or
/// `:` (also in a comment, or in a string that may have swallowed a key).
fn hits(line: &str, fields: &[Field<'_>], credentials: bool) -> Vec<Hit> {
    let mut out = vec![];
    let unescaped = view(line);
    for (in_view, text) in [(false, line), (true, &*unescaped)] {
        let s = Scan::of(text, None);
        for (at, word) in words(text) {
            let what = if let Some(f) = fields.iter().find(|f| word.eq_ignore_ascii_case(&f.field)) {
                What::Field(f.field.clone())
            } else if let Some(like) = credentials.then(|| like_credential(word)).flatten() {
                What::Like(like)
            } else {
                continue;
            };
            let after = &text[at + word.len()..];
            // Its closing quote and blanks, in any order (`"password " = …`).
            let rest = after.trim_start_matches(['"', '\'', ' ', '\t']);
            let closed = after[..after.len() - rest.len()].contains(['"', '\'']);
            let string = s.strings.iter().find(|r| r.contains(&at));
            // In a string, a `:` after a word is a sentence's ("Keyforge: Tokens of Power"),
            // unless the string ends there (`"password": "…"`).
            let before_eq = rest.starts_with('=') || (rest.starts_with(':') && (string.is_none() || closed));
            let named = before_eq
                || match (s.comment, string) {
                    (Some(c), _) if at >= c => false,
                    (_, Some(string)) => s.is_key(text, string),
                    _ => true,
                };
            if named {
                let next = after.trim_start_matches(['"', '\'', ' ', '\t', '\r', '\n']);
                out.push(Hit { at, in_view, what, alone: next.is_empty() || next.starts_with('#') });
            }
        }
        if *unescaped == *line {
            break;
        }
    }
    out
}

/// The words of `text` that could be names: runs of letters, digits, `_` and `-`.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find(is_word)?;
        let end = text[start..].find(|c: char| !is_word(c)).map_or(text.len(), |n| start + n);
        at = end;
        Some((start, &text[start..end]))
    })
}

/// How the log says what `name` is named like, when it is named like a credential: a part of it
/// (split at `_`, `-` and where a capital follows a small letter) starts like one, or ends like
/// one written as a single word.
fn like_credential(name: &str) -> Option<&'static str> {
    if ONLY_NAMES.iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return None;
    }
    let mut parts = vec![];
    let mut part = String::new();
    let mut lower_before = false;
    for c in name.chars() {
        if c == '_' || c == '-' || (c.is_ascii_uppercase() && lower_before) {
            parts.push(std::mem::take(&mut part));
        }
        if c != '_' && c != '-' {
            part.push(c.to_ascii_lowercase());
        }
        lower_before = c.is_ascii_lowercase();
    }
    parts.push(part);
    parts.iter().find_map(|p| {
        STARTS
            .iter()
            .find(|(s, _)| p.starts_with(s))
            .or_else(|| ENDS.iter().find(|(e, _)| p.ends_with(e)))
            .map(|(_, said)| *said)
    })
}

/// A word `found` names one of the secrets `fields` in the table the `context` names.
fn names_one(fields: &[Field<'_>], context: &str, found: &[Hit]) -> bool {
    found.iter().any(|h| match &h.what {
        What::Field(field) => fields.iter().any(|f| &f.field == field && context.contains(&f.table)),
        What::Like(_) => false,
    })
}

/// Note what a left-out line named: the secrets of `fields` whose table the `context` names,
/// else what it was named like.
fn note<'a>(g: &mut Guarded<'a>, fields: &[Field<'a>], context: &str, found: &[Hit]) {
    g.addons |= context.contains("addons");
    for hit in found {
        match &hit.what {
            What::Field(field) => {
                for f in fields.iter().filter(|f| &f.field == field && context.contains(&f.table)) {
                    g.names.insert(f.name);
                }
                if !names_one(fields, context, std::slice::from_ref(hit))
                    && let Some(f) = fields.iter().find(|f| &f.field == field)
                {
                    g.like.insert(match toml_path(f.name).and_then(|p| p.last().copied()) {
                        Some(setting) => setting,
                        None => f.name,
                    });
                }
            }
            What::Like(said) => {
                g.like.insert(said);
            }
        }
    }
}

/// A line read on its own: its strings and comment, and what it leaves open.
struct Scan {
    /// Each string: from its opening quote to after its closing one (or the line's end).
    strings: Vec<Range<usize>>,
    comment: Option<usize>,
    /// `[` less `]`, and `{` less `}`, outside strings and the comment.
    brackets: i64,
    braces: i64,
    /// A multi-line string open at the end.
    quote: Option<Quote>,
    /// Its value is still to come on the next line: it ends in `=` or `:`, or it is only words
    /// (a name without a value).
    pending: bool,
    /// It ends in a string that isn't closed: the rest may be on the next line.
    open_string: bool,
    /// Something outside the comment.
    content: bool,
}

impl Scan {
    /// Read `line`, starting inside the multi-line string `quote` if one is open.
    fn of(line: &str, mut quote: Option<Quote>) -> Scan {
        let b = line.as_bytes();
        let mut s = Scan {
            strings: vec![],
            comment: None,
            brackets: 0,
            braces: 0,
            quote: None,
            pending: false,
            open_string: false,
            content: false,
        };
        let (mut i, mut start) = (0, 0);
        while i < b.len() {
            let c = b[i];
            let three = |q: u8| b[i..].starts_with(&[q, q, q]);
            match quote {
                Some(Quote::Basic | Quote::MultiBasic) if c == b'\\' => i += 1,
                Some(Quote::MultiBasic) if three(b'"') => {
                    i += quotes(&b[i..], b'"') - 1;
                    s.strings.push(start..i + 1);
                    quote = None;
                }
                Some(Quote::MultiLiteral) if three(b'\'') => {
                    i += quotes(&b[i..], b'\'') - 1;
                    s.strings.push(start..i + 1);
                    quote = None;
                }
                Some(Quote::Basic) if c == b'"' => {
                    s.strings.push(start..i + 1);
                    quote = None;
                }
                Some(Quote::Literal) if c == b'\'' => {
                    s.strings.push(start..i + 1);
                    quote = None;
                }
                Some(_) => {}
                None => {
                    start = i;
                    match c {
                        b'#' => {
                            s.comment = Some(i);
                            break;
                        }
                        b'"' | b'\'' if three(c) => {
                            quote = Some(if c == b'"' { Quote::MultiBasic } else { Quote::MultiLiteral });
                            i += 2;
                        }
                        b'"' => quote = Some(Quote::Basic),
                        b'\'' => quote = Some(Quote::Literal),
                        b'[' => s.brackets += 1,
                        b']' => s.brackets -= 1,
                        b'{' => s.braces += 1,
                        b'}' => s.braces -= 1,
                        _ => {}
                    }
                }
            }
            i += 1;
        }
        if quote.is_some() {
            s.strings.push(start..b.len());
        }
        s.open_string = matches!(quote, Some(Quote::Basic | Quote::Literal));
        s.quote = quote.filter(|_| !s.open_string);
        let body = line[..s.comment.unwrap_or(line.len())].trim();
        s.content = !body.is_empty();
        s.pending = body.ends_with(['=', ':'])
            || (s.content && s.strings.is_empty() && !body.contains(['=', ':', '[', ']', '{', '}', ',']));
        s
    }

    /// The string at `string` in `text` is written where a key goes: it holds no blank (a name,
    /// not a sentence) and doesn't follow `=` or `:`, nor stand in a list between commas.
    fn is_key(&self, text: &str, string: &Range<usize>) -> bool {
        if text[string.clone()].contains(char::is_whitespace) {
            return false;
        }
        let before = text[..string.start].trim_end();
        let after = text[string.end..].trim_start();
        match before.chars().last() {
            Some('=' | ':') => false,
            Some(',') => !after.starts_with([',', ']']),
            // A list's first item, unless the `[` starts the line (a `["table"]` header).
            Some('[') => before.len() == text.len() - text.trim_start().len() + 1 && !after.starts_with(','),
            _ => true,
        }
    }
}

/// Where the `[header]` on `line` ends (after its `]`), when the line is one: a table's name of
/// bare or quoted parts, then nothing but a comment. A line of a list that only looks like one
/// is told apart by what is open above it ([`Region::ends_at`]).
fn header_end(line: &str) -> Option<usize> {
    let inner = line.trim_start().strip_prefix('[')?;
    let double = inner.starts_with('[');
    let (parts, rest) = super::key_parts(if double { &inner[1..] } else { inner }, ']');
    let rest = if double { rest?.strip_prefix(']')? } else { rest? };
    let after = rest.trim_start();
    (parts.iter().all(|p| !p.is_empty()) && (after.is_empty() || after.starts_with('#')))
        .then(|| line.len() - rest.len())
}

/// Where the name at `at` in `text` starts: before the blanks and the quote in front of it
/// (`"password"`, `" password"`), not before what an earlier setting on the line left.
fn name_start(text: &str, at: usize) -> usize {
    let before = text[..at].trim_end_matches([' ', '\t']);
    before.strip_suffix(['"', '\'']).unwrap_or(before).len()
}

/// The lines a left-out line takes with it.
struct Region {
    quote: Option<Quote>,
    brackets: i64,
    braces: i64,
    /// The value is still to come: the next line with anything on it is it, also one that
    /// looks like a header (`["…"]` is a list).
    pending: bool,
    /// A string wasn't closed: the next line may be the rest of it, unless it is a header.
    open_string: bool,
    /// A `[table]` named like a credential: all it holds, up to the next header.
    table: bool,
}

impl Region {
    /// What the left-out `line` leaves open, given the names `found` on it; `table` when it is a
    /// header naming a credential. What is open where the line starts can't be told from the
    /// line alone (`""", password = """` closes one string and opens another), so it is read
    /// from the line's start and from each name's, and whatever either leaves open counts. A
    /// string left open on the line is the line's own (a name in a URL is followed by its
    /// closing quote).
    fn after(line: &str, found: &[Hit], table: bool) -> Region {
        let whole = Scan::of(line, None);
        let unescaped = view(line);
        let from_names: Vec<Scan> = found
            .iter()
            .map(|h| {
                let text = if h.in_view { &*unescaped } else { line };
                Scan::of(&text[name_start(text, h.at)..], None)
            })
            .collect();
        let scans = || std::iter::once(&whole).chain(&from_names);
        Region {
            quote: from_names.iter().find_map(|s| s.quote).or(whole.quote),
            brackets: scans().map(|s| s.brackets).max().unwrap_or(0).max(0),
            braces: scans().map(|s| s.braces).max().unwrap_or(0).max(0),
            pending: !table && (scans().any(|s| s.pending) || found.iter().any(|h| h.alone)),
            open_string: !table && whole.open_string,
            table,
        }
    }

    /// The next line, `header` when it is one, is no part of it: a header ends a table's
    /// region and a string left open (a string can't run over a line, and a header is never
    /// the rest of one), but not a list, an inline table (which may run over lines too) or a
    /// multi-line string, nor a value still to come, where a line that looks like a header
    /// may be a list.
    fn ends_at(&self, header: bool) -> bool {
        header && self.quote.is_none() && self.brackets <= 0 && self.braces <= 0 && !self.pending
    }

    /// Take `line` in.
    fn follow(&mut self, line: &str) {
        let s = Scan::of(line, self.quote);
        self.quote = s.quote;
        self.brackets = (self.brackets + s.brackets).max(0);
        self.braces = (self.braces + s.braces).max(0);
        if s.content {
            self.pending = s.pending;
            self.open_string = s.open_string;
        }
    }

    /// Nothing more goes with it.
    fn done(&self) -> bool {
        !self.table
            && self.quote.is_none()
            && self.brackets <= 0
            && self.braces <= 0
            && !self.pending
            && !self.open_string
    }
}
