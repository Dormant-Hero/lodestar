use crate::theme::model::{Brush, Common, Element, Own, TextStyle, Unread};
use std::mem::size_of;

/// Every element is as big as the biggest kind, and a theme can hold tens of thousands of
/// them, so a value most elements leave unset is kept behind a pointer.
#[cfg(target_pointer_width = "64")]
#[test]
fn element_sizes_stay_small() {
    for (name, size, most) in [
        ("Unread", size_of::<Unread>(), 8),
        ("Own", size_of::<Own>(), 8),
        ("TextStyle", size_of::<TextStyle>(), 144),
        ("Common", size_of::<Common>(), 608),
        ("Brush", size_of::<Brush>(), 64),
        ("Element", size_of::<Element>(), 1_072),
    ] {
        assert!(size <= most, "{name} is {size} bytes, more than {most}: box a value that is usually unset");
    }
}

/// A table whose last unread value goes equals the same table read without one: the save
/// compares the model it wrote with the one it reads back.
#[test]
fn an_emptied_unread_equals_one_that_never_held_a_value() {
    let mut unread = Unread::default();
    unread.insert("gap".into(), toml::Value::Integer(1), "a reason".into());
    assert!(unread.remove("gap"));
    assert_eq!(unread, Unread::default());
    unread.insert("gap".into(), toml::Value::Integer(1), "a reason".into());
    unread.retain(|_, _| false);
    assert_eq!(unread, Unread::default());
}
