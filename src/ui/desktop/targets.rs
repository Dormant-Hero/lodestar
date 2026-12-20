//! Where the top bar's items, the view buttons and the shown games were drawn, for the
//! screenshot keys `click:slot:<name>`, `click:action:<action>` and `hover:item:<n>`, and for
//! the file `LODESTAR_DESKTOP_HOMES` names. Recorded only while one of those hooks is set.

use egui::{Pos2, Rect};
use serde_json::{Value, json};

/// Something drawn that a screenshot key can point at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target<'a> {
    /// A top-bar item: `menu`, `name`, `views`, `zoom`, `panel_toggle`, `explorer_toggle`,
    /// `reverse`, `sort`, `group`, `random`, `show`, `more` or `search`.
    Feature(&'a str),
    /// A button that does one action: `view:details`, `view:grid` or `view:list`.
    Action(&'a str),
    /// A game's tile or row, by its place in the shown list.
    Item(usize),
}

#[derive(Debug, Default)]
pub(crate) struct Targets {
    pub on: bool,
    /// Recorded in this frame so far.
    this: Vec<(Target<'static>, Rect)>,
    /// Recorded in the last frame: what the keys point at.
    pub(super) last: Vec<(Target<'static>, Rect)>,
}

impl Targets {
    /// A new frame: the keys now point at what the frame before recorded.
    pub fn next_frame(&mut self) {
        self.last = std::mem::take(&mut self.this);
    }

    pub fn record(&mut self, target: Target<'static>, rect: Rect) {
        if self.on {
            self.this.push((target, rect));
        }
    }

    /// Records the part of `rect` inside `shown` (none when it is all hidden), so that a key
    /// aims at what can be seen of a game half scrolled out of view.
    pub fn record_shown(&mut self, target: Target<'static>, rect: Rect, shown: Rect) {
        let part = rect.intersect(shown);
        if part.is_positive() {
            self.record(target, part);
        }
    }

    /// The centre of where `target` was drawn in the last frame.
    pub fn centre(&self, target: Target<'_>) -> Option<Pos2> {
        self.last.iter().find(|(t, _)| *t == target).map(|(_, r)| r.center())
    }

    /// Where this frame drew the top bar's features and actions, as JSON:
    /// `{"features":[{"name","home","rect":[x0,y0,x1,y1]}],"actions":[…]}`. Their home is
    /// `topbar`, the native top bar.
    pub fn homes_json(&self) -> String {
        let list = |name_of: fn(Target<'static>) -> Option<&'static str>| -> Vec<Value> {
            let entry =
                |name, r: &Rect| json!({"name": name, "home": "topbar", "rect": [r.min.x, r.min.y, r.max.x, r.max.y]});
            self.this.iter().filter_map(|(t, r)| name_of(*t).map(|name| entry(name, r))).collect()
        };
        let features = list(|t| if let Target::Feature(name) = t { Some(name) } else { None });
        let actions = list(|t| if let Target::Action(name) = t { Some(name) } else { None });
        json!({"features": features, "actions": actions}).to_string()
    }
}

/// The pointer key (`click` or `hover`) and the target a screenshot key names, for
/// `click:slot:<name>`, `click:action:<action>` and `hover:item:<n>`.
pub(crate) fn named(key: &str) -> Option<(&'static str, Target<'_>)> {
    if let Some(name) = key.strip_prefix("click:slot:") {
        Some(("click", Target::Feature(name)))
    } else if let Some(action) = key.strip_prefix("click:action:") {
        Some(("click", Target::Action(action)))
    } else {
        let n = key.strip_prefix("hover:item:")?.parse().ok()?;
        Some(("hover", Target::Item(n)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn recording() -> Targets {
        Targets { on: true, ..Default::default() }
    }

    #[test]
    fn a_target_resolves_to_the_centre_of_where_it_was_drawn() {
        let mut t = recording();
        t.record(Target::Feature("menu"), Rect::from_min_max(pos2(10.0, 20.0), pos2(30.0, 44.0)));
        t.record(Target::Item(3), Rect::from_min_max(pos2(100.0, 200.0), pos2(161.0, 300.0)));
        t.next_frame();
        assert_eq!(t.centre(Target::Feature("menu")), Some(pos2(20.0, 32.0)));
        assert_eq!(t.centre(Target::Item(3)), Some(pos2(130.5, 250.0)));
    }

    #[test]
    fn a_target_not_drawn_resolves_to_nothing() {
        let mut t = recording();
        t.record(Target::Feature("menu"), Rect::from_min_max(pos2(10.0, 20.0), pos2(30.0, 44.0)));
        t.next_frame();
        assert_eq!(t.centre(Target::Feature("search")), None);
        assert_eq!(t.centre(Target::Action("menu")), None);
        assert_eq!(t.centre(Target::Item(0)), None);
    }

    #[test]
    fn the_keys_use_the_last_whole_frame() {
        let mut t = recording();
        t.record(Target::Feature("menu"), Rect::from_min_max(pos2(10.0, 20.0), pos2(30.0, 44.0)));
        assert_eq!(t.centre(Target::Feature("menu")), None, "not before the frame is done");
        t.next_frame();
        t.record(Target::Feature("menu"), Rect::from_min_max(pos2(50.0, 20.0), pos2(70.0, 44.0)));
        assert_eq!(t.centre(Target::Feature("menu")), Some(pos2(20.0, 32.0)));
        t.next_frame();
        assert_eq!(t.centre(Target::Feature("menu")), Some(pos2(60.0, 32.0)));
    }

    #[test]
    fn only_the_shown_part_is_recorded() {
        let mut t = recording();
        let shown = Rect::from_min_max(pos2(0.0, 40.0), pos2(500.0, 300.0));
        t.record_shown(Target::Item(0), Rect::from_min_max(pos2(10.0, 20.0), pos2(110.0, 60.0)), shown);
        t.record_shown(Target::Item(1), Rect::from_min_max(pos2(10.0, 250.0), pos2(110.0, 350.0)), shown);
        t.record_shown(Target::Item(2), Rect::from_min_max(pos2(10.0, 300.0), pos2(110.0, 400.0)), shown);
        t.next_frame();
        assert_eq!(t.centre(Target::Item(0)), Some(pos2(60.0, 50.0)));
        assert_eq!(t.centre(Target::Item(1)), Some(pos2(60.0, 275.0)));
        assert_eq!(t.centre(Target::Item(2)), None, "all hidden");
    }

    #[test]
    fn keys_that_name_a_target() {
        assert_eq!(named("click:slot:menu"), Some(("click", Target::Feature("menu"))));
        assert_eq!(named("click:action:view:list"), Some(("click", Target::Action("view:list"))));
        assert_eq!(named("hover:item:3"), Some(("hover", Target::Item(3))));
        assert_eq!(named("hover:562:200"), None);
        assert_eq!(named("click:562:200"), None);
        assert_eq!(named("hover:item:x"), None);
    }
}
