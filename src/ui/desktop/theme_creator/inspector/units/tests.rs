use super::super::super::fields::{self, KINDS, Row, Widget};
use super::*;

const WIDE: Base = Base::Screen { width: 1920.0, height: SCREEN_HEIGHT };
const SQUARE: Base = Base::Screen { width: 1440.0, height: SCREEN_HEIGHT };

/// Every length unit of every row of every kind and section, nested tables included.
fn lengths(rows: &[Row], out: &mut Vec<(String, Axis)>) {
    for row in rows {
        let units: &[Unit] = match &row.unit {
            Unit::Each(each) => each,
            one => std::slice::from_ref(one),
        };
        for unit in units {
            if let Unit::Length(axis) = unit {
                out.push((row.path.to_string(), *axis));
            }
        }
        if let Some(sub) = row.widget.table() {
            lengths(sub, out);
        }
        if let Widget::List(w) | Widget::Map(w) = row.widget
            && let Some(sub) = w.table()
        {
            lengths(sub, out);
        }
    }
}

#[test]
fn a_length_across_is_a_share_of_the_screen_width_and_any_other_of_its_height() {
    let mut all = Vec::new();
    for kind in KINDS {
        let rows: Vec<Row> = kind.rows().into_iter().copied().collect();
        lengths(&rows, &mut all);
    }
    lengths(fields::rows_for_file(), &mut all);
    assert!(all.iter().any(|(_, a)| *a == Axis::X) && all.iter().any(|(_, a)| *a == Axis::Y), "{all:?}");
    for (path, axis) in all {
        let unit = Unit::Length(axis);
        let (wide, square) = (Scale::of(unit, WIDE, Reading::Pixels), Scale::of(unit, SQUARE, Reading::Pixels));
        // As the renderer lays a stack out: sizes across times the screen width, everything
        // else (sizes down, gaps, margins, padding) times its height.
        let (on_wide, on_square) = if axis == Axis::X { (192.0, 144.0) } else { (108.0, 108.0) };
        assert_eq!((wide.shown(0.1), square.shown(0.1)), (on_wide, on_square), "{path}");
        assert_eq!((wide.unit, wide.flips), ("px", true), "{path}");
        assert_eq!(Scale::of(unit, WIDE, Reading::Shares).shown(0.1), 10.0, "{path}: as a share");
    }
    assert_eq!(Base::new(fields::Parent::Stack, false, 4.0 / 3.0), SQUARE);
}

#[test]
fn a_length_typed_in_pixels_is_stored_as_its_share() {
    let across = Scale::of(Unit::Length(Axis::X), WIDE, Reading::Pixels);
    assert_eq!(across.stored(192.0), 0.1);
    assert_eq!(Scale::of(Unit::Length(Axis::Y), WIDE, Reading::Pixels).stored(54.0), 0.05);
    // Whatever is typed, in either reading and on either screen, what is stored reads back as
    // what was shown: only shares reach the file.
    for base in [WIDE, SQUARE, Base::Points, Base::Box, Base::Item] {
        for reading in [Reading::Pixels, Reading::Shares] {
            for axis in [Axis::X, Axis::Y, Axis::Any] {
                let scale = Scale::of(Unit::Length(axis), base, reading);
                for stored in [0.0, 0.0125, 0.1, 0.5, 1.0] {
                    assert_eq!(scale.stored(scale.shown(stored)), stored, "{base:?} {reading:?} {axis:?}");
                }
            }
        }
    }
}

#[test]
fn a_part_inside_a_box_or_an_item_says_its_pixels_come_later() {
    let unit = Unit::Length(Axis::X);
    let in_box = Scale::of(unit, Base::new(fields::Parent::Box, false, 16.0 / 9.0), Reading::Pixels);
    assert_eq!((in_box.unit, in_box.flips, in_box.shown(0.25)), ("% of box", false, 25.0));
    assert!(in_box.why.is_some_and(|w| w.contains("later version")));
    let in_item = Scale::of(unit, Base::new(fields::Parent::Item, false, 16.0 / 9.0), Reading::Pixels);
    assert_eq!((in_item.unit, in_item.flips), ("% of item", false));
    let desktop = Scale::of(unit, Base::new(fields::Parent::Box, true, 16.0 / 9.0), Reading::Pixels);
    assert_eq!((desktop.unit, desktop.flips, desktop.shown(12.0)), ("pt", false, 12.0), "points already");
}

#[test]
fn a_number_typed_shows_again_as_it_was_typed() {
    let across = Scale::of(Unit::Length(Axis::X), WIDE, Reading::Pixels);
    let down = Scale::of(Unit::Length(Axis::Y), WIDE, Reading::Pixels);
    for (scale, typed) in [(&across, 200.0), (&across, 37.0), (&down, 34.0), (&down, 30.0), (&down, 285.5)] {
        assert_eq!(scale.shown(scale.stored(typed)), typed);
    }
    assert_eq!(across.stored(200.0), 0.104167, "the shortest share that shows 200");
    assert_eq!(down.stored(108.0), 0.1, "no longer than it needs");
}
