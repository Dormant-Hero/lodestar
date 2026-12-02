use super::*;
use toml::{Table, Value};

/// A view's elements: a box holding a text, a scroll box holding a picture, and a stack
/// holding a text.
fn elements() -> Vec<Element> {
    let read = |text: &str| Element::from_table(toml::from_str::<Table>(text).expect("a table"));
    vec![
        read("type = 'box'\nid = 'panel'\nlayout = 'stack'\n[[children]]\ntype = 'text'\nid = 'label'\ntext = 'A'\n"),
        read("type = 'scroll'\nid = 'list'\n[[children]]\ntype = 'image'\nid = 'art'\npath = '{art.cover}'\n"),
        read("type = 'stack'\nid = 'info'\n[[children]]\ntype = 'text'\nid = 'year'\ntext = '{game.year}'\n"),
    ]
}

fn id(e: Option<&Element>) -> Option<&str> {
    e.map(|e| e.common().id.as_str())
}

#[test]
fn a_part_inside_a_box_or_a_scroll_box_has_a_place_of_its_own() {
    let mut els = elements();
    let label = ElPath::top(0).child(Nest::Children, 0);
    let art = ElPath::top(1).child(Nest::Children, 0);
    assert_eq!(id(get(&els, &label)), Some("label"));
    assert_eq!(id(get(&els, &art)), Some("art"));
    assert_eq!(id(get(&els, &ElPath::top(2).child(Nest::Children, 0))), Some("year"), "a stack's, as before");

    get_mut(&mut els, &label).expect("the label").common_mut().z = 2.0;
    assert_eq!(els[0].children()[0].common().z, 2.0);

    let copy = duplicate(&mut els, &art).expect("a copy");
    assert_eq!(copy, ElPath::top(1).child(Nest::Children, 1));
    assert_eq!(els[1].children().len(), 2);
    assert_eq!(shift_nested(&mut els, &copy, -1), Some(art.clone()));
    let gone = delete(&mut els, &art).expect("the copy");
    assert_ne!(gone.common().id, "art", "the copy, moved before the original, with an id of its own");
    assert_eq!(id(get(&els, &art)), Some("art"));
}

#[test]
fn a_box_part_reads_and_writes_back_as_it_was() {
    let els = elements();
    for e in &els {
        let t = e.to_table().expect("a table");
        assert_eq!(Element::from_table(t.clone()).to_table().expect("a table"), t);
    }
    let t = els[0].children()[0].to_table().expect("a table");
    assert_eq!(t.get("text"), Some(&Value::String("A".into())));
}
