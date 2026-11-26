//! Ids: a theme's identity, and the element ids patches, states and options use.
//!
//! **Theme ids** (`[theme] id`) are what a theme claims to be: `a–z 0–9 . _ -`, at most 96
//! characters, one or more non-empty parts separated by single dots. The creator writes
//! `<author>.<name>.<tag>` on a theme's first save, with a random tag that keeps two authors
//! with the same handle and theme name apart, and never changes it, so renames, reinstalls and
//! sharing keep it. Which folder holds which identity is Lodestar's own record
//! (theme/identities.rs); a file only claims one. `lodestar.`, `playnite.` and `dir.` are
//! Lodestar's: the built-ins, imports and folders without an id of their own.
//!
//! An element's `id` is unique within its scope. A scope is a view, a list's item template
//! (`item_elements`) or a repeated box's children (`repeat`), which are drawn once per item.
//! The children of a stack, a box or a scroll are in their container's scope, so moving an
//! element into or out of one keeps its address. Only explicit
//! ids are addresses: an element without one can't be patched.

use super::Element;
use std::collections::{HashMap, HashSet};

/// Longest theme id a file may claim.
const MAX_THEME_ID: usize = 96;
/// Each name in a creator id is cut to this, so the id fits whatever the names.
const MAX_CREATOR_PART: usize = 40;
/// Namespaces only Lodestar gives out.
const RESERVED: [&str; 3] = ["lodestar", "playnite", "dir"];

/// `s` lower-cased, every run of other characters than `a–z 0–9` one `-`, trimmed.
pub fn norm(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// A well-formed theme id.
pub fn is_theme_id(s: &str) -> bool {
    s.len() <= MAX_THEME_ID
        && s.split('.').all(|part| {
            !part.is_empty()
                && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        })
}

/// An id a theme file may claim: well formed, and not in one of Lodestar's namespaces.
pub fn is_claim(s: &str) -> bool {
    is_theme_id(s) && s.split_once('.').is_none_or(|(ns, _)| !RESERVED.contains(&ns))
}

/// The identity of a built-in theme, from its key.
pub fn builtin_identity(key: &str) -> String {
    format!("lodestar.{}", norm(key))
}

/// The identity of an import of the Playnite package `raw` (never cut: a package id is often
/// a name plus a GUID, and cutting could make two packages one).
pub fn playnite_identity(raw: &str) -> String {
    format!("playnite.{}", norm(raw))
}

/// The identity of a folder with no id of its own, from its key.
pub fn folder_identity(key: &str) -> String {
    format!("dir.{key}")
}

/// The id the creator writes on a theme's first save: `<author>.<name>.<tag>`.
pub fn creator_id(author: &str, name: &str, tag: &str) -> String {
    let part = |s: &str, empty: &str| {
        let n = norm(s);
        let cut = if n.len() <= MAX_CREATOR_PART {
            n.as_str()
        } else {
            let head = &n[..MAX_CREATOR_PART];
            head.rfind('-').map_or(head, |i| &head[..i])
        };
        let cut = cut.trim_end_matches('-');
        if cut.is_empty() { empty.to_string() } else { cut.to_string() }
    };
    format!("{}.{}.{tag}", part(author, "local"), part(name, "theme"))
}

/// Six random characters from `a–z 0–9`, for `creator_id`.
pub fn random_tag() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let mut n = h.finish();
    let chars = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..6)
        .map(|_| {
            let c = chars[(n % 36) as usize] as char;
            n /= 36;
            c
        })
        .collect()
}

/// Longest element id.
const MAX_ID: usize = 64;
/// Longest slug of a name, leaving room for a `-<n>` suffix within `MAX_ID`.
const MAX_SLUG: usize = 56;

/// `A–Z a–z 0–9 _ -`, 1 to 64 characters. (`/` separates scopes in a path, so it can't be part
/// of an id.)
pub fn is_element_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The ids in use in one scope, and how far the search for a free `-<n>` suffix got for each
/// base, so giving k elements one name costs k probes in all and not k²/2.
pub struct IdScope {
    taken: HashSet<String>,
    /// Per base, the lowest suffix that may still be free: every lower one is taken.
    next: HashMap<String, u32>,
}

impl IdScope {
    /// A scope whose ids are `taken` (`scope_ids`, or the upgrader's own walk).
    pub fn new(taken: HashSet<String>) -> IdScope {
        IdScope { taken, next: HashMap::new() }
    }

    /// The id for an element called `name` of kind `kind`, free in this scope and in use from
    /// now on: the slug of the name (or the kind when the slug is empty), then `-2`, `-3` …
    /// until free. The creator and the upgrader both use this, so they give an element the
    /// same id.
    pub fn claim(&mut self, name: &str, kind: &str) -> String {
        let slug = slug(name);
        let base = if slug.is_empty() { kind.to_string() } else { slug };
        let id = if self.taken.contains(&base) {
            // An id is never given back, so every suffix the search has already passed for
            // this base stays taken: go on from there, not from `-2` again.
            let mut n = self.next.get(&base).copied().unwrap_or(2);
            let mut id = format!("{base}-{n}");
            while self.taken.contains(&id) {
                n += 1;
                id = format!("{base}-{n}");
            }
            self.next.insert(base, n + 1);
            id
        } else {
            base
        };
        self.taken.insert(id.clone());
        id
    }
}

/// `name` as an id: lower case, every run of other characters one `-`, trimmed, at most 56
/// characters (cut at the last `-` within them when there is one).
fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_matches('-');
    if s.len() <= MAX_SLUG {
        return s.to_string();
    }
    let cut = &s[..MAX_SLUG];
    cut.rfind('-').map_or(cut, |i| &cut[..i]).trim_end_matches('-').to_string()
}

/// The ids already used in the scope of `els` (their containers' children included, item
/// templates and repeated boxes not: those are scopes of their own).
pub fn scope_ids(els: &[Element]) -> HashSet<String> {
    let mut ids = HashSet::new();
    each_in_scope(els, &mut |e| {
        let id = &e.common().id;
        if !id.is_empty() {
            ids.insert(id.clone());
        }
    });
    ids
}

/// Every element in the scope of `els`, in file order (a container before its children).
pub fn each_in_scope<'a>(els: &'a [Element], f: &mut dyn FnMut(&'a Element)) {
    for e in els {
        f(e);
        if !e.repeats() {
            each_in_scope(e.children(), f);
        }
    }
}

/// Ids used twice in one scope: this one, or one that starts anywhere in it.
pub fn duplicate_ids(els: &[Element]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut twice = Vec::new();
    let mut inner = Vec::new();
    each_in_scope(els, &mut |e| {
        let id = &e.common().id;
        if !id.is_empty() && !seen.insert(id.clone()) && !twice.contains(id) {
            twice.push(id.clone());
        }
        inner.push(e.common().item_elements.as_slice());
        if e.repeats() {
            inner.push(e.children());
        }
    });
    for scope in inner {
        for id in duplicate_ids(scope) {
            if !twice.contains(&id) {
                twice.push(id);
            }
        }
    }
    twice
}

#[cfg(test)]
mod tests;
