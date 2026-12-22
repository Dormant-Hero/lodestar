//! Lenient reading: a theme made by someone else, or by a newer Lodestar, always loads.
//!
//! A table is read whole first; only when that fails is each key tried on its own, to find
//! the ones at fault. A key that can't be read keeps its default for drawing, and its raw
//! value stays in the model (`Unread`), held by the value its table became (an element, a
//! section, a named entry), until the creator edits that key. The writer puts it back where it
//! was, so opening and saving a theme never loses or changes it. Holding it in the value
//! rather than at a path in the file is what lets moving, copying, renaming and undo carry it
//! along: the creator addresses elements by position and keeps undo steps as whole files, so
//! a value kept by its path would land on another element after a drag.
//!
//! An element whose kind can't be read becomes `Element::Unknown`, which keeps its whole table
//! and is written back from it.
//!
//! The tables inside an element refuse keys they don't know: a typo in one is a value that
//! can't be read, kept and named like any other, where serde's default would drop it unseen.
//! A text style, grid tiles, a glow, transitions and each of them, a rail's entry and a
//! gradient in a colour key set aside just that key, keeping it themselves (`InnerTable`), and
//! the rest of the table is used; any other (a shadow, an image's `tile`) is one value of the
//! element, and so is a glow without its colour and a gradient with something it can't read
//! and no stops it can. A rail entry without its key sets the whole `entries` list aside. A
//! gradient outside elements is one value of its section.

use super::{
    BoxKeys, Brush, Common, Element, Glow, Gradient, GridTiles, RailEntry, TextStyle, ThemeFile, Transition,
    Transitions,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use toml::{Table, Value};

/// A value the loader couldn't read, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct UnreadValue {
    pub raw: Value,
    pub reason: String,
}

/// The keys of one table that couldn't be read, by key. Almost every table has none, so the
/// map is kept behind a pointer, and only while it has an entry: an empty one would make two
/// tables that hold the same values compare unequal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unread(Option<Box<Entries>>);

/// The map of an `Unread` that has entries (a type of its own, so the box holds the map's
/// three words and an empty `Unread` is one null pointer).
#[derive(Clone, Debug, Default, PartialEq)]
struct Entries(BTreeMap<String, UnreadValue>);

impl Unread {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &UnreadValue)> {
        self.0.iter().flat_map(|m| m.0.iter())
    }

    #[cfg(test)]
    pub fn contains(&self, key: &str) -> bool {
        self.0.as_ref().is_some_and(|m| m.0.contains_key(key))
    }

    /// Forget the raw value of `key` (the creator's "Use the default", or an edit of it).
    pub fn remove(&mut self, key: &str) -> bool {
        let Some(m) = &mut self.0 else { return false };
        let gone = m.0.remove(key).is_some();
        if m.0.is_empty() {
            self.0 = None;
        }
        gone
    }

    pub(super) fn insert(&mut self, key: String, raw: Value, reason: String) {
        self.0.get_or_insert_default().0.insert(key, UnreadValue { raw, reason });
    }

    pub(super) fn retain(&mut self, f: impl FnMut(&String, &mut UnreadValue) -> bool) {
        if let Some(m) = &mut self.0 {
            m.0.retain(f);
            if m.0.is_empty() {
                self.0 = None;
            }
        }
    }

    /// Put the raw values into `t`, in place of whatever the fields wrote for those keys.
    pub(super) fn write_into(&self, t: &mut Table) {
        for (k, u) in self.iter() {
            t.insert(k.clone(), u.raw.clone());
        }
    }
}

/// Numbers in their shortest form as f32, recursively. Every number of the format is an f32 or
/// an integer; written through a `Value` an f32 would otherwise widen to its full f64 digits
/// ("0.02199999988" for 0.022).
pub(super) fn shorten_floats(v: &mut Value) {
    match v {
        Value::Float(f) => {
            let s = format!("{}", *f as f32);
            if let Ok(x) = s.parse::<f64>()
                && (x as f32) == (*f as f32)
            {
                *f = x;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(shorten_floats),
        Value::Table(t) => t.iter_mut().map(|(_, v)| v).for_each(shorten_floats),
        _ => {}
    }
}

/// Read `table` with `strict`, which reads it as one value. When that fails, each key is tried
/// alone (with the `fixed` keys every probe needs, such as an element's `type`), the keys that
/// fail are set aside, and the rest is read. Fails only when no single key is to blame.
///
/// A table is read up to three times here, so the keys that hold other tables read this way
/// (an element's children, its grid tiles and transitions, a view's elements) must be taken out
/// first and read once on their own (`read_apart`): left in, a tree whose tables each hold one
/// wrong key would cost three reads per level, and a stranger's theme could keep Lodestar busy
/// for hours.
pub(super) fn isolate<T>(
    table: &Table,
    fixed: &[&str],
    strict: impl Fn(Value) -> Result<T, toml::de::Error>,
) -> Result<(T, Unread), toml::de::Error> {
    let err = match strict(Value::Table(table.clone())) {
        Ok(t) => return Ok((t, Unread::default())),
        Err(e) => e,
    };
    let base: Table = fixed.iter().filter_map(|k| table.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    let mut unread = Unread::default();
    let mut rest = Table::new();
    for (k, v) in table {
        if fixed.contains(&k.as_str()) {
            rest.insert(k.clone(), v.clone());
            continue;
        }
        let mut one = base.clone();
        one.insert(k.clone(), v.clone());
        match strict(Value::Table(one)) {
            Ok(_) => {
                rest.insert(k.clone(), v.clone());
            }
            Err(e) => unread.insert(k.clone(), v.clone(), reason(&e)),
        }
    }
    match strict(Value::Table(rest)) {
        Ok(t) if !unread.is_empty() => Ok((t, unread)),
        _ => Err(err),
    }
}

/// An array of element tables, each read leniently. Never fails on its elements, only when
/// the value isn't an array of tables; the value comes back with the reason then.
fn elements_of(v: Value) -> Result<Vec<Element>, (Value, String)> {
    match v {
        Value::Array(a) if a.iter().all(Value::is_table) => Ok(a
            .into_iter()
            .map(|e| match e {
                Value::Table(t) => Element::from_table(t),
                _ => unreachable!("checked above"),
            })
            .collect()),
        Value::Array(_) => Err((v, "expected an array of element tables".into())),
        other => {
            let why = format!("expected an array of element tables, found {}", other.type_str());
            Err((other, why))
        }
    }
}

fn reason(e: &toml::de::Error) -> String {
    e.message().trim().to_string()
}

/// Read a section or named entry that holds its own `unread`: lenient inside, and an error
/// only when the value isn't a table at all.
pub(super) fn read_section<T>(
    v: Value,
    strict: impl Fn(Value) -> Result<T, toml::de::Error>,
    unread: impl FnOnce(&mut T) -> &mut Unread,
) -> Result<T, String> {
    read_with(v, &[], strict, unread)
}

/// `read_section` for a table that means nothing without its `fixed` keys (a glow's colour, a
/// rail entry's key): every key is tried with them, so a wrong or missing one fails the table.
pub(super) fn read_with<T>(
    v: Value,
    fixed: &[&str],
    strict: impl Fn(Value) -> Result<T, toml::de::Error>,
    unread: impl FnOnce(&mut T) -> &mut Unread,
) -> Result<T, String> {
    let Value::Table(t) = v else {
        return Err(format!("expected a table, found {}", v.type_str()));
    };
    let (mut out, bad) = isolate(&t, fixed, strict).map_err(|e| reason(&e))?;
    *unread(&mut out) = bad;
    Ok(out)
}

/// `read_section` for a section whose `keys` hold tables that are read leniently themselves
/// (see `isolate`): the rest is read first, then each of `keys` once, by `set`, which hands the
/// value back with the reason when it can't be read.
pub(super) fn read_apart<T>(
    v: Value,
    strict: impl Fn(Value) -> Result<T, toml::de::Error>,
    unread: impl Fn(&mut T) -> &mut Unread,
    keys: &[&str],
    mut set: impl FnMut(&mut T, &str, Value) -> Result<(), (Value, String)>,
) -> Result<T, String> {
    let Value::Table(mut t) = v else {
        return Err(format!("expected a table, found {}", v.type_str()));
    };
    let apart: Vec<(&str, Value)> = keys.iter().filter_map(|&k| t.remove(k).map(|v| (k, v))).collect();
    let mut out = read_section(Value::Table(t), strict, &unread)?;
    for (key, v) in apart {
        if let Err((raw, why)) = set(&mut out, key, v) {
            unread(&mut out).insert(key.to_string(), raw, why);
        }
    }
    Ok(out)
}

/// A value read apart (`read_apart`) with its type's own reader, into `slot`.
pub(super) fn set_read<T: serde::de::DeserializeOwned>(slot: &mut Option<T>, v: Value) -> Result<(), (Value, String)> {
    *slot = Some(T::deserialize(v.clone()).map_err(|e| (v, reason(&e)))?);
    Ok(())
}

/// `set_read` for a colour key (`brush`).
pub(super) fn set_brush(slot: &mut Option<Brush>, v: Value) -> Result<(), (Value, String)> {
    *slot = Some(brush(v.clone()).map_err(|e| (v, reason(&e)))?);
    Ok(())
}

/// An element's colour key (`deserialize_with`): a colour, or a gradient read key by key, which
/// keeps what it can't read itself. A gradient means nothing without its stops, so one whose
/// stops can't be read is read as one value, as a gradient anywhere else is
/// (`Brush::deserialize`), and kept whole; one without a list of stops at all is read that way
/// at once.
pub(super) fn brush<'de, D: Deserializer<'de>, B: From<Brush>>(d: D) -> Result<B, D::Error> {
    let v = Value::deserialize(d)?;
    if let Value::Table(t) = &v
        && t.get("stops").is_some_and(Value::is_array)
        && let Ok((mut g, unread)) = isolate(t, &[], Gradient::deserialize)
        && (unread.is_empty() || !g.stops.is_empty())
    {
        g.unread = unread;
        return Ok(Brush::Gradient(g).into());
    }
    Brush::deserialize(v).map(Into::into).map_err(|e| serde::de::Error::custom(e.message()))
}

/// `brush` for a key that may be left out.
pub(super) fn opt_brush<'de, D: Deserializer<'de>, B: From<Brush>>(d: D) -> Result<Option<B>, D::Error> {
    brush(d).map(Some)
}

/// `[…views]`' elements, for `read_apart`.
pub(super) fn set_elements(slot: &mut Vec<Element>, v: Value) -> Result<(), (Value, String)> {
    *slot = elements_of(v)?;
    Ok(())
}

/// Read a map section (`[sounds]`, `[collection_art]` …) entry by entry. An entry that can't
/// be read is set aside in `unread` under `<section>.<entry>`.
pub(super) fn read_map<V: serde::de::DeserializeOwned>(
    section: &str,
    v: Value,
    unread: &mut Unread,
) -> BTreeMap<String, V> {
    let Value::Table(t) = v else {
        unread.insert(section.to_string(), v.clone(), format!("expected a table, found {}", v.type_str()));
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (k, v) in t {
        match V::deserialize(v.clone()) {
            Ok(x) => {
                out.insert(k, x);
            }
            Err(e) => unread.insert(format!("{section}.{k}"), v, reason(&e)),
        }
    }
    out
}

/// Implements `Serialize` and `Deserialize` for a section type whose serde derive is
/// `#[serde(remote = "Self")]` and which has an `unread: Unread` field: reading is lenient
/// (`read_section`), writing puts the unread values back. `lenient_section!(T, ["key"] => set)`
/// reads those keys apart from the rest (`read_apart`), and `lenient_section!(T, fixed ["key"])`
/// with the keys it can't be read without (`read_with`).
macro_rules! lenient_section {
    ($t:ty) => {
        $crate::theme::model::lenient::lenient_section!($t, fixed []);
    };
    ($t:ty, fixed [$($fixed:literal),*]) => {
        impl<'de> serde::Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let v = <toml::Value as serde::Deserialize>::deserialize(d)?;
                $crate::theme::model::lenient::read_with(v, &[$($fixed),*], |v| <$t>::deserialize(v), |s| &mut s.unread)
                    .map_err(serde::de::Error::custom)
            }
        }
        $crate::theme::model::lenient::lenient_section!(@write $t);
    };
    ($t:ty, [$($key:literal),*] => $set:expr) => {
        impl<'de> serde::Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let v = <toml::Value as serde::Deserialize>::deserialize(d)?;
                $crate::theme::model::lenient::read_apart(v, |v| <$t>::deserialize(v), |s| &mut s.unread, &[$($key),*], $set)
                    .map_err(serde::de::Error::custom)
            }
        }
        $crate::theme::model::lenient::lenient_section!(@write $t);
    };
    (@write $t:ty) => {
        $crate::theme::model::lenient::lenient_section!(@drop $t);
        impl serde::Serialize for $t {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                struct Fields<'a>(&'a $t);
                impl serde::Serialize for Fields<'_> {
                    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                        <$t>::serialize(self.0, s)
                    }
                }
                let mut v = toml::Value::try_from(Fields(self)).map_err(serde::ser::Error::custom)?;
                $crate::theme::model::lenient::shorten_floats(&mut v);
                if let toml::Value::Table(t) = &mut v {
                    self.unread.write_into(t);
                }
                v.serialize(s)
            }
        }

    };
    (@drop $t:ty) => {
        impl $t {
            /// Forget the unread values of keys the creator has set since (see lenient.rs).
            pub fn drop_edited_unread(&mut self) {
                if self.unread.is_empty() {
                    return;
                }
                let mut bare = self.clone();
                bare.unread = Default::default();
                if let (Ok(toml::Value::Table(now)), Ok(toml::Value::Table(default))) =
                    (toml::Value::try_from(&bare), toml::Value::try_from(<$t>::default()))
                {
                    $crate::theme::model::lenient::drop_edited(&mut self.unread, &now, &default);
                }
            }
        }
    };
}

/// Drop the entries of `unread` whose key no longer holds what the loader left in it: the
/// field differs from the default, so it was set on purpose. (Setting it back to the default
/// changes nothing; that is what the creator's "Use the default" is for.)
pub(super) fn drop_edited(unread: &mut Unread, now: &Table, default: &Table) {
    unread.retain(|k, _| now.get(k) == default.get(k));
}
pub(super) use lenient_section;

/// The kinds a theme can name in `type`.
const KINDS: [&str; 16] = [
    "image", "text", "rect", "carousel", "grid", "textlist", "rows", "rail", "rating", "datetime", "badges", "stack",
    "helpbar", "box", "scroll", "slot",
];

impl<'de> Deserialize<'de> for Element {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Table(t) => Ok(Element::from_table(t)),
            other => Err(serde::de::Error::custom(format!("expected an element table, found {}", other.type_str()))),
        }
    }
}

impl Serialize for Element {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_table().map_err(serde::ser::Error::custom)?.serialize(s)
    }
}

impl Element {
    /// The element a table describes. A kind this Lodestar knows always reads, setting aside
    /// the keys it can't read; anything else is `Unknown`, with the reason.
    pub fn from_table(mut t: Table) -> Element {
        // Read once each, after the rest (see `isolate`).
        let children = t.remove("children");
        let items = t.remove("item_elements");
        let apart: Vec<(&str, Value)> =
            ["tiles", "transitions"].into_iter().filter_map(|k| t.remove(k).map(|v| (k, v))).collect();
        let reason = match t.get("type") {
            None => "it has no type".to_string(),
            Some(Value::String(k)) if !KINDS.contains(&k.as_str()) => {
                format!("this version of Lodestar has no element type “{k}”")
            }
            Some(Value::String(_)) => match isolate(&t, &["type"], Element::deserialize) {
                Ok((mut e, unread)) => {
                    e.common_mut().unread = unread;
                    if let Element::Text { common, .. } = &mut e
                        && let Some(v) = common.extra.remove("shadow")
                    {
                        common.unread.insert("shadow".into(), v, "a text's shadow is its style's: style.shadow".into());
                    }
                    if let Some(v) = children {
                        e.set_children(v);
                    }
                    for (key, v) in apart {
                        e.set_apart(key, v);
                    }
                    if let Some(v) = items {
                        let common = e.common_mut();
                        if let Err((raw, why)) = set_elements(&mut common.item_elements, v) {
                            common.unread.insert("item_elements".into(), raw, why);
                        }
                    }
                    return e;
                }
                Err(e) => reason(&e),
            },
            Some(v) => format!("its type is {}, not a word", v.type_str()),
        };
        // The keys every element has, for its place in the draw order and its outline in the
        // creator. It has no children: what it holds is written back from `raw` only.
        let mut common = isolate(&t, &[], Common::deserialize).map(|(c, _)| c).unwrap_or_default();
        common.extra.clear();
        t.extend(children.map(|v| ("children".to_string(), v)));
        t.extend(items.map(|v| ("item_elements".to_string(), v)));
        t.extend(apart.into_iter().map(|(k, v)| (k.to_string(), v)));
        Element::Unknown { common, raw: t, reason }
    }

    /// Put a table's `children` value in place: the children of a kind that has them, an
    /// unknown key of any other.
    fn set_children(&mut self, v: Value) {
        let (common, slot) = match self {
            Element::Stack { common, children, .. }
            | Element::Box { common, children, .. }
            | Element::Scroll { common, children, .. } => (common, children),
            _ => {
                self.common_mut().extra.insert("children".into(), v);
                return;
            }
        };
        if let Err((raw, why)) = set_elements(slot, v) {
            common.unread.insert("children".into(), raw, why);
        }
    }

    /// Put a table's `tiles` or `transitions` value in place: a grid's tiles, any element's
    /// transitions, and an unknown key otherwise.
    fn set_apart(&mut self, key: &str, v: Value) {
        let read = match (key, &mut *self) {
            ("tiles", Element::Grid { tiles, .. }) => set_read(tiles, v),
            ("tiles", e) => {
                e.common_mut().extra.insert(key.into(), v);
                return;
            }
            (_, e) => set_read(&mut e.common_mut().transitions, v),
        };
        if let Err((raw, why)) = read {
            self.common_mut().unread.insert(key.into(), raw, why);
        }
    }

    /// The element as the table the file holds: its keys, with the unread values back in place.
    pub fn to_table(&self) -> Result<Table, toml::ser::Error> {
        struct Fields<'a>(&'a Element);
        impl Serialize for Fields<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                Element::serialize(self.0, s)
            }
        }
        if let Element::Unknown { common, raw, .. } = self {
            // A part of a kind this Lodestar can't read is written back from its own table, but
            // the creator can still rename it, duplicate it (which gives the copy a name and an
            // id) and hide it with the layer panel's eye. Those three keys therefore come from
            // `common`; everything else is the part's own. A value the part holds that isn't of
            // the key's type is one Lodestar couldn't read as a name, id or flag, so it stays
            // as it is, and a key the part never had stays away.
            let mut t = raw.clone();
            for (key, set) in [("id", &common.id), ("name", &common.name)] {
                if !set.is_empty() {
                    t.insert(key.to_string(), Value::String(set.clone()));
                } else if t.get(key).is_some_and(Value::is_str) {
                    t.remove(key);
                }
            }
            if !common.visible || t.get("visible").is_some_and(Value::is_bool) {
                t.insert("visible".into(), Value::Boolean(common.visible));
            }
            return Ok(t);
        }
        let mut v = Value::try_from(Fields(self))?;
        shorten_floats(&mut v);
        let Value::Table(mut t) = v else {
            return Err(serde::ser::Error::custom("an element must write a table"));
        };
        self.common().unread.write_into(&mut t);
        Ok(t)
    }

    /// Drop the unread values whose keys the creator has edited, in this element and the
    /// tables inside it: a key whose field no longer holds the default the loader left in it
    /// was set on purpose.
    pub fn drop_edited_unread(&mut self) {
        each_inner_table!(self, common_mut, |_, t: &mut dyn InnerTable| t.drop_edited_unread(), &mut);
        if self.common().unread.is_empty() || matches!(self, Element::Unknown { .. }) {
            return;
        }
        if let (Ok(now), Some(default)) = (self.without_unread(), super::write::default_element_table(self.kind())) {
            drop_edited(&mut self.common_mut().unread, &now, default);
        }
    }

    /// The tables inside the element that keep the keys they couldn't read themselves, with
    /// their places.
    pub(super) fn inner_tables<'a>(&'a self) -> Vec<(At, &'a Unread)> {
        let mut out = vec![];
        each_inner_table!(self, common, |at, t: &'a dyn InnerTable| out.push((at, t.unread())), &);
        out
    }

    /// A copy with only what drawing the element reads: without its children, its states, its
    /// action, and the keys and names this version doesn't use. A part draws thousands of
    /// copies of an element, and those can be as long as the theme's file.
    pub fn for_drawing(&self) -> Element {
        let mut e = self.without_children();
        e.keep_what_is_drawn();
        e
    }

    /// Drop from a copy what `for_drawing` leaves out.
    pub fn keep_what_is_drawn(&mut self) {
        each_inner_table!(self, common_mut, |_, t: &mut dyn InnerTable| *t.unread_mut() = Unread::default(), &mut);
        let c = self.common_mut();
        (c.states, c.action, c.transitions) = (None, None, None);
        c.item_elements = vec![];
        c.name = String::new();
        c.extra = Table::new();
        c.unread = Unread::default();
    }

    fn without_unread(&self) -> Result<Table, toml::ser::Error> {
        let mut bare = self.clone();
        bare.common_mut().unread = Unread::default();
        bare.to_table()
    }

    /// For an element read from its own table `own` with `patch` laid over it: where a value
    /// the patch sets can't be read and the element has its own there, its own is drawn. With
    /// `keep`, for the creator, the patch's value inside a table is still kept as one that
    /// can't be read, so it is written back as it was. Without it, for drawing, it is not: a
    /// later layer starts from the drawn element's table, which would hold it again. A key of
    /// the element itself, or a list such as a rail's `entries` (laid over whole), takes the
    /// element's own value outright: the creator also sets those keys directly (a drag sets
    /// `pos`), and a kept value would be written over the change. A value the element has none
    /// of stays as it was read. Returns the places of own values.
    pub fn draw_own_under(&mut self, own: &Table, patch: &Table, keep: bool) -> Vec<String> {
        let mut places: Vec<Vec<String>> = vec![];
        let mut kept: Vec<(At, String, UnreadValue)> = vec![];
        for (k, u) in self.unread_values() {
            let steps = k.steps();
            let Some(path) = patched(patch, &steps) else { continue };
            if place(own, &path).is_none() || places.contains(&path) {
                continue;
            }
            if let Some(at) = k.at
                && keep
                && path == steps
            {
                kept.push((at, k.key.to_string(), u.clone()));
            }
            places.push(path);
        }
        if places.is_empty() {
            return vec![];
        }
        let Ok(mut t) = self.to_table() else { return vec![] };
        for path in &places {
            if let (Some(v), Some(slot)) = (place(own, path), place_mut(&mut t, path)) {
                *slot = v.clone();
            }
        }
        *self = Element::from_table(t);
        let mut put = |at: At, t: &mut dyn InnerTable| {
            for (_, key, u) in kept.iter().filter(|(kept_at, ..)| *kept_at == at) {
                t.unread_mut().insert(key.clone(), u.raw.clone(), u.reason.clone());
            }
        };
        each_inner_table!(self, common_mut, put, &mut);
        places.iter().map(|path| path.join(".")).collect()
    }
}

/// The part of `steps`, the place of a value an element couldn't read, that `patch` sets: all
/// of it, or the list it is in. None when the patch doesn't set it.
fn patched(patch: &Table, steps: &[String]) -> Option<Vec<String>> {
    let mut t = patch;
    for (i, step) in steps.iter().enumerate() {
        match t.get(step)? {
            Value::Table(inner) if i + 1 < steps.len() => t = inner,
            _ => return Some(steps[..=i].to_vec()),
        }
    }
    None
}

/// The value at `path` in `t`, through the tables on the way.
fn place<'a>(t: &'a Table, path: &[String]) -> Option<&'a Value> {
    let (last, on_the_way) = path.split_last()?;
    on_the_way.iter().try_fold(t, |t, k| t.get(k)?.as_table())?.get(last)
}

fn place_mut<'a>(t: &'a mut Table, path: &[String]) -> Option<&'a mut Value> {
    let (last, on_the_way) = path.split_last()?;
    on_the_way.iter().try_fold(t, |t, k| t.get_mut(k)?.as_table_mut())?.get_mut(last)
}

impl ThemeFile {
    /// After a change in the creator: forget the unread values of every key it has set.
    pub fn drop_edited_unread(&mut self) {
        self.theme.drop_edited_unread();
        self.palette.drop_edited_unread();
        self.fonts.drop_edited_unread();
        self.desktop.drop_edited_unread();
        self.desktop.frame.drop_edited_unread();
        let super::ControlLooks { looks, unread } = &mut self.desktop.controls;
        looks.values_mut().for_each(|c| c.drop_edited_unread());
        // A control whose whole entry couldn't be read is edited once the map has it again
        // (the rule the root's map sections follow, one level down).
        unread.retain(|k, _| !looks.contains_key(k));
        let views = [Some(&mut self.collections), Some(&mut self.games), self.details.as_mut(), self.home.as_mut()];
        for view in views.into_iter().flatten() {
            view.drop_edited_unread();
            each_element_mut(&mut view.elements, &mut Element::drop_edited_unread);
        }
        for o in self.overrides.values_mut().chain(self.variants.values_mut()).chain(self.aspects.values_mut()) {
            o.drop_edited_unread();
        }
        self.color_schemes.values_mut().for_each(|c| c.drop_edited_unread());
        self.collection_art.values_mut().for_each(|c| c.drop_edited_unread());
        self.backdrop.drop_edited_unread();
        self.drop_edited_root_unread();
    }

    /// The top-level values the loader kept (a whole section, or `<section>.<entry>` of a map
    /// section), forgotten once the creator has set what they held: a section that no longer
    /// holds the default the loader left in it, or a map entry the map has again.
    fn drop_edited_root_unread(&mut self) {
        // `drop_edited_unread` runs on every change in the creator, so don't clone and
        // serialise the whole theme when there is nothing to drop (as the sections do).
        if self.unread.is_empty() {
            return;
        }
        if let (Ok(Value::Table(now)), Ok(Value::Table(default))) =
            (self.without_root_unread(), Value::try_from(ThemeFile::default()))
        {
            self.unread.retain(|k, _| match k.split_once('.') {
                // An entry of a map section: kept until the map has that entry again. Not the
                // comparison below — the default theme's maps are empty, so any other entry
                // added to the map would drop this one.
                Some((section, entry)) => !matches!(now.get(section), Some(Value::Table(t)) if t.contains_key(entry)),
                // A whole section, which the loader left holding the default (`read_into`), so
                // anything else in that slot is the creator's own: the same test as `drop_edited`.
                None => now.get(k) == default.get(k),
            });
        }
        // Either serialisation failing leaves the kept values alone, which loses nothing.
    }

    /// The theme as a table without the top-level values the loader kept, so what the model
    /// itself holds can be compared with the default: `ThemeFile`'s own `Serialize` puts those
    /// values back (`write_root_unread`), which would compare them with themselves.
    fn without_root_unread(&self) -> Result<Value, toml::ser::Error> {
        let mut bare = self.clone();
        bare.unread = Unread::default();
        Value::try_from(&bare)
    }
}

impl ThemeFile {
    /// What couldn't be read outside elements, by the section it is in (`[palette]`,
    /// `[overrides.steam]` …; the file's own top level is `""`). Every lenient value of the
    /// model outside elements has its place here, as it does in `drop_edited_unread` above, and
    /// every one in an element or the tables inside it is in `Element::unread_values`: one left out
    /// is dropped on edit but never named to the creator (the Check page, and the log line).
    pub fn unread_sections(&self) -> Vec<(String, &Unread)> {
        let mut out = vec![
            (String::new(), &self.unread),
            ("[theme]".into(), &self.theme.unread),
            ("[palette]".into(), &self.palette.unread),
            ("[fonts]".into(), &self.fonts.unread),
            ("[desktop]".into(), &self.desktop.unread),
            ("[desktop.frame]".into(), &self.desktop.frame.unread),
            ("[collections]".into(), &self.collections.unread),
            ("[games]".into(), &self.games.unread),
        ];
        out.extend(self.details.as_ref().map(|v| ("[details]".into(), &v.unread)));
        out.extend(self.home.as_ref().map(|v| ("[home]".into(), &v.unread)));
        for (set, map) in [("overrides", &self.overrides), ("variants", &self.variants), ("aspects", &self.aspects)] {
            out.extend(map.iter().map(|(k, o)| (format!("[{set}.{k}]"), &o.unread)));
        }
        out.push(("[desktop.controls]".into(), &self.desktop.controls.unread));
        out.extend(self.desktop.controls.looks.iter().map(|(k, c)| (format!("[desktop.controls.{k}]"), &c.unread)));
        out.extend(self.color_schemes.iter().map(|(k, c)| (format!("[color_schemes.{k}]"), &c.unread)));
        out.extend(self.collection_art.iter().map(|(k, c)| (format!("[collection_art.{k}]"), &c.unread)));
        out.push(("[backdrop]".into(), &self.backdrop.unread));
        out.retain(|(_, u)| !u.is_empty());
        out
    }
}

/// A table inside an element that keeps the keys it couldn't read itself, as a section does
/// (`read_section`): a typo in it costs that key, not the table.
pub(super) trait InnerTable {
    fn unread(&self) -> &Unread;
    fn unread_mut(&mut self) -> &mut Unread;
    fn drop_edited_unread(&mut self);
}

macro_rules! inner_table {
    ($($t:ty),*) => {$(
        impl InnerTable for $t {
            fn unread(&self) -> &Unread {
                &self.unread
            }
            fn unread_mut(&mut self) -> &mut Unread {
                &mut self.unread
            }
            fn drop_edited_unread(&mut self) {
                <$t>::drop_edited_unread(self)
            }
        }
    )*};
}
inner_table!(TextStyle, GridTiles, Glow, Transitions, Transition, RailEntry, Gradient);

/// Where a table inside an element is: its key (`style`, `transitions.appear`), and for an
/// entry of a list, its place in the list, counted from 0 (`entries.2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    key: &'static str,
    entry: Option<usize>,
}

impl At {
    fn key(key: &'static str) -> At {
        At { key, entry: None }
    }

    /// The keys from the element's table down to this one, an entry by its place.
    pub(super) fn steps(&self) -> impl Iterator<Item = String> {
        self.key.split('.').map(str::to_string).chain(self.entry.map(|i| i.to_string()))
    }
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.entry {
            Some(i) => write!(f, "{}.{i}", self.key),
            None => f.write_str(self.key),
        }
    }
}

/// Gives `$visit` every table inside the element `$e` that keeps what it couldn't read, with
/// its place, borrowed with `$($r)+` (`&` or `&mut`; `$common` is `common` or `common_mut`):
/// the one list behind both what the notes name (`inner_tables`) and what an edit drops
/// (`drop_edited_unread`). An element of a kind Lodestar doesn't know is written back from its
/// own table, so it has none.
macro_rules! each_inner_table {
    ($e:expr, $common:ident, $visit:expr, $($r:tt)+) => {{
        let visit = &mut $visit;
        match $e {
            Element::Image { fallback_style, tint, overlay, .. } => {
                if let Some(s) = fallback_style {
                    visit(At::key("fallback_style"), s);
                }
                if let Some(Brush::Gradient(g)) = tint {
                    visit(At::key("tint"), g);
                }
                if let Some(Brush::Gradient(g)) = overlay {
                    visit(At::key("overlay"), g);
                }
            }
            Element::Text { style, background, .. }
            | Element::DateTime { style, background, .. }
            | Element::HelpBar { style, background, .. } => {
                visit(At::key("style"), style);
                if let Some(Brush::Gradient(g)) = background {
                    visit(At::key("background"), g);
                }
            }
            Element::TextList { style, selector_color, .. } => {
                visit(At::key("style"), style);
                if let Some(Brush::Gradient(g)) = selector_color {
                    visit(At::key("selector_color"), g);
                }
            }
            Element::Rail { style, entries, selector_color, background, .. } => {
                visit(At::key("style"), style);
                for (i, entry) in std::iter::zip(0.., entries) {
                    visit(At { key: "entries", entry: Some(i) }, entry);
                }
                if let Some(Brush::Gradient(g)) = selector_color {
                    visit(At::key("selector_color"), g);
                }
                if let Some(Brush::Gradient(g)) = background {
                    visit(At::key("background"), g);
                }
            }
            Element::Carousel { item_text_style, background, .. } => {
                visit(At::key("item_text_style"), item_text_style);
                if let Some(Brush::Gradient(g)) = background {
                    visit(At::key("background"), g);
                }
            }
            Element::Grid { item_text_style, tiles, .. } => {
                visit(At::key("item_text_style"), item_text_style);
                if let Some(t) = tiles {
                    visit(At::key("tiles"), $($r)+ **t);
                    if let Some(Brush::Gradient(g)) = $($r)+ t.selector_color {
                        visit(At::key("tiles.selector_color"), g);
                    }
                }
            }
            Element::Rows { title_style, item_text_style, .. } => {
                visit(At::key("title_style"), title_style);
                visit(At::key("item_text_style"), item_text_style);
            }
            Element::Rect { color: Brush::Gradient(g), .. } => visit(At::key("color"), g),
            Element::Stack { background: Some(Brush::Gradient(g)), .. }
            | Element::Box { keys: BoxKeys { background: Some(Brush::Gradient(g)), .. }, .. }
            | Element::Scroll { keys: BoxKeys { background: Some(Brush::Gradient(g)), .. }, .. } => {
                visit(At::key("background"), g)
            }
            _ => {}
        }
        if !matches!($e, Element::Unknown { .. }) {
            let common = $e.$common();
            if let Some(b) = $($r)+ common.item_background
                && let Brush::Gradient(g) = $($r)+ **b
            {
                visit(At::key("item_background"), g);
            }
            if let Some(b) = $($r)+ common.caption_background
                && let Brush::Gradient(g) = $($r)+ **b
            {
                visit(At::key("caption_background"), g);
            }
            if let Some(g) = $($r)+ common.selected_glow {
                visit(At::key("selected_glow"), $($r)+ **g);
            }
            if let Some(t) = $($r)+ common.transitions {
                visit(At::key("transitions"), $($r)+ **t);
                let Transitions { focus, unfocus, appear, disappear, .. } = $($r)+ **t;
                let each = [
                    ("transitions.focus", focus),
                    ("transitions.unfocus", unfocus),
                    ("transitions.appear", appear),
                    ("transitions.disappear", disappear),
                ];
                for (key, t) in each {
                    if let Some(t) = t {
                        visit(At::key(key), t);
                    }
                }
            }
        }
    }};
}
use each_inner_table;

/// Every element of `els` and the elements nested in them (stack children, item templates).
fn each_element_mut(els: &mut [Element], f: &mut dyn FnMut(&mut Element)) {
    for e in els {
        f(e);
        if let Element::Stack { children, .. } | Element::Box { children, .. } | Element::Scroll { children, .. } = e {
            each_element_mut(children, f);
        }
        each_element_mut(&mut e.common_mut().item_elements, f);
    }
}

#[cfg(test)]
mod tests;
