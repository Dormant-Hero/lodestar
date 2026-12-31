//! Settings → Share between PCs → Games on <PC>: what the other PC has, what would come before anything is copied,
//! and the copies under way. The words are `sharing_app/games_page.rs`'s and `copies.rs`'s.

use super::Pal;
use super::add::{Pick, PickKind};
use super::emulation_ui::{ChipTone, card, empty_row, experimental_tag, row, row_separator, tone};
use super::settings::{Tab, page_heading};
use crate::app::AppState;
use crate::db::sharing::PairedPc;
use crate::model::GameId;
use crate::sharing_app::copies::{Done, Found, Plan, Shelf, Stands, Start, end_line, fit_to_show};
use crate::sharing_app::games_page::{
    ADD_MYSELF, COPY_NOTE, Can, FORGET, Help, OnPage, done_line, found_line, help, may_go_elsewhere, needs_line, notes,
    picked_line, programs_line, room_line, stays_lines, steam_note,
};
use crate::sharing_app::in_library::SAVES_TOO;
use egui::{RichText, Ui};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// So many rows are drawn at first, and more with each click.
const ROWS: usize = 100;
/// So many files of a game are listed.
const FILES: usize = 200;

/// The page's own state while it is open.
pub(crate) struct GamesPage {
    pub pc: i64,
    ticked: BTreeSet<GameId>,
    search: String,
    /// Those that are here already are listed too.
    all: bool,
    rows: usize,
    /// Remove was clicked for this copy once: it asks.
    removing: Option<String>,
    /// Another folder is picked: for PC games, or for ROMs.
    pick: Option<(Pick, bool)>,
    asked: bool,
}

impl GamesPage {
    pub fn new(pc: i64) -> GamesPage {
        GamesPage {
            pc,
            ticked: BTreeSet::new(),
            search: String::new(),
            all: false,
            rows: ROWS,
            removing: None,
            pick: None,
            asked: false,
        }
    }
}

/// What a click asked for, done after the page is drawn.
enum Do {
    Look,
    Get,
    Copy,
    SavesToo(bool),
    NotNow,
    /// Another folder, for PC games or for ROMs.
    Folder(bool),
    Play(GameId),
    /// This program starts the game that was copied.
    StartsWith(GameId, PathBuf),
    /// The Windows games that are copied start with this Proton.
    Proton(PathBuf),
    Steam(GameId),
    SteamPage(u32, String),
    Pause(String, bool),
    Again(String, bool),
    Drop(String),
    Forget(String),
    Saves(GameId),
    /// What is done was seen: this game, or all.
    Seen(Option<GameId>),
    SavesSeen,
    FailedSeen,
}

/// True: back to the page it was opened from. The other: another page of Settings is wanted.
pub(super) fn page(ui: &mut Ui, st: &mut AppState, p: &mut GamesPage, pal: &Pal) -> (bool, Option<Tab>) {
    let back = ui.add(egui::Button::new(RichText::new("‹ Share between PCs").color(pal.selection)).frame(false));
    let Some(pc) = st.sharing.pcs.iter().find(|x| x.id == p.pc).cloned() else { return (true, None) };
    let title = page_heading(ui, &format!("Games on {}", pc.name), pal);
    experimental_tag(ui, title.rect, COPY_NOTE, pal);
    say(ui, COPY_NOTE, pal.dim);
    ui.add_space(6.0);
    if !std::mem::replace(&mut p.asked, true) {
        st.look_at_games(p.pc);
    }
    if let Some((dir, for_pc)) = p.pick.as_ref().and_then(|(pick, for_pc)| Some((pick.poll()?, *for_pc))) {
        p.pick = None;
        match dir.first() {
            Some(dir) if for_pc => st.copy_pc_games_into(dir),
            Some(dir) => st.copy_into(dir),
            None => {}
        }
    }
    let mut go = None;
    let mut act = under_way(ui, st, p, &pc, pal);
    if st.sharing.copies.look.as_ref().is_some_and(|l| l.pc == p.pc) {
        act = before(ui, st, p, &pc, pal, &mut go).or(act);
    } else {
        act = list(ui, st, p, &pc, pal).or(act);
    }
    do_it(ui, st, p, act);
    if st.sharing.copies.rows.iter().any(|r| st.sharing.copies.progress(&r.id).is_some()) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    (back.clicked(), go)
}

fn say(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

/// The copies of this PC's games, what is done and what couldn't be begun.
fn under_way(ui: &mut Ui, st: &AppState, p: &mut GamesPage, pc: &PairedPc, pal: &Pal) -> Option<Do> {
    let c = &st.sharing.copies;
    let its = || c.rows.iter().filter(|r| r.about.pc == pc.id);
    let done = || c.done.iter().filter(|d| d.pc == pc.id);
    let failed = || c.failed.iter().filter(|f| f.pc == pc.id);
    let saves = st.saves_line(pc);
    let copies = its().next().is_some() || done().next().is_some() || failed().next().is_some();
    if !copies && saves.is_none() && !c.beginning() {
        return None;
    }
    let mut act = None;
    let warn = tone(ChipTone::Warn, pal);
    card(ui, pal, |ui| {
        if c.beginning() {
            empty_row(ui, "Getting ready…", true, pal);
        }
        for r in its() {
            let asking = p.removing.as_ref() == Some(&r.id);
            let (line, trouble) = st.copy_line(r);
            row(ui, pal, &r.about.name, &[], |ui| {
                if asking {
                    if ui.button("Keep it").clicked() {
                        p.removing = None;
                    }
                    if ui.button("Remove what was copied").clicked() {
                        p.removing = None;
                        act = Some(Do::Drop(r.id.clone()));
                    }
                    return;
                }
                if r.stands == Stands::Goes {
                    return;
                }
                if ui.button("Remove").clicked() {
                    p.removing = Some(r.id.clone());
                }
                match help(r) {
                    Some(Help::Again) if ui.button("Try again").clicked() => {
                        act = Some(Do::Again(r.id.clone(), false));
                    }
                    Some(Help::Fewer) if ui.button("Copy it as it is now").clicked() => {
                        act = Some(Do::Again(r.id.clone(), true));
                    }
                    Some(Help::Forget) => {
                        if ui.button("Forget it").on_hover_text(FORGET).clicked() {
                            act = Some(Do::Forget(r.id.clone()));
                        }
                        if ui.button("Try again").clicked() {
                            act = Some(Do::Again(r.id.clone(), false));
                        }
                    }
                    Some(_) => {}
                    None if ui.button(if r.paused { "Resume" } else { "Pause" }).clicked() => {
                        act = Some(Do::Pause(r.id.clone(), !r.paused));
                    }
                    None => {}
                }
            });
            under(ui, |ui| {
                if let Some((bytes, of)) = c.progress(&r.id) {
                    let part = bytes as f32 / of.max(1) as f32;
                    ui.add(egui::ProgressBar::new(part).desired_height(6.0).fill(pal.accent));
                }
                say(ui, &line, if trouble { warn } else { pal.dim });
            });
            row_separator(ui, pal);
        }
        let clear = || done().filter(|d| !d.start.is_open());
        let many = clear().count() > 1;
        for d in done() {
            row(ui, pal, &format!("{} is copied", d.name), &[(d.main.display().to_string(), pal.dim)], |ui| {
                if d.start.is_open() {
                    if ui.button("I'll add it myself").on_hover_text(ADD_MYSELF).clicked() {
                        act = Some(Do::Seen(Some(d.game)));
                    }
                    return;
                }
                if ui.button("OK").clicked() {
                    act = Some(Do::Seen(Some(d.game)));
                }
                if many && clear().next().is_some_and(|first| first.game == d.game) && ui.button("OK to all").clicked()
                {
                    act = Some(Do::Seen(None));
                }
                if let Start::Here(id) = d.start
                    && st.library.get(id).is_some()
                    && ui.button("Play").clicked()
                {
                    act = Some(Do::Play(id));
                }
                let tip = format!("Get this game's saves from {} too", pc.name);
                if !d.saves && ui.button("Get its saves").on_hover_text(tip).clicked() {
                    act = Some(Do::Saves(d.game));
                }
            });
            act = which_starts(ui, d, pal).or(act.take());
            row_separator(ui, pal);
        }
        if let Some((line, warns)) = &saves {
            row(ui, pal, "Saves", &[], |ui| {
                if st.saves_are_over(pc.id) && ui.button("OK").clicked() {
                    act = Some(Do::SavesSeen);
                }
            });
            under(ui, |ui| say(ui, line, if *warns { warn } else { pal.dim }));
            row_separator(ui, pal);
        }
        for (n, f) in failed().enumerate() {
            row(ui, pal, &f.name, &[], |ui| {
                if n == 0 && ui.button("OK").clicked() {
                    act = Some(Do::FailedSeen);
                }
            });
            under(ui, |ui| say(ui, &end_line(&f.end, &pc.name), warn));
            row_separator(ui, pal);
        }
    });
    ui.add_space(14.0);
    act
}

/// The other PC didn't say what starts this one, or that is no program here.
fn which_starts(ui: &mut Ui, d: &Done, pal: &Pal) -> Option<Do> {
    if !d.start.is_open() {
        return None;
    }
    let mut act = None;
    under(ui, |ui| {
        say(ui, &done_line(d), tone(ChipTone::Warn, pal));
        let Start::Which(programs) = &d.start else {
            if ui.button("Look again").clicked() {
                act = Some(Do::StartsWith(d.game, d.main.clone()));
            }
            return;
        };
        ui.horizontal_wrapped(|ui| {
            for p in programs {
                if ui.button(d.within(p)).clicked() {
                    act = Some(Do::StartsWith(d.game, p.clone()));
                }
            }
        });
    });
    act
}

/// The lines under a row, where a long one wraps.
fn under(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = egui::Margin { left: 14, right: 14, top: 0, bottom: 8 };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
}

/// What would come, before anything is copied.
fn before(ui: &mut Ui, st: &AppState, p: &GamesPage, pc: &PairedPc, pal: &Pal, go: &mut Option<Tab>) -> Option<Do> {
    let look = st.sharing.copies.look.as_ref()?;
    let mut act = None;
    let warn = tone(ChipTone::Warn, pal);
    page_heading(ui, "Copy these?", pal);
    if look.looking() {
        card(ui, pal, |ui| empty_row(ui, &format!("Asking {} which files they have…", pc.name), true, pal));
        ui.add_space(8.0);
        return ui.button("Cancel").clicked().then_some(Do::NotNow);
    }
    let found = || look.plans.iter().filter_map(|x| x.found.as_ref().ok());
    card(ui, pal, |ui| {
        for (n, Plan { game, found }) in look.plans.iter().enumerate() {
            if n > 0 {
                row_separator(ui, pal);
            }
            ui.push_id(("ls_copy_plan", game.told.id), |ui| {
                ui.add_space(8.0);
                under(ui, |ui| {
                    ui.label(RichText::new(&game.told.name).size(14.0).color(pal.text));
                    match found {
                        Ok(f) => {
                            say(ui, &found_line(f, &st.paths.home), pal.dim);
                            if let Some(programs) = programs_line(f, &pc.name) {
                                say(ui, &programs, pal.text);
                            }
                            for (line, warns) in stays_lines(f, &pc.name) {
                                say(ui, &line, if warns { warn } else { pal.dim });
                            }
                            if let Some(needs) = needs_line(f) {
                                ui.horizontal_wrapped(|ui| {
                                    say(ui, &needs, warn);
                                    if !f.pc && ui.link(RichText::new("Set it up").size(12.5)).clicked() {
                                        *go = Some(Tab::Emulation);
                                    }
                                });
                            }
                            files(ui, f, None, pal);
                        }
                        Err(end) => say(ui, &format!("Not copied: {}", end_line(end, &pc.name)), warn),
                    }
                });
            });
        }
    });
    ui.add_space(8.0);
    if found().next().is_some() {
        let saves = st.saves_too().unwrap_or_default();
        notes(look, saves).into_iter().for_each(|(_, n)| say(ui, n, pal.dim));
    }
    if let Some(proton) = look.starts_with() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            say(ui, "Windows games start with", pal.dim);
            egui::ComboBox::from_id_salt("ls_copy_proton").width(220.0).selected_text(&proton.name).show_ui(ui, |ui| {
                for p in &look.protons {
                    let tip = p.path.display().to_string();
                    if ui.selectable_label(p.path == proton.path, &p.name).on_hover_text(tip).clicked() {
                        act = Some(Do::Proton(p.path.clone()));
                    }
                }
            });
        });
        ui.add_space(4.0);
    }
    let (line, full) = room_line(found());
    let any = found().next().is_some();
    if any {
        say(ui, &line, if full { warn } else { pal.text });
        if let Some(mut on) = st.saves_too()
            && ui.checkbox(&mut on, if look.plans.len() > 1 { "Get their saves too" } else { SAVES_TOO }).changed()
        {
            act = Some(Do::SavesToo(on));
        }
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(any && !full && !st.sharing.copies.beginning(), egui::Button::new("Copy")).clicked() {
            act = Some(Do::Copy);
        }
        let (roms, pc_games) = may_go_elsewhere(look);
        for (there, for_pc, both) in
            [(roms, false, "Another folder for ROMs…"), (pc_games, true, "Another folder for PC games…")]
        {
            let label = if roms && pc_games { both } else { "Another folder…" };
            if there && ui.add_enabled(p.pick.is_none(), egui::Button::new(label)).clicked() {
                act = Some(Do::Folder(for_pc));
            }
        }
        if ui.button("Cancel").clicked() {
            act = Some(Do::NotNow);
        }
    });
    act
}

pub(super) fn files(ui: &mut Ui, f: &Found, programs: Option<&str>, pal: &Pal) {
    let title = RichText::new("Show the files").size(12.5).color(pal.dim);
    egui::CollapsingHeader::new(title).id_salt("ls_copy_files").show(ui, |ui| {
        if let Some(line) = programs {
            say(ui, line, pal.text);
        }
        for (path, size) in f.files().take(FILES) {
            let line = format!("{}  ({})", fit_to_show(path), crate::saves::size_label(size));
            say(ui, &line, pal.dim);
        }
        let n = f.files().count();
        if n > FILES {
            say(ui, &format!("…and {} more", n - FILES), pal.dim);
        }
    });
}

/// The other PC's games.
fn list(ui: &mut Ui, st: &mut AppState, p: &mut GamesPage, pc: &PairedPc, pal: &Pal) -> Option<Do> {
    if let Some(why) = st.no_games_line(pc) {
        card(ui, pal, |ui| empty_row(ui, &why, false, pal));
        ui.add_space(8.0);
        return ui.button("Try again").clicked().then_some(Do::Look);
    }
    let Some(games) = st.games_on(pc.id) else {
        // (Not asked, as sharing isn't running: then it is asked once it is.)
        if !matches!(st.sharing.copies.shelves.get(&pc.id), Some(Shelf::Asked(_))) {
            p.asked = false;
        }
        card(ui, pal, |ui| empty_row(ui, &format!("Asking {} which games it has…", pc.name), true, pal));
        return None;
    };
    let mut act = None;
    p.ticked.retain(|id| games.iter().any(|g| g.game.told.id == *id && g.can == Can::Copy));
    let here = games.iter().filter(|g| g.can == Can::Here).count();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut p.search).hint_text("Search").desired_width(200.0));
        if here > 0 {
            ui.checkbox(&mut p.all, format!("Show games I already have ({here})"));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let get = match p.ticked.len() {
                0 => "Copy these".to_string(),
                n => format!("Copy these ({n})"),
            };
            if ui.add_enabled(!p.ticked.is_empty(), egui::Button::new(get)).clicked() {
                act = Some(Do::Get);
            }
        });
    });
    // (Always there: the rows would move away under the pointer at the first tick.)
    if games.iter().any(|g| g.can == Can::Copy) {
        let picked = games.iter().filter(|g| p.ticked.contains(&g.game.told.id));
        say(ui, &picked_line(picked.map(|g| g.game.size)), pal.dim);
    }
    if let Some(line) = st.pc_games_off_line(pc) {
        say(ui, &line, pal.dim);
    }
    ui.add_space(6.0);
    let search = p.search.trim().to_lowercase();
    // (Those that are being copied are listed above.)
    let wanted = |g: &&OnPage| {
        !matches!(g.can, Can::Coming(_))
            && (p.all || g.can != Can::Here)
            && (search.is_empty() || g.game.told.name.to_lowercase().contains(&search))
    };
    let shown: Vec<&OnPage> = games.iter().filter(wanted).collect();
    if shown.iter().any(|g| matches!(g.can, Can::Steam(_) | Can::SteamPage(_))) {
        say(ui, &steam_note(&pc.name), pal.dim);
        ui.add_space(6.0);
    }
    card(ui, pal, |ui| {
        if shown.is_empty() {
            let nothing = match () {
                _ if !search.is_empty() => "No game is called that.",
                _ if games.is_empty() => "It has no games.",
                _ => "Nothing more: its games are here already, or on their way.",
            };
            empty_row(ui, nothing, false, pal);
        }
        for (n, g) in shown.iter().take(p.rows).enumerate() {
            if n > 0 {
                row_separator(ui, pal);
            }
            ui.push_id(("ls_their_game", g.game.told.id), |ui| act = game_row(ui, p, g, pal).or(act.take()));
        }
    });
    if shown.len() > p.rows {
        ui.add_space(6.0);
        if ui.button(format!("Show more ({} left)", shown.len() - p.rows)).clicked() {
            p.rows += ROWS;
        }
    }
    act
}

fn game_row(ui: &mut Ui, p: &mut GamesPage, g: &OnPage, pal: &Pal) -> Option<Do> {
    let (mut act, id) = (None, g.game.told.id);
    let mut sub = vec![(g.line.clone(), pal.dim)];
    if let Can::Not(why) = &g.can {
        sub.push((format!(" · {why}"), pal.dim));
    }
    row(ui, pal, &g.game.told.name, &sub, |ui| match &g.can {
        Can::Copy => {
            let mut on = p.ticked.contains(&id);
            if ui.checkbox(&mut on, "Copy").changed() {
                if on {
                    p.ticked.insert(id)
                } else {
                    p.ticked.remove(&id)
                };
            }
        }
        Can::Steam(here) => {
            if ui.button("Install with Steam").clicked() {
                act = Some(Do::Steam(*here));
            }
        }
        Can::SteamPage(app) => {
            let tip = "Steam shows the game, with Install if your account may play it.";
            if ui.button("Open in Steam").on_hover_text(tip).clicked() {
                act = Some(Do::SteamPage(*app, g.game.told.name.clone()));
            }
        }
        Can::Here => drop(ui.label(RichText::new("On this PC").size(12.5).color(pal.dim))),
        Can::Coming(_) | Can::Not(_) => {}
    });
    act
}

fn do_it(ui: &Ui, st: &mut AppState, p: &mut GamesPage, act: Option<Do>) {
    match act {
        None => {}
        Some(Do::Look) => st.look_at_games(p.pc),
        Some(Do::Get) => {
            let games = st.games_on(p.pc).unwrap_or_default();
            let picked = games.iter().filter(|g| p.ticked.contains(&g.game.told.id));
            let picked = picked.map(|g| g.game.clone()).collect();
            st.look_into(p.pc, picked);
        }
        Some(Do::Copy) => {
            if st.answer_copy(true) {
                p.ticked.clear();
            }
        }
        Some(Do::SavesToo(on)) => st.copy_with_saves(on),
        Some(Do::NotNow) => st.sharing.copies.look = None,
        Some(Do::Folder(for_pc)) => {
            p.pick = Some((Pick::start(ui.ctx(), PickKind::Folder, "Folder for these games", None), for_pc));
        }
        Some(Do::Play(id)) => st.launch(id),
        Some(Do::StartsWith(game, program)) => st.copied_starts_with(p.pc, game, &program),
        Some(Do::Proton(path)) => st.copy_with_proton(path),
        Some(Do::Steam(id)) => st.install_game(id),
        Some(Do::SteamPage(app, name)) => st.open_in_steam(app, &name),
        Some(Do::Pause(id, paused)) => st.pause_copy(&id, paused),
        Some(Do::Again(id, fewer)) => st.copy_again(&id, fewer),
        Some(Do::Drop(id)) => st.drop_copy(&id),
        Some(Do::Forget(id)) => st.forget_copy(&id),
        Some(Do::Saves(game)) => st.saves_of_copied(p.pc, game),
        Some(Do::Seen(game)) => st.copied_seen(p.pc, game),
        Some(Do::SavesSeen) => st.saves_seen(p.pc),
        Some(Do::FailedSeen) => st.sharing.copies.failed.retain(|f| f.pc != p.pc),
    }
}
