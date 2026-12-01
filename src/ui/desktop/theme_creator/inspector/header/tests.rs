use super::*;
use egui::{Event, PointerButton, Pos2, RawInput, Rect};

const WIDTH: f32 = 346.0;

fn head(layer: Option<&str>) -> Head {
    Head {
        name: "shelf".into(),
        kind: "Carousel",
        crumb: vec![("Games".into(), None), ("shelf".into(), Some(ElPath::top(0)))],
        count: Some((18, 47)),
        layer: layer.map(str::to_string),
        element: true,
        layer_changes: layer.is_some(),
        base: layer.is_none(),
        screen: (1920.0, 1080.0),
    }
}

/// Draw the header in frames, one per batch of `events`; its height in the last.
fn draw(head: &Head, memory: &mut Memory, frames: Vec<Vec<Event>>) -> f32 {
    let ctx = egui::Context::default();
    let pal = Pal::from_palette(&crate::theme::Palette::default());
    let mut height = 0.0;
    for events in frames {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 400.0));
        let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let _ = ctx.run_ui(input, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(WIDTH);
            let top = ui.cursor().top();
            show(ui, head, memory, &pal);
            height = ui.cursor().top() - top;
        });
    }
    height
}

fn click(at: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

#[test]
fn the_header_is_as_high_for_every_element_and_one_line_higher_in_a_layer() {
    let mut memory = Memory::default();
    let base = draw(&head(None), &mut memory, vec![vec![], vec![]]);
    assert_eq!(base, height(false));
    let mut unnamed = head(None);
    unnamed.name.clear();
    unnamed.count = None;
    assert_eq!(draw(&unnamed, &mut memory, vec![vec![]]), base, "a name or none, a count or none");
    let layer = draw(&head(Some("Editing the 4:3 shape — 3 settings changed here")), &mut memory, vec![vec![]]);
    assert_eq!(layer, height(true));
    assert_eq!(layer - base, LAYER_ROW);
}

#[test]
fn clicking_the_count_shows_everything_and_clicking_again_puts_it_back() {
    let mut memory = Memory::default();
    memory.groups.insert(super::super::super::fields::Group::Look, false);
    let count = Pos2::new(WIDTH - 12.0, PAD + NAME_ROW + CRUMB_ROW / 2.0);
    draw(&head(None), &mut memory, vec![vec![], click(count)]);
    assert!(memory.everything, "the count shows everything");
    draw(&head(None), &mut memory, vec![vec![], click(count)]);
    assert!(!memory.everything, "and puts it back");
    assert_eq!(memory.groups.len(), 1, "the groups the author closed stay as they were");
}

#[test]
fn the_pixels_line_switches_how_lengths_read() {
    let mut memory = Memory::default();
    let words = Pos2::new(180.0, PAD + NAME_ROW + CRUMB_ROW + GAP + SEARCH_ROW + READING_ROW / 2.0);
    draw(&head(None), &mut memory, vec![vec![], click(words)]);
    assert_eq!(memory.reading, Reading::Shares);
}
