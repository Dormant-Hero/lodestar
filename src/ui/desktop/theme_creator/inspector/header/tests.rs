use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

const WIDTH: f32 = 346.0;

fn head(layer: Option<&str>) -> Head {
    Head {
        name: "shelf".into(),
        kind: "Carousel",
        crumb: vec![("Games".into(), None), ("shelf".into(), Some(ElPath::top(0)))],
        count: Some((18, 47)),
        found: None,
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

/// Draw the search box for each batch of `events`; whether an Escape was left for the
/// creator in the last.
fn escape_left(memory: &mut Memory, ctx: &egui::Context, events: Vec<Event>) -> bool {
    let pal = Pal::from_palette(&crate::theme::Palette::default());
    let mut left = false;
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 400.0));
    let _ = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
        show(ui, &head(None), memory, &pal);
        left = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Escape, .. })));
    });
    left
}

fn key(key: Key, modifiers: Modifiers) -> Vec<Event> {
    vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]
}

#[test]
fn ctrl_f_finds_and_escape_clears_then_leaves_the_search_never_closing_the_creator() {
    let ctx = egui::Context::default();
    let mut memory = Memory::default();
    let focused = |ctx: &egui::Context| ctx.memory(|m| m.has_focus(search_id()));
    escape_left(&mut memory, &ctx, vec![]);
    escape_left(&mut memory, &ctx, key(Key::F, Modifiers::COMMAND));
    escape_left(&mut memory, &ctx, vec![]);
    assert!(focused(&ctx), "Ctrl+F puts the caret in the search box");
    escape_left(&mut memory, &ctx, vec![Event::Text("corner".into())]);
    assert_eq!(memory.search, "corner");
    assert!(!escape_left(&mut memory, &ctx, key(Key::Escape, Modifiers::NONE)), "the first Escape is the search's");
    assert!(memory.search.is_empty() && focused(&ctx), "it clears the text and keeps the caret");
    assert!(!escape_left(&mut memory, &ctx, key(Key::Escape, Modifiers::NONE)), "so is the second");
    assert!(!focused(&ctx), "it gives up the caret");
    assert!(escape_left(&mut memory, &ctx, key(Key::Escape, Modifiers::NONE)), "the third is the creator's");
    memory.search = "corner".into();
    assert!(!escape_left(&mut memory, &ctx, key(Key::Escape, Modifiers::NONE)), "text left in the box is cleared");
    assert!(memory.search.is_empty());
}

#[test]
fn clearing_the_search_scrolls_back_to_where_the_settings_were() {
    let mut memory = Memory::default();
    memory.scroll = 120.0;
    assert_eq!(memory.scroll_back(true), None, "a search starts where the settings are");
    memory.scroll = 0.0;
    assert_eq!(memory.scroll_back(true), None);
    assert_eq!(memory.scroll_back(false), Some(120.0), "and its end goes back there");
    assert_eq!(memory.scroll_back(false), None, "once");
}
