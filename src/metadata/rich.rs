//! Rich descriptions: a store's full description with its headings, lists, pictures and clips,
//! kept as a small Markdown subset apart from `Metadata::description` (which stays the short
//! plain text themes, controller mode and Edit Game Details show; `Db::rich_description`).
//! Shown on the desktop game page only while Settings → Metadata → "Show store descriptions
//! with their pictures and clips" is on.
//!
//! The subset (what `from_html` writes and `parse` reads):
//! - `# Heading` … `###### Heading`, `- item`, `---` (a rule), blank-line separated paragraphs
//!   whose single line breaks are kept;
//! - `**bold**`, `*italic*`, `[text](url)` and `[**text**](url)` (a bold link) inside them;
//! - `![alt](url)` a picture, `[![](poster)](clip)` a clip with its still picture;
//! - `\x` a markup character `x` written as itself.
//!
//! The text comes from a store, so it is never trusted:
//! - a markup character in the store's text is escaped (`escape`): it can't become markup;
//! - a picture, clip or link is kept only over https from the hosts the store serves its own
//!   pages from (`allowed`); anything else (http, file://, a local path, a LAN address, another
//!   site) is dropped, a link keeps its text;
//! - only tags this converter knows are tags: a lone `<` or a word like `<Enter>` stays text.

pub mod media;

use crate::metadata::MetaSource;
use crate::metadata::parse::decode_entities;

/// Longest rich description kept (characters), cut at a paragraph.
const MAX_CHARS: usize = 20_000;

/// Inline piece of a paragraph, heading or list item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Bold(String),
    Italic(String),
    /// `bold`: the whole link is bold (`[**text**](url)`, Steam's bold links).
    Link {
        text: String,
        url: String,
        bold: bool,
    },
}

/// One block of a description, in reading order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Bullet(Vec<Span>),
    Image {
        alt: String,
        url: String,
    },
    /// A short clip: `poster` is its still picture (may be empty), `url` the clip.
    Video {
        poster: String,
        url: String,
    },
    Rule,
}

/// What an address in a description is for: a store serves its pictures from other hosts than
/// its pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// A picture or clip, downloaded and shown in place.
    Media,
    /// A link, opened in the browser when clicked.
    Link,
}

/// The hosts a store's descriptions may point at. An entry starting with a dot also covers
/// that domain's hosts. GOG and Epic add their arms here once they supply descriptions.
fn hosts(store: MetaSource, u: Use) -> &'static [&'static str] {
    match (store, u) {
        // Steam's CDN: shared.akamai / cdn.cloudflare / store.fastly … .steamstatic.com, and
        // the older steamcdn-a host that old store pages still name.
        (MetaSource::Steam, Use::Media) => &[".steamstatic.com", "steamcdn-a.akamaihd.net"],
        // Steam sends links to other sites through its own warning page (steamcommunity.com/
        // linkfilter), so a link always opens on Steam first.
        (MetaSource::Steam, Use::Link) => &["store.steampowered.com", "help.steampowered.com", "steamcommunity.com"],
    }
}

/// May a description from `store` use `url` for `u`? Only `https://` on one of the store's
/// hosts (`hosts`), with no user name or port, and no character the Markdown subset gives a
/// meaning (a space, brackets, quotes, a backslash).
pub fn allowed(store: MetaSource, u: Use, url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || "()[]<>\"'\\`".contains(c)) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.contains(['@', ':', '%']) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    hosts(store, u).iter().any(|h| match h.strip_prefix('.') {
        Some(domain) => host.strip_suffix(h).is_some_and(|sub| !sub.is_empty()) || host == domain,
        None => host == *h,
    })
}

/// A link may be opened from any store's description (the game page checks again before
/// opening one: the stored text is only as safe as the code that wrote it).
pub fn link_allowed(url: &str) -> bool {
    MetaSource::ALL.iter().any(|&s| allowed(s, Use::Link, url))
}

/// Characters that are markup in the subset.
const MARKUP: &str = "\\*[]#-";

/// `s` with every markup character escaped, so store text stays text.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if MARKUP.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `escape` undone: `\x` → `x` for a markup character; any other backslash stays.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&n) = chars.peek()
            && MARKUP.contains(n)
        {
            out.push(n);
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// Byte offset of the first `pat` in `s` that isn't escaped.
fn find_unescaped(s: &str, pat: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 2;
            continue;
        }
        if b[i..].starts_with(pat.as_bytes()) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ------------------------------------------------------------------------------------ parse

/// Parse the subset into blocks. Never fails: anything not understood stays text.
pub fn parse(md: &str) -> Vec<Block> {
    let mut blocks = vec![];
    let mut para: Vec<&str> = vec![];
    let flush = |para: &mut Vec<&str>, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            media_and_text(&para.join("\n"), blocks);
            para.clear();
        }
    };
    for line in md.lines() {
        let t = line.trim();
        if t.is_empty() {
            flush(&mut para, &mut blocks);
        } else if let Some((level, rest)) = heading(t) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(level, inline(rest)));
        } else if t == "-" {
            // An empty list item.
            flush(&mut para, &mut blocks);
        } else if t == "---" {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Rule);
        } else if let Some(rest) = t.strip_prefix("- ") {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Bullet(inline(rest.trim())));
        } else {
            para.push(t);
        }
    }
    flush(&mut para, &mut blocks);
    blocks
}

fn heading(t: &str) -> Option<(u8, &str)> {
    let hashes = t.bytes().take_while(|&c| c == b'#').count();
    let rest = t[hashes..].strip_prefix(' ')?;
    (1..=6).contains(&hashes).then(|| (hashes as u8, rest.trim()))
}

/// A picture or clip address: no spaces or brackets (as `allowed` asks of what is stored).
fn plain_url(u: &str) -> bool {
    !u.contains(|c: char| c.is_whitespace() || "()[]".contains(c))
}

/// `![alt](url)` at the start of `s`: (alt, url, the rest).
fn image_at(s: &str) -> Option<(String, String, &str)> {
    let r = s.strip_prefix("![")?;
    let close = find_unescaped(r, "](")?;
    let after = &r[close + 2..];
    let end = after.find(')')?;
    let url = &after[..end];
    plain_url(url).then(|| (unescape(&r[..close]), url.to_string(), &after[end + 1..]))
}

/// `[![](poster)](clip)` at the start of `s`: (poster, clip, the rest).
fn video_at(s: &str) -> Option<(String, String, &str)> {
    let r = s.strip_prefix("[![](")?;
    let end = r.find(")](")?;
    let poster = &r[..end];
    let after = &r[end + 3..];
    let close = after.find(')')?;
    let clip = &after[..close];
    (plain_url(poster) && plain_url(clip) && !clip.is_empty())
        .then(|| (poster.to_string(), clip.to_string(), &after[close + 1..]))
}

/// A paragraph may carry pictures and clips among its text: they become blocks of their own.
fn media_and_text(text: &str, blocks: &mut Vec<Block>) {
    let mut buf = String::new();
    let flush = |buf: &mut String, blocks: &mut Vec<Block>| {
        let t = buf.trim();
        if !t.is_empty() {
            blocks.push(Block::Para(inline(t)));
        }
        buf.clear();
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\\' && rest.len() > 1 {
            // An escaped character is copied with its backslash (`inline` undoes it).
            let n = rest[1..].chars().next().map_or(0, char::len_utf8);
            buf.push_str(&rest[..1 + n]);
            rest = &rest[1 + n..];
            continue;
        }
        if let Some((poster, url, tail)) = video_at(rest) {
            flush(&mut buf, blocks);
            blocks.push(Block::Video { poster, url });
            rest = tail;
        } else if let Some((alt, url, tail)) = image_at(rest) {
            flush(&mut buf, blocks);
            blocks.push(Block::Image { alt, url });
            rest = tail;
        } else {
            buf.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut buf, blocks);
}

/// Bold, italic and links inside a paragraph, heading or item.
fn inline(s: &str) -> Vec<Span> {
    let mut out: Vec<Span> = vec![];
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Span>| {
        if !text.is_empty() {
            out.push(Span::Text(unescape(&std::mem::take(text))));
        }
    };
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '\\' && rest.len() > 1 {
            let n = rest[1..].chars().next().map_or(0, char::len_utf8);
            text.push_str(&rest[..1 + n]);
            rest = &rest[1 + n..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("**")
            && let Some(end) = find_unescaped(r, "**").filter(|&e| e > 0)
        {
            flush(&mut text, &mut out);
            out.push(Span::Bold(unescape(&r[..end])));
            rest = &r[end + 2..];
        } else if let Some(r) = rest.strip_prefix('*')
            && let Some(end) = find_unescaped(r, "*").filter(|&e| e > 0 && !r.starts_with(' '))
        {
            flush(&mut text, &mut out);
            out.push(Span::Italic(unescape(&r[..end])));
            rest = &r[end + 1..];
        } else if let Some(r) = rest.strip_prefix('[')
            && let Some(close) = find_unescaped(r, "](")
            && let Some(end) = r[close + 2..].find(')')
            && plain_url(&r[close + 2..close + 2 + end])
        {
            flush(&mut text, &mut out);
            let label = inline(&r[..close]);
            let bold = !label.is_empty() && label.iter().all(|s| matches!(s, Span::Bold(_)));
            let text = label.iter().map(span_text).collect();
            out.push(Span::Link { text, url: r[close + 2..close + 2 + end].to_string(), bold });
            rest = &r[close + 2 + end + 1..];
        } else {
            text.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut text, &mut out);
    out
}

fn span_text(s: &Span) -> &str {
    match s {
        Span::Text(t) | Span::Bold(t) | Span::Italic(t) => t,
        Span::Link { text, .. } => text,
    }
}

/// Every picture of a description (pictures and clips' stills), each once, in order.
pub fn picture_urls(blocks: &[Block]) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for b in blocks {
        let u = match b {
            Block::Image { url, .. } => url.as_str(),
            Block::Video { poster, .. } if !poster.is_empty() => poster.as_str(),
            _ => continue,
        };
        if !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

/// Every clip of a description, each once, in order.
pub fn clip_urls(blocks: &[Block]) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for b in blocks {
        if let Block::Video { url, .. } = b
            && !out.contains(&url.as_str())
        {
            out.push(url);
        }
    }
    out
}

// ------------------------------------------------------------------------------------- HTML

/// Tags the converter understands; any other `<…>` is text. Tags it doesn't draw (`span`,
/// `table` …) are dropped, their text kept.
const KNOWN_TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "center",
    "code",
    "div",
    "em",
    "font",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "iframe",
    "img",
    "li",
    "ol",
    "p",
    "pre",
    "script",
    "section",
    "source",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
    "video",
];

/// A tag at the start of `s` (which starts with `<`), whose first `>` is at `gt` (None: there is
/// none): (lower-case name, closing, the tag's text between `<` and `>`, its length). None when
/// it isn't a known tag: the `<` is text.
fn tag_at(s: &str, gt: Option<usize>) -> Option<(String, bool, &str, usize)> {
    let body = &s[1..];
    let (closing, name_from) = match body.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, body),
    };
    let name: String = name_from.chars().take_while(char::is_ascii_alphanumeric).collect::<String>();
    let name = name.to_ascii_lowercase();
    if !KNOWN_TAGS.contains(&name.as_str()) {
        return None;
    }
    // `<b>`, `<br/>`, `<img src=…>`: the name ends at a space, `/` or `>`.
    let after = &name_from[name.len()..];
    if !after.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
        return None;
    }
    let end = gt?;
    Some((name, closing, &s[1..end], end + 1))
}

/// Convert a store's HTML into the subset: text escaped, pictures, clips and links kept only
/// when `allowed` for `store`, unknown markup left as text, `<script>`, `<style>` and
/// `<iframe>` dropped. Cut to `MAX_CHARS` at a paragraph.
pub fn from_html(store: MetaSource, html: &str) -> String {
    let mut c = Converter { store, out: String::new(), link: None, bold: None, italic: None, video: None };
    let mut rest = html;
    // Where the next `>` is, kept from one tag to the next: looking for it again at every `<`
    // would take time growing with the square of the length when it never comes.
    let mut gt = html.find('>');
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        let at = html.len() - rest.len();
        if gt.is_some_and(|g| g < at) {
            gt = html[at..].find('>').map(|g| g + at);
        }
        if rest.starts_with('<')
            && let Some((name, closing, tag, len)) = tag_at(rest, gt.map(|g| g - at))
        {
            rest = &rest[len..];
            if !closing && matches!(name.as_str(), "script" | "style" | "iframe") {
                // Their content is code, never text (an iframe's is what a browser shows only
                // when it can't show the frame).
                rest = find_ignoring_case(rest, &format!("</{name}")).map_or("", |e| &rest[e..]);
                continue;
            }
            c.tag(&name, closing, tag);
            continue;
        }
        // Text up to the next `<` (a `<` that isn't a known tag is text too). The search starts
        // after the first character, whole: it may be `é`, `•` or `“`, more than one byte.
        let w = rest.chars().next().map_or(1, char::len_utf8);
        let next = rest[w..].find('<').map_or(rest.len(), |n| n + w);
        c.text(&rest[..next]);
        rest = &rest[next..];
    }
    c.end_inline();
    truncate(&tidy(&c.out), MAX_CHARS)
}

/// An open `<video>`: its still picture and first clip address.
struct OpenVideo {
    poster: Option<String>,
    src: Option<String>,
}

/// An open `<a>` whose address is allowed.
struct OpenLink {
    href: String,
    /// Where its text starts in `out`.
    start: usize,
    /// It opened inside bold text: its text is bold.
    bold: bool,
    /// That bold text goes on after the link (its `</b>` hasn't come yet): opened again then.
    bold_after: bool,
}

struct Converter {
    store: MetaSource,
    out: String,
    /// An open `<a>` whose address is allowed.
    link: Option<OpenLink>,
    /// An open `**` / `*`: where its text starts in `out`.
    bold: Option<usize>,
    italic: Option<usize>,
    video: Option<OpenVideo>,
}

impl Converter {
    fn text(&mut self, raw: &str) {
        if self.video.is_some() {
            return; // "Your browser can't play this video" fallbacks
        }
        let mut decoded = decode_entities(raw);
        if self.out.ends_with("\n- ") {
            // A list item that writes its own bullet ("<li>• Fast") gets one bullet, not two.
            decoded =
                decoded.trim_start().trim_start_matches(['\u{2022}', '\u{25e6}', '\u{25aa}', '\u{2023}']).to_string();
        }
        // HTML: any run of white space is one space (line breaks come from tags), and none is
        // needed at the start of a line.
        if decoded.starts_with(char::is_whitespace) {
            self.gap();
        }
        let words: Vec<&str> = decoded.split_whitespace().collect();
        if words.is_empty() {
            return;
        }
        self.out.push_str(&escape(&words.join(" ")));
        if decoded.ends_with(char::is_whitespace) {
            self.gap();
        }
    }

    /// One space, unless the line or a space is already there. It goes before bold / italic
    /// markers that have just opened: `** a**` isn't bold to the parser.
    fn gap(&mut self) {
        let mut at = self.out.len();
        loop {
            if self.italic == Some(at) {
                at -= 1;
            } else if self.bold == Some(at) {
                at -= 2;
            } else {
                break;
            }
        }
        if at == 0 || self.out[..at].ends_with([' ', '\n']) {
            return;
        }
        self.out.insert(at, ' ');
        for open in [&mut self.bold, &mut self.italic].into_iter().flatten().filter(|o| **o >= at) {
            *open += 1;
        }
    }

    /// The address in attribute `name` of a tag, made absolute (`//host/…` → https), when it is
    /// allowed for `u`.
    fn url(&self, tag: &str, name: &str, u: Use) -> Option<String> {
        let v = attr(tag, name)?;
        let v = v.trim();
        let v = match v.strip_prefix("//") {
            Some(r) => format!("https://{r}"),
            None => v.to_string(),
        };
        allowed(self.store, u, &v).then_some(v)
    }

    /// Close bold / italic before a block ends, so markers never pair across blocks.
    fn end_inline(&mut self) {
        if self.italic.is_some() {
            self.toggle("*", false);
        }
        if self.bold.is_some() {
            self.toggle("**", true);
        }
    }

    fn block(&mut self, sep: &str) {
        self.end_inline();
        self.out.push_str(sep);
    }

    /// Open or close `**` / `*`. A pair around nothing but white space is removed instead of
    /// closed, and a closing marker goes before the white space it follows (`**a **` isn't
    /// markup to the parser).
    fn toggle(&mut self, marker: &str, bold: bool) {
        let open = if bold { &mut self.bold } else { &mut self.italic };
        let Some(at) = open.take() else {
            self.out.push_str(marker);
            *open = Some(self.out.len());
            return;
        };
        let trimmed = self.out.trim_end_matches(' ').len().max(at);
        let tail = self.out.split_off(trimmed);
        if trimmed == at {
            self.out.truncate(at - marker.len());
        } else {
            self.out.push_str(marker);
        }
        if !tail.is_empty() && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
    }

    fn tag(&mut self, name: &str, closing: bool, tag: &str) {
        match (name, closing) {
            ("br", _) => {
                self.end_inline();
                self.out.push('\n');
            }
            ("p" | "div" | "section" | "table" | "tr" | "blockquote" | "pre" | "center", _) => self.block("\n\n"),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                let level = name[1..].parse::<usize>().unwrap_or(2);
                self.block("\n\n");
                self.out.push_str(&"#".repeat(level));
                self.out.push(' ');
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => self.block("\n\n"),
            ("strong" | "b", true) if self.bold.is_none() && self.link.as_ref().is_some_and(|l| l.bold_after) => {
                // The bold around a link ends inside it (closed when the link opened): the
                // link is bold only if some of its text was.
                if let Some(l) = self.link.as_mut() {
                    l.bold_after = false;
                    l.bold &= self.out.get(l.start..).is_some_and(|t| !t.trim().is_empty());
                }
            }
            ("strong" | "b", _) if closing == self.bold.is_some() => self.toggle("**", true),
            ("em" | "i", _) if closing == self.italic.is_some() => self.toggle("*", false),
            ("ul" | "ol", _) => self.block("\n\n"),
            ("li", false) => self.block("\n- "),
            ("li", true) => self.end_inline(),
            ("hr", _) => self.block("\n\n---\n\n"),
            ("img", false) => {
                if let Some(src) = self.url(tag, "src", Use::Media) {
                    // On one line: a caption with a line break would end the picture's markup.
                    let alt = attr(tag, "alt").map(|a| escape(&a.split_whitespace().collect::<Vec<_>>().join(" ")));
                    let alt = alt.unwrap_or_default();
                    self.block(&format!("\n\n![{alt}]({src})\n\n"));
                }
            }
            ("video", false) => {
                let src = self.url(tag, "src", Use::Media);
                self.video = Some(OpenVideo { poster: self.url(tag, "poster", Use::Media), src });
            }
            ("source", false) => {
                let src = self.url(tag, "src", Use::Media);
                if let Some(v) = self.video.as_mut()
                    && v.src.is_none()
                {
                    v.src = src;
                }
            }
            ("video", true) => {
                if let Some(OpenVideo { poster, src: Some(src) }) = self.video.take() {
                    self.block(&format!("\n\n[![]({})]({src})\n\n", poster.unwrap_or_default()));
                }
            }
            ("a", false) => {
                // Bold or italic open around the link is closed first: a marker that opened
                // before the link and closed inside it would pair across the link's brackets,
                // and an empty pair removed there would cut into the link's text. A bold link
                // is marked bold inside its brackets instead, and the bold goes on after it.
                let Some(href) = self.url(tag, "href", Use::Link) else {
                    self.link = None;
                    return;
                };
                let bold = self.bold.is_some();
                self.end_inline();
                self.link = Some(OpenLink { href, start: self.out.len(), bold, bold_after: bold });
            }
            ("a", true) => {
                let Some(OpenLink { href, start, bold, bold_after }) = self.link.take() else { return };
                self.end_inline();
                // Nothing before the link is ever taken back (see the opening tag); if a later
                // change breaks that, the link stays text instead of cutting a character.
                let label = self.out.get(start..).map(str::trim).unwrap_or_default();
                // A linked picture or clip stays one (it sits on lines of its own): a link is
                // text on one line.
                if !label.is_empty() && !label.contains('\n') && !label.contains("![") {
                    let label = if bold && !label.contains("**") { format!("**{label}**") } else { label.to_string() };
                    self.out.truncate(start);
                    self.out.push_str(&format!("[{label}]({href})"));
                }
                if bold_after {
                    self.toggle("**", true);
                }
            }
            _ => {}
        }
    }
}

/// Byte offset of the first ASCII `needle` in `hay`, in any case.
fn find_ignoring_case(hay: &str, needle: &str) -> Option<usize> {
    hay.as_bytes().windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The value of `name="…"` (or `'…'`, or unquoted) in a tag's text, entities decoded.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find(name) {
        let at = from + p;
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = tag[at + name.len()..].trim_start();
        if before_ok && let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start();
            let q = v.chars().next()?;
            if q == '"' || q == '\'' {
                let inner = &v[1..];
                return inner.find(q).map(|e| decode_entities(&inner[..e]));
            }
            let e = v.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(v.len());
            return Some(decode_entities(v[..e].trim_end_matches('/')));
        }
        from = at + name.len();
    }
    None
}

/// Trim every line, keep at most one blank line between blocks, trim the ends.
fn tidy(s: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in s.lines() {
        let l = line.trim();
        if l.is_empty() {
            blank = true;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        out.push_str(l);
    }
    out
}

/// At most about `max` characters, cut at a paragraph so no picture, link or marker is left
/// half open.
fn truncate(md: &str, max: usize) -> String {
    let Some((cut, _)) = md.char_indices().nth(max) else {
        return md.to_string();
    };
    match md[..cut].rfind("\n\n") {
        Some(i) if i > 0 => md[..i].trim_end().to_string(),
        // One huge paragraph: cut at a line, else at a word.
        _ => {
            let i = md[..cut].rfind('\n').or_else(|| md[..cut].rfind(' ')).unwrap_or(cut);
            md[..i].trim_end().to_string()
        }
    }
}

#[cfg(test)]
mod tests;
