//! `{ui.*}`: a part follows the desktop's settings from one frame to the next.

use super::*;

#[test]
fn a_part_follows_a_flipped_setting_on_the_next_frame_without_a_new_prepare() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nvalign = \"top\"\n{}{}",
        child("names", "height = 10\nvisible_if = \"{ui.show_names}\""),
        child("art", "height = 10\nvisible_if = \"{ui.background_image}\""),
    );
    let mut h = Harness::new(&src);
    let file = h.theme.file.clone();
    let size = vec2(300.0, 200.0);
    h.draw(size);
    let prepared = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    assert!(collapsed("names") && collapsed("art"));
    h.ui.show_names = true;
    h.draw(size);
    assert!(!collapsed("names") && collapsed("art"));
    h.ui.background_image = true;
    h.draw(size);
    assert!(!collapsed("names") && !collapsed("art"));
    let again = h.r.prepare(&h.theme, ViewRef::Desktop(DeskPart::Page), None, None).unwrap();
    assert!(Arc::ptr_eq(&prepared, &again), "the view prepared once is still the one drawn");
    assert_eq!(h.theme.file, file, "the theme is untouched");
}

#[test]
fn a_size_from_the_cover_width_lays_the_part_out_once_per_change() {
    let src = format!(
        "{PAGE}type = \"box\"\nlayout = \"stack\"\nvalign = \"top\"\nhalign = \"left\"\n{}",
        child("cover", "width = \"{ui.cover_width}\"\nheight = \"{ui.cover_height}\""),
    );
    let mut h = Harness::new(&src);
    h.settle_fonts();
    h.ui = DeskUi { cover_width: 170.0, cover_height: 255.0, ..DeskUi::default() };
    let size = vec2(800.0, 600.0);
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1);
    assert_eq!(rect_of("cover").size(), vec2(170.0, 255.0));
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0, "the same settings");
    h.ui.cover_width = 200.0;
    h.ui.cover_height = 300.0;
    assert_eq!(layouts_in(|| drop(h.draw(size))), 1, "a new cover size");
    assert_eq!(rect_of("cover").size(), vec2(200.0, 300.0));
    assert_eq!(layouts_in(|| drop(h.draw(size))), 0);
}
