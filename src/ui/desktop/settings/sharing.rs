//! Settings → Share between PCs: the switch (off until the player turns it on), the paired PCs,
//! pairing one with a six-digit code, and under Advanced this PC's name and address and the
//! networks it shares on. The work and the words are in `sharing_app.rs`.

use super::*;
use crate::db::sharing::{PairedPc, SavesWith};
use crate::saves_app::menu::NOT_CONNECTED;
use crate::sharing::pair::{Side, clean_name};
use crate::sharing::service::{PORT, Pairing, Place, Status, Step};
use crate::sharing_app::by_itself::{BACKUPS_TOO, CHOICES, EITHER_WAY, KEEP, asks_first, saves_note, takes_note};
use crate::sharing_app::games_page::{FORGET, GIVES, GIVES_PC, GIVES_PC_NOTE, gives_note, unread_line};
use crate::sharing_app::saves::card::BACKED_UP_FIRST;
use crate::sharing_app::saves::{Answered, Which, exchange_line, exchange_misses};
use crate::sharing_app::{
    BLOCKED, COPY, EXPERIMENTAL_NOTE, KeyState, NEW_KEY_NOTE, blocked, pairing_line, pc_line, place_line, share_here,
};
use crate::ui::desktop::emulation_ui::{
    ChipTone, card, empty_row, experimental_tag, plural, row, row_separator, row_tagged, tone,
};
use crate::ui::desktop::shared_games::{self, GamesPage};
use crate::ui::desktop::shared_saves::question;
use std::net::{IpAddr, SocketAddr};

/// The page's own state while Settings is open.
#[derive(Default)]
pub(crate) struct SharingPage {
    /// The PC picked from the list of those that show a code.
    picked: Option<IpAddr>,
    /// An address typed instead, and whether its field is open.
    address: String,
    by_address: bool,
    code: String,
    /// What was wrong with what was typed.
    wrong: Option<String>,
    /// Remove was clicked for this PC once: it asks.
    removing: Option<i64>,
    /// Saves were just switched on for this PC, and save backups are off: it asks about those.
    backups_too: Option<i64>,
    /// The games of a PC, when that page is open.
    pub games: Option<GamesPage>,
    /// This PC's name while it is typed.
    name: Option<String>,
}

/// What a click asked for, done after the page is drawn.
enum Do {
    Pair(Side),
    StopPairing,
    TypeCode,
    Remove(PairedPc),
    NewKey,
    ShareHere(crate::sharing::home::Network),
    StopSharingOn(crate::db::sharing::SharedNetwork),
    /// Look at the saves of all games on both, and then do what is clear.
    LookAtSaves(i64),
    SyncClear(i64),
    /// … or not.
    LeaveClear(i64),
    /// Whether that is for this game too.
    PickClear(i64, crate::model::GameId, bool),
    Answer(i64, crate::model::GameId, Answered),
    /// To a PC that wants to send its saves: get them, and always.
    Offer(i64, bool, bool),
    AskFirst(i64),
    AlwaysGet(i64),
    StopGetting(i64),
    /// Whether saves go to and from this PC.
    Saves(i64, SavesWith),
    /// To "Back up your saves on this PC too?".
    BackupsToo(bool),
    /// It may copy games from here, or not.
    Gives(i64, bool),
    /// … PC games too.
    GivesPc(i64, bool),
    Games(i64),
    /// A half copy of a PC that was removed goes.
    DropCopy(String),
    ForgetCopy(String),
    /// To its new saves: get them, and always.
    NewSaves(PairedPc, bool, bool),
    KeepRunning,
}

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    if let Some(games) = &mut d.sharing.games {
        let (back, go) = shared_games::page(ui, st, games, pal);
        if back || go.is_some() {
            d.sharing.games = None;
        }
        d.tab = go.unwrap_or(d.tab);
        return false;
    }
    let all_open = d.all_open;
    let p = &mut d.sharing;
    let mut act = None;
    let title = rows::page_heading(ui, "Share between your PCs", pal);
    experimental_tag(ui, title.rect, EXPERIMENTAL_NOTE, pal);
    ui.add(egui::Label::new(RichText::new(EXPERIMENTAL_NOTE).size(12.5).color(pal.dim)).wrap());
    ui.add_space(6.0);
    let mut switched = false;
    let status = st.sharing.status();
    card(ui, pal, |ui| {
        switched = switch_row(
            ui,
            "Share with my other PCs",
            "Play on one PC, continue on another. Only on your home network.",
            &mut st.config.sharing.enabled,
            pal,
        );
        if st.config.sharing.enabled && !switched {
            row_separator(ui, pal);
            act = where_it_runs(ui, st, status.as_ref(), pal);
        }
    });
    if switched {
        *p = SharingPage::default();
        st.sharing_switched();
        return true;
    }
    let Some(status) = status.filter(|_| st.config.sharing.enabled) else {
        do_it(st, p, act);
        return false;
    };
    ui.add_space(14.0);
    rows::page_heading(ui, "Your PCs", pal);
    card(ui, pal, |ui| {
        for pc in &st.sharing.pcs {
            act = pc_row(ui, p, pc, &status, pal).or(act.take());
            act = saves_with(ui, st, p, pc, &status, pal).or(act.take());
            act = games_with(ui, st, pc, pal).or(act.take());
            row_separator(ui, pal);
        }
        if let Some(line) = unread_line(st.sharing.copies.unread) {
            rows::warning(ui, pal, &line);
            row_separator(ui, pal);
        }
        for l in &st.sharing.copies.left_over {
            row(ui, pal, &l.name, &[(l.line(), pal.dim)], |ui| {
                if ui.button("Remove what was copied").clicked() {
                    act = Some(Do::DropCopy(l.id.clone()));
                }
                if l.may_be_forgotten() && ui.button("Forget it").on_hover_text(FORGET).clicked() {
                    act = Some(Do::ForgetCopy(l.id.clone()));
                }
            });
            row_separator(ui, pal);
        }
        if let Some(note) = st.could_keep_running() {
            row(ui, pal, KEEP, &[(note.to_string(), pal.dim)], |ui| {
                if ui.button("Keep it running").clicked() {
                    act = Some(Do::KeepRunning);
                }
            });
            row_separator(ui, pal);
        }
        if st.sharing.pcs.is_empty() && status.pairing.is_none() {
            empty_row(ui, "No PC is paired yet.", false, pal);
            row_separator(ui, pal);
        }
        match &status.pairing {
            Some(pairing) => act = pairing_box(ui, p, pairing, pal).or(act.take()),
            None => {
                let on = matches!(status.place, Place::On(..));
                let says = "Do this on both PCs: one shows a code, you type it on the other.";
                row(ui, pal, "Pair a PC", &[(says.to_string(), pal.dim)], |ui| {
                    // (Laid out from the right.)
                    if ui.add_enabled(on, egui::Button::new("Type a code")).clicked() {
                        act = Some(Do::Pair(Side::Types));
                    }
                    if ui.add_enabled(on, egui::Button::new("Show a code")).clicked() {
                        act = Some(Do::Pair(Side::Shows));
                    }
                });
            }
        }
    });
    act = trouble(ui, st, &status, pal).or(act);
    ui.add_space(10.0);
    egui::CollapsingHeader::new(RichText::new("Advanced").strong().color(pal.text))
        .id_salt("ls_sharing_advanced")
        .default_open(all_open)
        .show(ui, |ui| act = advanced(ui, st, p, &status, pal).or(act.take()));
    do_it(st, p, act)
}

/// The line about the network, with the button that helps when it is paused.
fn where_it_runs(ui: &mut Ui, st: &AppState, status: Option<&Status>, pal: &Pal) -> Option<Do> {
    let (line, warn) = place_line(st);
    let color = if warn { tone(ChipTone::Warn, pal) } else { pal.dim };
    let mut act = None;
    let title = if warn { "Not sharing now" } else { "Sharing" };
    row(ui, pal, title, &[(line, color)], |ui| {
        if st.sharing.key == KeyState::Missing {
            if ui.button("Make a new key").on_hover_text(NEW_KEY_NOTE).clicked() {
                act = Some(Do::NewKey);
            }
        } else if let Some(Place::Elsewhere(n)) = status.map(|s| &s.place)
            && ui.button(share_here(st)).clicked()
        {
            act = Some(Do::ShareHere(n.clone()));
        }
    });
    act
}

fn pc_row(ui: &mut Ui, p: &mut SharingPage, pc: &PairedPc, status: &Status, pal: &Pal) -> Option<Do> {
    let (line, warn) = pc_line(pc, Some(status));
    let connected = status.pcs.get(&pc.key).is_some_and(|c| c.connected);
    let color = match (warn, connected) {
        (true, _) => tone(ChipTone::Warn, pal),
        (_, true) => tone(ChipTone::Good, pal),
        _ => pal.dim,
    };
    let mut act = None;
    let asking = p.removing == Some(pc.id);
    let says =
        if asking { ("Remove it? To connect again, pair the two again.".into(), pal.text) } else { (line, color) };
    row(ui, pal, &pc.name, &[says], |ui| {
        if !asking {
            if ui.button("Remove").clicked() {
                p.removing = Some(pc.id);
            }
            return;
        }
        if ui.button("Cancel").clicked() {
            p.removing = None;
        }
        if ui.button("Remove").clicked() {
            p.removing = None;
            act = Some(Do::Remove(pc.clone()));
        }
    });
    act
}

/// The games one click would get or send, each with its tick.
fn clear_list(ui: &mut Ui, st: &AppState, pc: &PairedPc, pal: &Pal) -> Option<Do> {
    let mut act = None;
    let games = st.clear_games(pc.id);
    egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 2, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        hint_text(ui, "Untick a game to leave it as it is.", pal);
        for (get, heading) in [(true, format!("Get from {}", pc.name)), (false, format!("Send to {}", pc.name))] {
            let mut its = games.iter().filter(|c| c.get == get).peekable();
            if its.peek().is_some() {
                ui.add_space(4.0);
                ui.label(RichText::new(heading).size(12.5).color(pal.dim));
            }
            for c in its {
                let mut picked = c.picked;
                if ui.push_id(c.game, |ui| ui.checkbox(&mut picked, &c.name)).inner.changed() {
                    act = Some(Do::PickClear(pc.id, c.game, picked));
                }
            }
        }
    });
    act
}

/// Whether saves go between the two; once they do, getting and sending them: the buttons, how it goes, and what is
/// asked.
fn saves_with(ui: &mut Ui, st: &AppState, p: &SharingPage, pc: &PairedPc, status: &Status, pal: &Pal) -> Option<Do> {
    let mut act = None;
    row(ui, pal, "Saves", &[(saves_note(pc), pal.dim)], |ui| {
        let shown = CHOICES.iter().find(|c| c.0 == pc.saves).map_or("", |c| c.1);
        egui::ComboBox::from_id_salt(("ls_saves_with", pc.id)).width(150.0).selected_text(shown).show_ui(ui, |ui| {
            for (how, name) in CHOICES {
                if ui.selectable_label(how == pc.saves, name).clicked() && how != pc.saves {
                    act = Some(Do::Saves(pc.id, how));
                }
            }
        });
    });
    if pc.saves == SavesWith::Off {
        return act;
    }
    if p.backups_too == Some(pc.id) && !st.config.save_backups.enabled {
        row(ui, pal, BACKUPS_TOO, &[(EITHER_WAY.to_string(), pal.dim)], |ui| {
            // (Laid out from the right.)
            if ui.button("No thanks").clicked() {
                act = Some(Do::BackupsToo(false));
            }
            if ui.button("Turn on backups").clicked() {
                act = Some(Do::BackupsToo(true));
            }
        });
    }
    let ex = &st.sharing.exchanges;
    let ready = status.pcs.get(&pc.key).is_some_and(|p| p.connected) && !ex.busy(pc.id);
    let line = exchange_line(st, pc);
    let hint = "See which PC has the latest saves of each game. Nothing is changed by that.".to_string();
    let says = if line.is_none() { vec![(hint, pal.dim)] } else { vec![] };
    row(ui, pal, "Saves of all games", &says, |ui| {
        if ex.busy(pc.id) {
            if ui.button("Stop").clicked() {
                act = Some(Do::StopGetting(pc.id));
            }
            return;
        }
        let sync = ui.add_enabled(ready, egui::Button::new("Sync saves…"));
        if sync.on_disabled_hover_text(NOT_CONNECTED).clicked() {
            act = Some(Do::LookAtSaves(pc.id));
        }
    });
    // (Under the row, where a long one wraps: the row's own line is cut.)
    match line {
        Some((line, true)) => rows::warning(ui, pal, &line),
        Some((line, false)) => rows::note(ui, pal, &line),
        None => {}
    }
    if let Some(sum) = ex.sum(pc.id).filter(|s| s.clear()) {
        act = clear_list(ui, st, pc, pal).or(act.take());
        row(ui, pal, "Get and send the newer ones", &[(BACKED_UP_FIRST.to_string(), pal.dim)], |ui| {
            // (Laid out from the right.)
            if ui.add_enabled(ready && !sum.none_picked(), egui::Button::new(sum.does(&pc.name))).clicked() {
                act = Some(Do::SyncClear(pc.id));
            }
            if ui.button("Not now").clicked() {
                act = Some(Do::LeaveClear(pc.id));
            }
        });
    }
    for (game, why) in exchange_misses(st, pc.id) {
        rows::note(ui, pal, &format!("{game}: {why}"));
    }
    if ex.offered.iter().any(|o| o.0 == pc.id) {
        row(ui, pal, &format!("{} wants to send its saves", pc.name), &[], |ui| {
            if ui.button("Not now").clicked() {
                act = Some(Do::Offer(pc.id, false, false));
            }
            if ui.button(format!("Always from {}", pc.name)).clicked() {
                act = Some(Do::Offer(pc.id, true, true));
            }
            if ui.button("Get them").clicked() {
                act = Some(Do::Offer(pc.id, true, false));
            }
        });
        rows::note(ui, pal, "They are only used where they are newer. What is here is backed up first.");
    }
    if let Some((_, says)) = st.new_saves_of(pc).filter(|_| !ex.busy(pc.id)) {
        row(ui, pal, &says, &[], |ui| {
            if ui.button("Not now").clicked() {
                act = Some(Do::NewSaves(pc.clone(), false, false));
            }
            if ui.button(format!("Always from {}", pc.name)).clicked() {
                act = Some(Do::NewSaves(pc.clone(), true, true));
            }
            if ui.button("Get them").clicked() {
                act = Some(Do::NewSaves(pc.clone(), true, false));
            }
        });
    }
    for o in ex.open.iter().filter(|o| o.pc() == pc.id) {
        ui.push_id(("ls_shared_saves", o.pc(), o.game()), |ui| {
            if let Some(a) = question(ui, &st.open_shown(o), pal) {
                act = Some(Do::Answer(o.pc(), o.game(), a));
            }
        });
    }
    if let Some(why) = st.by_itself_trouble(pc) {
        rows::warning(ui, pal, &why);
    }
    if pc.takes {
        row(ui, pal, "Always get them", &[(takes_note(pc), pal.dim)], |ui| {
            if ui.button("Ask first").clicked() {
                act = Some(Do::AskFirst(pc.id));
            }
        });
    } else if pc.saves == SavesWith::Themselves {
        row(ui, pal, "Ask first", &[(asks_first(&pc.name), pal.dim)], |ui| {
            if ui.button("Always get them").clicked() {
                act = Some(Do::AlwaysGet(pc.id));
            }
        });
    }
    act
}

/// Copying games: from it, and to it when that is switched on.
fn games_with(ui: &mut Ui, st: &AppState, pc: &PairedPc, pal: &Pal) -> Option<Do> {
    let mut act = None;
    let says = format!("See what {} has, and copy it here.", pc.name);
    row_tagged(ui, pal, "Games", Some(crate::saves::EXPERIMENTAL), &[(says, pal.dim)], |ui| {
        if ui.button(format!("Games on {}…", pc.name)).clicked() {
            act = Some(Do::Games(pc.id));
        }
    });
    let mut on = pc.gives;
    if switch_row(ui, GIVES, &gives_note(&pc.name), &mut on, pal) {
        act = Some(Do::Gives(pc.id, on));
    }
    // (Nothing without the first.)
    if pc.gives {
        let mut on = pc.gives_pc;
        let notes = [(GIVES_PC_NOTE.to_string(), pal.dim)];
        row_tagged(ui, pal, GIVES_PC, Some(crate::saves::EXPERIMENTAL), &notes, |ui| {
            if crate::ui::widgets::toggle_switch(ui, &mut on, 20.0, pal.accent).changed() {
                act = Some(Do::GivesPc(pc.id, on));
            }
        });
    }
    let last = st.sharing.given.lock().get(&pc.id).filter(|_| pc.gives).cloned();
    if let Some(last) = last {
        let title = format!("Last asked for: {} ({})", last.name, plural(last.files.len(), "file", "files"));
        egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 0, bottom: 8 }).show(ui, |ui| {
            egui::CollapsingHeader::new(RichText::new(title).size(12.5).color(pal.dim))
                .id_salt(("ls_last_given", pc.id))
                .show(ui, |ui| {
                    for (path, size) in last.files.iter().take(200) {
                        let line = format!("{path}  ({})", crate::saves::size_label(*size));
                        ui.add(egui::Label::new(RichText::new(line).size(12.5).color(pal.dim)).wrap());
                    }
                });
        });
    }
    act
}

/// The open pairing window: the code, or the PCs that show one and a field for it.
fn pairing_box(ui: &mut Ui, p: &mut SharingPage, pairing: &Pairing, pal: &Pal) -> Option<Do> {
    let mut act = None;
    let open = !matches!(pairing.step, Step::Over | Step::Done(_));
    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        let title = if pairing.side == Side::Shows { "Pair a PC: code of this PC" } else { "Pair a PC: type a code" };
        ui.label(RichText::new(title).size(14.0).color(pal.text));
        if let Some(digits) = &pairing.digits {
            let shown = format!("{} {}", &digits[..3], &digits[3..]);
            ui.label(RichText::new(shown).size(34.0).strong().color(pal.text));
        }
        if open && pairing.side == Side::Types {
            act = typing(ui, p, pairing, pal);
        }
        let (line, warn) = match &p.wrong {
            Some(w) => (w.clone(), true),
            None => pairing_line(pairing),
        };
        let color = if warn { tone(ChipTone::Warn, pal) } else { pal.dim };
        ui.add(egui::Label::new(RichText::new(line).size(12.5).color(color)).wrap());
        ui.horizontal(|ui| {
            if open {
                if ui.button("Cancel").clicked() {
                    act = Some(Do::StopPairing);
                }
                let left = pairing.until.saturating_duration_since(std::time::Instant::now()).as_secs();
                let left = format!("{}:{:02} left", left / 60, left % 60);
                ui.label(RichText::new(left).size(12.5).color(pal.dim));
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                return;
            }
            if ui.button(if pairing.step == Step::Over { "Close" } else { "OK" }).clicked() {
                act = Some(Do::StopPairing);
            }
            if pairing.step == Step::Over && ui.button("Start again").clicked() {
                act = Some(Do::Pair(pairing.side));
            }
        });
    });
    act
}

fn typing(ui: &mut Ui, p: &mut SharingPage, pairing: &Pairing, pal: &Pal) -> Option<Do> {
    if !p.by_address {
        // The only one there is meant, until the player picks another.
        if !pairing.others.iter().any(|o| Some(o.ip) == p.picked) {
            p.picked = pairing.others.first().map(|o| o.ip);
        }
        for o in &pairing.others {
            let label = RichText::new(format!("{} ({})", o.name, o.ip)).color(pal.text);
            if ui.radio(p.picked == Some(o.ip), label).clicked() {
                p.picked = Some(o.ip);
            }
        }
    }
    let label = if p.by_address { "Pick from the list instead" } else { "Can't find it? Type its address" };
    if ui.link(RichText::new(label).size(12.5)).clicked() {
        p.by_address = !p.by_address;
        p.wrong = None;
    }
    if p.by_address {
        let field = egui::TextEdit::singleline(&mut p.address).hint_text("192.168.1.20").desired_width(180.0);
        ui.add(field).on_hover_text("The other PC shows it under Advanced on this same page.");
    }
    let mut go = false;
    ui.horizontal(|ui| {
        let field = egui::TextEdit::singleline(&mut p.code)
            .hint_text("123 456")
            .char_limit(9)
            .font(egui::FontId::proportional(20.0))
            .desired_width(110.0);
        let r = ui.add(field);
        go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = pairing.step != Step::Trying && (p.by_address || p.picked.is_some()) && !p.code.trim().is_empty();
        go |= ui.add_enabled(ready, egui::Button::new("Pair")).clicked();
        go &= ready;
    });
    go.then_some(Do::TypeCode)
}

/// What keeps the PCs apart, and what helps.
fn trouble(ui: &mut Ui, st: &mut AppState, status: &Status, pal: &Pal) -> Option<Do> {
    let mut act = None;
    if status.copy {
        ui.add_space(6.0);
        rows::warning(ui, pal, COPY);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            if ui.button("Make a new key").on_hover_text(NEW_KEY_NOTE).clicked() {
                act = Some(Do::NewKey);
            }
        });
    }
    if !blocked(&st.sharing.pcs, status) {
        return act;
    }
    ui.add_space(6.0);
    rows::warning(ui, pal, BLOCKED);
    if let Some(command) = st.firewall_command() {
        rows::note(ui, pal, "To allow it on this PC, run this in a terminal here:");
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(command.clone());
            }
            ui.add(egui::Label::new(RichText::new(&command).monospace().size(12.0).color(pal.text)).wrap());
        });
    }
    act
}

fn advanced(ui: &mut Ui, st: &mut AppState, p: &mut SharingPage, status: &Status, pal: &Pal) -> Option<Do> {
    let mut act = None;
    let shown = st.sharing_name();
    let mut named = false;
    card(ui, pal, |ui| {
        row(ui, pal, "This PC's name", &[("What your other PCs call it.".to_string(), pal.dim)], |ui| {
            let name = p.name.get_or_insert_with(|| shown.clone());
            let r = ui.add(egui::TextEdit::singleline(name).char_limit(40).desired_width(180.0));
            if r.lost_focus() {
                st.config.sharing.name =
                    clean_name(name).filter(|n| *n != shown || !st.config.sharing.name.is_empty()).unwrap_or_default();
                named = true;
            }
        });
        if let Place::On(_, at) = &status.place {
            row_separator(ui, pal);
            // (With the port only when it isn't the usual one.)
            let usual = at.port() == PORT;
            let address = if usual { at.ip().to_string() } else { at.to_string() };
            row(
                ui,
                pal,
                "This PC's address",
                &[("To type on the other PC when it can't find this one.".to_string(), pal.dim)],
                |ui| {
                    ui.label(RichText::new(address).color(pal.text));
                },
            );
        }
        for n in &st.sharing.networks {
            row_separator(ui, pal);
            row(ui, pal, &n.name, &[("Lodestar shares on this network.".to_string(), pal.dim)], |ui| {
                if ui.button("Stop sharing here").clicked() {
                    act = Some(Do::StopSharingOn(n.clone()));
                }
            });
        }
    });
    if named {
        p.name = None;
        st.sharing_name_changed();
        st.save_config();
    }
    act
}

/// True: a setting changed.
fn do_it(st: &mut AppState, p: &mut SharingPage, act: Option<Do>) -> bool {
    match act {
        None => return false,
        Some(Do::Pair(side)) => {
            (p.code, p.wrong, p.picked) = (String::new(), None, None);
            st.pair_a_pc(side);
        }
        Some(Do::StopPairing) => {
            (p.code, p.wrong, p.by_address) = (String::new(), None, false);
            st.stop_pairing();
        }
        Some(Do::TypeCode) => {
            let at = match p.picked {
                _ if p.by_address => st.pairing_address(&p.address),
                Some(ip) => Ok(SocketAddr::new(ip, PORT)),
                None => return false,
            };
            p.wrong = at.and_then(|at| st.type_pairing_code(at, &p.code)).err();
            if p.wrong.is_none() {
                p.code.clear();
            }
        }
        Some(Do::Remove(pc)) => st.remove_paired_pc(&pc),
        Some(Do::NewKey) => st.replace_sharing_key(),
        Some(Do::ShareHere(n)) => st.share_on(&n),
        Some(Do::StopSharingOn(n)) => st.stop_sharing_on(&n),
        Some(Do::LookAtSaves(pc)) => st.get_saves(pc, Which::LookAll),
        Some(Do::SyncClear(pc)) => st.sync_the_clear(pc),
        Some(Do::LeaveClear(pc)) => st.leave_the_clear(pc),
        Some(Do::PickClear(pc, game, picked)) => st.pick_clear(pc, game, picked),
        Some(Do::Answer(pc, game, a)) => st.answer_saves(pc, game, &a),
        Some(Do::Offer(pc, get, always)) => st.answer_offer(pc, get, always),
        Some(Do::AskFirst(pc)) => st.ask_before_taking(pc),
        Some(Do::AlwaysGet(pc)) => st.take_from(pc, true),
        Some(Do::StopGetting(pc)) => st.stop_getting_saves(pc),
        Some(Do::Saves(pc, how)) => {
            if st.share_saves(pc, how) {
                p.backups_too = Some(pc);
            }
        }
        Some(Do::BackupsToo(yes)) => {
            p.backups_too = None;
            if yes {
                st.turn_on_save_backups();
            }
        }
        Some(Do::NewSaves(pc, get, always)) => st.answer_new_saves(&pc, get, always),
        Some(Do::Gives(pc, on)) => st.give_games_to(pc, on),
        Some(Do::GivesPc(pc, on)) => st.give_pc_games_to(pc, on),
        Some(Do::Games(pc)) => p.games = Some(GamesPage::new(pc)),
        Some(Do::DropCopy(id)) => st.drop_copy(&id),
        Some(Do::ForgetCopy(id)) => st.forget_copy(&id),
        Some(Do::KeepRunning) => st.keep_running(),
    }
    false
}
