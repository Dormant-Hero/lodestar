//! The Save backups page (menu → Save backups, Settings → Save backups' "Backups use …" row, the
//! "Back up all" toast's Show): every game with backups, newest first, with search; a game's
//! backups and what each holds (its folders and files, from the backup's own index: nothing is
//! unpacked, no save file opened); Restore saves (the newest backup, one question), Restore… on
//! any backup, and "Restore latest" for several games at once. Then what the last "Back up all"
//! did, and the games it leaves out with why. Shown in place of the games, like Statistics; Esc
//! or "Back to games" closes it.

use super::dialogs::{Buttons, footer, modal_esc_only, title};
use super::emulation_ui::{ChipTone, card, empty_row, experimental_tag, group_title, row_separator, tone};
use super::settings::Tab;
use super::{Action, DesktopUi, Pal};
use crate::app::AppState;
use crate::images::ImgSize;
use crate::model::GameId;
use crate::saves::contents::{Holds, files_label};
use crate::saves::store::{Backup, when_in_text, when_label};
use crate::saves::{short_path, size_label};
use crate::saves_app::cards::{Pick, Question};
use crate::saves_app::{BackedUp, LeftOut, Went, cards};
use crate::ui::widgets::{mix, name_tint, paint_cover, truncated, with_alpha};
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

/// The page's state.
#[derive(Default)]
pub(crate) struct BackupsPage {
    search: String,
    /// The game shown on the right (`GameRef::key`).
    sel: Option<String>,
    /// Ticked for "Restore latest for these".
    checked: BTreeSet<String>,
    /// Backups whose contents are shown, and the newest ones closed by hand (open at first).
    open: HashSet<PathBuf>,
    closed: HashSet<PathBuf>,
    /// The question open: nothing is restored until it is answered.
    ask: Option<Ask>,
    /// The game is picked these backups are restored to: their key, what is searched for.
    give: Option<(String, String)>,
    /// Testing hook (`LODESTAR_DESKTOP_OPEN=save-backups-page[-<what>]`): pick the first game,
    /// tick the first games, or ask.
    debug: Option<String>,
}

impl BackupsPage {
    /// Esc: closes the question if one is open (true), else the page closes.
    pub(crate) fn close_question(&mut self) -> bool {
        self.ask.take().is_some() || self.give.take().is_some()
    }

    pub(super) fn of(key: String) -> BackupsPage {
        BackupsPage { sel: Some(key), ..Default::default() }
    }

    pub(crate) fn debug(rest: &str) -> BackupsPage {
        BackupsPage { debug: Some(rest.trim_start_matches('-').to_string()), ..Default::default() }
    }
}

/// A restore the page asks about first.
#[derive(Clone)]
enum Ask {
    /// One backup of one game, or of a memory card: then what of it was picked.
    One { id: GameId, name: String, backup: Box<Backup>, pick: Option<Pick> },
    /// Each of these games' newest backup.
    Many { ids: Vec<GameId>, names: Vec<String> },
}

impl Ask {
    fn one(id: GameId, name: &str, backup: &Backup) -> Ask {
        Ask::One { id, name: name.into(), backup: Box::new(backup.clone()), pick: None }
    }
}

/// Something clicked on the page (applied after drawing).
enum Click {
    Close,
    BackUpAll,
    OpenFolder,
    Settings,
    /// One of the ways on when the backup folder isn't there.
    Away(Action),
    /// A memory card's Back up now, or one of its choices.
    Do(Action),
    Select(String),
    Tick(String, bool),
    /// Tick these too (their keys).
    TickAll(Vec<String>),
    TickNone,
    Ask(Ask),
    Restore(Ask),
    /// Show or hide what a backup holds.
    Contents(PathBuf, bool),
    /// Pick the game these backups are restored to (their key).
    Give(String),
    /// They aren't of the game they were given to.
    TakeBack(String),
    /// Whether these backups are the game's that has their Lutris number now: it, their id, yes or no.
    Number(GameId, String, bool),
    /// A left-out game: its Save backups dialog (where its folder can be added).
    Game(GameId),
}

impl DesktopUi {
    pub(super) fn open_backups_page(&mut self, st: &mut AppState, page: BackupsPage) {
        self.stats = None;
        self.card = None;
        st.open_backups_page();
        self.backups = Some(page);
    }

    pub(super) fn backups_page(&mut self, ui: &mut Ui, st: &mut AppState) {
        let pal = self.pal;
        let bold = self.fonts.bold.clone();
        let (entries, cards) = st.games_and_cards();
        let Some(page) = self.backups.as_mut() else { return };
        debug_hook(page, &entries, &cards, st);
        if page.sel.as_ref().is_none_or(|k| !entries.iter().chain(&cards).any(|e| &e.key == k)) {
            page.sel = entries.first().or(cards.first()).map(|e| e.key.clone());
        }
        let mut click: Option<Click> = None;
        let busy = st.saves.progress.is_some() || st.saves.restoring.is_some() || batch_running(st);
        egui::ScrollArea::vertical().id_salt("ls_backups_scroll").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 18)).show(ui, |ui| {
                let w = ui.available_width();
                header(ui, st, &cards::count_listed(&entries, &cards), busy, &bold, &pal, &mut click);
                ui.add_space(10.0);
                last_all(ui, st, &pal, &mut click);
                super::move_backups::line(ui, st, &pal);
                batch_result(ui, st, &pal);
                if let Some(line) = st.backup_folder_away(None) {
                    card(ui, &pal, |ui| {
                        empty_row(ui, &format!("{line}. {}", crate::saves::away::CONNECT), false, &pal);
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            let clicked = super::details::saves::folder_away_buttons(ui);
                            click = clicked.map(Click::Away).or(click.take());
                        });
                        ui.add_space(8.0);
                    });
                } else if entries.is_empty() && cards.is_empty() {
                    card(ui, &pal, |ui| {
                        empty_row(ui, "No backups yet. \"Back up all saves now\" makes the first ones.", false, &pal)
                    });
                } else {
                    search_and_ticks(ui, page, &entries, st, busy, &pal, &mut click);
                    ui.add_space(8.0);
                    let shown: Vec<&BackedUp> = entries.iter().filter(|e| matches(e, &page.search)).collect();
                    let two = w >= 900.0;
                    let shown_cards: Vec<&BackedUp> = cards.iter().filter(|e| matches(e, &page.search)).collect();
                    let shown_cards = shown_cards.as_slice();
                    let sel = shown.iter().chain(shown_cards).find(|e| Some(&e.key) == page.sel.as_ref()).copied();
                    if two {
                        ui.horizontal_top(|ui| {
                            let lw = (w * 0.42).clamp(340.0, 520.0);
                            // Its own top-down column (the row around it lays out sideways).
                            ui.vertical(|ui| {
                                ui.set_width(lw);
                                memory_cards(ui, st, page, shown_cards, busy, &pal, &mut click);
                                list(ui, st, page, &shown, busy, &pal, &mut click);
                            });
                            ui.add_space(16.0);
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                if let Some(e) = sel {
                                    game_panel(ui, st, page, e, busy, &bold, &pal, &mut click);
                                }
                            });
                        });
                    } else {
                        memory_cards(ui, st, page, shown_cards, busy, &pal, &mut click);
                        list(ui, st, page, &shown, busy, &pal, &mut click);
                        if let Some(e) = sel {
                            ui.add_space(14.0);
                            game_panel(ui, st, page, e, busy, &bold, &pal, &mut click);
                        }
                    }
                }
                left_out(ui, st, &pal, &mut click);
            });
        });
        // The game to restore to, over the page.
        if let Some((key, mut search)) = page.give.clone() {
            match pick_game(ui.ctx(), st, &key, &mut search, &pal, &bold) {
                Some(Picked::Game(ask)) => {
                    page.give = None;
                    page.ask = Some(ask);
                }
                Some(Picked::None) => page.give = None,
                None => page.give = Some((key, search)),
            }
        }
        // The question, over the page.
        if let Some(mut a) = page.ask.clone() {
            let blocked = match &a {
                Ask::One { id, .. } => st.restore_waits(*id).then_some("Close the game first"),
                Ask::Many { .. } => None,
            };
            let (notes, cloud) = match &a {
                Ask::One { id, backup, .. } => {
                    st.count_newer(*id, &backup.path);
                    let notes = [
                        st.given_note(*id, &backup.path),
                        st.accounts_note(*id, &backup.path),
                        st.offers_note(*id, &backup.path),
                        st.left_note(*id, &backup.path),
                        st.emulated_note(*id, &backup.path).filter(|_| !cards::is_card_id(*id)),
                        st.newer_note(*id, &backup.path),
                        st.fuller_backup_note(*id, &backup.path),
                    ];
                    (notes.into_iter().flatten().collect::<Vec<_>>(), st.restore_cloud_note(&[*id]))
                }
                Ask::Many { ids, .. } => {
                    let all = st.latest_notes(ids);
                    (all.notes.clone(), all.cloud.clone())
                }
            };
            let blocked = blocked.or(st.restore_looks().then_some(super::saves_ui::LOOKING));
            let answer = ask(ui.ctx(), st, &mut a, (cloud.as_deref(), &notes), blocked, &pal, &bold);
            if answer == Some(false) {
                st.saves.newer = None;
                st.forget_offers();
            }
            match answer {
                Some(true) => {
                    page.ask = None;
                    click = Some(Click::Restore(a));
                }
                Some(false) => page.ask = None,
                None => page.ask = Some(a),
            }
        }
        if let Some(c) = click {
            self.backups_click(st, c);
        }
    }

    fn backups_click(&mut self, st: &mut AppState, c: Click) {
        let Some(page) = self.backups.as_mut() else { return };
        match c {
            Click::Close => self.backups = None,
            Click::BackUpAll => st.back_up_all_saves(),
            Click::OpenFolder => st.open_saves_folder(None),
            Click::Away(a) | Click::Do(a) => self.push(a),
            Click::Settings => {
                self.backups = None;
                self.push(Action::Settings(Tab::SaveBackups));
            }
            Click::Select(k) => page.sel = Some(k),
            Click::Tick(k, on) => {
                if on {
                    page.checked.insert(k);
                } else {
                    page.checked.remove(&k);
                }
            }
            Click::TickAll(keys) => page.checked.extend(keys),
            Click::TickNone => page.checked.clear(),
            Click::Ask(a) => page.ask = Some(a),
            Click::Restore(Ask::One { id, backup, pick, .. }) => {
                // The game is shown: how its restore goes is said there, and stays.
                st.restore_part(id, backup.path.clone(), &pick.unwrap_or(Pick::Whole));
                // (A backup of a game not in the library is this one's now.)
                let its = st.backed_up_games().into_iter().find(|e| e.id == Some(id));
                page.sel = its.map(|e| e.key).or(page.sel.take());
            }
            Click::Give(key) => page.give = Some((key, String::new())),
            Click::TakeBack(key) => st.take_back(&key),
            Click::Number(id, of, same) => {
                // The game they turn out to be of stays shown.
                let shown = |page: &BackupsPage, st: &AppState| {
                    let e = st.backed_up_games().into_iter().find(|e| Some(&e.key) == page.sel.as_ref());
                    e.and_then(|e| Some(e.backups.first()?.path.clone()))
                };
                let first = shown(page, st);
                st.answer_number(id, &of, same);
                let its = |e: &BackedUp| e.backups.iter().any(|b| Some(&b.path) == first.as_ref());
                page.sel = st.backed_up_games().into_iter().find(its).map(|e| e.key).or(page.sel.take());
            }
            Click::Restore(Ask::Many { ids, .. }) => {
                page.checked.clear();
                st.restore_latest(&ids);
            }
            Click::Contents(p, show) => {
                if show {
                    page.closed.remove(&p);
                    page.open.insert(p);
                } else {
                    page.open.remove(&p);
                    page.closed.insert(p);
                }
            }
            Click::Game(id) => self.dlg.saves = super::saves_ui::SavesDlg::open(st, id),
        }
    }
}

fn matches(e: &BackedUp, search: &str) -> bool {
    let s = search.trim().to_lowercase();
    s.is_empty() || e.name.to_lowercase().contains(&s)
}

fn batch_running(st: &AppState) -> bool {
    st.saves.batch.as_ref().is_some_and(|b| !b.queue.is_empty())
}

fn backups_word(n: usize) -> String {
    if n == 1 { "1 backup".to_string() } else { format!("{n} backups") }
}

fn games_word(n: usize) -> String {
    if n == 1 { "1 game".to_string() } else { format!("{n} games") }
}

/// The testing hook: `game` picks the first game, `card` the first memory card, `ticked` ticks the first three, `ask` asks
/// about the first game's newest backup, `many` about the ticked games, `remove` asks to remove the newest,
/// `move` chooses another backup folder.
fn debug_hook(page: &mut BackupsPage, entries: &[BackedUp], cards: &[BackedUp], st: &mut AppState) {
    let Some(what) = page.debug.clone() else { return };
    let has = |w: &str| what.split('-').any(|x| x == w);
    let entries = if has("card") { cards } else { entries };
    if entries.is_empty() || st.saves.totals.is_none() {
        return;
    }
    page.debug = None;
    if has("card") {
        page.sel = Some(entries[0].key.clone());
    }
    if has("second") && entries.len() > 1 {
        page.sel = Some(entries[1].key.clone());
    }
    if has("ticked") || has("many") {
        page.checked = entries.iter().filter(|e| e.tickable()).take(3).map(|e| e.key.clone()).collect();
    }
    if has("ask")
        && let Some(e) = entries.iter().find(|e| Some(&e.key) == page.sel.as_ref()).or(entries.first())
        && let (Some(id), Some(b)) = (e.id, e.latest())
    {
        page.ask = Some(Ask::one(id, &e.name, b));
    }
    if has("remove")
        && let Some(e) = entries.iter().find(|e| Some(&e.key) == page.sel.as_ref()).or(entries.first())
        && let Some(b) = e.backups.first()
    {
        st.ask_remove(&b.path);
    }
    if has("move") {
        st.choose_backup_folder(&st.paths.home.join("Other backups"));
    }
    if has("many") {
        let picked: Vec<&BackedUp> = entries.iter().filter(|e| page.checked.contains(&e.key)).collect();
        page.ask = Some(Ask::Many {
            ids: picked.iter().filter_map(|e| e.id).collect(),
            names: picked.iter().map(|e| e.name.clone()).collect(),
        });
    }
}

/// Title, what the backups use, and the page's buttons.
fn header(
    ui: &mut Ui,
    st: &AppState,
    count: &str,
    busy: bool,
    bold: &egui::FontFamily,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    ui.horizontal(|ui| {
        let title = ui.label(RichText::new("Save backups").family(bold.clone()).size(24.0).strong().color(pal.text));
        let tag = experimental_tag(ui, title.rect, crate::saves::EXPERIMENTAL_NOTE, pal);
        ui.advance_cursor_after_rect(tag);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(RichText::new("Back to games").size(13.5))).on_hover_text("Esc").clicked() {
                *click = Some(Click::Close);
            }
            ui.menu_button(RichText::new("More").size(13.5), |ui| {
                if ui.button("Open folder").on_hover_text("The backup folder, in the file manager").clicked() {
                    *click = Some(Click::OpenFolder);
                }
                if ui
                    .button("Settings…")
                    .on_hover_text("When games are backed up, where to, and how many stay")
                    .clicked()
                {
                    *click = Some(Click::Settings);
                }
            });
            let label = match &st.saves.progress {
                Some((done, of, _)) if *of > 0 => format!("Backing up… {} of {of}", (done + 1).min(*of)),
                _ => "Back up all saves now".to_string(),
            };
            // Switched off (in Settings, with the page open): the way to switch them on.
            if !st.config.save_backups.enabled {
                if ui.add(egui::Button::new(RichText::new("Save backups are off: Settings…").size(13.5))).clicked() {
                    *click = Some(Click::Settings);
                }
                return;
            }
            let b = egui::Button::new(RichText::new(label).size(13.5).color(pal.accent_text).strong()).fill(pal.accent);
            if ui.add_enabled(!busy, b).clicked() {
                *click = Some(Click::BackUpAll);
            }
        });
    });
    ui.add_space(4.0);
    let line = match st.saves.totals.as_ref() {
        None => "Reading the backup folder…".to_string(),
        Some(t) if t.away.is_some() => "Your backups can't be read now".to_string(),
        Some(t) => format!(
            "{} of {} · {} · {}",
            backups_word(t.backups),
            count,
            size_label(t.bytes),
            short_path(&st.config.save_backups.folder(&st.paths), &st.paths.home)
        ),
    };
    ui.label(RichText::new(line).size(13.0).color(pal.dim));
}

/// What the last "Back up all" did, game by game (this session).
fn last_all(ui: &mut Ui, st: &AppState, pal: &Pal, click: &mut Option<Click>) {
    let Some(l) = st.saves.last_all.as_ref() else { return };
    group_title(ui, &format!("LAST \"BACK UP ALL\" · {}", when_label(l.when).to_uppercase()), pal);
    ui.add_space(4.0);
    card(ui, pal, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            let names = |v: Vec<&str>| v.join(", ");
            let line = |ui: &mut Ui, head: String, colour: Color32, text: String| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(head).size(13.0).strong().color(colour));
                    ui.label(RichText::new(text).size(13.0).color(pal.text));
                });
            };
            if l.made.is_empty() {
                line(ui, "No new backups.".into(), pal.dim, String::new());
            } else {
                let bytes: u64 = l.made.iter().map(|(_, _, b)| b).sum();
                line(
                    ui,
                    format!("New backups ({}, {}):", l.made.len(), size_label(bytes)),
                    tone(ChipTone::Good, pal),
                    names(l.made.iter().map(|(_, n, _)| n.as_str()).collect()),
                );
            }
            if !l.same.is_empty() {
                line(
                    ui,
                    format!("Unchanged since their last backup ({}):", l.same.len()),
                    pal.dim,
                    names(l.same.iter().map(|(_, n)| n.as_str()).collect()),
                );
            }
            if !l.failed.is_empty() {
                let text: Vec<String> = l.failed.iter().map(|(_, n, why)| format!("{n} ({why})")).collect();
                line(ui, format!("Couldn't be backed up ({}):", l.failed.len()), pal.danger, text.join("; "));
            }
            for (_, name, note) in &l.unread {
                line(ui, format!("{name}:"), tone(ChipTone::Warn, pal), note.clone());
            }
            if !l.left.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Left out: {}, listed below with why.", games_word(l.left.len())))
                            .size(13.0)
                            .color(pal.dim),
                    );
                    if ui.link(RichText::new("Settings…").size(13.0)).clicked() {
                        *click = Some(Click::Settings);
                    }
                });
            }
        });
    });
}

/// "Restore latest for these": how each game went, while it runs and after.
fn batch_result(ui: &mut Ui, st: &AppState, pal: &Pal) {
    let Some(b) = st.saves.batch.as_ref() else { return };
    group_title(ui, "RESTORE LATEST", pal);
    ui.add_space(4.0);
    card(ui, pal, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            if let Some(text) = b.running_line() {
                ui.horizontal(|ui| {
                    crate::ui::widgets::lazy_spinner(ui, 13.0, pal.dim);
                    ui.label(RichText::new(text).size(13.0).color(pal.dim));
                });
            }
            // Of many games they scroll here, so the list below stays in sight.
            egui::ScrollArea::vertical().id_salt("ls_backups_went").max_height(240.0).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    let mut start = b.start_first();
                    for (w, text, more) in b.others() {
                        // (After those that weren't restored, however many it names.)
                        if !matches!(w, Went::Not(_)) {
                            start_first(ui, start.take(), pal);
                        }
                        let colour = match w {
                            Went::Restored { .. } => tone(ChipTone::Good, pal),
                            Went::Same { .. } => pal.dim,
                            Went::Not(_) | Went::StartFirst(_) => pal.danger,
                        };
                        let r = ui.add(egui::Label::new(RichText::new(text).size(13.0).color(colour)).wrap());
                        if let Some(more) = more {
                            r.on_hover_text(more);
                        }
                    }
                    start_first(ui, start, pal);
                },
            );
        });
    });
    ui.add_space(6.0);
}

/// The games to start once, and on hover why each.
fn start_first(ui: &mut Ui, it: Option<(String, String)>, pal: &Pal) {
    let Some((line, why)) = it else { return };
    let text = RichText::new(line).size(13.0).color(tone(ChipTone::Warn, pal));
    ui.add(egui::Label::new(text).wrap()).on_hover_text(why);
}

/// The search field, "Tick all" (the games the search shows), and once games are ticked, "Restore
/// latest for these".
fn search_and_ticks(
    ui: &mut Ui,
    page: &mut BackupsPage,
    entries: &[BackedUp],
    st: &AppState,
    busy: bool,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    ui.add_space(12.0);
    // (In a narrow window its buttons go on to the next line.)
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut page.search)
                .hint_text("Search games with backups")
                .desired_width(280.0)
                .id_salt("ls_backups_search"),
        );
        // Always at this place, so a second click on it never lands on "Restore latest for these".
        let left: Vec<&BackedUp> = entries
            .iter()
            .filter(|e| e.tickable() && matches(e, &page.search) && !page.checked.contains(&e.key))
            .collect();
        let all = ui
            .add_enabled(!left.is_empty(), egui::Button::new("Tick all"))
            .on_hover_text("Ticks the games below that can be restored. Nothing is restored yet.")
            .on_disabled_hover_text("No more games below to tick");
        if all.clicked() {
            *click = Some(Click::TickAll(left.iter().map(|e| e.key.clone()).collect()));
        }
        let ticked: Vec<&BackedUp> = entries.iter().filter(|e| e.tickable() && page.checked.contains(&e.key)).collect();
        if ticked.is_empty() {
            ui.label(
                RichText::new("Tick games to restore the latest saves of several at once (after a reinstall).")
                    .size(12.5)
                    .color(pal.dim),
            );
            return;
        }
        let ids: Vec<GameId> = ticked.iter().filter_map(|e| e.id).collect();
        let text = format!("Restore latest for these ({})", ids.len());
        let b = egui::Button::new(RichText::new(text).color(pal.accent_text).strong()).fill(pal.accent);
        // While any game runs nothing is restored: said, rather than asked and refused.
        let blocked = !st.launcher.active_games().is_empty();
        let r = ui.add_enabled(!busy && !blocked && !ids.is_empty(), b).on_disabled_hover_text(if busy {
            "Wait for the backup or restore running"
        } else {
            "Close the running game first"
        });
        if r.clicked() {
            *click = Some(Click::Ask(Ask::Many { ids, names: ticked.iter().map(|e| e.name.clone()).collect() }));
        }
        if ui.button("Untick all").clicked() {
            *click = Some(Click::TickNone);
        }
        let hidden = ticked.iter().filter(|e| !matches(e, &page.search)).count();
        if hidden > 0 {
            let text = format!("{hidden} of them not shown by this search");
            ui.label(RichText::new(text).size(12.5).color(pal.dim));
        }
        if blocked {
            let text = "A game is running: nothing is restored until it closes.";
            ui.label(RichText::new(text).size(12.5).color(tone(ChipTone::Warn, pal)));
        }
    });
}

/// The memory cards, over the games: what is on each, its newest backup.
fn memory_cards(
    ui: &mut Ui,
    st: &mut AppState,
    page: &BackupsPage,
    shown: &[&BackedUp],
    busy: bool,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    if shown.is_empty() {
        return;
    }
    group_title(ui, "MEMORY CARDS", pal);
    ui.add_space(2.0);
    ui.add(egui::Label::new(RichText::new(cards::ABOUT).size(12.5).color(pal.dim)).wrap());
    ui.add_space(4.0);
    card(ui, pal, |ui| {
        for (i, e) in shown.iter().enumerate() {
            if i > 0 {
                row_separator(ui, pal);
            }
            game_row(ui, st, page, e, busy, pal, click);
        }
    });
    ui.add_space(8.0);
    group_title(ui, "GAMES", pal);
    ui.add_space(4.0);
}

/// The games with backups, newest first: tick, cover, name, newest backup, count and size. Picking one shows it, with
/// its Restore saves; Restore latest is in the row's right-click menu too.
fn list(
    ui: &mut Ui,
    st: &mut AppState,
    page: &BackupsPage,
    shown: &[&BackedUp],
    busy: bool,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    if shown.is_empty() {
        let none =
            if page.search.trim().is_empty() { "No backups of games yet." } else { "No game with backups matches." };
        card(ui, pal, |ui| empty_row(ui, none, false, pal));
        return;
    }
    // Games no longer in the library apart, so their backups aren't lost among the others.
    let (mine, gone): (Vec<&BackedUp>, Vec<&BackedUp>) = shown.iter().partition(|e| e.id.is_some());
    let rows = |ui: &mut Ui, st: &mut AppState, v: &[&BackedUp], click: &mut Option<Click>| {
        card(ui, pal, |ui| {
            for (i, e) in v.iter().enumerate() {
                if i > 0 {
                    row_separator(ui, pal);
                }
                game_row(ui, st, page, e, busy, pal, click);
            }
        });
    };
    if !mine.is_empty() {
        rows(ui, st, &mine, click);
    }
    if !gone.is_empty() {
        ui.add_space(14.0);
        // Those a game is still asked about may be of one that is in the library.
        let (asked, title) = match gone.iter().filter(|e| st.asked_about(&e.key).is_some()).count() {
            0 => (false, "BACKUPS FOR GAMES NOT IN YOUR LIBRARY"),
            n if n == gone.len() => (true, "WHOSE BACKUPS ARE THESE?"),
            _ => (true, "OTHER BACKUPS"),
        };
        group_title(ui, title, pal);
        ui.add_space(2.0);
        let text = if asked {
            "Kept for you. Pick one to see what Lodestar needs to know about it."
        } else {
            "Kept for you. Add the game to your library again and its backups are found by its name."
        };
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(pal.dim)).wrap());
        ui.add_space(4.0);
        rows(ui, st, &gone, click);
    }
}

fn game_row(
    ui: &mut Ui,
    st: &mut AppState,
    page: &BackupsPage,
    e: &BackedUp,
    busy: bool,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    let w = ui.available_width();
    let h = 56.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let sel = page.sel.as_ref() == Some(&e.key);
    if !ui.is_rect_visible(rect) {
        return;
    }
    if sel {
        ui.painter().rect_filled(rect.shrink2(vec2(4.0, 2.0)), 6.0, with_alpha(pal.accent, 40));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(4.0, 2.0)), 6.0, pal.hover);
    }
    // (Reached with Tab: Enter shows it, with its Restore saves.)
    if resp.has_focus() {
        let line = egui::Stroke::new(1.5, pal.accent);
        ui.painter().rect_stroke(rect.shrink2(vec2(4.0, 2.0)), 6.0, line, egui::StrokeKind::Inside);
    }
    // The tick box.
    let tick = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(20.0, 20.0));
    let mut on = page.checked.contains(&e.key);
    if e.tickable() {
        let r = ui.put(tick, egui::Checkbox::without_text(&mut on)).on_hover_text("Tick to restore several at once");
        if r.changed() {
            *click = Some(Click::Tick(e.key.clone(), on));
        }
    }
    let p = ui.painter();
    let cover = Rect::from_min_size(pos2(rect.left() + 42.0, rect.top() + 6.0), vec2(33.0, h - 12.0));
    let cover_art = e.id.and_then(|id| st.library.get(id)).and_then(|g| g.art.cover.clone());
    match cover_art.as_ref().and_then(|c| st.images.get(c, ImgSize::Icon)) {
        // (A memory card has no cover.)
        _ if e.is_card() => {}
        Some(t) => paint_cover(p, cover, &t, 3, Color32::WHITE, vec2(0.5, 0.25)),
        None => {
            p.rect_filled(cover, 3.0, name_tint(&e.name, pal.surface_alt));
        }
    }
    let x = if e.is_card() { rect.left() + 16.0 } else { cover.right() + 12.0 };
    let text_w = rect.right() - x - 12.0;
    let fg = if sel { pal.text } else { mix(pal.text, pal.dim, 0.1) };
    let ng = truncated(p, &e.name, egui::FontId::proportional(14.0), fg, text_w);
    p.galley(pos2(x, rect.top() + 9.0), ng, fg);
    let sub = format!("{} · {} · {}", when_label(e.newest), backups_word(e.backups.len()), size_label(e.bytes));
    let sub = if e.only_settings() { format!("Only its settings, not its saves · {sub}") } else { sub };
    let sub = if e.backups.is_empty() { "Not backed up yet".to_string() } else { sub };
    let on_it = e.id.and_then(|id| st.card_games(id, false));
    let sub = on_it.map_or(sub.clone(), |on| format!("{sub} · {on}"));
    let sg = truncated(p, &sub, egui::FontId::proportional(12.0), pal.dim, text_w);
    p.galley(pos2(x, rect.top() + 31.0), sg, pal.dim);
    // Restore latest.
    if let (Some(id), Some(b)) = (e.id, e.latest()) {
        let blocked = st.restore_waits(id);
        resp.context_menu(|ui| {
            let r = ui
                .add_enabled(!blocked && !busy, egui::Button::new("Restore latest"))
                .on_hover_text(format!("Restore the backup from {}", when_in_text(b.created)))
                .on_disabled_hover_text("Saves are never restored while a game runs, or during another restore");
            if r.clicked() {
                *click = Some(Click::Ask(Ask::one(id, &e.name, b)));
            }
        });
    }
    // (The tick box moved where the next row goes: up into this one.)
    ui.advance_cursor_after_rect(rect);
    if resp.clicked() {
        *click = Some(Click::Select(e.key.clone()));
    }
}

/// The picked game: Restore saves (its newest backup), then each backup with what it holds and
/// Restore….
#[allow(clippy::too_many_arguments)]
fn game_panel(
    ui: &mut Ui,
    st: &mut AppState,
    page: &BackupsPage,
    e: &BackedUp,
    busy: bool,
    bold: &egui::FontFamily,
    pal: &Pal,
    click: &mut Option<Click>,
) {
    ui.label(RichText::new(&e.name).family(bold.clone()).size(18.0).strong().color(pal.text));
    ui.add_space(6.0);
    let blocked = e.id.is_some_and(|id| st.restore_waits(id));
    if e.is_card() {
        card_about(ui, st, e, busy, pal, click);
    }
    match (e.id, e.latest()) {
        (Some(id), Some(b)) => {
            ui.horizontal(|ui| {
                let btn =
                    egui::Button::new(RichText::new(restore_label(e, b)).size(14.0).color(pal.accent_text).strong())
                        .fill(pal.accent)
                        .min_size(vec2(130.0, 32.0));
                if ui.add_enabled(!blocked && !busy, btn).clicked() {
                    *click = Some(Click::Ask(Ask::one(id, &e.name, b)));
                }
                ui.label(RichText::new(format!("from {}", when_in_text(b.created))).size(13.0).color(pal.dim));
            });
            if blocked {
                ui.label(
                    RichText::new("Close the game first: saves are never restored while a game runs.")
                        .size(12.5)
                        .color(tone(ChipTone::Warn, pal)),
                );
            }
        }
        (None, _) if let Some(ask) = st.asked_about(&e.key) => {
            ui.add(egui::Label::new(RichText::new(ask.text()).size(13.0).color(pal.text)).wrap());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (label, same) in ask.answers() {
                    if ui.add_enabled(!busy, egui::Button::new(label).min_size(vec2(0.0, 30.0))).clicked() {
                        *click = Some(Click::Number(ask.id, ask.of.clone(), same));
                    }
                }
            });
        }
        (None, _) => {
            let can = !st.give_targets(&e.key).is_empty();
            let more = if can { " If you have it under another name, restore its saves to that game." } else { "" };
            let line =
                if e.is_card() { cards::not_here(e, can) } else { format!("This game isn't in your library.{more}") };
            let text = RichText::new(line).size(12.5).color(pal.dim);
            ui.add(egui::Label::new(text).wrap());
            if can {
                ui.add_space(4.0);
                let label = if e.is_card() { "Restore to another card…" } else { "Restore to a game…" };
                if ui.add_enabled(!busy, egui::Button::new(label).min_size(vec2(130.0, 30.0))).clicked() {
                    *click = Some(Click::Give(e.key.clone()));
                }
            }
        }
        _ => {}
    }
    if e.only_settings() {
        let text = format!("{} Its backups don't have them either.", crate::saves::ONLY_SETTINGS);
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(tone(ChipTone::Warn, pal))).wrap());
    }
    // How the last restore of this game went.
    if let Some(id) = e.id {
        if st.saves.restoring == Some(id) {
            ui.horizontal(|ui| {
                crate::ui::widgets::lazy_spinner(ui, 14.0, pal.dim);
                ui.label(RichText::new("Restoring…").size(12.5).color(pal.dim));
            });
        } else if let Some((_, r)) = st.saves.restored.as_ref().filter(|(r, _)| *r == id) {
            let (text, colour) = match r {
                Ok(t) => (t, tone(ChipTone::Good, pal)),
                Err(t) => (t, pal.danger),
            };
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(colour)).wrap());
        }
    }
    // Backups of another game the player restored to this one.
    for (key, from) in e.id.map(|id| st.given_to(id)).unwrap_or_default() {
        let (label, more) = crate::saves_app::not_its(e.id.unwrap_or_default());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(crate::saves_app::given_line(&from)).size(12.5).color(pal.dim));
            let undo = ui.add_enabled(!busy, egui::Button::new(RichText::new(label).size(12.5)));
            if undo.on_hover_text(more).clicked() {
                *click = Some(Click::TakeBack(key));
            }
        });
    }
    group_title(ui, "BACKUPS", pal);
    ui.add_space(4.0);
    if e.backups.is_empty() {
        card(ui, pal, |ui| empty_row(ui, "No backups yet. \"Back up now\" makes the first one.", false, pal));
    }
    // The newest shows what it holds at first.
    let open = |i: usize, b: &Backup| page.open.contains(&b.path) || (i == 0 && !page.closed.contains(&b.path));
    for (i, b) in e.backups.iter().enumerate() {
        if open(i, b) {
            st.backup_contents(&b.path);
        }
    }
    match backup_list(ui, &st.saves.contents, &st.paths.home, &e.backups, open, e.id.is_some(), blocked || busy, pal) {
        Some(BackupClick::Contents(p, show)) => *click = Some(Click::Contents(p, show)),
        Some(BackupClick::Remove(p)) => st.ask_remove(&p),
        Some(BackupClick::Restore(backup)) => {
            if let Some(id) = e.id {
                *click = Some(Click::Ask(Ask::one(id, &e.name, &backup)));
            }
        }
        None => {}
    }
}

fn restore_label(e: &BackedUp, b: &Backup) -> String {
    if e.is_card() { "Restore…".into() } else { format!("Restore {}", b.what()) }
}

/// Of a memory card: the games on it, Back up now, and its own choices.
fn card_about(ui: &mut Ui, st: &mut AppState, e: &BackedUp, busy: bool, pal: &Pal, click: &mut Option<Click>) {
    let Some(id) = e.id else { return };
    let on = st.card_games(id, true).map_or_else(|| cards::NOTHING.to_string(), |on| cards::on_line(&on));
    ui.add(egui::Label::new(RichText::new(on).size(13.0).color(pal.text)).wrap());
    let mut acts = vec![];
    super::details::saves::choices_of(ui, st, id, pal, &mut acts);
    ui.add_space(6.0);
    if ui.add_enabled(!busy, egui::Button::new("Back up now").min_size(vec2(110.0, 30.0))).clicked() {
        acts.push(Action::BackUpGame(id));
    }
    ui.add_space(6.0);
    *click = acts.pop().map(Click::Do).or(click.take());
}

/// A click on one of a game's backups.
pub(super) enum BackupClick {
    /// Show (true) or hide what it holds.
    Contents(PathBuf, bool),
    /// Restore… (asked about first, by the caller).
    Restore(Box<Backup>),
    /// Remove this backup… (asked about first: `AppState::ask_remove`).
    Remove(PathBuf),
}

/// A game's backups, newest first, one card each: when, how it was made, its files and size,
/// "What it holds" (the folders and files, when `open` says so: ask for them first with
/// `AppState::backup_contents`; `read`: what was read, `home` to shorten folders) and, with
/// `restore`, Restore… (`blocked`: shown disabled). The Save backups page, a game's Saves section
/// and Settings draw it.
#[allow(clippy::too_many_arguments)]
pub(super) fn backup_list(
    ui: &mut Ui,
    read: &Read,
    home: &std::path::Path,
    backups: &[Backup],
    open: impl Fn(usize, &Backup) -> bool,
    restore: bool,
    blocked: bool,
    pal: &Pal,
) -> Option<BackupClick> {
    let mut click = None;
    for (i, b) in backups.iter().enumerate() {
        let shown = open(i, b);
        card(ui, pal, |ui| {
            if let Some(c) = backup_row(ui, b, shown, restore, blocked, pal) {
                click = Some(c);
            }
            if shown {
                row_separator(ui, pal);
                contents(ui, read, home, &b.path, pal);
                if remove_button(ui, pal) {
                    click = Some(BackupClick::Remove(b.path.clone()));
                }
            }
        });
        ui.add_space(6.0);
    }
    click
}

/// Under what a backup holds.
fn remove_button(ui: &mut Ui, pal: &Pal) -> bool {
    let margin = egui::Margin { left: 14, right: 14, top: 0, bottom: 10 };
    let text = RichText::new(crate::saves_app::remove::ACTION).size(12.5).color(pal.dim);
    egui::Frame::new().inner_margin(margin).show(ui, |ui| ui.button(text).clicked()).inner
}

/// What backups hold, as read so far (`SavesState::contents`: an empty error while reading).
pub(super) type Read = std::collections::HashMap<PathBuf, Result<Holds, String>>;

fn backup_row(ui: &mut Ui, b: &Backup, shown: bool, restore: bool, blocked: bool, pal: &Pal) -> Option<BackupClick> {
    let mut click = None;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(when_label(b.created)).size(14.0).color(pal.text));
                let sub = if b.newer {
                    format!("{} · made by a newer Lodestar: update Lodestar to restore it", size_label(b.size))
                } else {
                    let what = b.lacks();
                    format!("{} · {} · {}{what}", b.label(), files_label(b.files), size_label(b.size))
                };
                ui.label(RichText::new(sub).size(12.0).color(pal.dim));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if restore
                    && !b.newer
                    && ui
                        .add_enabled(!blocked, egui::Button::new("Restore…"))
                        .on_disabled_hover_text(
                            "Saves are never restored while a game runs, or during another backup or restore",
                        )
                        .clicked()
                {
                    click = Some(BackupClick::Restore(Box::new(b.clone())));
                }
                let label = if shown { "Hide what it holds" } else { "What it holds" };
                if ui.button(label).clicked() {
                    click = Some(BackupClick::Contents(b.path.clone(), !shown));
                }
            });
        });
    });
    click
}

/// What a backup holds: each save folder with its folders and files (names and sizes only).
fn contents(ui: &mut Ui, read: &Read, home: &std::path::Path, backup: &std::path::Path, pal: &Pal) {
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 6, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        match read.get(backup) {
            Some(Ok(h)) => holds(ui, home, h, pal),
            // Asked and not answered yet: an empty reason.
            Some(Err(why)) if !why.is_empty() => {
                let text = format!("Its list of files couldn't be read: {why}");
                ui.label(RichText::new(text).size(12.5).color(pal.danger));
            }
            _ => {
                ui.horizontal(|ui| {
                    crate::ui::widgets::lazy_spinner(ui, 13.0, pal.dim);
                    ui.label(RichText::new("Reading its list of files…").size(12.5).color(pal.dim));
                });
            }
        }
    });
}

fn holds(ui: &mut Ui, home: &std::path::Path, h: &Holds, pal: &Pal) {
    let text = |t: String, c: Color32| RichText::new(t).size(12.5).color(c);
    for (i, f) in h.folders.iter().enumerate() {
        if i > 0 {
            ui.add_space(6.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(text(format!("🗀\u{a0}{}", short_path(&f.path, home)), pal.text).strong());
            ui.label(text(format!("{} · {}", files_label(f.files), size_label(f.bytes)), pal.dim));
        });
        for e in &f.entries {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                if e.dir {
                    ui.label(text(format!("🗀 {}", e.name), pal.text));
                    ui.label(text(format!("{} · {}", files_label(e.files), size_label(e.bytes)), pal.dim));
                } else {
                    ui.label(text(e.name.clone(), pal.text));
                    ui.label(text(size_label(e.bytes), pal.dim));
                }
            });
        }
        if let Some((n, files, bytes)) = f.more {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(text(format!("and {n} more ({}, {})", files_label(files), size_label(bytes)), pal.dim));
            });
        }
    }
    if h.skipped > 0 {
        ui.add_space(4.0);
        ui.label(text(
            format!("{} left out when it was made (links or special files).", files_label(h.skipped)),
            pal.dim,
        ));
    }
}

/// The games "Back up all" leaves out, by why: each kind's games by name (a name opens its Save
/// backups, where its folder can be added).
fn left_out(ui: &mut Ui, st: &AppState, pal: &Pal, click: &mut Option<Click>) {
    group_title(ui, "LEFT OUT OF \"BACK UP ALL\"", pal);
    ui.add_space(4.0);
    let Some(v) = st.saves.left_out.as_ref() else {
        card(ui, pal, |ui| empty_row(ui, "Looking at which games \"Back up all\" leaves out…", true, pal));
        return;
    };
    if v.is_empty() {
        card(ui, pal, |ui| empty_row(ui, "None: \"Back up all\" backs up every game with saves here.", false, pal));
        return;
    }
    let groups = st.left_out_groups().unwrap_or_default();
    card(ui, pal, |ui| {
        for (i, (kind, games)) in groups.iter().enumerate() {
            let (head, note) = (kind.heading(), note(*kind));
            if i > 0 {
                row_separator(ui, pal);
            }
            egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::CollapsingHeader::new(
                    RichText::new(format!("{head} ({})", games.len())).size(13.5).color(pal.text),
                )
                .id_salt(("ls_backups_left", i))
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(note.as_str()).size(12.5).color(pal.dim));
                        if note.contains("Settings") && ui.link(RichText::new("Settings…").size(12.5)).clicked() {
                            *click = Some(Click::Settings);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (id, name) in games {
                            if ui
                                .link(RichText::new(name.as_str()).size(13.0))
                                .on_hover_text("Its Save backups")
                                .clicked()
                            {
                                *click = Some(Click::Game(*id));
                            }
                        }
                    });
                });
            });
        }
    });
}

/// What the player can do about a kind of left-out game (in desktop mode).
fn note(k: LeftOut) -> String {
    match k {
        LeftOut::Cloud(s) => {
            format!("Tick {} under Settings → Save backups → Advanced to back them up here too.", s.name())
        }
        LeftOut::Online => "Their progress is kept on their servers. Click a game to back it up yourself.".into(),
        LeftOut::Unknown => "Click a game to add its save folder.".into(),
        LeftOut::SharedPrefix => "Lodestar doesn't guess there: click a game to add its save folder.".into(),
        LeftOut::Registry => "Lodestar can't back that up yet.".into(),
        LeftOut::Emulated => "Click a game to see why, or to add its save folder.".into(),
        LeftOut::OnCard => "The cards are listed above, under Memory cards.".into(),
        LeftOut::NoWorlds => "They are backed up once they have a world.".into(),
        LeftOut::NoSaves => "Not installed, or not played here yet.".into(),
    }
}

/// What was clicked in [`pick_game`]: a game, with the question to ask next, or Cancel.
enum Picked {
    Game(Ask),
    None,
}

/// Which game of the library the backups under `key` are restored to: nothing is restored yet.
fn pick_game(
    ctx: &egui::Context,
    st: &AppState,
    key: &str,
    search: &mut String,
    pal: &Pal,
    fam: &egui::FontFamily,
) -> Option<Picked> {
    let entry = st.backed_up_games().into_iter().find(|e| e.key == key);
    let Some((e, latest)) = entry.as_ref().and_then(|e| Some((e, e.latest()?))) else { return Some(Picked::None) };
    let mut picked = None;
    let (_, close) = modal_esc_only(ctx, "ls_backups_give", pal, 460.0, |ui| {
        title(
            ui,
            if e.is_card() { "Restore to which card?" } else { "Restore to which game?" },
            Some(&e.name),
            pal,
            fam,
        );
        let text = if e.is_card() {
            "Pick the memory card to put this backup on. You are asked once more before anything changes."
        } else {
            "Pick the game in your library these saves are for. You are asked once more before anything changes."
        };
        ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap());
        ui.add_space(8.0);
        ui.add(egui::TextEdit::singleline(search).hint_text("Search games").desired_width(f32::INFINITY));
        ui.add_space(6.0);
        let wanted = search.trim().to_lowercase();
        let games = st.give_targets(key).into_iter().filter_map(|id| st.saves_game(id));
        let games: Vec<_> = games.filter(|g| g.display_name().to_lowercase().contains(&wanted)).collect();
        if games.is_empty() {
            ui.label(RichText::new("No game with that name.").color(pal.dim));
        }
        let height = ui.spacing().interact_size.y + 4.0;
        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show_rows(
            ui,
            height,
            games.len(),
            |ui, rows| {
                for g in &games[rows] {
                    let of = match crate::saves::emu::card::file(g) {
                        Some(p) => short_path(p, &st.paths.home),
                        None => g.source_name().to_string(),
                    };
                    let label = format!("{}  ·  {of}", g.display_name());
                    let size = vec2(ui.available_width(), height);
                    let left = egui::Layout::left_to_right(egui::Align::Center).with_main_justify(true);
                    let row = egui::Button::selectable(false, label).truncate();
                    let row =
                        ui.allocate_ui_with_layout(size, left.with_main_align(egui::Align::Min), |ui| ui.add(row));
                    if row.inner.clicked() {
                        picked = Some(Picked::Game(Ask::one(g.id, g.display_name(), latest)));
                    }
                }
            },
        );
        if footer(ui, pal, Buttons::primary("Cancel", true), |_| {}).primary {
            picked = Some(Picked::None);
        }
    });
    picked.or(close.then_some(Picked::None))
}

/// The question before a restore: Some(true) for Restore, Some(false) for Cancel.
fn ask(
    ctx: &egui::Context,
    st: &AppState,
    a: &mut Ask,
    (cloud, notes): (Option<&str>, &[String]),
    blocked: Option<&str>,
    pal: &Pal,
    fam: &egui::FontFamily,
) -> Option<bool> {
    let mut answer = None;
    let of_card = match a {
        Ask::One { id, backup, pick, .. } if cards::is_card_id(*id) => {
            Some(st.card_question(*id, &backup.path, backup.created, pick.as_ref()))
        }
        _ => None,
    };
    let blocked = blocked.or_else(|| not_picked(of_card.as_ref()));
    let mut picked = None;
    let (_, close) = modal_esc_only(ctx, "ls_backups_ask", pal, 460.0, |ui| {
        let (head, sub, text) = match &*a {
            Ask::One { name, .. } if let Some(q) = &of_card => (q.head.to_string(), Some(name.clone()), q.text.clone()),
            Ask::One { name, backup, .. } => (
                format!("Restore {}?", backup.what()),
                Some(name.clone()),
                format!(
                    "Restore {name}'s {} from the backup of {}? {}{}",
                    backup.what(),
                    when_in_text(backup.created),
                    if backup.settings { format!("{} ", crate::saves::SETTINGS_BACKUP) } else { String::new() },
                    crate::saves::RESTORE_NOTE
                ),
            ),
            Ask::Many { names, .. } => (
                format!("Restore the latest saves of {}?", games_word(names.len())),
                None,
                format!(
                    "{}: each game's newest backup goes back, and the save files that replaces are backed up first. While a game is \
                     running, nothing is restored.",
                    crate::saves_app::ticked_names(names)
                ),
            ),
        };
        title(ui, &head, sub.as_deref(), pal, fam);
        // Many games can have a lot to say: it scrolls, so the buttons stay in the window.
        let room = (ctx.content_rect().height() - 220.0).max(120.0);
        // (While it does, its paragraphs take the focus: Tab and the pad go through them.)
        let id = egui::Id::unique("ls_backups_ask_text");
        let (long, was): (bool, f32) = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        let sense = if long { egui::Sense::focusable_noninteractive() } else { egui::Sense::hover() };
        let area = egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
            if let Some(q) = &of_card {
                picked = card_choice(ui, q, pal);
            }
            for (i, text) in text.split("\n\n").enumerate() {
                ui.add_space(if i > 0 { 6.0 } else { 0.0 });
                ui.add(egui::Label::new(RichText::new(text).color(pal.text)).wrap().sense(sense));
            }
            for note in notes.iter().flat_map(|n| n.split("\n\n")) {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(note).color(pal.text)).wrap().sense(sense));
            }
            if let Some(note) = cloud {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(note).size(12.0).color(pal.dim)).wrap().sense(sense));
            }
        });
        // The window gets taller a little each time it is drawn: on until it has its height.
        let (height, whole) = (area.inner_rect.height(), area.content_size.y);
        let now = (whole > height + 1.0, height);
        if now != (long, was) {
            ctx.data_mut(|d| d.insert_temp(id, now));
            ctx.request_repaint();
        }
        let buttons = Buttons::primary("Restore", blocked.is_none())
            .danger()
            .disabled_hint(blocked.unwrap_or_default())
            .cancel("Cancel");
        let f = footer(ui, pal, buttons, |_| {});
        if f.primary {
            answer = Some(true);
        } else if f.cancel {
            answer = Some(false);
        }
    });
    if close && answer.is_none() {
        answer = Some(false);
    }
    if let Ask::One { pick, .. } = a {
        // (What Restore puts back is what was said.)
        *pick = picked.or(of_card.and_then(|q| q.pick)).or(pick.take());
    }
    answer
}

/// Why Restore waits, while nothing of a memory card is picked, or can be.
pub(super) fn not_picked(q: Option<&Question>) -> Option<&'static str> {
    q.filter(|q| q.pick.is_none()).map(|q| if q.of.is_empty() { cards::CANNOT } else { cards::CHOOSE })
}

/// The games in a card's backup and the whole card, one of which is picked. Some: another was.
pub(super) fn card_choice(ui: &mut Ui, q: &Question, pal: &Pal) -> Option<Pick> {
    if q.of.is_empty() {
        return None;
    }
    let games = q.of.iter().map(|g| (Pick::Game(g.name.clone()), g.name.as_str(), g.now.label()));
    let whole = (Pick::Whole, cards::WHOLE_CARD, cards::WHOLE_CARD_HELP);
    let mut picked = None;
    for (pick, name, says) in games.chain([whole]) {
        ui.horizontal(|ui| {
            // (What is said of it keeps its place beside a long name.)
            let room = (ui.available_width() - 170.0).max(80.0);
            let was = q.pick.as_ref() == Some(&pick);
            let label = truncated(ui.painter(), name, egui::FontId::proportional(14.0), pal.text, room);
            let row = egui::RadioButton::new(was, label);
            let r = ui.add(row).on_hover_text(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(says).size(12.5).color(pal.dim));
            });
            if r.clicked() && !was {
                picked = Some(pick);
            }
        });
    }
    ui.add_space(8.0);
    picked
}
