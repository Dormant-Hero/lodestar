use super::*;

/// The height the layer rows of the first element of `src`'s game list take.
fn rows_height(src: &str) -> f32 {
    let f = ThemeFile::parse(src).unwrap();
    let ctx = egui::Context::default();
    let mut height = 0.0;
    ctx.run_ui(Default::default(), |ui| {
        let (mut toggle, mut select) = (None, None);
        let top = ui.min_rect().bottom();
        nested_rows(ui, &f.games.elements[0], &ElPath::top(0), None, 1, &Pal::default(), &mut toggle, &mut select);
        height = ui.min_rect().bottom() - top;
    })
    .textures_delta
    .clear();
    height
}

#[test]
fn an_unknown_element_in_a_stack_is_one_row() {
    let unknown = r##"
[[games.elements]]
type = "stack"
id = "tabs"
[[games.elements.children]]
type = "hologram"
id = "future"
visible_if = "{collection.key} == steam"
[[games.elements.children.children]]
type = "text"
visible_if = "{collection.key} == gog"
[[games.elements.children]]
type = "text"
id = "all"
visible_if = "{collection.key} == all"
"##;
    // The same stack with a plain text in the unknown element's place.
    let known = unknown.replace("type = \"hologram\"", "type = \"text\"").replace(".children.children", ".children");
    let plain = r##"
[[games.elements]]
type = "stack"
[[games.elements.children]]
type = "text"
[[games.elements.children]]
type = "text"
"##;
    assert!(rows_height(plain) > 0.0);
    assert_eq!(rows_height(unknown), rows_height(plain));
    assert!(rows_height(&known) > rows_height(plain), "a stack of three rows is taller");
}
