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

use super::{Common, Element};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use toml::{Table, Value};

/// A value the loader couldn't read, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct UnreadValue {
    pub raw: Value,
    pub reason: String,
}

/// The keys of one table that couldn't be read, by key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unread(BTreeMap<String, UnreadValue>);

impl Unread {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &UnreadValue)> {
        self.0.iter()
    }

    #[cfg(test)]
    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub(super) fn insert(&mut self, key: String, raw: Value, reason: String) {
        self.0.insert(key, UnreadValue { raw, reason });
    }

    /// Put the raw values into `t`, in place of whatever the fields wrote for those keys.
    pub(super) fn write_into(&self, t: &mut Table) {
        for (k, u) in &self.0 {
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
pub(super) fn isolate<T>(
    table: Table,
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
            rest.insert(k, v);
            continue;
        }
        let mut one = base.clone();
        one.insert(k.clone(), v.clone());
        match strict(Value::Table(one)) {
            Ok(_) => {
                rest.insert(k, v);
            }
            Err(e) => unread.insert(k, v, reason(&e)),
        }
    }
    match strict(Value::Table(rest)) {
        Ok(t) if !unread.is_empty() => Ok((t, unread)),
        _ => Err(err),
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
    let Value::Table(t) = v else {
        return Err(format!("expected a table, found {}", v.type_str()));
    };
    let (mut out, bad) = isolate(t, &[], strict).map_err(|e| reason(&e))?;
    *unread(&mut out) = bad;
    Ok(out)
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
/// (`read_section`), writing puts the unread values back.
macro_rules! lenient_section {
    ($t:ty) => {
        impl<'de> serde::Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let v = <toml::Value as serde::Deserialize>::deserialize(d)?;
                $crate::theme::model::lenient::read_section(v, |v| <$t>::deserialize(v), |s| &mut s.unread)
                    .map_err(serde::de::Error::custom)
            }
        }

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
}

pub(super) use lenient_section;

/// The kinds a theme can name in `type`.
const KINDS: [&str; 13] = [
    "image", "text", "rect", "carousel", "grid", "textlist", "rows", "rail", "rating", "datetime", "badges", "stack",
    "helpbar",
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
    pub fn from_table(t: Table) -> Element {
        let reason = match t.get("type") {
            None => "it has no type".to_string(),
            Some(Value::String(k)) if !KINDS.contains(&k.as_str()) => {
                format!("this version of Lodestar has no element type “{k}”")
            }
            Some(Value::String(_)) => match isolate(t.clone(), &["type"], Element::deserialize) {
                Ok((mut e, unread)) => {
                    e.common_mut().unread = unread;
                    return e;
                }
                Err(e) => reason(&e),
            },
            Some(v) => format!("its type is {}, not a word", v.type_str()),
        };
        // The keys every element has, for its place in the draw order and its outline in the
        // creator. It has no children: what it holds is written back from `raw` only.
        let mut common = isolate(t.clone(), &[], Common::deserialize).map(|(c, _)| c).unwrap_or_default();
        common.extra.clear();
        common.item_elements.clear();
        Element::Unknown { common, raw: t, reason }
    }

    /// The element as the table the file holds: its keys, with the unread values back in place.
    pub fn to_table(&self) -> Result<Table, toml::ser::Error> {
        struct Fields<'a>(&'a Element);
        impl Serialize for Fields<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                Element::serialize(self.0, s)
            }
        }
        if let Element::Unknown { raw, .. } = self {
            return Ok(raw.clone());
        }
        let mut v = Value::try_from(Fields(self))?;
        shorten_floats(&mut v);
        let Value::Table(mut t) = v else {
            return Err(serde::ser::Error::custom("an element must write a table"));
        };
        self.common().unread.write_into(&mut t);
        Ok(t)
    }
}

#[cfg(test)]
mod tests;
