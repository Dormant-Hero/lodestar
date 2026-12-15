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
use serde::de;
use serde::{Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// A value a `[palette]` entry can stand for: a colour, or a number.
pub trait RefValue: Copy + PartialEq {
    /// What a reference holds until a fill resolves its name.
    const EMPTY: Self;
    /// A reference to it may ask for its own transparency (`"@accent/80"`).
    const TAKES_ALPHA: bool;
    /// The entry's value at the transparency the reference asked for.
    fn with_ref_alpha(self, alpha: u8) -> Self;
}

impl RefValue for super::Color {
    const EMPTY: super::Color = super::Color::TRANSPARENT;
    const TAKES_ALPHA: bool = true;

    fn with_ref_alpha(self, alpha: u8) -> super::Color {
        self.with_alpha(alpha)
    }
}

impl RefValue for f32 {
    const EMPTY: f32 = 0.0;
    const TAKES_ALPHA: bool = false;

    fn with_ref_alpha(self, _alpha: u8) -> f32 {
        self
    }
}

/// A value that may name a `[palette]` entry instead of holding a literal: `"@accent"`, or
/// `"@accent/80"` for that entry's colour at its own transparency.
///
/// The name is part of the value, so moving, copying, pasting, patching and undoing an element
/// carry it and the writer needs no record of where the references were. Fill (theme/fill.rs)
/// puts the entry's value in; drawing reads `get` and knows nothing about names.
#[derive(Clone, Debug, Default)]
pub struct Ref<T> {
    /// The entry it names, if it names one: behind a pointer, because most values name none,
    /// and shared by every copy of the value (an element copied for a view, a layer or an undo
    /// step), since a name never changes in place: a new one is a new link.
    link: Option<Arc<Link>>,
    value: T,
    /// The value the last fill put in for the name (`T::EMPTY` until one resolves it). It is
    /// the copy's own, so a fill that gives one copy another value leaves the others' alone.
    filled: T,
}

/// The `[palette]` entry a `Ref` names.
#[derive(Debug)]
struct Link {
    name: Box<str>,
    /// `"@accent/80"`: the transparency asked of the entry.
    alpha: Option<u8>,
}

impl<T: RefValue> Ref<T> {
    pub fn new(value: T) -> Ref<T> {
        Ref { link: None, value, filled: T::EMPTY }
    }

    /// A reference to the entry `name`, until a fill gives it a value.
    pub fn named(name: impl Into<String>, alpha: Option<u8>) -> Ref<T> {
        let link = Link { name: name.into().into_boxed_str(), alpha };
        Ref { link: Some(Arc::new(link)), value: T::EMPTY, filled: T::EMPTY }
    }

    /// The value to draw: the literal, or what the last fill resolved the name to.
    pub fn get(&self) -> T {
        self.value
    }

    /// The `[palette]` entry it names.
    pub fn name(&self) -> Option<&str> {
        self.link.as_ref().map(|l| &*l.name)
    }

    /// The transparency its name asks of the entry (`"@accent/80"`).
    pub fn alpha(&self) -> Option<u8> {
        self.link.as_ref().and_then(|l| l.alpha)
    }

    /// Put a value in, keeping the name. A value that differs from what fill set is an edit,
    /// which the next fill finds (spec §1.10); no edit path drops a name by hand.
    pub fn set(&mut self, value: T) {
        self.value = value;
    }

    /// The value was changed since the last fill set it: the creator typed one in, so the
    /// name goes (spec §1.10, "Fill finds the creator's edits"). A name no fill could resolve
    /// holds nothing, so any other value there was typed in too. A change of the link itself
    /// (a swatch, "Use the default") changes the name, not only the value, so it isn't this.
    pub(crate) fn edited(&self) -> bool {
        self.link.is_some() && self.filled != self.value
    }

    /// Keep the value, drop the name ("Unlink").
    pub(crate) fn unlink(&mut self) {
        self.link = None;
    }

    /// Its name stands for nothing the palette has: it holds nothing, as before any fill
    /// reached it, so what it drew while the entry was there goes with the entry.
    pub(crate) fn unresolved(&mut self) {
        self.filled = T::EMPTY;
        self.value = T::EMPTY;
    }

    /// Set the value its name stands for, and remember it.
    pub(crate) fn fill(&mut self, entry: T) {
        let value = match self.alpha() {
            Some(a) => entry.with_ref_alpha(a),
            None => entry,
        };
        self.filled = value;
        self.value = value;
    }
}

/// A reference is the entry it names and the value it draws. What the last fill recorded is
/// bookkeeping for the next one, so a model built in code is equal to the same model read from
/// a file — which the writer's parse-back check rests on (write.rs).
impl<T: RefValue> PartialEq for Ref<T> {
    fn eq(&self, other: &Ref<T>) -> bool {
        fn named<T>(r: &Ref<T>) -> Option<(&str, Option<u8>)> {
            r.link.as_ref().map(|l| (&*l.name, l.alpha))
        }
        self.value == other.value && named(self) == named(other)
    }
}

impl<T: RefValue> From<T> for Ref<T> {
    fn from(value: T) -> Ref<T> {
        Ref::new(value)
    }
}

impl<T: RefValue + Serialize> Serialize for Ref<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.link {
            Some(l) => match l.alpha {
                Some(a) => format!("@{}/{a:02x}", l.name).serialize(s),
                None => format!("@{}", l.name).serialize(s),
            },
            None => self.value.serialize(s),
        }
    }
}

impl<'de, T: RefValue + Deserialize<'de>> Deserialize<'de> for Ref<T> {
    /// Read through a TOML value, not an untagged enum, so what is wrong with a name or a
    /// value is what the Check page says, not serde's "data did not match any variant".
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match toml::Value::deserialize(d)? {
            toml::Value::String(s) if s.starts_with('@') => {
                let (name, alpha) = ref_name(&s).map_err(de::Error::custom)?;
                if alpha.is_some() && !T::TAKES_ALPHA {
                    return Err(de::Error::custom("only a colour takes a transparency of its own (\"@accent/80\")"));
                }
                Ok(Ref::named(name, alpha))
            }
            v => T::deserialize(v).map(Ref::new).map_err(|e| de::Error::custom(e.message())),
        }
    }
}

/// A `[palette]` entry's name as a reference may write it: letters, numbers and `_`.
pub fn is_entry_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `"@name"` or `"@name/aa"`: the name, and the transparency asked of it. Only a string
/// starting with `@` is one, so a colour's own `"#rrggbb"` reads as a value.
fn ref_name(s: &str) -> Result<(&str, Option<u8>), String> {
    let text = s.strip_prefix('@').ok_or("not a palette name")?;
    let (name, alpha) = match text.split_once('/') {
        Some((name, a)) if a.len() == 2 && a.bytes().all(|b| b.is_ascii_hexdigit()) => {
            (name, Some(u8::from_str_radix(a, 16).map_err(|e| e.to_string())?))
        }
        Some(_) => return Err(format!("“{s}” needs two hex digits after the “/”")),
        None => (text, None),
    };
    if !is_entry_name(name) {
        return Err(format!("“{s}” isn't a palette entry's name"));
    }
    Ok((name, alpha))
}

/// A length on each side of a box: `12`, or `[left, top, right, bottom]`; each a number or a
/// `[palette]` number's name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sides {
    pub left: Ref<f32>,
    pub top: Ref<f32>,
    pub right: Ref<f32>,
    pub bottom: Ref<f32>,
}

impl Sides {
    pub fn all(v: f32) -> Sides {
        Sides::new([v; 4])
    }

    /// `x` on the left and right, `y` on the top and bottom.
    pub fn symmetric(x: f32, y: f32) -> Sides {
        Sides::new([x, y, x, y])
    }

    pub fn new([left, top, right, bottom]: [f32; 4]) -> Sides {
        Sides { left: Ref::new(left), top: Ref::new(top), right: Ref::new(right), bottom: Ref::new(bottom) }
    }

    /// Nothing on any side, and no side naming a `[palette]` entry: the key may then be left
    /// out of a file. A reference is always written, so that its name isn't lost when the
    /// entry it names happens to hold 0.
    pub fn is_zero(&self) -> bool {
        self.each().all(|r| r.name().is_none()) && self.to_array() == [0.0; 4]
    }

    fn each(&self) -> impl Iterator<Item = &Ref<f32>> {
        [&self.left, &self.top, &self.right, &self.bottom].into_iter()
    }

    /// Its four values, to fill or to list (left, top, right, bottom).
    pub(crate) fn each_mut(&mut self) -> [(&'static str, &mut Ref<f32>); 4] {
        [("left", &mut self.left), ("top", &mut self.top), ("right", &mut self.right), ("bottom", &mut self.bottom)]
    }

    pub fn to_array(&self) -> [f32; 4] {
        [self.left.get(), self.top.get(), self.right.get(), self.bottom.get()]
    }
}

impl Serialize for Sides {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        write_four([&self.left, &self.top, &self.right, &self.bottom], s)
    }
}

/// Four sides or corners: one value standing for all four, a palette name included
/// (`padding = "@gap"`), or a list of four. Read through a TOML value, as `Ref` is, so a name
/// that can't be read says what is wrong with it; any other value gets `expecting`.
fn read_four<'de, D: Deserializer<'de>>(d: D, expecting: &'static str) -> Result<[Ref<f32>; 4], D::Error> {
    use toml::Value;
    let v = Value::deserialize(d)?;
    match &v {
        Value::Integer(_) | Value::Float(_) => {}
        Value::String(s) if s.starts_with('@') => {}
        Value::Array(_) => {
            return <[Ref<f32>; 4]>::deserialize(v)
                .map_err(|e| de::Error::custom(format!("{expecting}: {}", e.message())));
        }
        _ => return Err(de::Error::custom(expecting)),
    }
    let one = Ref::deserialize(v).map_err(|e| de::Error::custom(e.message()))?;
    Ok([one.clone(), one.clone(), one.clone(), one])
}

impl<'de> serde::Deserialize<'de> for Sides {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [left, top, right, bottom] = read_four(d, "a number, a palette name or [left, top, right, bottom]")?;
        Ok(Sides { left, top, right, bottom })
    }
}

/// A radius at each corner of a box: `12`, or `[top_left, top_right, bottom_right,
/// bottom_left]`; each a number or a `[palette]` number's name. Drawn with the top-left
/// corner's radius on every corner until each corner is drawn on its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Corners {
    pub top_left: Ref<f32>,
    pub top_right: Ref<f32>,
    pub bottom_right: Ref<f32>,
    pub bottom_left: Ref<f32>,
}

impl Corners {
    pub fn all(v: f32) -> Corners {
        Corners::new([v; 4])
    }

    pub fn new([top_left, top_right, bottom_right, bottom_left]: [f32; 4]) -> Corners {
        Corners {
            top_left: Ref::new(top_left),
            top_right: Ref::new(top_right),
            bottom_right: Ref::new(bottom_right),
            bottom_left: Ref::new(bottom_left),
        }
    }

    /// Its four values, to fill or to list (clockwise from the top left).
    pub(crate) fn each_mut(&mut self) -> [(&'static str, &mut Ref<f32>); 4] {
        [
            ("top_left", &mut self.top_left),
            ("top_right", &mut self.top_right),
            ("bottom_right", &mut self.bottom_right),
            ("bottom_left", &mut self.bottom_left),
        ]
    }
}

impl Serialize for Corners {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        write_four([&self.top_left, &self.top_right, &self.bottom_right, &self.bottom_left], s)
    }
}

impl<'de> serde::Deserialize<'de> for Corners {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let [top_left, top_right, bottom_right, bottom_left] =
            read_four(d, "a number, a palette name or [top_left, top_right, bottom_right, bottom_left]")?;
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

    /// Every video the leading entries name, tried in order: `["video:{art.video}",
    /// "video:videos/default.mp4", "{art.hero}"]` plays the game's own, else the theme's.
    pub fn videos(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map_while(|e| e.strip_prefix("video:"))
    }

    /// The entries tried for a picture, in order.
    pub fn pictures(&self) -> &[String] {
        &self.0[self.videos().count()..]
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

    /// Put `video` in place of the first video (the ones after it stay: a default for games
    /// without one); None takes every video off.
    pub fn set_video(&mut self, video: Option<String>) {
        let mut entries: Vec<String> = match video {
            Some(v) => std::iter::once(format!("video:{v}"))
                .chain(self.videos().skip(1).map(|v| format!("video:{v}")))
                .collect(),
            None => vec![],
        };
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

    /// Put `video` in front of the videos the chain plays, the others staying after it as
    /// the ones tried when it's missing (the game's own video before the theme's).
    pub fn put_video_first(&mut self, video: &str) {
        let first = format!("video:{video}");
        self.0.retain(|e| *e != first);
        self.0.insert(0, first);
    }

    /// Put `pictures` in place of the entries tried for a picture, keeping the videos. A
    /// `video:` entry among them joins the videos, since only leading ones play.
    pub fn set_pictures(&mut self, pictures: Vec<String>) {
        let (more, pictures): (Vec<String>, Vec<String>) = pictures.into_iter().partition(|e| e.starts_with("video:"));
        let videos: Vec<String> = self.videos().map(|v| format!("video:{v}")).chain(more).collect();
        self.0 = Chain::from_entries(videos.into_iter().chain(pictures).collect()).0;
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

/// The four values of a `Sides` or a `Corners`, as the shortest value that reads back the
/// same: one when they agree (`is_zero` and the writer's tidy form rest on that).
fn write_four<S: Serializer>(v: [&Ref<f32>; 4], s: S) -> Result<S::Ok, S::Error> {
    if v.iter().all(|x| **x == *v[0]) { v[0].serialize(s) } else { v.serialize(s) }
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
        assert_eq!(read("[1, 2, 3, 4]"), Ok(Sides::new([1.0, 2.0, 3.0, 4.0])));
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
        let full = Corners::new([1.0, 2.0, 3.0, 4.0]);
        assert_eq!(read("[1, 2, 3, 4]").unwrap(), full);
        assert!(read("[1, 2]").unwrap_err().message().contains("[top_left, top_right, bottom_right, bottom_left]"));
        assert_eq!(toml::to_string(&C { c: Corners::all(0.5) }).unwrap(), "c = 0.5\n");
        assert_eq!(read(toml::to_string(&C { c: full.clone() }).unwrap().trim_start_matches("c = ")).unwrap(), full);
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
        // The game's own video, then the theme's for games without one.
        let mut two = read("[\"video:{art.video}\", \"video:videos/default.mp4\", \"{art.hero}\"]").unwrap();
        assert_eq!(two.videos().collect::<Vec<_>>(), ["{art.video}", "videos/default.mp4"]);
        assert_eq!(two.pictures(), ["{art.hero}".to_string()]);
        two.set_first("{art.cover}".into());
        two.set_video(Some("{art.video}".into()));
        assert_eq!(two.0, ["video:{art.video}", "video:videos/default.mp4", "{art.cover}"]);
        two.set_video(None);
        assert_eq!(two.0, ["{art.cover}"]);
        // The game's video goes in front of the theme's, which stays as the one for games
        // without one; a video typed among the pictures joins the videos.
        let mut theirs = read("[\"video:videos/default.mp4\", \"{art.hero}\"]").unwrap();
        theirs.put_video_first("{art.video}");
        assert_eq!(theirs.0, ["video:{art.video}", "video:videos/default.mp4", "{art.hero}"]);
        theirs.put_video_first("{art.video}");
        assert_eq!(theirs.0, ["video:{art.video}", "video:videos/default.mp4", "{art.hero}"], "once");
        theirs.set_rest(vec!["video:videos/more.mp4".into(), "{art.cover}".into()]);
        assert_eq!(
            theirs.0,
            ["video:{art.video}", "video:videos/default.mp4", "video:videos/more.mp4", "{art.hero}", "{art.cover}"]
        );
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
        for s in [Sides::all(3.0), Sides::symmetric(1.0, 2.0), Sides::new([1.0, 2.0, 3.0, 4.0])] {
            assert_eq!(toml::from_str::<T>(&text(s.clone())).unwrap().s, s);
        }
    }

    #[test]
    fn copies_of_a_reference_share_its_name_whatever_their_fills_give_them() {
        let shared = |a: &Ref<f32>, b: &Ref<f32>| Arc::ptr_eq(a.link.as_ref().unwrap(), b.link.as_ref().unwrap());
        let mut a: Ref<f32> = Ref::named("gap", None);
        a.fill(12.0);
        // A view, a layer or an undo step copies its elements and fills them again.
        let mut b = a.clone();
        b.fill(12.0);
        assert!(shared(&a, &b));
        // A palette edit reaches one copy: the name is still the one both hold, and the other
        // copy keeps what its own fill set, so its edit finding still works.
        b.fill(20.0);
        assert!(shared(&a, &b));
        assert_eq!((a.get(), b.get(), a.edited(), b.edited()), (12.0, 20.0, false, false));
        a.set(5.0);
        assert!(a.edited() && !b.edited());
    }
}
