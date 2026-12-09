//! "Choose what to play" on the desktop: a small list under the Play button (or where the game
//! was started from) when Play has several ways — several Play actions, a "Choose when playing"
//! emulator action, a game with several ROMs (`emulation::roms::entries`). One click starts that
//! line; "Always use this for this game" remembers it (Play ▾ → Ask every time forgets it).
//! Play ▾ lists the same lines. A game of several discs whose emulator opens no playlist asks
//! "Choose disc" the same way, without remembering (Edit → Installation keeps a disc).

use super::super::Action;
use crate::app::AppState;
use crate::emulation::roms::Entry;
use crate::model::{Game, GameId};
use egui::{Pos2, RichText};

#[derive(Clone)]
struct Open {
    id: GameId,
    pos: Pos2,
    entries: Vec<Entry>,
    /// The pass it opened in (that pass's click is the one that opened it).
    pass: u64,
    focused: bool,
}

fn state_id() -> egui::Id {
    egui::Id::unique("ls_play_chooser")
}

fn button_id() -> egui::Id {
    egui::Id::unique("ls_play_button")
}

fn always_id(id: GameId) -> egui::Id {
    egui::Id::NULL.with(("ls_play_choose_always", id))
}

/// The game page shows `id`'s Play button this frame (`pos` = its bottom-left corner): the list
/// opens under it, however Play was pressed (mouse, keyboard or pad).
pub(crate) fn note_button(ctx: &egui::Context, id: GameId, pos: Pos2) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(button_id(), (id, pos, pass)));
}

/// Play for `id` from anywhere on the desktop: starts it, or opens the list when Play has to ask.
pub(crate) fn play(ctx: &egui::Context, st: &mut AppState, id: GameId) {
    let now = ctx.cumulative_pass_nr();
    let button = ctx
        .data(|d| d.get_temp::<(GameId, Pos2, u64)>(button_id()))
        .filter(|(game, _, pass)| *game == id && pass + 1 >= now)
        .map(|(_, pos, _)| pos);
    if let Some(entries) = st.play_or_choose(id) {
        let pos = button.or_else(|| ctx.pointer_latest_pos()).unwrap_or_else(|| ctx.content_rect().center());
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.remove::<bool>(always_id(id));
            d.insert_temp(state_id(), Open { id, pos, entries, pass, focused: false });
        });
    }
}

/// Is the list open (for keyboard shortcuts that shouldn't act behind it)?
pub(crate) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Open>(state_id())).is_some()
}

/// Testing hook (`LODESTAR_DESKTOP_OPEN=choose-play`): open the list for `id` at `pos`.
pub(crate) fn open_at(ctx: &egui::Context, st: &AppState, id: GameId, pos: Pos2) -> bool {
    let Some(g) = st.library.get(id) else { return false };
    let entries = crate::emu_app::play_entries_now(g);
    if entries.len() < 2 {
        return false;
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(state_id(), Open { id, pos, entries, pass, focused: false }));
    true
}

/// Draw the list when it is open (every frame, over everything).
pub(crate) fn show(ctx: &egui::Context, st: &mut AppState, pal: &super::super::Pal) {
    let Some(open) = ctx.data(|d| d.get_temp::<Open>(state_id())) else { return };
    if st.library.get(open.id).is_none() {
        ctx.data_mut(|d| d.remove::<Open>(state_id()));
        return;
    }
    if let Some((c, always)) = list(ctx, pal) {
        ctx.data_mut(|d| d.remove::<bool>(always_id(open.id)));
        st.launch_choice(open.id, c, always);
    }
}

/// The open list: the line picked (the list then closes), if any.
fn list(ctx: &egui::Context, pal: &super::super::Pal) -> Option<(crate::model::PlayChoice, bool)> {
    let mut open = ctx.data(|d| d.get_temp::<Open>(state_id()))?;
    let close = |ctx: &egui::Context| ctx.data_mut(|d| d.remove::<Open>(state_id()));
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close(ctx);
        return None;
    }
    let mut picked: Option<(crate::model::PlayChoice, bool)> = None;
    let screen = ctx.content_rect();
    let pos =
        egui::pos2(open.pos.x.min(screen.right() - 300.0).max(screen.left()), open.pos.y.min(screen.bottom() - 60.0));
    let resp = egui::Area::new(egui::Id::unique("ls_play_chooser_area"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain(true)
        .show(ctx, |ui| {
            // The focus stays in the list: the pad moves through its lines in Tab order and
            // never reaches the page behind it.
            ui.ctx().memory_mut(|m| m.set_modal_layer(ui.layer_id()));
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(300.0);
                let discs = crate::emulation::roms::is_disc_choice(&open.entries);
                let title = if discs { "Choose disc" } else { "Choose what to play" };
                ui.label(RichText::new(title).size(12.5).color(pal.dim));
                ui.add_space(2.0);
                let mut always = ui.data(|d| d.get_temp::<bool>(always_id(open.id))).unwrap_or(false);
                for (i, e) in open.entries.iter().enumerate() {
                    let b = ui.add(
                        egui::Button::new(RichText::new(&e.label).size(14.0))
                            .min_size(egui::vec2(ui.available_width(), 28.0)),
                    );
                    if i == 0 && !open.focused {
                        b.request_focus();
                    }
                    if b.clicked() {
                        picked = Some((e.choice.clone(), always));
                    }
                }
                if discs {
                    return;
                }
                ui.separator();
                if ui
                    .checkbox(&mut always, "Always use this for this game")
                    .on_hover_text("Play starts the one you pick from now on (Play ▾ lists the others)")
                    .changed()
                {
                    ui.data_mut(|d| d.insert_temp(always_id(open.id), always));
                }
            });
        })
        .response;
    if !open.focused {
        open.focused = true;
        ctx.data_mut(|d| d.insert_temp(state_id(), open.clone()));
    }
    if picked.is_some() {
        close(ctx);
        return picked;
    }
    // A click elsewhere closes it (not the click that opened it).
    let outside =
        ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !resp.rect.contains(p)));
    if outside && ctx.cumulative_pass_nr() > open.pass {
        close(ctx);
    }
    None
}

/// Play ▾ (and the right-click menu): one entry per line of "Choose what to play", then "Ask
/// every time" when a line is remembered. False (nothing drawn) when Play has one way only.
pub(crate) fn menu_entries(ui: &mut egui::Ui, g: &Game, enabled: bool, acts: &mut Vec<Action>) -> bool {
    let entries = crate::emu_app::play_entries_now(g);
    if entries.len() < 2 {
        return false;
    }
    let remembered = crate::emulation::roms::remembered(g, &entries);
    for e in &entries {
        let current = remembered.as_ref() == Some(&e.choice);
        let text = if current { RichText::new(format!("{}  ✓", e.label)).strong() } else { RichText::new(&e.label) };
        let r = ui.add_enabled(enabled, egui::Button::new(text));
        let r = if current { r.on_hover_text("What Play starts (you chose Always use this)") } else { r };
        if r.clicked() {
            acts.push(Action::PlayChoice(g.id, e.choice.clone()));
        }
    }
    if remembered.is_some()
        && ui
            .add_enabled(enabled, egui::Button::new("Ask every time"))
            .on_hover_text("Play asks what to play again")
            .clicked()
    {
        acts.push(Action::ForgetPlayChoice(g.id));
    }
    ui.separator();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Nav;
    use crate::model::PlayChoice;

    /// "Choose disc" over the game page, with the pad (`keyboard` false) or the keyboard: ↓ then
    /// A / Enter. The disc picked, if any.
    fn second_line(keyboard: bool) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut desktop = super::super::super::DesktopUi::new();
        let ctx = egui::Context::default();
        let pal = super::super::super::Pal::default();
        let disc = |n: u32| Entry {
            label: format!("Disc {n}"),
            choice: PlayChoice { file: Some(format!("Game (Disc {n}).iso")), ..Default::default() },
        };
        let pos = egui::pos2(100.0, 100.0);
        let open = Open { id: 1, pos, entries: vec![disc(1), disc(2)], pass: 0, focused: false };
        ctx.data_mut(|d| d.insert_temp(state_id(), open));
        // A link of the page, behind the list and closer to Disc 1 than Disc 2 is.
        let behind = std::cell::Cell::new(None::<egui::Rect>);
        let mut picked = None;
        let mut pass = |desktop: &mut super::super::super::DesktopUi, raw: egui::RawInput| {
            let _ = ctx.run_ui(raw, |ui| {
                desktop.pad_pass(ui.ctx(), &mut st);
                if let Some(r) = behind.get() {
                    ui.put(r, egui::Button::new("Source"));
                }
                if let Some(p) = list(ui.ctx(), &pal) {
                    picked = Some(p);
                }
                desktop.pad_end(ui.ctx());
            });
        };
        for _ in 0..3 {
            pass(&mut desktop, egui::RawInput::default());
        }
        let first = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).unwrap().rect;
        behind.set(Some(egui::Rect::from_min_size(
            egui::pos2(first.center().x, first.bottom() - 5.0),
            egui::vec2(68.0, 23.0),
        )));
        for (nav, key) in [(Nav::Down, egui::Key::ArrowDown), (Nav::Accept, egui::Key::Enter)] {
            let mut raw = egui::RawInput::default();
            if keyboard {
                let modifiers = egui::Modifiers::NONE;
                raw.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
            } else {
                desktop.take_pad(&[nav]);
            }
            pass(&mut desktop, raw);
            for _ in 0..2 {
                pass(&mut desktop, egui::RawInput::default());
            }
        }
        picked.and_then(|(c, _)| c.file)
    }

    /// ↓ goes to Disc 2, not to a link of the page drawn behind the list between the two lines.
    #[test]
    fn the_pad_and_the_arrows_move_through_the_discs() {
        assert_eq!(second_line(false).as_deref(), Some("Game (Disc 2).iso"), "pad");
        assert_eq!(second_line(true).as_deref(), Some("Game (Disc 2).iso"), "keyboard");
    }
}
