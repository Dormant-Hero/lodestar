use super::*;
use crate::theme::model::ThemeFile;

thread_local! {
    /// Elements this thread read once for their copies (`Once::read`).
    pub(in crate::theme::render) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn read() {
    READS.with(|n| n.set(n.get() + 1));
}

/// The page part of a theme whose page holds `elements`.
fn page(elements: &str) -> View {
    let file = ThemeFile::parse(&format!("[[desktop.views.page.elements]]\n{elements}")).unwrap();
    file.desktop.views.get(DeskPart::Page).unwrap().clone()
}

#[test]
fn a_state_that_sets_a_key_it_cant_change_is_named_once_per_prepared_view() {
    let view = page(
        "type = \"box\"\nid = \"card\"\nstates = [\n  { when = \"{self.hovered}\", set = { id = \"x\", action = \"play\", \
         background = \"#ffffff\" } },\n  { when = \"{game.favorite}\", set = { width = 20 } },\n]\n\
         [[desktop.views.page.elements.children]]\ntype = \"text\"\nid = \"name\"\n\
         states = [{ when = \"{self.hovered}\", set = { visible_if = \"{game.favorite}\" } }]\n",
    );
    assert_eq!(
        fixed_key_notes(&view),
        [
            "theme element \"card\": a state can't change action, id, left as it is",
            "theme element \"name\": a state can't change visible_if, left as it is",
        ]
    );
    assert!(
        fixed_key_notes(&page("type = \"rect\"\nstates = [{ when = \"{self.hovered}\", set = { width = 5 } }]"))
            .is_empty()
    );
}

#[test]
fn many_states_with_such_keys_are_counted_on_one_line() {
    let rect = "type = \"rect\"\nstates = [{ when = \"{self.hovered}\", set = { id = \"x\" } }]\n";
    let notes = fixed_key_notes(&page(&vec![rect; 100].join("[[desktop.views.page.elements]]\n")));
    assert_eq!(notes.len(), 20);
    assert_eq!(notes[19], "81 more states set keys a state can't change");
}

#[test]
fn a_states_conditions_and_tip_are_compiled_with_the_view() {
    let texts = ["{var.tab} == 1 && 'compiled-with-the-view'", "{self.hovered} || 'compiled-with-the-view'"];
    let tip = "Play {game.name} compiled-with-the-view";
    let view = page(&format!(
        "type = \"rect\"\nactive_if = \"{}\"\ntooltip = \"{tip}\"\n\
         states = [{{ when = \"{}\", set = {{ color = \"#ffffff\" }} }}]",
        texts[0], texts[1]
    ));
    Prepared::from_view(view, None);
    let before = super::super::expr::draw_time_compiles();
    let b = Binder::default();
    for t in texts {
        b.condition(t);
    }
    b.resolve(tip, false);
    assert_eq!(super::super::expr::draw_time_compiles(), before);
}
