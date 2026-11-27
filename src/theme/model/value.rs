//! Value types several keys share. (Re-exported from model.rs.)
//!
//! * `Ref`: a value a `[palette]` entry can stand for.
//! * `Sides`: a length on each side of a box (`padding`, `margin`, `border_width`): one number
//!   for all four sides, or `[left, top, right, bottom]`.
//! * `Corners`: a radius at each corner (`corner_radius`): one number for all four, or
//!   `[top_left, top_right, bottom_right, bottom_left]`.
//! * `Chain`: where a picture comes from (`path`): one path, or several tried in order.
//! * `Tile`: a picture repeated over its box (`tile`): `true`, or a size and an anchor.

use serde::Deserialize;
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserializer, Serialize, Serializer};
use std::fmt;

/// A value a `[palette]` entry can stand for: a colour, or a number.
///
/// The entry is named in the file (`color = "@accent"`); fill (theme/fill.rs) puts its value
/// in, and drawing reads `get` and knows nothing about names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ref<T> {
    value: T,
}

impl<T: Copy> Ref<T> {
    pub fn new(value: T) -> Ref<T> {
        Ref { value }
    }

    /// The value to draw.
    pub fn get(&self) -> T {
        self.value
    }

    pub fn set(&mut self, value: T) {
        self.value = value;
    }
}

impl<T: Copy> From<T> for Ref<T> {
    fn from(value: T) -> Ref<T> {
        Ref::new(value)
    }
}

impl<T: Serialize> Serialize for Ref<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(s)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ref<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Ref { value: T::deserialize(d)? })
    }
}

/// A length on each side of a box: `12`, or `[left, top, right, bottom]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Sides {
    pub fn all(v: f32) -> Sides {
        Sides { left: v, top: v, right: v, bottom: v }
    }

    /// `x` on the left and right, `y` on the top and bottom.
    pub fn symmetric(x: f32, y: f32) -> Sides {
        Sides { left: x, top: y, right: x, bottom: y }
    }

    pub fn is_zero(&self) -> bool {
        self.to_array() == [0.0; 4]
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.left, self.top, self.right, self.bottom]
    }
}

impl Serialize for Sides {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        write_four(self.to_array(), s)
    }
}

impl<'de> serde::Deserialize<'de> for Sides {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [left, top, right, bottom] = d.deserialize_any(Four("[left, top, right, bottom]"))?;
        Ok(Sides { left, top, right, bottom })
    }
}

/// A radius at each corner of a box: `12`, or `[top_left, top_right, bottom_right,
/// bottom_left]`. Drawn with the top-left corner's radius on every corner until each corner is
/// drawn on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub fn all(v: f32) -> Corners {
        Corners { top_left: v, top_right: v, bottom_right: v, bottom_left: v }
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.top_left, self.top_right, self.bottom_right, self.bottom_left]
    }
}

impl Serialize for Corners {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        write_four(self.to_array(), s)
    }
}

impl<'de> serde::Deserialize<'de> for Corners {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [top_left, top_right, bottom_right, bottom_left] =
            d.deserialize_any(Four("[top_left, top_right, bottom_right, bottom_left]"))?;
        Ok(Corners { top_left, top_right, bottom_right, bottom_left })
    }
}

/// Where a picture comes from: `"bg.png"`, or a list tried in order until one gives a picture
/// (`["{art.hero}", "{art.cover}", "bg.png"]`). A first entry `"video:<file>"` plays that video
/// in the box, the pictures showing while it starts or when videos can't play. Empty entries
/// name nothing and are left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chain(pub Vec<String>);

impl Chain {
    pub fn one(path: impl Into<String>) -> Chain {
        Chain::from_entries(vec![path.into()])
    }

    fn from_entries(mut entries: Vec<String>) -> Chain {
        entries.retain(|e| !e.is_empty());
        Chain(entries)
    }

    /// The video the first entry names, if it names one.
    pub fn video(&self) -> Option<&str> {
        self.0.first()?.strip_prefix("video:")
    }

    /// The entries tried for a picture, in order.
    pub fn pictures(&self) -> &[String] {
        &self.0[usize::from(self.video().is_some())..]
    }

    /// The first picture entry ("" when there is none) and the ones tried after it.
    pub fn split(&self) -> (&str, &[String]) {
        match self.pictures().split_first() {
            Some((first, rest)) => (first, rest),
            None => ("", &[]),
        }
    }

    /// Some entry has a binding in it (`{art.cover}`), so what it shows changes with the game.
    pub fn is_bound(&self) -> bool {
        self.0.iter().any(|e| e.contains('{'))
    }

    pub fn set_video(&mut self, video: Option<String>) {
        let mut entries: Vec<String> = video.map(|v| format!("video:{v}")).into_iter().collect();
        entries.extend(self.pictures().iter().cloned());
        self.0 = entries;
    }

    /// Put `first` in place of the first picture entry, keeping the video and the rest.
    pub fn set_first(&mut self, first: String) {
        let (_, rest) = self.split();
        self.set_pictures(std::iter::once(first).chain(rest.iter().cloned()).collect());
    }

    /// Put `rest` in place of the entries after the first picture.
    pub fn set_rest(&mut self, rest: Vec<String>) {
        let (first, _) = self.split();
        self.set_pictures(std::iter::once(first.to_string()).chain(rest).collect());
    }

    /// Put `pictures` in place of the entries tried for a picture, keeping the video.
    pub fn set_pictures(&mut self, pictures: Vec<String>) {
        let video = self.video().map(|v| format!("video:{v}"));
        self.0 = Chain::from_entries(video.into_iter().chain(pictures).collect()).0;
    }
}

impl Serialize for Chain {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [] => "".serialize(s),
            [one] => one.serialize(s),
            all => all.serialize(s),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Chain {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "a path or a list of paths")]
        enum Form {
            One(String),
            Many(Vec<String>),
        }
        Ok(Chain::from_entries(match Form::deserialize(d)? {
            Form::One(p) => vec![p],
            Form::Many(all) => all,
        }))
    }
}

/// A picture repeated to fill its box: `true` (at its natural size, from the top left), or
/// `{ size = [w, h], anchor = [x, y] }`. A size or anchor is drawn by a later version: until
/// then the table form is drawn as `true`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<[f32; 2]>,
}

/// `tile` as a field: `true` / `false` or the table (`#[serde(with = "tile")]`).
pub mod tile {
    use super::Tile;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(t: &Option<Tile>, s: S) -> Result<S::Ok, S::Error> {
        match t {
            None => false.serialize(s),
            Some(t) if *t == Tile::default() => true.serialize(s),
            Some(t) => t.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Tile>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, expecting = "true, false or { size = [w, h], anchor = [x, y] }")]
        enum Form {
            On(bool),
            Table(Tile),
        }
        Ok(match Form::deserialize(d)? {
            Form::On(on) => on.then(Tile::default),
            Form::Table(t) => Some(t),
        })
    }
}

/// Four numbers as the shortest value that reads back the same: one number when they agree.
fn write_four<S: Serializer>(v: [f32; 4], s: S) -> Result<S::Ok, S::Error> {
    if v.iter().all(|x| x.to_bits() == v[0].to_bits()) { v[0].serialize(s) } else { v.serialize(s) }
}

/// Reads one number, or a list of exactly four; `.0` names the four in the error.
struct Four(&'static str);

impl<'de> Visitor<'de> for Four {
    type Value = [f32; 4];

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "a number or {}", self.0)
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<[f32; 4], E> {
        Ok([v as f32; 4])
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<[f32; 4], E> {
        Ok([v as f32; 4])
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<[f32; 4], E> {
        Ok([v as f32; 4])
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<[f32; 4], A::Error> {
        let mut out = [0.0; 4];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = seq.next_element()?.ok_or_else(|| de::Error::invalid_length(i, &self))?;
        }
        if seq.next_element::<de::IgnoredAny>()?.is_some() {
            return Err(de::Error::invalid_length(5, &self));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    struct T {
        s: Sides,
    }

    fn read(v: &str) -> Result<Sides, String> {
        toml::from_str::<T>(&format!("s = {v}")).map(|t| t.s).map_err(|e| e.message().to_string())
    }

    #[test]
    fn sides_read_one_number_or_four() {
        assert_eq!(read("2"), Ok(Sides::all(2.0)));
        assert_eq!(read("0.5"), Ok(Sides::all(0.5)));
        assert_eq!(read("[1, 2, 3, 4]"), Ok(Sides { left: 1.0, top: 2.0, right: 3.0, bottom: 4.0 }));
        for bad in ["[1, 2]", "[1, 2, 3, 4, 5]", "\"wide\""] {
            assert!(read(bad).is_err_and(|e| e.contains("[left, top, right, bottom]")), "{bad}: {:?}", read(bad));
        }
    }

    #[test]
    fn corners_read_one_number_or_four_and_write_the_shortest() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct C {
            c: Corners,
        }
        let read = |v: &str| toml::from_str::<C>(&format!("c = {v}")).map(|t| t.c);
        assert_eq!(read("12").unwrap(), Corners::all(12.0));
        let full = Corners { top_left: 1.0, top_right: 2.0, bottom_right: 3.0, bottom_left: 4.0 };
        assert_eq!(read("[1, 2, 3, 4]").unwrap(), full);
        assert!(read("[1, 2]").unwrap_err().message().contains("[top_left, top_right, bottom_right, bottom_left]"));
        assert_eq!(toml::to_string(&C { c: Corners::all(0.5) }).unwrap(), "c = 0.5\n");
        assert_eq!(read(toml::to_string(&C { c: full }).unwrap().trim_start_matches("c = ")).unwrap(), full);
    }

    #[test]
    fn a_chain_reads_one_path_or_a_list_and_writes_the_shortest() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct P {
            path: Chain,
        }
        let read = |v: &str| toml::from_str::<P>(&format!("path = {v}")).map(|p| p.path);
        let text = |c: Chain| toml::to_string(&P { path: c }).unwrap();
        assert_eq!(read("\"bg.png\"").unwrap(), Chain::one("bg.png"));
        assert_eq!(read("\"\"").unwrap(), Chain::default());
        let full = read("[\"video:v.mp4\", \"\", \"{art.hero}\", \"bg.png\"]").unwrap();
        assert_eq!(full.0, ["video:v.mp4", "{art.hero}", "bg.png"]);
        assert_eq!((full.video(), full.split()), (Some("v.mp4"), ("{art.hero}", &["bg.png".to_string()][..])));
        assert!(read("5").unwrap_err().message().contains("a path or a list of paths"));
        assert_eq!(text(Chain::default()), "path = \"\"\n");
        assert_eq!(text(Chain::one("a.png")), "path = \"a.png\"\n");
        assert_eq!(read(text(full.clone()).trim_start_matches("path = ")).unwrap(), full);
        // The creator's fields: the video, the first picture, the rest.
        let mut c = full;
        c.set_video(None);
        c.set_first("x.png".into());
        assert_eq!(c.0, ["x.png", "bg.png"]);
        c.set_video(Some("w.mp4".into()));
        c.set_rest(vec![]);
        assert_eq!(c.0, ["video:w.mp4", "x.png"]);
    }

    #[test]
    fn a_tile_is_true_or_a_size_and_an_anchor() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct I {
            #[serde(default, with = "tile")]
            tile: Option<Tile>,
        }
        let read = |v: &str| toml::from_str::<I>(&format!("tile = {v}")).map(|i| i.tile);
        assert_eq!(read("true").unwrap(), Some(Tile::default()));
        assert_eq!(read("false").unwrap(), None);
        let sized = read("{ size = [64, 32], anchor = [0.5, 1] }").unwrap().unwrap();
        assert_eq!((sized.size, sized.anchor), (Some([64.0, 32.0]), Some([0.5, 1.0])));
        assert!(read("{ glow = 1 }").unwrap_err().message().contains("true, false or {"));
        for t in [None, Some(Tile::default()), Some(sized)] {
            let text = toml::to_string(&I { tile: t }).unwrap();
            assert_eq!(toml::from_str::<I>(&text).unwrap().tile, t, "{text}");
        }
        assert_eq!(toml::to_string(&I { tile: Some(Tile::default()) }).unwrap(), "tile = true\n");
    }

    #[test]
    fn sides_write_their_shortest_form() {
        let text = |s: Sides| toml::to_string(&T { s }).unwrap();
        assert_eq!(text(Sides::all(0.5)), "s = 0.5\n");
        assert_eq!(text(Sides::symmetric(1.0, 2.0)), "s = [1.0, 2.0, 1.0, 2.0]\n");
        for s in [Sides::all(3.0), Sides::symmetric(1.0, 2.0), Sides { left: 1.0, top: 2.0, right: 3.0, bottom: 4.0 }] {
            assert_eq!(toml::from_str::<T>(&text(s)).unwrap().s, s);
        }
    }
}
