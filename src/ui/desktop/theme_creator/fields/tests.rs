use super::*;

#[test]
fn the_groups_come_in_one_fixed_order() {
    let titles: Vec<&str> = Group::ALL.iter().map(|g| g.title("Carousel")).collect();
    assert_eq!(
        titles,
        ["Carousel", "Items", "Look", "Place", "When it shows", "Motion", "Does something", "Kept from the file"]
    );
    assert!(Group::ALL.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn a_row_naming_an_editor_nobody_registered_is_drawn_with_its_fallback() {
    static FALLBACK: Widget = Widget::Brush;
    let w = Widget::Editor { name: "x", fallback: &FALLBACK };
    assert!(editors::editor("x").is_none());
    assert!(matches!(w.drawn(), Widget::Brush));
}
