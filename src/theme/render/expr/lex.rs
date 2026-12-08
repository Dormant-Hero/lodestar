//! The tokenizer of theme text. It moves by whole characters, so no text can make it cut inside
//! one.
//!
//! A binding runs from `{` to the first `}` after it. Inside it, the key may be followed by
//! filters, each after a single `|` (`{game.name|upper}`, `{x|default:none}`); in a filter `\|`,
//! `\}` and `\\` stand for `|`, `}` and `\`, and the binding ends at the first `}` that isn't
//! escaped. A `{` that no `}` closes starts literal text that runs to the end.

use std::borrow::Cow;

/// A piece of a template: literal text, or the text between a binding's braces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Piece<'a> {
    Text(&'a str),
    Bind(&'a str),
}

/// The pieces of a template.
pub(super) fn pieces(text: &str) -> Pieces<'_> {
    Pieces { rest: text }
}

pub(super) struct Pieces<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        if self.rest.is_empty() {
            return None;
        }
        let rest = self.rest;
        match rest.find('{') {
            Some(0) => match binding_len(rest) {
                Some(len) => {
                    self.rest = &rest[len..];
                    Some(Piece::Bind(&rest[1..len - 1]))
                }
                None => {
                    self.rest = "";
                    Some(Piece::Text(rest))
                }
            },
            Some(open) => {
                self.rest = &rest[open..];
                Some(Piece::Text(&rest[..open]))
            }
            None => {
                self.rest = "";
                Some(Piece::Text(rest))
            }
        }
    }
}

/// The length of the binding `text` starts with (`{` to its closing `}`), None when no `}`
/// closes it.
fn binding_len(text: &str) -> Option<usize> {
    let mut filters = false;
    let mut chars = text.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '}' => return Some(i + 1),
            '|' => filters = true,
            '\\' if filters => {
                chars.next();
            }
            _ => {}
        }
    }
    #[cfg(test)]
    UNCLOSED_READS.set(UNCLOSED_READS.get() + 1);
    None
}

#[cfg(test)]
thread_local! {
    /// Bindings this thread read to the end of their text without finding their `}`.
    pub(super) static UNCLOSED_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A binding's text split into its key and its filters' text (after the first `|`, if any).
pub(super) fn key_and_filters(binding: &str) -> (&str, Option<&str>) {
    match binding.split_once('|') {
        Some((key, filters)) => (key.trim(), Some(filters)),
        None => (binding.trim(), None),
    }
}

/// The filters of a binding (the text after its first `|`) as (name, argument) pairs:
/// `default:x\|y` is the filter `default` with the argument `x|y`.
pub(super) fn filters(text: &str) -> impl Iterator<Item = (&str, Cow<'_, str>)> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let t = rest?;
        let mut end = t.len();
        let mut chars = t.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '|' => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        rest = t.get(end + 1..).filter(|_| end < t.len());
        let one = &t[..end];
        let (name, arg) = one.split_once(':').unwrap_or((one, ""));
        Some((name.trim(), unescape(arg)))
    })
}

fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// The parts of a `chips` text: split at each `|` outside bindings.
pub(super) fn chip_parts(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    // Once a `{` has no `}` to close it, a later `{` can only be closed by a `}` before the next
    // `|`: past that `|` it reads on exactly as the unclosed one did. So the rest of the text is
    // read once, not again to its end for every `{`.
    let mut unclosed = false;
    std::iter::from_fn(move || {
        let t = rest?;
        let mut i = 0;
        while let Some(c) = t[i..].chars().next() {
            match c {
                '|' => {
                    rest = Some(&t[i + 1..]);
                    return Some(&t[..i]);
                }
                '{' if unclosed => {
                    i = match t[i + 1..].find(['}', '|']) {
                        Some(at) if t[i + 1 + at..].starts_with('}') => i + at + 2,
                        Some(at) => i + 1 + at,
                        None => t.len(),
                    }
                }
                '{' => match binding_len(&t[i..]) {
                    Some(len) => i += len,
                    None => {
                        unclosed = true;
                        i += 1;
                    }
                },
                c => i += c.len_utf8(),
            }
        }
        rest = None;
        Some(t)
    })
}
