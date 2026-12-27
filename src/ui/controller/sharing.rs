//! Sharing between the player's own PCs in controller mode (Menu → Settings → General → Share
//! between your PCs): the switch, the paired PCs, and pairing one with a six-digit code. The work
//! and the words are in `sharing_app.rs`; this PC's name and its networks are in desktop mode.

use super::osk::{Osk, Purpose};
use super::*;
use crate::sharing::pair::Side;
use crate::sharing::service::{PORT, Pairing, Place, Status, Step};
use crate::sharing_app::{
    BLOCKED, COPY, KeyState, NEW_KEY_NOTE, blocked, pairing_line, pc_line, place_line, share_here,
};
use std::net::SocketAddr;

/// What A does on the page's rows.
#[derive(Clone, Debug, PartialEq)]
pub enum SharingAct {
    Page,
    Switch,
    NewKey,
    ShareHere,
    Pair(Side),
    /// The PC that shows a code: type it.
    Pick(SocketAddr),
    /// Type the address of one that isn't listed.
    Address,
    StopPairing,
    /// A paired PC (its id): ask to remove it, and do it.
    AskRemove(i64),
    Remove(i64),
}

fn act(a: SharingAct) -> Act {
    Act::Sharing(a)
}

impl ControllerUi {
    /// Settings → General: the way to the page.
    pub(super) fn sharing_settings_item(st: &AppState) -> Item {
        Item::value("Share between your PCs", settings::on(st.config.sharing.enabled), act(SharingAct::Page))
            .with_help("Play on one PC, continue on another. Only on your home network.")
    }

    pub(super) fn sharing_act(&mut self, st: &mut AppState, a: SharingAct, now: f64) {
        match a {
            SharingAct::Page => {
                let items = sharing_items(st, None);
                self.menus.push(Menu::new(MenuKind::Sharing, "Share between your PCs", items, now).wide());
            }
            SharingAct::Switch => {
                st.config.sharing.enabled = !st.config.sharing.enabled;
                st.sharing_switched();
                self.refresh_settings(st);
            }
            SharingAct::NewKey => st.replace_sharing_key(),
            SharingAct::ShareHere => {
                if let Some(Place::Elsewhere(n)) = st.sharing.status().map(|s| s.place) {
                    st.share_on(&n);
                }
            }
            SharingAct::Pair(side) => {
                st.pair_a_pc(side);
                if !self.menus.iter().any(|m| m.kind == MenuKind::SharingPair) {
                    let items = vec![Item::info("Pair a PC", "Starting…"), cancel()];
                    self.menus.push(Menu::new(MenuKind::SharingPair, "Pair a PC", items, now).wide());
                }
            }
            SharingAct::Pick(at) => self.ask_pairing_code(at, now),
            SharingAct::Address => {
                let title = "The other PC's address, like 192.168.1.20";
                self.osk = Some(Osk::new(Purpose::PairAddress, title, String::new(), now));
            }
            SharingAct::StopPairing => self.pop_menu(st),
            SharingAct::AskRemove(id) => {
                let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id) else { return };
                let items = vec![
                    Item::info(&pc.name, "To connect again, pair the two again."),
                    Item::action("Remove", act(SharingAct::Remove(id))).danger(),
                    Item::action("Cancel", Act::CloseMenu),
                ];
                let mut m = Menu::new(MenuKind::Confirm, format!("Remove {}?", pc.name), items, now).centred();
                m.select_act(&Act::CloseMenu);
                self.menus.push(m);
            }
            SharingAct::Remove(id) => {
                if let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id).cloned() {
                    st.remove_paired_pc(&pc);
                }
                self.menus.pop();
            }
        }
        self.refresh_sharing(st);
    }

    pub(super) fn ask_pairing_code(&mut self, at: SocketAddr, now: f64) {
        self.osk = Some(Osk::new(Purpose::PairCode(at), "The code the other PC shows", String::new(), now));
    }

    /// Per frame while the page or the pairing is open: what they show follows what happens.
    pub(super) fn refresh_sharing(&mut self, st: &mut AppState) {
        if !self.menus.iter().any(|m| matches!(m.kind, MenuKind::Sharing | MenuKind::SharingPair)) {
            return;
        }
        let status = st.sharing.status();
        let command = status.as_ref().filter(|s| blocked(&st.sharing.pcs, s)).and_then(|_| st.firewall_command());
        let page = sharing_items(st, command);
        let pairing = status.as_ref().and_then(|s| s.pairing.as_ref()).map(pairing_items);
        for m in &mut self.menus {
            let items = match m.kind {
                MenuKind::Sharing => &page,
                MenuKind::SharingPair => match &pairing {
                    Some(items) => items,
                    None => continue,
                },
                _ => continue,
            };
            if m.items != *items {
                m.replace_items(items.clone());
            }
        }
    }
}

fn cancel() -> Item {
    Item::action("Cancel", act(SharingAct::StopPairing))
}

fn sharing_items(st: &AppState, command: Option<String>) -> Vec<Item> {
    let on = st.config.sharing.enabled;
    let mut v = vec![
        Item::value("Share with my other PCs", settings::on(on), act(SharingAct::Switch))
            .with_help("Play on one PC, continue on another. Only on your home network."),
    ];
    if !on {
        return v;
    }
    let (line, warn) = place_line(st);
    v.push(Item::info(if warn { "Not sharing now" } else { "Sharing" }, line));
    let status = st.sharing.status();
    if st.sharing.key == KeyState::Missing {
        v.push(Item::action("Make a new key", act(SharingAct::NewKey)).with_help(NEW_KEY_NOTE));
    }
    let Some(status) = status else { return v };
    if matches!(status.place, Place::Elsewhere(_)) {
        v.push(Item::action(share_here(st), act(SharingAct::ShareHere)));
    }
    if st.sharing.pcs.is_empty() {
        v.push(Item::info("Your PCs", "No PC is paired yet."));
    } else {
        v.push(Item::heading("Your PCs"));
    }
    for pc in &st.sharing.pcs {
        let line = pc_line(pc, Some(&status)).0;
        v.push(Item::value(&pc.name, line, act(SharingAct::AskRemove(pc.id))).with_help("A: remove this PC"));
    }
    trouble_items(st, &status, command, &mut v);
    if let Place::On(_, at) = &status.place {
        v.push(Item::heading("Pair a PC"));
        let help = "Do this on both PCs: one shows a code, you type it on the other.";
        v.push(Item::action("Show a code", act(SharingAct::Pair(Side::Shows))).with_help(help));
        v.push(Item::action("Type a code", act(SharingAct::Pair(Side::Types))).with_help(help));
        let address = if at.port() == PORT { at.ip().to_string() } else { at.to_string() };
        v.push(Item::info("This PC's address", address));
    }
    v
}

fn trouble_items(st: &AppState, status: &Status, command: Option<String>, v: &mut Vec<Item>) {
    if status.copy {
        v.push(Item::info("Same key", COPY));
        v.push(Item::action("Make a new key", act(SharingAct::NewKey)).with_help(NEW_KEY_NOTE));
    }
    if blocked(&st.sharing.pcs, status) {
        v.push(Item::info("Can't connect", BLOCKED));
        if let Some(c) = command {
            v.push(Item::action("Copy the command that allows it here", Act::CopyText(c.clone())).with_help(c));
        }
    }
}

fn pairing_items(p: &Pairing) -> Vec<Item> {
    let mut v = vec![];
    if let Some(d) = &p.digits {
        v.push(Item::info("Code", format!("{} {}", &d[..3], &d[3..])));
    }
    v.push(Item::info("Pair a PC", pairing_line(p).0));
    match p.step {
        Step::Done(_) => v.push(Item::action("OK", act(SharingAct::StopPairing))),
        Step::Over => {
            v.push(Item::action("Start again", act(SharingAct::Pair(p.side))));
            v.push(Item::action("Close", act(SharingAct::StopPairing)));
        }
        Step::Trying => v.push(cancel()),
        _ => {
            if p.side == Side::Types {
                for o in &p.others {
                    let label = format!("{} ({})", o.name, o.ip);
                    v.push(Item::action(label, act(SharingAct::Pick(SocketAddr::new(o.ip, PORT)))));
                }
                v.push(Item::action("Can't find it? Type its address", act(SharingAct::Address)));
            }
            v.push(cancel());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::service::Other;

    fn labels(v: &[Item]) -> Vec<&str> {
        v.iter().filter(|i| i.act.is_some()).map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn the_page_is_only_a_switch_until_it_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        assert_eq!(labels(&sharing_items(&st, None)), ["Share with my other PCs"]);
        st.config.sharing.enabled = true;
        st.sharing.key = KeyState::Missing;
        assert_eq!(labels(&sharing_items(&st, None)), ["Share with my other PCs", "Make a new key"]);
    }

    #[test]
    fn the_pairing_page_offers_what_its_step_allows() {
        let mut p = Pairing {
            side: Side::Shows,
            digits: Some("012345".into()),
            until: std::time::Instant::now(),
            others: vec![],
            step: Step::Waiting,
        };
        let items = pairing_items(&p);
        assert_eq!(items[0].value.as_deref(), Some("012 345"));
        assert_eq!(labels(&items), ["Cancel"]);
        (p.side, p.digits) = (Side::Types, None);
        p.others = vec![Other { name: "Laptop".into(), ip: [10, 0, 0, 2].into() }];
        assert_eq!(labels(&pairing_items(&p)), ["Laptop (10.0.0.2)", "Can't find it? Type its address", "Cancel"]);
        p.step = Step::Over;
        assert_eq!(labels(&pairing_items(&p)), ["Start again", "Close"]);
        p.step = Step::Done("Laptop".into());
        assert_eq!(labels(&pairing_items(&p)), ["OK"]);
    }
}
