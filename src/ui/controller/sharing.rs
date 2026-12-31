//! Sharing between the player's own PCs in controller mode (Menu → Settings → General → Share
//! between your PCs): the switch, the paired PCs, and pairing one with a six-digit code. The work
//! and the words are in `sharing_app.rs`; this PC's name and its networks are in desktop mode.

use super::osk::{Osk, Purpose};
use super::*;
use crate::db::sharing::{PairedPc, SavesWith};
use crate::saves_app::menu::NOT_CONNECTED;
use crate::sharing::pair::Side;
use crate::sharing::service::{PORT, Pairing, Place, Status, Step};
use crate::sharing_app::at_a_glance::set_up;
use crate::sharing_app::by_itself::{
    BACKUPS_TOO, CHOICES, EITHER_WAY, KEEP, SHARE_SAVES, SYNC_ALL, saves_note, takes_label, takes_note,
};
use crate::sharing_app::saves::card::{BACKED_UP_FIRST, Choice};
use crate::sharing_app::saves::{Answered, Open, Which, exchange_line, exchange_misses};
use crate::sharing_app::{
    BLOCKED, COPY, EXPERIMENTAL_NOTE, KeyState, NEW_KEY_NOTE, blocked, pairing_line, pc_line, place_line, share_here,
};
use std::net::SocketAddr;

/// What A does on the page's rows.
#[derive(Clone, Debug, PartialEq)]
pub enum SharingAct {
    Page,
    /// All there is to do with a paired PC.
    Pc(i64),
    /// Both ways to pair one.
    Ways,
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
    /// … whether the hours that were played there stay.
    KeepHours(i64, bool),
    Remove(i64, bool),
    /// A game's saves here and on a PC: which are the latest, and the player's choice then.
    Sync(i64, GameId),
    OnCard(i64, GameId, Choice),
    /// The same for all games: look, then do what is clear, or not.
    LookAtSaves(i64),
    SyncClear(i64),
    LeaveClear(i64),
    /// Leave a game out of that, or don't: whether it is picked then.
    PickClear(i64, GameId, bool),
    /// The question about a game's saves with this PC, and an answer to it.
    AskSaves(i64, GameId),
    Answer(i64, GameId, Answered),
    /// To a PC that wants to send its saves: get them, and always.
    Offer(i64, bool, bool),
    AskFirst(i64),
    AlwaysGet(i64),
    StopGetting(i64),
    /// Whether saves go to and from this PC: the choices, and one of them.
    PickSaves(i64),
    Saves(i64, SavesWith),
    /// To "Back up your saves on this PC too?".
    TurnOnBackups,
    /// To its new saves: get them, and always.
    NewSaves(i64, bool, bool),
    KeepRunning,
}

fn act(a: SharingAct) -> Act {
    Act::Sharing(a)
}

impl ControllerUi {
    /// Settings → General: the way to the page.
    pub(super) fn sharing_settings_item(st: &AppState) -> Item {
        Item::value("Share between your PCs", settings::on(st.config.sharing.enabled), act(SharingAct::Page))
            .with_help(about())
    }

    pub(super) fn sharing_act(&mut self, st: &mut AppState, a: SharingAct, now: f64) {
        match a {
            SharingAct::Page => {
                let items = sharing_items(st, None);
                self.menus.push(
                    Menu::new(MenuKind::Sharing, "Share between your PCs", items, now)
                        .with_subtitle(crate::saves::EXPERIMENTAL)
                        .wide(),
                );
            }
            SharingAct::Pc(id) => {
                let (Some(pc), Some(status)) = (st.sharing.pcs.iter().find(|p| p.id == id), st.sharing.status()) else {
                    return;
                };
                let items = pc_items(st, pc, &status);
                let m = Menu::new(MenuKind::SharingPc(id), &pc.name, items, now);
                self.menus.push(m.with_subtitle(crate::saves::EXPERIMENTAL).wide());
            }
            SharingAct::Ways => {
                let Some(status) = st.sharing.status() else { return };
                self.menus.push(Menu::new(MenuKind::SharingWays, "Pair a PC", ways(&status), now).wide());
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
                self.menus.pop_if(|m| m.kind == MenuKind::SharingWays);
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
                let items = remove_items(st, pc, true);
                let mut m = Menu::new(MenuKind::Confirm, format!("Remove {}?", pc.name), items, now).centred();
                m.select_act(&Act::CloseMenu);
                self.menus.push(m);
            }
            SharingAct::KeepHours(id, keep) => {
                let pc = st.sharing.pcs.iter().find(|p| p.id == id);
                if let (Some(pc), Some(m)) = (pc, self.menus.last_mut()) {
                    m.replace_items(remove_items(st, pc, keep));
                }
            }
            SharingAct::Remove(id, keep) => {
                if let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id).cloned() {
                    st.keep_hours_of(&pc, keep);
                    st.remove_paired_pc(&pc);
                }
                self.menus.pop();
            }
            SharingAct::Sync(pc, game) => {
                // (Chosen all the same while it has to wait: the line says why.)
                let menu = st.saves_menu(game);
                let mut its = menu.groups.iter().flatten().filter(|e| e.what == crate::saves_app::menu::Do::Sync(pc));
                if its.any(|e| e.waits.is_none()) {
                    st.look_with(pc, game);
                    let (title, items) = sync_items(st, pc, game);
                    let m = Menu::new(MenuKind::SyncSaves(pc, game), title, items, now);
                    self.menus.push(m.with_subtitle(crate::ui::game_name(st, game)).wide());
                }
            }
            SharingAct::OnCard(_, _, Choice::Close) => self.pop_menu(st),
            SharingAct::OnCard(pc, game, c) => st.choose_on_card(pc, game, &c),
            SharingAct::LookAtSaves(pc) => st.get_saves(pc, Which::LookAll),
            SharingAct::SyncClear(pc) => st.sync_the_clear(pc),
            SharingAct::LeaveClear(pc) => st.leave_the_clear(pc),
            SharingAct::PickClear(pc, game, picked) => st.pick_clear(pc, game, picked),
            SharingAct::AskSaves(pc, game) => {
                let open = st.sharing.exchanges.open.iter().find(|o| (o.pc(), o.game()) == (pc, game));
                let Some(open) = open else { return };
                let shown = st.open_shown(open);
                let mut items: Vec<Item> = vec![];
                if !shown.lines.is_empty() {
                    items.push(Item::info("Whose saves?", shown.lines.join("\n")));
                }
                let answer = |a: Answered| act(SharingAct::Answer(pc, game, a));
                items.extend(shown.answers.into_iter().map(|(label, a)| Item::action(label, answer(a))));
                let mut m = Menu::new(MenuKind::Confirm, shown.title, items, now).centred().wide();
                // A stray double press must not replace the saves.
                m.select_act(&answer(Answered::Later));
                self.menus.push(m);
            }
            SharingAct::Answer(pc, game, a) => {
                self.menus.pop();
                st.answer_saves(pc, game, &a);
            }
            SharingAct::Offer(pc, get, always) => st.answer_offer(pc, get, always),
            SharingAct::AskFirst(pc) => st.ask_before_taking(pc),
            SharingAct::AlwaysGet(pc) => st.take_from(pc, true),
            SharingAct::StopGetting(pc) => st.stop_getting_saves(pc),
            SharingAct::PickSaves(id) => {
                let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id) else { return };
                let row = |(how, name)| {
                    let used = if how == pc.saves { "In use" } else { "" };
                    let says = saves_note(&PairedPc { saves: how, ..pc.clone() });
                    Item::value(name, used, act(SharingAct::Saves(id, how))).with_help(says)
                };
                let title = format!("Saves with {}", pc.name);
                let mut m = Menu::new(MenuKind::Confirm, title, CHOICES.map(row).to_vec(), now).wide();
                m.select_act(&act(SharingAct::Saves(id, pc.saves)));
                self.menus.push(m);
            }
            SharingAct::Saves(pc, how) => {
                self.menus.pop();
                if st.share_saves(pc, how) {
                    let items = vec![
                        Item::action("Turn on backups", act(SharingAct::TurnOnBackups)),
                        Item::action("No thanks", Act::CloseMenu),
                    ];
                    let m = Menu::new(MenuKind::Confirm, BACKUPS_TOO, items, now);
                    self.menus.push(m.with_subtitle(EITHER_WAY).centred().wide());
                }
            }
            SharingAct::TurnOnBackups => {
                self.menus.pop();
                st.turn_on_save_backups();
                self.refresh_settings(st);
            }
            SharingAct::NewSaves(id, get, always) => {
                if let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id).cloned() {
                    st.answer_new_saves(&pc, get, always);
                }
            }
            SharingAct::KeepRunning => st.keep_running(),
        }
        self.refresh_sharing(st);
        self.refresh_save_backups(st);
    }

    pub(super) fn ask_pairing_code(&mut self, at: SocketAddr, now: f64) {
        self.osk = Some(Osk::new(Purpose::PairCode(at), "The code the other PC shows", String::new(), now));
    }

    /// Per frame while the page or the pairing is open: what they show follows what happens.
    pub(super) fn refresh_sharing(&mut self, st: &mut AppState) {
        // (A game's Saves menu, while saves come or go.)
        if !st.sharing.exchanges.reports.is_empty()
            && self.menus.iter().any(|m| matches!(m.kind, MenuKind::SaveBackups(_)))
        {
            self.refresh_save_backups(st);
        }
        for m in &mut self.menus {
            if let MenuKind::SyncSaves(pc, game) = m.kind {
                let (title, items) = sync_items(st, pc, game);
                if m.items != items {
                    m.title = title;
                    m.replace_items(items);
                    // (A press meant for what was there must not replace saves.)
                    m.select_act(&act(SharingAct::OnCard(pc, game, Choice::Close)));
                }
            }
        }
        // (The PC was removed, or sharing is off.)
        let status = st.sharing.status();
        let there = |id: i64| status.is_some() && st.sharing.pcs.iter().any(|p| p.id == id);
        self.menus.retain(|m| !matches!(m.kind, MenuKind::SharingPc(id) if !there(id)));
        let its = |m: &Menu| matches!(m.kind, MenuKind::Sharing | MenuKind::SharingPair | MenuKind::SharingPc(_));
        if !self.menus.iter().any(its) {
            return;
        }
        let command = status.as_ref().filter(|s| blocked(&st.sharing.pcs, s)).and_then(|_| st.firewall_command());
        let page = sharing_items(st, command);
        let pairing = status.as_ref().and_then(|s| s.pairing.as_ref()).map(pairing_items);
        for m in &mut self.menus {
            if let MenuKind::SharingPc(id) = m.kind {
                let pc = st.sharing.pcs.iter().find(|p| p.id == id);
                let items = pc.zip(status.as_ref()).map(|(pc, status)| pc_items(st, pc, status));
                if let Some(items) = items.filter(|i| m.items != *i) {
                    m.replace_items(items);
                }
                continue;
            }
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

/// "Remove Laptop?". `keep`: the hours that were played there stay.
fn remove_items(st: &AppState, pc: &PairedPc, keep: bool) -> Vec<Item> {
    let says = format!("{} {}", AppState::REMOVED_STAY, st.removing_ends(pc));
    let hours = Item::value(AppState::hours_label(pc), settings::on(keep), act(SharingAct::KeepHours(pc.id, !keep)));
    let mut v = vec![Item::info(&pc.name, says)];
    v.extend(st.has_hours_of(pc).then_some(hours));
    v.push(Item::action("Remove", act(SharingAct::Remove(pc.id, keep))).danger());
    v.push(Item::action("Cancel", Act::CloseMenu));
    v
}

/// What the page and its switch are for.
fn about() -> String {
    let tag = crate::saves::EXPERIMENTAL;
    format!("Play on one PC, continue on another. Only on your home network. {tag}: {EXPERIMENTAL_NOTE}")
}

fn cancel() -> Item {
    Item::action("Cancel", act(SharingAct::StopPairing))
}

fn sharing_items(st: &AppState, command: Option<String>) -> Vec<Item> {
    let on = st.config.sharing.enabled;
    let mut v =
        vec![Item::value("Share with my other PCs", settings::on(on), act(SharingAct::Switch)).with_help(about())];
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
        let (line, warn) = pc_line(pc, Some(&status));
        let value = match st.waits_with(pc) {
            _ if warn => "Can't connect".into(),
            Some(waits) => waits.says,
            None => line,
        };
        let help = st.same_name_says(pc, NAMES).unwrap_or_else(|| set_up(pc));
        v.push(Item::value(&pc.name, value, act(SharingAct::Pc(pc.id))).with_help(help));
    }
    shared_games::left_over(st, &mut v);
    if let Some(note) = st.could_keep_running() {
        v.push(Item::action(KEEP, act(SharingAct::KeepRunning)).with_help(note));
    }
    trouble_items(st, &status, command, &mut v);
    if matches!(status.place, Place::On(..)) {
        // (With one paired it is seldom needed.)
        if st.sharing.pcs.is_empty() {
            v.push(Item::heading("Pair a PC"));
            v.extend(ways(&status));
        } else {
            v.push(Item::action("Pair a PC…", act(SharingAct::Ways)).with_help(WAYS));
        }
    }
    v
}

/// Where a PC gets another name.
const NAMES: &str = " in desktop mode: Settings, Share between PCs, Advanced";
const WAYS: &str = "Do this on both PCs: one shows a code, you type it on the other.";

fn ways(status: &Status) -> Vec<Item> {
    let way = |label, side| Item::action(label, act(SharingAct::Pair(side))).with_help(WAYS);
    let mut v = vec![way("Show a code", Side::Shows), way("Type a code", Side::Types)];
    if let Place::On(_, at) = &status.place {
        let address = if at.port() == PORT { at.ip().to_string() } else { at.to_string() };
        let what = "To type on the other PC when it can't find this one.";
        v.push(Item::info("This PC's address", format!("{address}\n{what}")));
    }
    v
}

/// All there is to do with `pc`, grouped as in desktop mode.
fn pc_items(st: &AppState, pc: &PairedPc, status: &Status) -> Vec<Item> {
    let (line, warn) = pc_line(pc, Some(status));
    let mut v = vec![Item::info(if warn { "Can't connect" } else { "Connection" }, line)];
    v.extend(st.same_name_says(pc, NAMES).map(|says| Item::info("Same name", says)));
    v.push(Item::heading("Saves"));
    saves_items(st, pc, status, None, &mut v);
    v.push(Item::heading("Games"));
    shared_games::of_pc(st, pc, &mut v);
    // (Never "This PC": that is the one the player sits at.)
    v.push(Item::heading("Pairing"));
    let help = AppState::REMOVING;
    v.push(Item::action(format!("Remove {}…", pc.name), act(SharingAct::AskRemove(pc.id))).with_help(help));
    v
}

/// Getting and sending saves with `pc`, of `game` alone or of all.
fn saves_items(st: &AppState, pc: &PairedPc, status: &Status, game: Option<GameId>, v: &mut Vec<Item>) {
    let name = &pc.name;
    if game.is_none() {
        let used = CHOICES.iter().find(|c| c.0 == pc.saves).map_or("", |c| c.1);
        v.push(Item::value(SHARE_SAVES, used, act(SharingAct::PickSaves(pc.id))).with_help(saves_note(pc)));
    }
    if pc.saves == SavesWith::Off {
        return;
    }
    let ex = &st.sharing.exchanges;
    let ready = status.pcs.get(&pc.key).is_some_and(|p| p.connected);
    if game.is_none() && !ex.busy(pc.id) {
        let sync = SYNC_ALL;
        v.push(if ready {
            let help = "See which PC has the latest saves of each game. Nothing is changed by that.";
            Item::action(sync, act(SharingAct::LookAtSaves(pc.id))).with_help(help)
        } else {
            Item::info(sync, NOT_CONNECTED)
        });
    }
    if game.is_none() && ex.offered.iter().any(|o| o.0 == pc.id) {
        let says = "They are only used where they are newer. What is here is backed up first.";
        v.push(Item::info(format!("{name} wants to send its saves"), says));
        v.push(Item::action("Get them", act(SharingAct::Offer(pc.id, true, false))));
        v.push(Item::action(format!("Always from {name}"), act(SharingAct::Offer(pc.id, true, true))));
        v.push(Item::action("Not now", act(SharingAct::Offer(pc.id, false, false))));
    }
    if let Some((_, says)) = st.new_saves_of(pc).filter(|_| game.is_none() && !ex.busy(pc.id)) {
        let answer = |get, always| act(SharingAct::NewSaves(pc.id, get, always));
        v.push(Item::info("New saves", says));
        v.push(Item::action("Get them", answer(true, false)));
        v.push(Item::action(format!("Always from {name}"), answer(true, true)));
        v.push(Item::action("Not now", answer(false, false)));
    }
    for o in ex.open.iter().filter(|o| o.pc() == pc.id && game.is_none_or(|g| g == o.game())) {
        let what = if matches!(o, Open::Whose { .. }) { "Whose saves?" } else { "Which game?" };
        let label = st.library.get(o.game()).map_or_else(String::new, |g| g.display_name().to_string());
        v.push(Item::value(label, what, act(SharingAct::AskSaves(o.pc(), o.game()))).with_help(st.open_shown(o).title));
    }
    // (Newer ones there are said at the top of the game's menu.)
    let said = game.is_some_and(|g| !st.newer_lines(g).is_empty());
    if let Some((line, _)) = game.and_then(|g| st.by_itself_line(pc, g)).filter(|l| !(l.1 && said)) {
        v.push(Item::info(name, line));
    }
    let its = game.is_none() || ex.reports.get(&pc.id).is_some_and(|r| r.of == game);
    if let Some((line, _)) = exchange_line(st, pc).filter(|_| its) {
        v.push(Item::info(format!("Saves and {name}"), line));
    }
    if game.is_none() {
        v.extend(exchange_misses(st, pc.id).into_iter().map(|(g, why)| Item::info(g, why)));
    }
    if ex.busy(pc.id) {
        v.push(Item::action("Stop", act(SharingAct::StopGetting(pc.id))));
    } else if let Some(sum) = ex.sum(pc.id).filter(|s| game.is_none() && s.clear()) {
        for c in st.clear_games(pc.id) {
            let what = match (c.picked, c.get) {
                (false, _) => "Stays as it is",
                (true, true) => "Get",
                (true, false) => "Send",
            };
            let pick = act(SharingAct::PickClear(pc.id, c.game, !c.picked));
            v.push(Item::value(c.name, what, pick).with_help("Select to leave this game as it is, or not"));
        }
        if !sum.none_picked() {
            v.push(if ready {
                Item::action(sum.does(name), act(SharingAct::SyncClear(pc.id))).with_help(BACKED_UP_FIRST)
            } else {
                Item::info(sum.does(name), NOT_CONNECTED)
            });
        }
        v.push(Item::action("Not now", act(SharingAct::LeaveClear(pc.id))));
    }
    if game.is_some() {
        return;
    }
    if let Some(why) = st.by_itself_trouble(pc) {
        v.push(Item::info("Not yet", why));
    }
    if pc.takes || pc.saves == SavesWith::Themselves {
        let switch = act(if pc.takes { SharingAct::AskFirst(pc.id) } else { SharingAct::AlwaysGet(pc.id) });
        v.push(Item::value(takes_label(&pc.name), settings::on(pc.takes), switch).with_help(takes_note(pc)));
    }
}

/// "Sync with …": who has the latest saves, a line for each PC, and what can be done.
fn sync_items(st: &AppState, pc: i64, game: GameId) -> (String, Vec<Item>) {
    let c = st.sync_card(pc, game);
    let mut v: Vec<Item> = vec![];
    for s in c.sides {
        v.push(Item::info(if s.latest { format!("{} (latest)", s.name) } else { s.name }, s.when));
    }
    if !c.lines.is_empty() {
        v.push(Item::info(if c.works { "Please wait" } else { "Good to know" }, c.lines.join("\n")));
    }
    // The sensible one first; without one, what changes nothing.
    let first = c.main.unwrap_or(Choice::Close);
    let (one, rest): (Vec<_>, Vec<_>) = c.choices.into_iter().partition(|(_, a)| *a == first);
    let item = |(label, a)| Item::action(label, act(SharingAct::OnCard(pc, game, a)));
    v.extend(one.into_iter().chain(rest).map(item));
    (c.title, v)
}

/// The same in a game's Saves menu, each naming its PC. Nothing for those who don't share.
pub(super) fn game_items(st: &AppState, id: GameId, v: &mut Vec<Item>) {
    let Some(status) = st.sharing.status() else { return };
    for pc in &st.sharing.pcs {
        saves_items(st, pc, &status, Some(id), v);
    }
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

    /// The menu of the only paired PC.
    fn its_items(st: &AppState) -> Vec<Item> {
        pc_items(st, &st.sharing.pcs[0], &st.sharing.status().unwrap())
    }

    /// Two PCs of the same name can't be told apart: said at the row and in its menu until one has another.
    #[test]
    fn a_name_that_two_pcs_have_is_said() {
        use crate::sharing_app::saves::tests::Two;
        let mut t = Two::new(&[], &[]);
        let st = &mut t.desk;
        let pc = st.sharing.pcs[0].id;
        for (mine, same) in [("LAPTOP", true), ("Desktop", false)] {
            st.config.sharing.name = mine.into();
            let says = "Another of your PCs has this name too. Change it on one of them in desktop mode: Settings, \
                        Share between PCs, Advanced.";
            let row = sharing_items(st, None).into_iter().find(|i| i.act == Some(act(SharingAct::Pc(pc)))).unwrap();
            assert_eq!(row.help.as_deref() == Some(says), same, "{:?}", row.help);
            assert_eq!(its_items(st).iter().any(|i| i.label == "Same name"), same);
        }
    }

    /// A PC is one row; its own menu has the rest, in the groups of desktop mode, and closes once it is removed.
    #[test]
    fn a_paired_pc_has_a_menu_of_its_own() {
        use crate::sharing_app::games_page::{GIVES_PC, gives_label};
        use crate::sharing_app::saves::tests::{GAMES, Two};
        let mut t = Two::new(GAMES, GAMES);
        let st = &mut t.desk;
        let pc = st.sharing.pcs[0].id;
        st.share_saves(pc, SavesWith::Themselves);
        st.give_games_to(pc, true);
        let mut ui = ControllerUi::new();
        ui.menu_act(st, act(SharingAct::Page), 0.0);
        let page = sharing_items(st, None);
        assert_eq!(labels(&page), ["Share with my other PCs", "Laptop", "Keep Lodestar running", "Pair a PC…"]);
        let row = page.iter().find(|i| i.label == "Laptop").unwrap();
        assert_eq!(row.value.as_deref(), Some("Connected"));
        assert_eq!(row.help.as_deref(), Some("Saves: by themselves · Favourites: off · May copy games: yes"));
        ui.menu_act(st, act(SharingAct::Pc(pc)), 0.0);
        let (takes, shows, gives) =
            (takes_label("Laptop"), crate::sharing_app::in_library::shows_label("Laptop"), gives_label("Laptop"));
        let steps = crate::sharing_app::in_step::steps_label("Laptop");
        let all =
            [SHARE_SAVES, SYNC_ALL, &takes, "Games on Laptop", &shows, &steps, &gives, GIVES_PC, "Remove Laptop…"];
        let m = ui.menus.last().unwrap();
        assert_eq!(labels(&m.items), all);
        // (Said once, for all of it.)
        assert_eq!(m.subtitle.as_deref(), Some(crate::saves::EXPERIMENTAL));
        assert!(!m.items.iter().any(|i| i.help.as_ref().is_some_and(|h| h.contains(crate::saves::EXPERIMENTAL))));
        // It follows what is chosen.
        ui.menu_act(st, act(SharingAct::AlwaysGet(pc)), 0.0);
        let switch = ui.menus.last().unwrap().items.iter().find(|i| i.label == takes).unwrap().clone();
        assert_eq!((switch.value.as_deref(), switch.act), (Some("On"), Some(act(SharingAct::AskFirst(pc)))));
        ui.menu_act(st, act(SharingAct::AskRemove(pc)), 0.0);
        assert_eq!(ui.menus.last().unwrap().selected_act(), Some(&Act::CloseMenu));
        ui.menu_act(st, act(SharingAct::Remove(pc, true)), 0.0);
        assert_eq!(ui.menus.last().unwrap().kind, MenuKind::Sharing, "nothing is left of it");
        assert_eq!(labels(&sharing_items(st, None)), ["Share with my other PCs", "Show a code", "Type a code"]);
    }

    #[test]
    fn the_page_is_only_a_switch_until_it_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        assert!(!st.config.sharing.enabled, "off until the player turns it on");
        assert_eq!(labels(&sharing_items(&st, None)), ["Share with my other PCs"]);
        // Said before it is switched on.
        for i in [ControllerUi::sharing_settings_item(&st), sharing_items(&st, None).remove(0)] {
            assert!(i.help.is_some_and(|h| h.contains("Experimental") && h.contains(EXPERIMENTAL_NOTE)));
        }
        st.config.sharing.enabled = true;
        st.sharing.key = KeyState::Missing;
        assert_eq!(labels(&sharing_items(&st, None)), ["Share with my other PCs", "Make a new key"]);
    }

    /// Get, the question, and its answer, from the page's rows to the files.
    #[test]
    fn saves_are_got_and_asked_about_on_the_page() {
        use crate::sharing_app::saves::tests::{GAMES, Two, id, read, save};
        let mut t = Two::new(GAMES, GAMES);
        save(&t.desk, "quest", "slot.sav", "here");
        save(&t.lap, "quest", "slot.sav", "there");
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut t.desk, act(SharingAct::Page), 0.0);
        let find = |v: &[Item], label: &str| v.iter().find(|i| i.label == label).and_then(|i| i.act.clone());
        assert!(find(&sharing_items(&t.desk, None), SYNC_ALL).is_none(), "behind the PC's row");
        let look = find(&its_items(&t.desk), SYNC_ALL).unwrap();
        ui.menu_act(&mut t.desk, look, 0.0);
        t.settle();
        // On the page, and in the game's Saves menu.
        let quest = id(&t.desk, "Made-up Quest");
        let mut its = vec![];
        game_items(&t.desk, quest, &mut its);
        let ask = find(&its_items(&t.desk), "Made-up Quest").unwrap();
        let row = sharing_items(&t.desk, None).into_iter().find(|i| i.label == "Laptop").unwrap();
        assert_eq!(row.value.as_deref(), Some("1 game needs your answer"));
        assert_eq!(find(&its, "Made-up Quest"), Some(ask.clone()));
        ui.menu_act(&mut t.desk, ask, 0.0);
        let m = ui.menus.last().unwrap();
        assert_eq!(labels(&m.items), ["Use Laptop's", "Keep this PC's", "Decide later"]);
        let later = act(SharingAct::Answer(t.desk.sharing.pcs[0].id, quest, Answered::Later));
        assert_eq!(m.selected_act(), Some(&later), "a stray press changes nothing");
        let theirs = find(&m.items, "Use Laptop's").unwrap();
        ui.menu_act(&mut t.desk, theirs, 0.0);
        t.settle();
        assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some("there"));
        // One game, from its Saves menu: who has the latest, and offered. The other PC asks.
        save(&t.desk, "quest", "slot.sav", "went on");
        let pc = t.desk.sharing.pcs[0].id;
        ui.menu_act(&mut t.desk, act(SharingAct::Sync(pc, quest)), 0.0);
        t.settle();
        ui.refresh_sharing(&mut t.desk);
        // (No heading over nothing in the game's Saves menu.)
        let mut its = vec![];
        game_items(&t.desk, quest, &mut its);
        assert!(its.iter().all(|i| i.label != "Your other PCs"));
        let m = ui.menus.last().unwrap();
        assert_eq!((m.title.as_str(), &m.items[0].label[..]), ("This PC has the latest saves", "This PC (latest)"));
        assert_eq!(labels(&m.items), ["Send to Laptop", "Get from Laptop", "Not now"]);
        assert_eq!(m.selected_act(), Some(&act(SharingAct::OnCard(pc, quest, Choice::Close))), "a stray press");
        let send = find(&m.items, "Send to Laptop").unwrap();
        ui.menu_act(&mut t.desk, send, 0.0);
        t.settle();
        ui.menu_act(&mut t.desk, act(SharingAct::OnCard(pc, quest, Choice::Close)), 0.0);
        assert!(!ui.menus.iter().any(|m| matches!(m.kind, MenuKind::SyncSaves(..))));
        let asked = its_items(&t.lap);
        assert!(asked.iter().any(|i| i.label == "Desktop wants to send its saves"));
        assert!(find(&asked, "Get them").is_some() && find(&asked, "Always from Desktop").is_some());
    }

    /// Newer saves on the other PC: the game's Saves menu opens on getting them, not on a backup.
    #[test]
    fn newer_saves_elsewhere_are_the_first_entry() {
        use crate::sharing_app::saves::tests::{GAMES, Two, id, save};
        let mut t = Two::new(GAMES, GAMES);
        t.by_itself();
        let (quest, there) = (id(&t.desk, "Made-up Quest"), id(&t.lap, "Made-up Quest"));
        save(&t.lap, "quest", "slot.sav", "one");
        t.lap.saves_after_play(there);
        assert!(t.until(|t| t.desk.newer_on(quest).is_some()));
        let items = ControllerUi::save_backup_items(&t.desk, quest);
        assert_eq!(labels(&items).first(), Some(&"Get saves from Laptop…"));
        assert!(items[0].value.as_deref().is_some_and(|l| l.ends_with("Newer saves on Laptop")));
    }

    /// Off, when asked, by themselves: chosen from a list. While it is off nothing else is there of saves.
    #[test]
    fn whether_saves_go_to_a_pc_is_chosen_there() {
        use crate::sharing_app::saves::tests::{GAMES, Two, id};
        let mut t = Two::new(GAMES, GAMES);
        let (pc, quest) = (t.desk.sharing.pcs[0].id, id(&t.desk, "Made-up Quest"));
        let mut ui = ControllerUi::new();
        for (how, name) in CHOICES.into_iter().rev() {
            ui.menu_act(&mut t.desk, act(SharingAct::Page), 0.0);
            ui.menu_act(&mut t.desk, act(SharingAct::PickSaves(pc)), 0.0);
            assert_eq!(labels(&ui.menus.last().unwrap().items), CHOICES.map(|c| c.1));
            ui.menu_act(&mut t.desk, act(SharingAct::Saves(pc, how)), 0.0);
            let page = its_items(&t.desk);
            let row = page.iter().find(|i| i.label == SHARE_SAVES).unwrap();
            assert_eq!((t.desk.sharing.pcs[0].saves, row.value.as_deref()), (how, Some(name)));
            let mut its = vec![];
            game_items(&t.desk, quest, &mut its);
            let on = how != SavesWith::Off;
            assert_eq!(labels(&page).contains(&SYNC_ALL), on, "{name}");
            // (Its entry is in the list both modes share. More is only said once there is something to say.)
            assert!(its.is_empty(), "{name}: {:?}", labels(&its));
        }
    }

    /// Saves are switched on and save backups are off: whether those too is asked, once, and the saves go either way.
    #[test]
    fn turning_saves_on_asks_once_about_save_backups() {
        use crate::sharing_app::saves::tests::Two;
        for yes in [true, false] {
            let mut t = Two::new(&[], &[]);
            let pc = t.desk.sharing.pcs[0].id;
            let mut ui = ControllerUi::new();
            let mut pick = |st: &mut AppState, how| {
                ui.menu_act(st, act(SharingAct::Page), 0.0);
                ui.menu_act(st, act(SharingAct::PickSaves(pc)), 0.0);
                ui.menu_act(st, act(SharingAct::Saves(pc, how)), 0.0);
                let m = ui.menus.last().unwrap();
                let asked = m.title == BACKUPS_TOO;
                if asked {
                    assert_eq!(labels(&m.items), ["Turn on backups", "No thanks"]);
                    let a = if yes { act(SharingAct::TurnOnBackups) } else { Act::CloseMenu };
                    ui.menu_act(st, a, 0.0);
                    assert_eq!(ui.menus.last().unwrap().kind, MenuKind::Sharing);
                }
                asked
            };
            t.desk.share_saves(pc, SavesWith::Off);
            assert!(!pick(&mut t.desk, SavesWith::Ask), "backups are on");
            t.desk.config.save_backups.enabled = false;
            assert!(!pick(&mut t.desk, SavesWith::Themselves), "they were on before");
            assert!(!pick(&mut t.desk, SavesWith::Off));
            assert!(pick(&mut t.desk, SavesWith::Themselves));
            assert_eq!((t.desk.config.save_backups.enabled, t.desk.saves_used()), (yes, true));
            t.desk.config.save_backups.enabled = false;
            pick(&mut t.desk, SavesWith::Off);
            assert!(!pick(&mut t.desk, SavesWith::Ask), "once");
            assert!(t.desk.saves_used());
        }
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
