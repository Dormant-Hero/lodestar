//! Value types several keys share. (Re-exported from model.rs.)
//!
//! * `Sides`: a length on each side of a box (`padding`, `margin`, `border_width`): one number
//!   for all four sides, or `[left, top, right, bottom]`.
//! * `Corners`: a radius at each corner (`corner_radius`): one number for all four, or
//!   `[top_left, top_right, bottom_right, bottom_left]`.

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserializer, Serialize, Serializer};
use std::fmt;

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

    pub fn is_zero(&self) -> bool {
        self.to_array() == [0.0; 4]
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
    fn sides_write_their_shortest_form() {
        let text = |s: Sides| toml::to_string(&T { s }).unwrap();
        assert_eq!(text(Sides::all(0.5)), "s = 0.5\n");
        assert_eq!(text(Sides::symmetric(1.0, 2.0)), "s = [1.0, 2.0, 1.0, 2.0]\n");
        for s in [Sides::all(3.0), Sides::symmetric(1.0, 2.0), Sides { left: 1.0, top: 2.0, right: 3.0, bottom: 4.0 }] {
            assert_eq!(toml::from_str::<T>(&text(s)).unwrap().s, s);
        }
    }
}
