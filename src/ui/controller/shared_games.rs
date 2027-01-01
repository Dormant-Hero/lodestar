//! "Games on <PC>" in controller mode: the other PC's games, what would come of the one that was picked, and the
//! copies under way. The words are `sharing_app/games_page.rs`'s and `copies.rs`'s.

use super::*;
use crate::db::sharing::PairedPc;
use crate::sharing_app::copies::{Row, Stands, Start, end_line};
use crate::sharing_app::games_page::{
    ADD_MYSELF, COPY_NOTE, Can, FORGET, GIVES_PC, GIVES_PC_NOTE, Help, OnPage, done_line, found_line, gives_label,
    gives_note, help, names_line, needs_line, notes, programs_line, room_line, stays_lines, steam_note, unread_line,
    wants_folder,
};
use crate::sharing_app::in_library::{ELSEWHERE, FromPc, Question, SAVES_TOO, SHOWS_NOTE, shows_label};
use crate::sharing_app::in_step::{STEPS_HELP, With, steps_label};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The list may be long: it is worked out again this often.
const ANEW: Duration = Duration::from_millis(250);
/// So many games are in the menu.
const GAMES: usize = 2_000;

/// What A does on its rows.
#[derive(Clone, Debug, PartialEq)]
pub enum GamesAct {
    /// The page of a PC.
    Page(i64),
    Look(i64),
    /// This PC may copy games from here, or not.
    Gives(i64, bool),
    /// … PC games too.
    GivesPc(i64, bool),
    /// Its games are in this library, or not.
    Shows(i64, bool),
    /// Favourites, collections and so on are the same on this PC, or not.
    InStep(i64, bool),
    TakeBack(i64),
    /// Say what would come of this game.
    Pick(i64, GameId),
    Copy,
    /// The button of a game of this library that another PC has.
    FromPc(GameId),
    /// The game that is asked about: its saves too, or not.
    SavesToo(bool),
    /// … and all there is to say of it.
    Elsewhere,
    Steam(GameId),
    SteamPage(u32, String),
    /// What can be done with a copy, and doing it.
    Ask(String),
    Pause(String, bool),
    Again(String, bool),
    Drop(String),
    Forget(String),
    /// It is here: its saves too, or not.
    Saves(i64, GameId),
    /// This program starts the game that was copied.
    StartsWith(i64, GameId, PathBuf),
    /// The player adds the game that was copied by hand.
    AddMyself(i64, GameId),
    /// The Windows games that are copied start with this Proton.
    Proton(PathBuf),
    /// What is done was seen, of this PC.
    Seen(i64),
    FailedSeen(i64),
}

fn act(a: GamesAct) -> Act {
    Act::SharedGames(a)
}

impl ControllerUi {
    pub(super) fn games_act(&mut self, st: &mut AppState, a: GamesAct, now: f64) {
        match a {
            GamesAct::Page(id) => {
                let Some(pc) = st.sharing.pcs.iter().find(|p| p.id == id).cloned() else { return };
                st.look_at_games(id);
                let title = format!("Games on {}", pc.name);
                let m = Menu::new(MenuKind::SharedGames(id), title, page_items(st, &pc), now);
                self.menus.push(m.with_subtitle(crate::saves::EXPERIMENTAL).wide());
            }
            GamesAct::Look(pc) => st.look_at_games(pc),
            GamesAct::Gives(pc, on) => st.give_games_to(pc, on),
            GamesAct::GivesPc(pc, on) => st.give_pc_games_to(pc, on),
            GamesAct::Shows(pc, on) => st.show_games_of(pc, on),
            GamesAct::InStep(pc, on) => st.keep_in_step(pc, on),
            GamesAct::TakeBack(pc) => st.undo_in_step(pc),
            GamesAct::StartsWith(pc, game, program) => st.copied_starts_with(pc, game, &program),
            GamesAct::AddMyself(pc, game) => st.copied_seen(pc, Some(game)),
            GamesAct::Proton(path) => st.copy_with_proton(path),
            GamesAct::Pick(pc, game) => {
                let games = st.games_on(pc).unwrap_or_default();
                let Some(g) = games.iter().find(|g| g.game.told.id == game) else { return };
                st.look_into(pc, vec![g.game.clone()]);
                let m = Menu::new(MenuKind::SharedGame, g.game.told.name.clone(), look_items(st), now);
                self.menus.push(m.wide());
            }
            GamesAct::FromPc(id) => {
                self.close_menus(st);
                self.press_from_pc(st, id, now);
            }
            GamesAct::SavesToo(on) => st.copy_with_saves(on),
            GamesAct::Elsewhere => drop(st.ask_on_page()),
            GamesAct::Copy => {
                if st.answer_copy(true) {
                    self.menus.retain(|m| m.kind != MenuKind::SharedGame);
                }
            }
            GamesAct::Steam(id) => st.install_game(id),
            GamesAct::SteamPage(app, name) => st.open_in_steam(app, &name),
            GamesAct::Ask(copy) => {
                let Some(r) = st.sharing.copies.row(&copy) else { return };
                let items = copy_choices(r);
                let mut m = Menu::new(MenuKind::Confirm, r.about.name.clone(), items, now).centred();
                m.select_act(&Act::CloseMenu);
                self.menus.push(m);
            }
            GamesAct::Pause(copy, on) => self.done_with(st, |st| st.pause_copy(&copy, on)),
            GamesAct::Again(copy, fewer) => self.done_with(st, |st| st.copy_again(&copy, fewer)),
            GamesAct::Drop(copy) => {
                self.done_with(st, |st| st.drop_copy(&copy));
                if !self.menus.iter().any(|m| matches!(m.kind, MenuKind::SharedGames(_))) {
                    self.close_menus(st);
                }
            }
            GamesAct::Forget(copy) => self.done_with(st, |st| st.forget_copy(&copy)),
            GamesAct::Saves(pc, game) => st.saves_of_copied(pc, game),
            GamesAct::Seen(pc) => {
                st.copied_seen(pc, None);
                if st.saves_are_over(pc) {
                    st.saves_seen(pc);
                }
            }
            GamesAct::FailedSeen(pc) => st.sharing.copies.failed.retain(|f| f.pc != pc),
        }
        self.games_at = None;
        self.refresh_sharing(st);
        self.refresh_shared_games(st);
    }

    /// The button of a game that another PC has.
    pub(super) fn press_from_pc(&mut self, st: &mut AppState, id: GameId, now: f64) {
        let Some(from) = st.pc_button(id) else { return };
        if !from.works() {
            st.notify(from.tip());
            return;
        }
        if let Some(pc) = st.press_from_pc(id) {
            return self.games_act(st, GamesAct::Page(pc), now);
        }
        if let Some(q) = st.copy_question() {
            self.menus.push(Menu::new(MenuKind::SharedGame, q.title, look_items(st), now).wide());
        }
    }

    /// An answer in the menu of a copy: that menu closes.
    fn done_with(&mut self, st: &mut AppState, f: impl FnOnce(&mut AppState)) {
        self.menus.pop_if(|m| m.kind == MenuKind::Confirm);
        f(st);
    }

    /// Screenshot runs (`LODESTAR_CONTROLLER_OPEN=…`), once the first paired PC is connected: its page (`paired-pc`), or
    /// its games (`games-on[:copies]`), with made-up copies under way.
    pub(super) fn debug_games_on(&mut self, st: &mut AppState, now: f64) {
        self.debug_their_games(st, now);
        if self.debug_launch.as_deref() == Some("paired-pc") {
            let Some(pc) = st.sharing.pcs.first().map(|p| p.id).filter(|pc| st.connected_to(*pc)) else { return };
            self.debug_launch = None;
            return self.menu_act(st, Act::Sharing(super::sharing::SharingAct::Pc(pc)), now);
        }
        let Some(what) = self.debug_launch.as_deref().and_then(|w| w.strip_prefix("games-on")) else { return };
        let copies = what == ":copies";
        let Some(pc) = st.sharing.pcs.first().map(|p| p.id).filter(|pc| st.connected_to(*pc)) else { return };
        self.debug_launch = None;
        if copies {
            crate::sharing_app::copies::pretend(st, pc);
        }
        self.games_act(st, GamesAct::Page(pc), now);
    }

    /// `LODESTAR_CONTROLLER_OPEN=their-games[-question|-coming|-off]:<name>`: that game of a paired PC, on its page.
    fn debug_their_games(&mut self, st: &mut AppState, now: f64) {
        let Some(rest) = self.debug_launch.as_deref().and_then(|w| w.strip_prefix("their-games")) else { return };
        let (what, name) = rest.split_once(':').map(|(w, n)| (w.to_string(), n.to_string())).unwrap_or_default();
        let Some(id) = st.library.games.iter().find(|g| g.name == name).map(|g| g.id) else { return };
        if !matches!(st.pc_button(id), Some(FromPc::Copy(_))) {
            return;
        }
        self.debug_launch = None;
        self.debug_show(st, id, now);
        if what == "-question" {
            return self.press_from_pc(st, id, now);
        }
        crate::sharing_app::in_library::pretend(st, &what, id);
    }

    /// The page of the game `id`, for a picture.
    pub(super) fn debug_show(&mut self, st: &mut AppState, id: GameId, now: f64) {
        use crate::library::CollectionKind;
        self.refresh_collections(&st.library);
        if let Some(all) = self.colls.iter().position(|c| c.collection.kind == CollectionKind::All) {
            self.enter_collection(&st.library, all, now);
        }
        self.refresh_list(&st.library);
        self.show_details_of(st, id, now);
    }

    /// Per frame while one of the pages is open.
    pub(super) fn refresh_shared_games(&mut self, st: &mut AppState) {
        if !self.menus.iter().any(|m| matches!(m.kind, MenuKind::SharedGames(_) | MenuKind::SharedGame)) {
            return;
        }
        if self.games_at.is_some_and(|t| t.elapsed() < ANEW) {
            return;
        }
        self.games_at = Some(Instant::now());
        st.ctx().request_repaint_after(ANEW);
        for m in &mut self.menus {
            let items = match m.kind {
                MenuKind::SharedGames(id) => match st.sharing.pcs.iter().find(|p| p.id == id).cloned() {
                    Some(pc) => {
                        // (Not asked before, as sharing wasn't running.)
                        if !st.sharing.copies.shelves.contains_key(&id) {
                            st.look_at_games(id);
                        }
                        page_items(st, &pc)
                    }
                    None => vec![Item::info("Games", "This PC isn't paired any more.")],
                },
                MenuKind::SharedGame => look_items(st),
                _ => continue,
            };
            if m.items != items {
                // (The other PC has answered: the button that was asked for is where the player is.)
                let copy = act(GamesAct::Copy);
                let has = |v: &[Item]| v.iter().any(|i| i.act.as_ref() == Some(&copy));
                let now = st.copy_question().is_some() && has(&items) && !has(&m.items);
                m.replace_items(items);
                if now {
                    m.select_act(&copy);
                }
            }
        }
    }
}

/// On the page about sharing: the way to its games, and whether it may have this PC's.
pub(super) fn of_pc(st: &AppState, pc: &PairedPc, v: &mut Vec<Item>) {
    let games = format!("Games on {}", pc.name);
    v.push(Item::action(games, act(GamesAct::Page(pc.id))).with_help(COPY_NOTE));
    let shows = act(GamesAct::Shows(pc.id, !pc.shows));
    v.push(Item::value(shows_label(&pc.name), settings::on(pc.shows), shows).with_help(SHOWS_NOTE));
    let steps = act(GamesAct::InStep(pc.id, !pc.in_step));
    let (says, _) = st.in_step_says(pc);
    // (All there is to it, while the player decides.)
    let decides = st.in_step_with(pc) == With::Off { wanted: false };
    let help = if decides { STEPS_HELP.into() } else { says.clone() };
    v.push(Item::value(steps_label(&pc.name), settings::on(pc.in_step), steps).with_help(help));
    if st.can_take_back(pc) {
        let help = format!("{says} {} keeps what it has, and what it got from here.", pc.name);
        v.push(
            Item::action(format!("Undo what came from {}", pc.name), act(GamesAct::TakeBack(pc.id))).with_help(help),
        );
    }
    let switch = act(GamesAct::Gives(pc.id, !pc.gives));
    v.push(Item::value(gives_label(&pc.name), settings::on(pc.gives), switch).with_help(gives_note(pc)));
    if pc.gives {
        let switch = act(GamesAct::GivesPc(pc.id, !pc.gives_pc));
        v.push(Item::value(GIVES_PC, settings::on(pc.gives_pc), switch).with_help(GIVES_PC_NOTE));
    }
    if let Some(last) = st.sharing.given.lock().get(&pc.id).filter(|_| pc.gives) {
        v.push(Item::info("Last asked for", format!("{} ({} files)", last.name, last.files.len())));
    }
}

/// Half copies of PCs that were removed.
pub(super) fn left_over(st: &AppState, v: &mut Vec<Item>) {
    v.extend(unread_line(st.sharing.copies.unread).map(|l| Item::info("Copied games", l)));
    for l in &st.sharing.copies.left_over {
        let label = format!("Remove what was copied of {}", l.name);
        v.push(Item::action(label, act(GamesAct::Drop(l.id.clone()))).with_help(l.line()));
        if l.may_be_forgotten() {
            let label = format!("Forget {}", l.name);
            v.push(Item::action(label, act(GamesAct::Forget(l.id.clone()))).with_help(FORGET));
        }
    }
}

fn copy_choices(r: &Row) -> Vec<Item> {
    let id = || r.id.clone();
    let again = || Item::action("Try again", act(GamesAct::Again(id(), false)));
    let mut v = match help(r) {
        Some(Help::Again) => vec![again()],
        Some(Help::Fewer) => vec![Item::action("Copy it as it is now", act(GamesAct::Again(id(), true)))],
        Some(Help::Forget) => {
            vec![again(), Item::action("Forget it", act(GamesAct::Forget(id()))).with_help(FORGET)]
        }
        None => {
            let label = if r.paused { "Resume" } else { "Pause" };
            vec![Item::action(label, act(GamesAct::Pause(id(), !r.paused)))]
        }
    };
    v.push(Item::action("Remove what was copied", act(GamesAct::Drop(id()))).danger());
    v.push(Item::action("Close", Act::CloseMenu));
    v
}

fn page_items(st: &mut AppState, pc: &PairedPc) -> Vec<Item> {
    let mut v = vec![Item::info("Copying games", COPY_NOTE)];
    let c = &st.sharing.copies;
    if c.beginning() {
        v.push(Item::info("Copy", "Getting ready…"));
    }
    for r in c.rows.iter().filter(|r| r.about.pc == pc.id) {
        let (name, line) = (&r.about.name, st.copy_line(r).0);
        // (What is in the way can be long: that is said below, not beside the name.)
        v.push(match r.stands {
            Stands::Goes => Item::info(name, line),
            _ => Item::value(name, st.copy_state(r), act(GamesAct::Ask(r.id.clone()))).with_help(line),
        });
    }
    for d in c.done.iter().filter(|d| d.pc == pc.id) {
        v.push(Item::info(format!("{} is copied", d.name), done_line(d)));
        match &d.start {
            Start::Here(id) if st.library.get(*id).is_some() => {
                v.push(Item::action(format!("Play {}", d.name), Act::Play(*id)));
            }
            Start::Which(programs) => v.extend(programs.iter().map(|p| {
                let its = act(GamesAct::StartsWith(pc.id, d.game, p.clone()));
                Item::action(d.within(p), its).with_help(format!("This starts {}", d.name))
            })),
            Start::NoProton => {
                v.push(Item::action("Look again", act(GamesAct::StartsWith(pc.id, d.game, d.main.clone()))));
            }
            _ => {}
        }
        if d.start.is_open() {
            let its = act(GamesAct::AddMyself(pc.id, d.game));
            v.push(Item::action("I'll add it myself", its).with_help(ADD_MYSELF));
        } else if !d.saves {
            v.push(Item::action(format!("Get the saves of {}", d.name), act(GamesAct::Saves(pc.id, d.game))));
        }
    }
    v.extend(st.saves_line(pc).map(|(line, _)| Item::info("Saves", line)));
    if c.done.iter().any(|d| d.pc == pc.id && !d.start.is_open()) || st.saves_are_over(pc.id) {
        v.push(Item::action("OK", act(GamesAct::Seen(pc.id))));
    }
    let failed = || c.failed.iter().filter(|f| f.pc == pc.id);
    if failed().next().is_some() {
        v.extend(failed().map(|f| Item::info(&f.name, end_line(&f.end, &pc.name))));
        v.extend(failed().any(|f| wants_folder(&f.end)).then(another_folder));
        v.push(Item::action("OK", act(GamesAct::FailedSeen(pc.id))));
    }
    v.push(Item::heading(format!("Games on {}", pc.name)));
    if let Some(why) = st.no_games_line(pc) {
        v.push(Item::info("Nothing to show", why));
        v.push(Item::action("Try again", act(GamesAct::Look(pc.id))));
        return v;
    }
    let Some(games) = st.games_on(pc.id) else {
        v.push(Item::info("One moment", format!("Asking {} which games it has…", pc.name)));
        return v;
    };
    v.extend(st.pc_games_off_line(pc).map(|l| Item::info(GIVES_PC, l)));
    let wanted = || games.iter().filter(|g| !matches!(g.can, Can::Here | Can::Coming(_)));
    v.extend(wanted().take(GAMES).map(|g| game_item(pc, g)));
    let more = wanted().count().saturating_sub(GAMES);
    if more > 0 {
        let how = "Search for them in desktop mode: Settings, Share between PCs.";
        v.push(Item::info(format!("{more} more games"), how));
    }
    if wanted().next().is_none() {
        v.push(Item::info("Nothing more", "All of its games are here already, or on their way."));
    }
    v
}

fn another_folder() -> Item {
    Item::info("Another folder", "Choose one in desktop mode: Settings, Share between PCs.")
}

fn game_item(pc: &PairedPc, g: &OnPage) -> Item {
    let name = &g.game.told.name;
    match &g.can {
        Can::Copy => Item::action(name, act(GamesAct::Pick(pc.id, g.game.told.id))).with_help(g.line.clone()),
        Can::Steam(id) => {
            Item::value(name, "Install with Steam", act(GamesAct::Steam(*id))).with_help(steam_note(&pc.name))
        }
        Can::SteamPage(app) => {
            let open = act(GamesAct::SteamPage(*app, name.clone()));
            Item::value(name, "Open in Steam", open).with_help(steam_note(&pc.name))
        }
        Can::Not(why) => Item::info(name, why),
        Can::Here | Can::Coming(_) => Item::info(name, &g.line),
    }
}

fn saves_item(saves: Option<bool>) -> Option<Item> {
    saves.map(|on| Item::value(SAVES_TOO, settings::on(on), act(GamesAct::SavesToo(!on))))
}

/// The one question before a game of the library is copied from the PC that has it.
fn question_items(q: &Question) -> Vec<Item> {
    let mut v = vec![];
    v.extend(q.busy.as_ref().map(|b| Item::info("One moment", b)));
    let title = |n: usize| if n == 0 && q.can { "Copy" } else { "Good to know" };
    v.extend(q.lines.iter().enumerate().map(|(n, (line, _))| Item::info(title(n), line)));
    if let Some((now, all)) = &q.proton {
        let at = all.iter().position(|(n, _)| n == now).unwrap_or(0);
        let next = all[(at + 1) % all.len()].1.clone();
        v.push(match all.len() {
            1 => Item::info("Starts with", now),
            _ => Item::value("Starts with", now, act(GamesAct::Proton(next))),
        });
    }
    v.extend(saves_item(q.saves));
    if q.can {
        v.push(Item::action("Copy", act(GamesAct::Copy)));
    } else if q.elsewhere {
        v.push(Item::action(ELSEWHERE, act(GamesAct::Elsewhere)));
    }
    v.push(Item::action("Cancel", Act::CloseMenu));
    v
}

/// What would come of the game that was picked.
fn look_items(st: &AppState) -> Vec<Item> {
    let close = Item::action("Cancel", Act::CloseMenu);
    if let Some(q) = st.copy_question() {
        return question_items(&q);
    }
    let Some(look) = &st.sharing.copies.look else { return vec![close] };
    let pc = st.sharing.pcs.iter().find(|p| p.id == look.pc).map_or("the other PC", |p| p.name.as_str());
    if look.looking() {
        return vec![Item::info("One moment", format!("Asking {pc} which files it has…")), close];
    }
    // (The buttons at the end are where the page opens: what may be in the way is right above them.)
    let found = || look.plans.iter().filter_map(|p| p.found.as_ref().ok());
    let mut v = vec![];
    for f in found() {
        v.push(Item::info("Files", names_line(f)));
    }
    if found().next().is_some() {
        let saves = st.saves_too().unwrap_or_default();
        v.extend(notes(look, saves).into_iter().map(|(title, note)| Item::info(title, note)));
    }
    for f in found() {
        v.push(Item::info("Copy", found_line(f, &st.paths.home)));
    }
    let (room, full) = room_line(found());
    if found().next().is_some() {
        v.push(Item::info("Room", room));
    }
    if let Some(proton) = look.starts_with() {
        let at = look.protons.iter().position(|p| p.path == proton.path).unwrap_or(0);
        let next = look.protons[(at + 1) % look.protons.len()].path.clone();
        let how = "Windows games start with it. Select it for the next one.";
        v.push(match look.protons.len() {
            1 => Item::info("Proton", &proton.name),
            _ => Item::value("Proton", &proton.name, act(GamesAct::Proton(next))).with_help(how),
        });
    }
    for plan in &look.plans {
        match &plan.found {
            Ok(f) => {
                v.extend(needs_line(f).map(|n| Item::info("Not ready", n)));
                v.extend(stays_lines(f, pc).into_iter().map(|(l, _)| Item::info("Good to know", l)));
                v.extend(programs_line(f, pc).map(|l| Item::info("Programs", l)));
            }
            Err(end) => {
                v.push(Item::info("Not copied", end_line(end, pc)));
                v.extend(wants_folder(end).then(another_folder));
            }
        }
    }
    v.extend(full.then(another_folder));
    if found().next().is_some() && !full {
        v.extend(saves_item(st.saves_too()));
        v.push(Item::action("Copy it", act(GamesAct::Copy)));
    }
    v.push(close);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing_app::games::tests::{QUEST, rom_here};
    use crate::sharing_app::saves::tests::{GAMES, Two, pc};

    fn find(ui: &ControllerUi, label: &str) -> Option<Act> {
        ui.menus.last()?.items.iter().find(|i| i.label == label).and_then(|i| i.act.clone())
    }

    /// From the switch on one PC to the game on the other, with the pad alone.
    #[test]
    fn a_game_is_copied_with_the_pad() {
        let mut t = Two::new(GAMES, GAMES);
        rom_here(&mut t.desk, QUEST, "sony_playstation", &["ps1/q.chd"]);
        rom_here(&mut t.lap, "Another", "sony_playstation", &["psx/a.chd"]);
        let (desk, lap) = (pc(&t.lap), pc(&t.desk));
        let mut ui = ControllerUi::new();
        ui.menu_act(&mut t.desk, act(GamesAct::Gives(lap.id, true)), 0.0);
        assert!(pc(&t.desk).gives);
        let mut v = vec![];
        of_pc(&t.lap, &desk, &mut v);
        ui.menu_act(&mut t.lap, v.remove(0).act.unwrap(), 0.0);
        let fresh = |ui: &mut ControllerUi, st: &mut AppState| {
            ui.games_at = None;
            ui.refresh_shared_games(st);
        };
        assert!(t.until(|t| t.lap.no_games_line(&desk).is_none() && t.lap.sharing.copies.has_games(desk.id)));
        fresh(&mut ui, &mut t.lap);
        assert_eq!(find(&ui, "Racer"), None, "it is here already");
        let pick = find(&ui, QUEST).unwrap();
        ui.menu_act(&mut t.lap, pick, 0.0);
        assert!(find(&ui, "Copy it").is_none(), "nothing is known of it yet");
        assert!(t.until(|t| !t.lap.sharing.copies.look.as_ref().unwrap().looking()));
        fresh(&mut ui, &mut t.lap);
        // (Its saves come with it, unless the player says no.)
        assert_eq!(t.lap.saves_too(), Some(true));
        let saves = find(&ui, SAVES_TOO).unwrap();
        ui.menu_act(&mut t.lap, saves, 0.0);
        assert_eq!(t.lap.saves_too(), Some(false));
        fresh(&mut ui, &mut t.lap);
        let copy = find(&ui, "Copy it").unwrap();
        ui.menu_act(&mut t.lap, copy, 0.0);
        assert!(matches!(ui.menus.last().unwrap().kind, MenuKind::SharedGames(_)));
        assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
        assert!(t.lap.paths.home.join("roms/psx/q.chd").is_file());
        fresh(&mut ui, &mut t.lap);
        assert!(find(&ui, &format!("Get the saves of {QUEST}")).is_some());
    }

    /// … a PC game too, once its switch is on: with Play when it is here, and nothing started before.
    #[test]
    fn a_pc_game_is_copied_with_the_pad() {
        use std::os::unix::fs::PermissionsExt;
        let mut t = Two::new(GAMES, GAMES);
        let (desk, lap) = (pc(&t.lap), pc(&t.desk));
        let program = t.desk.paths.home.join("Games/Harbour/harbour");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let launch = crate::model::LaunchSpec::Command {
            program: program.to_string_lossy().into_owned(),
            args: vec![],
            cwd: None,
            env: vec![],
        };
        let new = crate::edit_app::NewGame { name: "Paper Harbour".into(), launch: Some(launch), ..Default::default() };
        t.desk.add_game(new).unwrap();
        let mut ui = ControllerUi::new();
        let switches = |st: &AppState| {
            let mut v = vec![];
            of_pc(st, &pc(st), &mut v);
            v.iter().filter(|i| i.label == GIVES_PC).count()
        };
        assert_eq!(switches(&t.desk), 0, "nothing without the first");
        ui.menu_act(&mut t.desk, act(GamesAct::Gives(lap.id, true)), 0.0);
        assert_eq!(switches(&t.desk), 1);
        ui.menu_act(&mut t.desk, act(GamesAct::GivesPc(lap.id, true)), 0.0);
        assert!(pc(&t.desk).gives_pc);
        ui.menu_act(&mut t.lap, act(GamesAct::Page(desk.id)), 0.0);
        let fresh = |ui: &mut ControllerUi, st: &mut AppState| {
            ui.games_at = None;
            ui.refresh_shared_games(st);
        };
        assert!(t.until(|t| t.lap.sharing.copies.has_games(desk.id)));
        fresh(&mut ui, &mut t.lap);
        let pick = find(&ui, "Paper Harbour").unwrap();
        ui.menu_act(&mut t.lap, pick, 0.0);
        assert!(t.until(|t| !t.lap.sharing.copies.look.as_ref().unwrap().looking()));
        fresh(&mut ui, &mut t.lap);
        let says = |ui: &ControllerUi, label: &str| ui.menus.last().unwrap().items.iter().any(|i| i.label == label);
        assert!(says(&ui, "Programs") && says(&ui, "Logins"));
        let copy = find(&ui, "Copy it").unwrap();
        ui.menu_act(&mut t.lap, copy, 0.0);
        assert!(t.until(|t| t.lap.sharing.copies.done.len() == 1));
        fresh(&mut ui, &mut t.lap);
        assert!(matches!(find(&ui, "Play Paper Harbour"), Some(Act::Play(_))));
        assert!(t.lap.launcher.active_games().is_empty());
    }

    /// Beside each name in a word or two, and in full below.
    #[test]
    fn copies_under_way_say_how_they_stand() {
        let mut t = Two::new(GAMES, GAMES);
        let desk = pc(&t.lap);
        crate::sharing_app::copies::pretend(&mut t.lap, desk.id);
        let items = page_items(&mut t.lap, &desk);
        let of = |name: &str| items.iter().find(|i| i.label == name).unwrap();
        // Its programs are asked for, and its saves only then.
        assert!(of("tools/editor").help.as_ref().is_some_and(|h| h == "This starts Paper Maze"));
        assert!(items.iter().any(|i| i.label == "Play Lantern Hill"));
        for (name, short, full) in [
            ("Long Road", "43 %", "Copying, 43 % of 650 MB"),
            ("Made-up Quest", "Waits", "Waits for its turn"),
            ("Cloud Racer", "Paused", "Paused (12 MB of 32 MB are here)"),
            ("Star Garden", "Needs you", "Star Garden (USA).sfc is there already"),
        ] {
            let i = of(name);
            assert_eq!(i.value.as_deref(), Some(short), "{name}");
            assert!(i.help.as_deref().unwrap().starts_with(full), "{name}: {:?}", i.help);
        }
    }
}
