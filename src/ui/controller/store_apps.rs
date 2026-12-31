//! Menu → Store apps: the stores' own Windows apps on this computer, to open one of them, and
//! setting one up (`stores_app::set_up`).

use super::*;
use crate::model::Source;
use crate::stores::StoreApp;
use crate::stores::installer::{INSTALLERS, of};
use crate::stores_app::set_up::{AGAIN, PROTON_IS, Question, firm, name, page_of, said};
use crate::stores_app::{EXPERIMENTAL_NOTE, Listed, known_for};
use std::path::PathBuf;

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

/// What is in there, for somebody who has none yet.
pub(super) const ABOUT: &str = "Battle.net, EA app, Ubisoft Connect and Rockstar: open the stores' own Windows apps, or have Lodestar set \
     one up. Experimental.";

/// What A does on the rows about setting one up.
#[derive(Clone, Debug, PartialEq)]
pub enum SetUpAct {
    /// Ask whether to set up this store's app.
    Ask(Source),
    /// What else can be done with this one, which Lodestar set up.
    More(Box<StoreApp>),
    Proton(Box<StoreApp>),
    Again(Box<StoreApp>),
    /// The question's rows.
    Yes,
    No,
    Places,
    Place(PathBuf),
    Protons,
    With(PathBuf),
    GetProton,
    Look,
    /// It is under way: ask, then stop it.
    AskStop(Source),
    Stop(Source),
    /// It came to nothing: what can be done.
    Failed(Source),
    Retry(Source),
    Page(Source),
    RemoveLeft(Source),
}

fn act(a: SetUpAct) -> Act {
    Act::SetUpStore(a)
}

/// The row of the app `l`: A opens it; Options has the rest for one that Lodestar set up.
fn app_row(st: &AppState, l: &Listed) -> Item {
    let games = if l.games == 1 { "1 game".to_string() } else { format!("{} games", l.games) };
    let trouble = st.store_trouble(l);
    let says = match (l.open, trouble, l.games) {
        (true, ..) => "Open now".to_string(),
        _ if st.store_opening(l) => "Opening…".to_string(),
        (_, Some(_), _) => "Didn't start · Open".to_string(),
        (_, _, 0) => "Open".to_string(),
        _ => format!("{games} · Open"),
    };
    let help = trouble.map(str::to_string).or_else(|| st.next_after_set_up(l)).unwrap_or_else(|| {
        let place = l.place.as_deref().unwrap_or_default();
        format!("{}. {place}", known_for(l.app.store))
    });
    let mut row = Item::value(l.name(), says, Act::OpenStoreApp(Box::new(l.app.clone()))).with_help(help);
    row.more = l.ours.then(|| act(SetUpAct::More(Box::new(l.app.clone()))));
    row
}

/// The rows of a store whose app Lodestar can set up: its apps, and how far that is.
fn store_rows(st: &AppState, store: Source, v: &mut Vec<Item>) {
    let apps: Vec<&Listed> = windows(st).filter(|l| l.app.store == store).collect();
    v.extend(apps.iter().map(|l| app_row(st, l)));
    let (name, app) = (name(store), said(store).0);
    if let Some(p) = st.set_up_progress(store) {
        let says = p.part.map_or("Being set up", |_| "Loading").to_string();
        let mut row = Item::value(name, format!("{says} · Cancel"), act(SetUpAct::AskStop(store))).with_help(p.says);
        row.bar = p.part;
        v.push(row);
    } else if let Some(f) = st.set_up_failed(store) {
        v.push(Item::value(name, "Didn't work…", act(SetUpAct::Failed(store))).with_help(&f.why));
    } else if st.can_set_up(store) {
        let row = |says: &str| Item::value(name, says, act(SetUpAct::Ask(store)));
        v.push(if apps.is_empty() {
            row("Set up…").with_help(format!("{}. Lodestar sets up {app} for you.", known_for(store)))
        } else {
            let help = format!("Lodestar sets up {app} for you, beside the one you have, which stays as it is.");
            row("Set up Lodestar's own…").with_help(help)
        });
    }
}

fn items(st: &AppState) -> Vec<Item> {
    let mut v = vec![Item::info(
        "The stores' own apps",
        format!(
            "Their windows need a mouse or touchpad. Sign in and install games there: the games appear in Lodestar by \
             themselves. {EXPERIMENTAL_NOTE}"
        ),
    )];
    if st.store_apps().is_none() {
        v.push(Item::heading("Looking…"));
        return v;
    }
    for i in &INSTALLERS {
        store_rows(st, i.store, &mut v);
    }
    v.extend(windows(st).filter(|l| of(l.app.store).is_none()).map(|l| app_row(st, l)));
    v
}

/// The question's rows: the same words and order as in desktop mode.
fn question_items(q: &Question) -> Vec<Item> {
    let mut lines = q.lines.clone();
    if q.place.is_some() {
        lines.push("You need a mouse or touchpad for the installer and for signing in.".into());
    }
    lines.extend(q.too_small.clone());
    lines.extend(q.note.clone());
    let mut v = vec![Item::info("What Lodestar does", lines.join("\n"))];
    if q.looking {
        v.push(Item::heading("Looking for room and for Proton…"));
    } else if q.no_proton {
        v.push(Item::action("Get Proton in Steam", act(SetUpAct::GetProton)));
        v.push(Item::action("Look again", act(SetUpAct::Look)));
    } else {
        v.push(Item::action(q.yes, act(SetUpAct::Yes)));
        if let Some((place, room)) = &q.place {
            v.push(Item::value("Place", format!("{place} · {room}"), act(SetUpAct::Places)));
        }
        if let Some((now, _)) = &q.proton {
            v.push(Item::value("Runs with", now, act(SetUpAct::Protons)).with_help(PROTON_IS));
        }
    }
    v.push(Item::action("Cancel", act(SetUpAct::No)));
    v
}

impl ControllerUi {
    pub(super) fn open_stores(&mut self, st: &AppState, now: f64) {
        let m = Menu::new(MenuKind::Stores, "Store apps", items(st), now);
        self.menus.push(m.with_subtitle(crate::saves::EXPERIMENTAL).wide());
    }

    /// Per frame: the open menu shows which apps are open now and how far a set-up is, the question
    /// what was found meanwhile.
    pub(super) fn refresh_stores(&mut self, st: &mut AppState, now: f64) {
        let Some(m) = self.menus.iter_mut().find(|m| m.kind == MenuKind::Stores) else { return };
        let new = items(st);
        if m.items != new {
            m.replace_items(new);
        }
        st.set_up_rows_shown();
        self.refresh_question(st, now);
        st.ctx().request_repaint_after(crate::stores_app::LOOK_AGAIN);
    }

    fn refresh_question(&mut self, st: &AppState, now: f64) {
        let is = |m: &Menu| m.kind == MenuKind::SetUpStore;
        let Some(q) = st.set_up_question() else {
            // (With what was open over it; other choices are none of its own.)
            if let Some(at) = self.menus.iter().position(is) {
                self.menus.truncate(at);
            }
            return;
        };
        let items = question_items(&q);
        match self.menus.iter_mut().find(|m| is(m)) {
            Some(m) if m.items != items => {
                // (Looked: on Set up, not on the Cancel that was all there was.)
                let first = !m.items.iter().any(|i| i.act == Some(act(SetUpAct::Yes)));
                m.replace_items(items);
                if first {
                    m.select_act(&act(SetUpAct::Yes));
                }
            }
            Some(_) => {}
            None => {
                let m = Menu::new(MenuKind::SetUpStore, q.title, items, now).wide();
                self.menus.push(m.with_subtitle(crate::saves::EXPERIMENTAL));
            }
        }
    }

    fn choose(&mut self, title: &str, rows: Vec<Item>, chosen: &Act, now: f64) {
        let mut m = Menu::new(MenuKind::SetUpChoice, title, rows, now).wide();
        m.select_act(chosen);
        self.menus.push(m);
    }

    fn listed(st: &AppState, app: &StoreApp) -> Option<Listed> {
        st.store_apps().unwrap_or_default().iter().find(|l| l.app == *app).cloned()
    }

    pub(super) fn set_up_act(&mut self, st: &mut AppState, a: SetUpAct, now: f64) {
        match a {
            SetUpAct::Ask(store) => st.ask_set_up(store),
            SetUpAct::More(app) => {
                let rows = vec![
                    Item::action("Choose Proton…", act(SetUpAct::Proton(app.clone()))).with_help(PROTON_IS),
                    Item::action("Set up again…", act(SetUpAct::Again(app.clone()))).with_help(AGAIN),
                ];
                self.choose(app.name(), rows, &Act::CloseMenu, now);
            }
            SetUpAct::Proton(app) => {
                self.menus.pop_if(|m| m.kind == MenuKind::SetUpChoice);
                if let Some(l) = Self::listed(st, &app) {
                    st.ask_store_proton(&l);
                }
            }
            SetUpAct::Again(app) => {
                self.menus.pop_if(|m| m.kind == MenuKind::SetUpChoice);
                if let Some(l) = Self::listed(st, &app) {
                    st.ask_set_up_again(&l);
                }
            }
            SetUpAct::Yes => drop(st.answer_set_up(true)),
            SetUpAct::No => drop(st.answer_set_up(false)),
            SetUpAct::Places => {
                let base = st.set_up_base().unwrap_or_default();
                let row = |(place, says): (PathBuf, String)| {
                    let shown = crate::scan::winprefix::tilde(&place, &st.paths.home);
                    Item::value(shown, says, act(SetUpAct::Place(place)))
                };
                let rows: Vec<Item> = st.set_up_places().into_iter().map(row).collect();
                self.choose("Where to put it", rows, &act(SetUpAct::Place(base)), now);
            }
            SetUpAct::Place(p) => {
                self.menus.pop_if(|m| m.kind == MenuKind::SetUpChoice);
                st.set_up_into(p);
            }
            SetUpAct::Protons => {
                let Some((now_with, all)) = st.set_up_question().and_then(|q| q.proton) else { return };
                let chosen = all.iter().find(|p| p.name == now_with).map(|p| p.path.clone()).unwrap_or_default();
                let row = |p: crate::addgame::ProtonVersion| Item::action(p.name, act(SetUpAct::With(p.path)));
                self.choose("Runs with", all.into_iter().map(row).collect(), &act(SetUpAct::With(chosen)), now);
            }
            SetUpAct::With(p) => {
                self.menus.pop_if(|m| m.kind == MenuKind::SetUpChoice);
                st.set_up_with(p);
            }
            SetUpAct::GetProton => st.get_proton(),
            SetUpAct::Look => st.look_for_set_up(),
            SetUpAct::AskStop(store) => {
                let about = Item::info(name(store), "What was made so far is removed.");
                let rows = vec![
                    about,
                    Item::action("Stop", act(SetUpAct::Stop(store))).danger(),
                    Item::action("Go on", Act::CloseMenu),
                ];
                let mut m = Menu::new(MenuKind::Confirm, "Stop setting it up?", rows, now).centred();
                m.select_act(&Act::CloseMenu);
                self.menus.push(m);
            }
            SetUpAct::Stop(store) => {
                self.menus.pop_if(|m| m.kind == MenuKind::Confirm);
                st.cancel_set_up(store);
            }
            SetUpAct::Failed(store) => {
                let Some(f) = st.set_up_failed(store) else { return };
                let mut rows = vec![Item::info("What happened", &f.why)];
                rows.push(Item::action("Try again", act(SetUpAct::Retry(store))));
                if f.page {
                    rows.push(Item::action(format!("{}'s page", firm(store)), act(SetUpAct::Page(store))));
                }
                if f.removable {
                    rows.push(Item::action("Remove what is left", act(SetUpAct::RemoveLeft(store))));
                }
                self.choose(name(store), rows, &act(SetUpAct::Retry(store)), now);
            }
            SetUpAct::Retry(store) | SetUpAct::Page(store) | SetUpAct::RemoveLeft(store) => {
                self.menus.pop_if(|m| m.kind == MenuKind::SetUpChoice);
                match a {
                    SetUpAct::Retry(_) => st.try_set_up_again(store),
                    SetUpAct::Page(_) => st.open_url(page_of(store)),
                    _ => st.remove_left(store),
                }
            }
        }
        // (The question comes up with the same press.)
        self.refresh_question(st, now);
    }

    /// Screenshot hook: `LODESTAR_CONTROLLER_OPEN=stores[:…]`, with `pretend_set_ups`' words, or
    /// `download-<store>-<state>:<name>`, that game on its page (`pretend_download`).
    pub(super) fn debug_stores(&mut self, st: &mut AppState, now: f64) {
        if let Some(rest) = self.debug_launch.as_deref().and_then(|w| w.strip_prefix("download-")) {
            let (what, name) = rest.split_once(':').unwrap_or((rest, ""));
            let Some(id) = st.library.games.iter().find(|g| g.name == name).map(|g| g.id) else { return };
            st.pretend_download(id, what);
            self.debug_launch = None;
            return self.debug_show(st, id, now);
        }
        let Some(what) = self.debug_launch.as_deref().and_then(|w| w.strip_prefix("stores")) else { return };
        let what = what.trim_start_matches(':').to_string();
        self.debug_launch = None;
        self.open_stores(st, now);
        st.pretend_set_ups(&what);
    }

    pub(super) fn open_store_app(&mut self, st: &mut AppState, app: &StoreApp) {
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
        let own = Some("Set up Lodestar's own…");
        let want = [("Battle.net", Some("Open")), ("Battle.net", own), ("EA app", Some("Open now")), ("EA app", own)];
        let absent = [("Ubisoft Connect", Some("Set up…")), ("Rockstar Games Launcher", Some("Set up…"))];
        assert_eq!(said, [&want[..], &absent].concat());
        // It closes meanwhile: the menu says so.
        st.set_store_apps(vec![(bnet.clone(), true), (ea, false)]);
        ui.refresh_stores(&mut st, 0.0);
        let opens = |i: &&Item| matches!(i.act, Some(Act::OpenStoreApp(_)));
        let said: Vec<Option<&str>> =
            ui.menus.last().unwrap().items.iter().filter(opens).map(|i| i.value.as_deref()).collect();
        assert_eq!(said, [Some("Open now"), Some("Open")]);
        ui.menu_act(&mut st, Act::OpenStoreApp(Box::new(bnet)), 0.0);
        assert!(st.toasts.last().unwrap().text.ends_with("Showing Battle.net"));
    }

    /// What else can be done with one that Lodestar set up is behind its row's Options button, not
    /// in rows of its own.
    #[test]
    fn options_opens_the_rest_of_lodestars_own() {
        use crate::theme::render::draw::Button;
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.no_launch = true;
        let folder = t.path().join("Battle.net");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("lodestar-store.json"), r#"{"store":"battlenet","proton":"/p/GE"}"#).unwrap();
        let own = windows(Source::BattleNet, "", folder.to_str().unwrap());
        st.set_store_apps(vec![(own.clone(), false), (windows(Source::Ea, "Lutris: e", "/h/e"), false)]);
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut st, Act::StoresMenu, 0.0);
        assert!(!ui.menus[0].items.iter().any(|i| i.label.contains("options")));
        let named = |ui: &ControllerUi| ui.menus[0].own_hints().iter().any(|h| h.button == Button::Select);
        // Another launcher's has none.
        ui.menus[0].select_act(&Act::OpenStoreApp(Box::new(windows(Source::Ea, "Lutris: e", "/h/e"))));
        ui.menu_nav(&mut st, Nav::Select, 0.0);
        assert!(!named(&ui) && ui.menus.len() == 1);
        ui.menus[0].select_act(&Act::OpenStoreApp(Box::new(own)));
        assert!(named(&ui), "the hints name it");
        ui.menu_nav(&mut st, Nav::Select, 0.0);
        let m = &ui.menus[1];
        let said: Vec<&str> = m.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!((m.title.as_str(), said), ("Battle.net", vec!["Choose Proton…", "Set up again…"]));
        ui.menu_nav(&mut st, Nav::Down, 0.0);
        ui.menu_nav(&mut st, Nav::Accept, 0.0);
        assert_eq!(st.set_up_question().unwrap().title, "Set up Battle.net again?");
    }

    #[test]
    fn a_store_app_is_set_up_with_the_pad() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        st.no_launch = true;
        st.set_store_apps(vec![]);
        let mut ui = ControllerUi::new();
        // Without any store app the way there is in Settings.
        assert!(line(&st).is_none());
        assert!(ControllerUi::settings_items(&st, 0).iter().any(|i| i.act == Some(Act::StoresMenu)));
        ui.menu_act(&mut st, Act::StoresMenu, 0.0);
        let kinds = |ui: &ControllerUi| ui.menus.iter().map(|m| m.kind.clone()).collect::<Vec<_>>();
        let ask = act(SetUpAct::Ask(Source::BattleNet));
        ui.menu_act(&mut st, ask.clone(), 0.0);
        assert_eq!(kinds(&ui), [MenuKind::Stores, MenuKind::SetUpStore]);
        assert_eq!(ui.menus[1].title, "Set up Battle.net?");
        // Cancel and B both answer no, and it doesn't come back.
        ui.menu_act(&mut st, act(SetUpAct::No), 0.0);
        ui.refresh_stores(&mut st, 0.0);
        assert!(st.set_up_question().is_none() && kinds(&ui) == [MenuKind::Stores]);
        ui.menu_act(&mut st, ask, 0.0);
        ui.pop_menu(&mut st);
        ui.refresh_stores(&mut st, 0.0);
        assert!(st.set_up_question().is_none() && kinds(&ui) == [MenuKind::Stores]);
        // Under way: A asks before it stops it.
        st.pretend_set_ups("battlenet=loading,ea=left");
        ui.refresh_stores(&mut st, 0.0);
        let row = |ui: &ControllerUi, name: &str| ui.menus[0].items.iter().find(|i| i.label == name).cloned().unwrap();
        let bnet = row(&ui, "Battle.net");
        assert!(bnet.value.as_deref() == Some("Loading · Cancel") && bnet.bar.is_some());
        ui.menu_act(&mut st, bnet.act.unwrap(), 0.0);
        assert_eq!(ui.menus.last().unwrap().selected_act(), Some(&Act::CloseMenu));
        ui.menu_act(&mut st, act(SetUpAct::Stop(Source::BattleNet)), 0.0);
        assert_eq!(kinds(&ui), [MenuKind::Stores]);
        assert_eq!(st.set_up_progress(Source::BattleNet).unwrap().says, "Cancelling…");
        // It went wrong: why, and what can be done. (No message beside the row.)
        assert!(st.toasts.iter().all(|t| t.action.is_none()));
        let ea = row(&ui, "EA app");
        assert_eq!(ea.value.as_deref(), Some("Didn't work…"));
        ui.menu_act(&mut st, ea.act.unwrap(), 0.0);
        let said: Vec<&str> = ui.menus[1].items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(said, ["What happened", "Try again", "Remove what is left"]);
        ui.menu_act(&mut st, act(SetUpAct::Retry(Source::Ea)), 0.0);
        assert_eq!(kinds(&ui), [MenuKind::Stores, MenuKind::SetUpStore]);
    }
}
