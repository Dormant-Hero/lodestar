//! Controller mode's question before a Windows game from itch starts with Proton for the first time
//! (`itch_app::ask`).

use super::*;
use crate::itch_app::ask::{Answer, AskKind, place_of};

impl ControllerUi {
    /// Per frame: the question appears when a launch waits on it, and goes with it.
    pub(super) fn refresh_itch(&mut self, st: &AppState, now: f64) {
        let kind = st.itch.ask.as_ref().map(|a| MenuKind::ItchAsk(a.id, a.kind.title()));
        self.menus.retain(|m| !matches!(m.kind, MenuKind::ItchAsk(..)) || Some(&m.kind) == kind.as_ref());
        let (Some(ask), Some(kind)) = (&st.itch.ask, kind) else { return };
        if self.menus.iter().any(|m| m.kind == kind) {
            return;
        }
        let dir = st.library.get(ask.id).and_then(|g| g.install_dir.clone());
        let mut items = vec![Item::info(crate::ui::game_name(st, ask.id), ask.kind.text())];
        // (The look takes a moment: a button pressed twice must not answer it. B cancels.)
        let answers = if ask.kind == AskKind::Looking { vec![] } else { ask.kind.answers() };
        let first = answers.first().map(|(a, _)| Act::ItchAnswer(a.clone()));
        items.extend(answers.into_iter().map(|(a, label)| {
            let label = if let Answer::Program(p) = &a { place_of(p, dir.as_deref()) } else { label };
            Item::action(label, Act::ItchAnswer(a))
        }));
        if first.is_some() {
            items.push(Item::action("Cancel", Act::ItchAnswer(Answer::Cancel)));
        }
        let mut m = Menu::new(kind, ask.kind.title(), items, now).centred();
        if let Some(a) = &first {
            m.select_act(a);
        }
        self.menus.push(m);
    }
}
