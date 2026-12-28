//! Controller mode's word on what a start waits for while another PC of the player's may have newer saves of the
//! game (`sharing_app::before_play`).

use super::*;
use crate::sharing_app::before_play::{Answer, Question};

fn items(q: &Question) -> Vec<Item> {
    let mut v = vec![Item::info(if q.busy { "One moment" } else { "Your saves" }, q.lines.join("\n"))];
    v.extend(q.answers.iter().map(|(label, a)| Item::action(label, Act::BeforePlay(a.clone()))));
    if !q.answers.iter().any(|(_, a)| *a == Answer::Cancel) {
        v.push(Item::action("Cancel", Act::BeforePlay(Answer::Cancel)));
    }
    v
}

/// So long after the question came up or changed, a press was still meant for what was there before.
const SECOND_PRESS: f64 = 0.6;

impl ControllerUi {
    /// The second press of two would answer a question that nobody has read yet, or cancel the start.
    pub(super) fn before_play_just_changed(&self, now: f64) -> bool {
        let its = |m: &&Menu| matches!(m.kind, MenuKind::BeforePlay(..));
        self.menus.iter().find(its).is_some_and(|m| now - m.opened < SECOND_PRESS)
    }

    /// Per frame: it appears when a launch waits, follows it, and goes with it.
    pub(super) fn refresh_before_play(&mut self, st: &AppState, now: f64) {
        let q = st.before_play_question();
        let kind = q.as_ref().map(|q| MenuKind::BeforePlay(q.game, q.stage));
        self.menus.retain(|m| !matches!(m.kind, MenuKind::BeforePlay(..)) || Some(&m.kind) == kind.as_ref());
        let (Some(q), Some(kind)) = (q, kind) else { return };
        let items = items(&q);
        if let Some(m) = self.menus.iter_mut().find(|m| m.kind == kind) {
            if m.items != items {
                m.replace_items(items);
            }
            return;
        }
        let first = q.first();
        let mut m = Menu::new(kind, q.title, items, now).centred().wide();
        m.select_act(&Act::BeforePlay(first));
        self.menus.push(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing_app::by_itself::tests::QUEST;
    use crate::sharing_app::saves::tests::{GAMES, Two, id, read, save};

    fn labels(m: &Menu) -> Vec<&str> {
        m.items.iter().filter(|i| i.act.is_some()).map(|i| i.label.as_str()).collect()
    }

    /// With the pad alone: the question comes up, its recommended answer is the one selected, and B starts nothing.
    #[test]
    fn the_question_before_a_start_is_a_menu() {
        let mut t = Two::new(GAMES, GAMES);
        t.by_itself();
        save(&t.desk, "quest", "slot.sav", "one");
        let quest = id(&t.lap, QUEST);
        let mut ui = ControllerUi::new();
        for back in [true, false] {
            t.lap.launch(quest);
            assert!(t.until(|t| t.lap.before_play_question().is_some_and(|q| !q.busy)));
            ui.refresh_before_play(&t.lap, 0.0);
            ui.refresh_before_play(&t.lap, 0.0);
            assert_eq!(ui.menus.len(), 1);
            let m = &ui.menus[0];
            assert_eq!(labels(m), ["Get them and play", "Play without them", "Cancel"]);
            assert_eq!(m.selected_act(), Some(&Act::BeforePlay(Answer::Get)));
            if back {
                ui.pop_menu(&mut t.lap);
            } else {
                // (Pressed as it came up: not yet.)
                ui.menu_act(&mut t.lap, Act::BeforePlay(Answer::Get), 0.2);
                assert_eq!(ui.menus.len(), 1);
                ui.menu_act(&mut t.lap, Act::BeforePlay(Answer::Get), 1.0);
                // Pressed twice: the next menu has "Cancel" selected, which that press doesn't mean.
                ui.refresh_before_play(&t.lap, 1.0);
                assert_eq!(ui.menus[0].selected_act(), Some(&Act::BeforePlay(Answer::Cancel)));
                ui.menu_act(&mut t.lap, Act::BeforePlay(Answer::Cancel), 1.2);
            }
            ui.refresh_before_play(&t.lap, 0.0);
            assert_eq!(t.lap.before_play_question().is_none(), back);
        }
        assert!(t.until(|t| t.lap.before_play_question().is_none()));
        ui.refresh_before_play(&t.lap, 0.0);
        assert!(ui.menus.is_empty());
        assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
    }
}
