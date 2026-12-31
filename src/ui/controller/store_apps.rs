//! Menu → Store apps: the stores' own Windows apps on this computer, to open one of them.

use super::*;
use crate::stores_app::{EXPERIMENTAL_NOTE, Listed, known_for};

/// The Windows store apps, as in the menu.
fn windows(st: &AppState) -> impl Iterator<Item = &Listed> {
    st.store_apps().unwrap_or_default().iter().filter(|l| l.is_windows())
}

/// The menu's "Store apps" line; None while there is no store app to open.
pub(super) fn line(st: &AppState) -> Option<Item> {
    let mut names: Vec<&str> = vec![];
    for l in windows(st) {
        if !names.contains(&l.app.name()) {
            names.push(l.app.name());
        }
    }
    (!names.is_empty()).then(|| Item::value("Store apps", names.join(", "), Act::StoresMenu))
}

fn items(st: &AppState) -> Vec<Item> {
    let mut v = vec![Item::info(
        "The stores' own apps",
        format!(
            "Their windows need a mouse or touchpad. Sign in and install games there: the games appear in Lodestar by \
             themselves. {EXPERIMENTAL_NOTE}"
        ),
    )];
    for l in windows(st) {
        let games = if l.games == 1 { "1 game".to_string() } else { format!("{} games", l.games) };
        let trouble = st.store_trouble(l);
        let says = match (l.open, trouble, l.games) {
            (true, ..) => "Open now".to_string(),
            _ if st.store_opening(l) => "Opening…".to_string(),
            (_, Some(_), _) => "Didn't start · Open".to_string(),
            (_, _, 0) => "Open".to_string(),
            _ => format!("{games} · Open"),
        };
        let help = trouble.map(str::to_string).unwrap_or_else(|| {
            let place = l.place.as_deref().unwrap_or_default();
            format!("{}. {place}", known_for(l.app.store))
        });
        v.push(Item::value(l.name(), says, Act::OpenStoreApp(Box::new(l.app.clone()))).with_help(help));
    }
    v
}

impl ControllerUi {
    pub(super) fn open_stores(&mut self, st: &AppState, now: f64) {
        let m = Menu::new(MenuKind::Stores, "Store apps", items(st), now);
        self.menus.push(m.with_subtitle(crate::saves::EXPERIMENTAL).wide());
    }

    /// Per frame: the open menu shows which apps are open now.
    pub(super) fn refresh_stores(&mut self, st: &AppState) {
        let Some(m) = self.menus.iter_mut().find(|m| m.kind == MenuKind::Stores) else { return };
        let new = items(st);
        if m.items != new {
            m.replace_items(new);
        }
        st.ctx().request_repaint_after(crate::stores_app::LOOK_AGAIN);
    }

    pub(super) fn open_store_app(&mut self, st: &mut AppState, app: &crate::stores::StoreApp) {
        let l = st.store_apps().unwrap_or_default().iter().find(|l| l.app == *app).cloned();
        if let Some(l) = l {
            st.open_store_app(&l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;
    use crate::stores_app::tests::{steam, windows};

    #[test]
    fn the_menu_opens_the_windows_store_apps() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.no_launch = true;
        assert!(line(&st).is_none(), "not looked yet");
        st.set_store_apps(vec![(steam(), false)]);
        assert!(line(&st).is_none(), "Steam alone brings no line");
        let (bnet, ea) = (windows(Source::BattleNet, "Faugus: b", "/h/b"), windows(Source::Ea, "Lutris: e", "/h/e"));
        st.set_store_apps(vec![(steam(), false), (bnet.clone(), false), (ea.clone(), true)]);
        assert_eq!(line(&st).unwrap().value.as_deref(), Some("Battle.net, EA app"));
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut st, Act::StoresMenu, 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!(m.subtitle.as_deref(), Some("Experimental"));
        let said: Vec<(&str, Option<&str>)> =
            m.items.iter().filter(|i| i.act.is_some()).map(|i| (i.label.as_str(), i.value.as_deref())).collect();
        assert_eq!(said, [("Battle.net", Some("Open")), ("EA app", Some("Open now"))]);
        assert!(!said.iter().any(|(l, _)| l.contains("Set up")));
        // It closes meanwhile: the menu says so.
        st.set_store_apps(vec![(bnet.clone(), true), (ea, false)]);
        ui.refresh_stores(&st);
        let said: Vec<Option<&str>> =
            ui.menus.last().unwrap().items.iter().filter(|i| i.act.is_some()).map(|i| i.value.as_deref()).collect();
        assert_eq!(said, [Some("Open now"), Some("Open")]);
        ui.menu_act(&mut st, Act::OpenStoreApp(Box::new(bnet)), 0.0);
        assert!(st.toasts.last().unwrap().text.ends_with("Showing Battle.net"));
    }
}
