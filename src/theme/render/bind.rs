//! Binding resolution: `{game.name}`, `{art.cover}`, `{collection.count}` … (see theme/model.rs).

mod art;
mod collection;
mod dates;
mod game;
mod item;
mod list;
mod section;
mod system;
mod theme;

pub use dates::{format_date, local_time};
pub use game::{format_size, set_achievements, set_library_achievements};
pub use system::fake_battery;

use crate::library::Collection;
use crate::model::*;
use std::borrow::Cow;
use std::path::Path;

/// How a value is written: as people read it ("3 days ago"), in machine form (unix seconds;
/// conditions, progress fills and dates read this), or as part of a picture's path (as people
/// read it, except values that name files, such as `{game.platform}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Text,
    Raw,
    Path,
}

type Write = fn(&Binder, &str, Form, &mut String);
type Namespace = fn(&str) -> Option<(Field, &str)>;

/// What a binding key reads: found once by `field`, then called for every value written.
#[derive(Clone, Copy)]
pub(crate) struct Field {
    write: Write,
}

impl Field {
    /// An unknown key: writes nothing.
    const NONE: Field = Field { write: |_, _, _, _| {} };

    const fn new(write: Write) -> Field {
        Field { write }
    }

    /// Write the value for `b`; `arg` is what `field` left of the key (`hero` in
    /// `collection.art.hero`).
    fn write(self, b: &Binder, arg: &str, form: Form, out: &mut String) {
        (self.write)(b, arg, form, out)
    }
}

/// Each binding namespace lives in its own file; the first word of a key names it. A
/// namespace's `field(name)` returns the field and what is left of the name as its argument
/// (for `collection.art.hero`: the console-art field and "hero"); a later stage adds a namespace
/// with one file and one row here.
const NAMESPACES: &[(&str, Namespace)] = &[
    ("art", art::field),
    ("collection", collection::field),
    ("game", game::field),
    ("item", item::field),
    ("list", list::field),
    ("section", section::field),
    ("system", system::field),
    ("theme", theme::field),
];

/// The field a key names and its argument. The key splits at its first `.` into namespace and
/// name; a key without a dot is a namespace with the name "". None for an unknown key.
fn field(key: &str) -> Option<(Field, &str)> {
    let (namespace, name) = key.split_once('.').unwrap_or((key, ""));
    NAMESPACES.iter().find(|(n, _)| *n == namespace).and_then(|(_, field)| field(name))
}

/// One entry of the collections view.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionItem {
    pub collection: Collection,
    /// Display name (theme `display_name` override already applied by the caller if wanted).
    pub name: String,
    /// Number of visible games.
    pub count: usize,
    /// Artwork of a representative game (for `{collection.cover}` / `{collection.hero}` …).
    pub art: Art,
}

/// What bindings resolve against.
#[derive(Clone, Copy, Default)]
pub struct Binder<'a> {
    pub game: Option<&'a Game>,
    pub collection: Option<&'a CollectionItem>,
    pub theme_dir: Option<&'a Path>,
    /// (0-based index, count) of the selection in the focused list.
    pub list: Option<(usize, usize)>,
    /// Name of the navigation rail's open section ("Platforms" …) for `{section.name}`.
    pub section: Option<&'a str>,
    /// Item templates (`Common::item_elements`): the item has the focus (`{item.focused}`).
    pub focused: bool,
    /// Drawing a game's page: `{game.achievements…}` show the page's own answer (the library's
    /// count elsewhere).
    pub page: bool,
    /// The theme's own pictures per collection (`Theme::own_art`) for `{collection.art.*}` /
    /// `{game.consoleart.*}`; None = Lodestar's console artwork only.
    pub collection_art: Option<&'a std::collections::BTreeMap<String, crate::theme::console_art::OwnArt>>,
}

impl<'a> Binder<'a> {
    pub fn with_game(mut self, g: Option<&'a Game>) -> Self {
        self.game = g;
        self
    }
    pub fn with_collection(mut self, c: Option<&'a CollectionItem>) -> Self {
        self.collection = c;
        self
    }

    /// Value of one binding key. `raw` = machine form (DateTime elements want unix seconds).
    pub fn value(&self, key: &str, raw: bool, out: &mut String) {
        let (field, arg) = field(key).unwrap_or((Field::NONE, ""));
        field.write(self, arg, if raw { Form::Raw } else { Form::Text }, out);
    }

    /// Resolve every `{key}` in `tpl`. Text without braces is returned borrowed.
    pub fn resolve<'t>(&self, tpl: &'t str, raw: bool) -> Cow<'t, str> {
        if !tpl.contains('{') {
            return Cow::Borrowed(tpl);
        }
        let mut out = String::with_capacity(tpl.len() + 16);
        self.resolve_into(tpl, raw, &mut out, false);
        Cow::Owned(out)
    }

    /// Resolve `tpl` into `out`.
    /// `path`: a picture's path, where values that name files are used as stored.
    fn resolve_into(&self, tpl: &str, raw: bool, out: &mut String, path: bool) {
        let mut rest = tpl;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) => {
                    let (field, arg) = field(after[..close].trim()).unwrap_or((Field::NONE, ""));
                    let form = match (path, raw) {
                        (true, _) => Form::Path,
                        (false, true) => Form::Raw,
                        (false, false) => Form::Text,
                    };
                    field.write(self, arg, form, out);
                    rest = &after[close + 1..];
                }
                None => {
                    out.push_str(&rest[open..]);
                    rest = "";
                }
            }
        }
        out.push_str(rest);
    }

    /// Candidate strings for an image path: the resolved template (nothing for an empty one).
    pub fn path_candidates(&self, tpl: &str, out: &mut Vec<String>) {
        if tpl.trim().is_empty() {
            return;
        }
        let mut s = String::with_capacity(tpl.len() + 16);
        self.resolve_into(tpl, false, &mut s, true);
        out.push(s);
        // A theme's own console picture that is missing falls back to Lodestar's.
        if self.collection_art.is_some() && (tpl.contains("{collection.art.") || tpl.contains("{game.consoleart.")) {
            let mut s = String::with_capacity(tpl.len() + 16);
            Binder { collection_art: None, ..*self }.resolve_into(tpl, false, &mut s, true);
            if out.last() != Some(&s) {
                out.push(s);
            }
        }
    }

    /// The part of the picture an image element shows ("focus"): the game's background
    /// placement when the element is bound to the game's background (`{art.hero}` in its path
    /// or a fallback) and `chosen` is that background (the hero, else the banner or cover
    /// standing in for it). None = the element's own automatic crop.
    pub fn image_crop(
        &self,
        tpl: &str,
        fallbacks: &[String],
        chosen: &Path,
    ) -> Option<crate::model::BackgroundPlacement> {
        let g = self.game?;
        let pl = g.edits.background_placement?;
        let bound = |t: &str| t.contains("{art.hero}");
        if !(bound(tpl) || fallbacks.iter().any(|f| bound(f))) {
            return None;
        }
        (g.art.background().map(|p| p.as_path()) == Some(chosen)).then_some(pl)
    }

    /// Visibility rules of an element.
    pub fn visible(&self, c: &crate::theme::Common) -> bool {
        if !c.visible || c.opacity.get() <= 0.0 {
            return false;
        }
        if let Some(v) = &c.visible_if
            && !self.condition(v)
        {
            return false;
        }
        if let Some(h) = &c.hidden_if
            && self.condition(h)
        {
            return false;
        }
        true
    }

    /// A `visible_if` / `hidden_if` condition. A binding is true when it resolves to something
    /// non-empty ("{art.logo}", "{game.favorite}"); `!` negates one; `a == b`, `a != b` compare
    /// (as numbers when both are numbers, else as trimmed text ignoring case; a side may be a
    /// binding or a literal, quotes optional; against `true` / `false` as truth values), `<`,
    /// `<=`, `>`, `>=` compare numbers (false when a side isn't one); `&&` and `||` combine
    /// (`&&` first, no brackets).
    pub fn condition(&self, expr: &str) -> bool {
        if !expr.contains("||") && !expr.contains("&&") {
            return self.term(expr);
        }
        expr.split("||").any(|any| any.split("&&").all(|t| self.term(t)))
    }

    fn term(&self, t: &str) -> bool {
        let t = t.trim();
        const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
        // The first operator outside a binding.
        let mut found: Option<(usize, &str)> = None;
        let mut depth = 0i32;
        let b = t.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ if depth <= 0 && t.is_char_boundary(i) => {
                    if let Some(op) = OPS.iter().find(|op| t[i..].starts_with(**op)) {
                        found = Some((i, op));
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let Some((at, op)) = found else {
            return match t.strip_prefix('!') {
                Some(rest) => !self.truthy(rest),
                None => self.truthy(t),
            };
        };
        let side = |s: &str| {
            let s = s.trim();
            let s = s
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .or_else(|| s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                .unwrap_or(s);
            self.resolve(s, true).trim().to_string()
        };
        let (l, r) = (side(&t[..at]), side(&t[at + op.len()..]));
        // Flags resolve to "true" / "": against `true` / `false` they compare as truth values
        // (`{game.installed} == false`, Playnite's "IsInstalled = False" trigger).
        let is_bool = |s: &str| s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false");
        if matches!(op, "==" | "!=") && (is_bool(&l) || is_bool(&r)) {
            let truth = |s: &str| !s.is_empty() && !s.eq_ignore_ascii_case("false");
            return (truth(&l) == truth(&r)) == (op == "==");
        }
        let nums = (l.parse::<f64>().ok(), r.parse::<f64>().ok());
        match (op, nums) {
            ("==", (Some(a), Some(b))) => a == b,
            ("!=", (Some(a), Some(b))) => a != b,
            ("==", _) => same_text(&l, &r),
            ("!=", _) => !same_text(&l, &r),
            (">=", (Some(a), Some(b))) => a >= b,
            ("<=", (Some(a), Some(b))) => a <= b,
            (">", (Some(a), Some(b))) => a > b,
            ("<", (Some(a), Some(b))) => a < b,
            _ => false,
        }
    }

    fn truthy(&self, t: &str) -> bool {
        !self.resolve(t.trim(), true).trim().is_empty()
    }
}

/// Text comparison of conditions: equal ignoring case.
fn same_text(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[cfg(test)]
mod corpus_tests;

#[cfg(test)]
mod tests;
