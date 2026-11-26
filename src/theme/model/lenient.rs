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

use super::{Common, Element, TextStyle, ThemeFile};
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

    /// Forget the raw value of `key` (the creator's "Use the default", or an edit of it).
    pub fn remove(&mut self, key: &str) -> bool {
        self.0.remove(key).is_some()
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
    unread.0.retain(|k, _| now.get(k) == default.get(k));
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

    /// Drop the unread values whose keys the creator has edited, in this element and its
    /// text styles: a key whose field no longer holds the default the loader left in it was
    /// set on purpose.
    pub fn drop_edited_unread(&mut self) {
        for style in self.text_styles_mut() {
            style.drop_edited_unread();
        }
        if self.common().unread.is_empty() || matches!(self, Element::Unknown { .. }) {
            return;
        }
        if let (Ok(now), Some(default)) = (self.without_unread(), super::write::default_element_table(self.kind())) {
            drop_edited(&mut self.common_mut().unread, &now, default);
        }
    }

    fn text_styles_mut(&mut self) -> Vec<&mut TextStyle> {
        match self {
            Element::Image { fallback_style, .. } => fallback_style.iter_mut().collect(),
            Element::Text { style, .. }
            | Element::TextList { style, .. }
            | Element::DateTime { style, .. }
            | Element::Rail { style, .. }
            | Element::HelpBar { style, .. } => vec![style],
            Element::Carousel { item_text_style, .. } | Element::Grid { item_text_style, .. } => vec![item_text_style],
            Element::Rows { title_style, item_text_style, .. } => vec![title_style, item_text_style],
            _ => vec![],
        }
    }

    fn without_unread(&self) -> Result<Table, toml::ser::Error> {
        let mut bare = self.clone();
        bare.common_mut().unread = Unread::default();
        bare.to_table()
    }
}

impl ThemeFile {
    /// After a change in the creator: forget the unread values of every key it has set.
    pub fn drop_edited_unread(&mut self) {
        self.theme.drop_edited_unread();
        self.palette.drop_edited_unread();
        self.fonts.drop_edited_unread();
        self.desktop.drop_edited_unread();
        self.desktop.frame.drop_edited_unread();
        self.desktop.controls.values_mut().for_each(|c| c.drop_edited_unread());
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
        // A map entry that couldn't be read is edited once the map has that entry again.
        let (sounds, art) = (&self.sounds, &self.collection_art);
        self.unread.0.retain(|k, _| match k.split_once('.') {
            Some(("sounds", e)) => !sounds.contains_key(e),
            Some(("collection_art", e)) => !art.contains_key(e),
            _ => true,
        });
    }
}

impl ThemeFile {
    /// What couldn't be read outside elements, by the section it is in (`[palette]`,
    /// `[overrides.steam]` …; the file's own top level is `""`).
    pub fn unread_sections(&self) -> Vec<(String, &Unread)> {
        let mut out = vec![
            (String::new(), &self.unread),
            ("[theme]".into(), &self.theme.unread),
            ("[palette]".into(), &self.palette.unread),
            ("[fonts]".into(), &self.fonts.unread),
            ("[desktop]".into(), &self.desktop.unread),
            ("[collections]".into(), &self.collections.unread),
            ("[games]".into(), &self.games.unread),
        ];
        out.extend(self.details.as_ref().map(|v| ("[details]".into(), &v.unread)));
        out.extend(self.home.as_ref().map(|v| ("[home]".into(), &v.unread)));
        for (set, map) in [("overrides", &self.overrides), ("variants", &self.variants), ("aspects", &self.aspects)] {
            out.extend(map.iter().map(|(k, o)| (format!("[{set}.{k}]"), &o.unread)));
        }
        out.extend(self.color_schemes.iter().map(|(k, c)| (format!("[color_schemes.{k}]"), &c.unread)));
        out.extend(self.collection_art.iter().map(|(k, c)| (format!("[collection_art.{k}]"), &c.unread)));
        out.retain(|(_, u)| !u.is_empty());
        out
    }
}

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
