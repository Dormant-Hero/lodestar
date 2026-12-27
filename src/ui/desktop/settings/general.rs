//! Settings → General, in sections of rows: start-up, updates, what happens while playing,
//! store launchers and Steam, the interface, scripts around games and troubleshooting.

use super::rows::{self, Section, section};
use super::*;
use crate::ui::desktop::emulation_ui::{self, row_separator};
use crate::ui::desktop::zoom::{SCALE_MAX, SCALE_MIN};

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    ch |= section(ui, st, d, pal, Section::open("general.startup", "Startup"), |ui, st, d| {
        let mut ch = false;
        let c = &mut st.config;
        rows::row(ui, pal, "Start in", "", None, |ui| {
            // Right to left: Desktop mode reads first.
            ch |= ui.radio_value(&mut c.start_mode, StartMode::Controller, "Controller mode").changed();
            ch |= ui.radio_value(&mut c.start_mode, StartMode::Desktop, "Desktop mode").changed();
        });
        row_separator(ui, pal);
        login_start(ui, st, pal);
        app_menu::block(ui, st, &mut d.looked_at_menu, pal);
        ch
    });
    ch |= section(ui, st, d, pal, Section::open("general.updates", "Updates"), |ui, st, _| {
        let ch = rows::switch(
            ui,
            pal,
            "Check for updates automatically",
            "Once a day, from GitHub",
            Some(crate::ui::desktop::update_ui::AUTO_CHECK_HELP),
            &mut st.config.check_updates,
        );
        row_separator(ui, pal);
        emulation_ui::indented(ui, |ui| {
            ui.add_space(8.0);
            crate::ui::desktop::update_ui::settings_status(ui, st, pal);
        });
        ch
    });
    ch |= section(ui, st, d, pal, Section::open("general.playing", "While playing"), |ui, st, _| {
        while_playing(ui, st, pal)
    });
    let lead = "Store apps such as Battle.net, the EA app, Ubisoft Connect or Heroic that a game is started through.";
    ch |= section(ui, st, d, pal, Section::open("general.launchers", "Launchers").lead(lead), |ui, st, _| {
        launchers(ui, st, pal)
    });
    let steam_on = {
        let l = &st.config.launchers;
        let on = [l.hide_steam, l.close_steam_after, l.keep_steam_for_controller].iter().filter(|o| **o).count();
        format!("{on} of 3 on")
    };
    let lead = "When Steam isn't open yet, Lodestar starts it quietly in the background: no library window.";
    ch |=
        section(ui, st, d, pal, Section::closed("general.steam", "Steam").summary(steam_on).lead(lead), |ui, st, _| {
            steam(ui, st, pal)
        });
    ch |=
        section(ui, st, d, pal, Section::open("general.interface", "Interface"), |ui, st, d| interface(ui, st, d, pal));
    let scripts_set = {
        let sc = &st.config.scripts;
        match [&sc.before_start, &sc.after_start, &sc.after_exit].iter().filter(|t| !t.trim().is_empty()).count() {
            0 => "none set".to_string(),
            n => format!("{n} of 3 set"),
        }
    };
    let lead = "Shell commands run around every game, as you (never as root). A game can opt out in Edit… → Scripts.";
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::closed("general.scripts", "Scripts").summary(scripts_set).lead(lead),
        |ui, st, _| scripts(ui, st, pal),
    );
    let logging = match st.detailed_logging() {
        Some(_) => "detailed logging on",
        None => "detailed logging off",
    };
    let lead = "Something not working? Turn on detailed logging, make it happen again, then save the logs and \
                attach the file to your bug report or Discord message.";
    let trouble = Section::closed("general.troubleshooting", "Troubleshooting").summary(logging).lead(lead);
    ch |= section(ui, st, d, pal, trouble, |ui, st, _| {
        troubleshooting(ui, st, pal);
        false
    });
    ch
}

/// General → Interface: UI scale and own windows. Returns "changed".
fn interface(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    let c = &mut st.config;
    if !d.scale_drag {
        d.ui_scale = c.ui_scale;
    }
    rows::row(
        ui,
        pal,
        "UI scale",
        "",
        Some(
            "Ctrl with + and -, or Ctrl + mouse wheel away from the covers, changes it too. Ctrl + 0 goes back to 1×.",
        ),
        |ui| {
            if ui.button("Reset").clicked() {
                d.ui_scale = 1.0;
                c.ui_scale = 1.0;
                ui.ctx().set_zoom_factor(1.0);
                ch = true;
            }
            let r = ui.add(
                egui::Slider::new(&mut d.ui_scale, SCALE_MIN..=SCALE_MAX).step_by(0.05).fixed_decimals(2).suffix("×"),
            );
            d.scale_drag = r.dragged();
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && (d.ui_scale - c.ui_scale).abs() > 0.001 {
                c.ui_scale = d.ui_scale;
                ui.ctx().set_zoom_factor(c.ui_scale.clamp(0.5, 3.0));
                ch = true;
            }
        },
    );
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Open settings and editors in their own windows",
        "Off: they open inside the main window",
        Some(
            "Settings, Add-ons, Edit game details, Emulated games and the artwork editor open as \
             separate windows you can move and resize (Lodestar remembers their size). Off: they \
             open inside the main window.",
        ),
        &mut st.config.desktop.own_windows,
    );
    ch
}

/// General → Scripts: the three shell commands around every game. Returns "changed".
fn scripts(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    let mut test = None;
    emulation_ui::indented(ui, |ui| {
        ui.add_space(8.0);
        let sc = &mut st.config.scripts;
        for (label, text) in [
            ("Before a game starts", &mut sc.before_start),
            ("After a game has started", &mut sc.after_start),
            ("After a game exits", &mut sc.after_exit),
        ] {
            let (changed, t) = crate::ui::desktop::edit::script_box(ui, label, text, pal);
            ch |= changed;
            if t {
                test = Some(text.clone());
            }
        }
    });
    if let Some(t) = test {
        st.test_script(&t);
    }
    ch
}

/// Troubleshooting: Detailed logging and Save logs… (logs_app.rs). Saves the config itself.
fn troubleshooting(ui: &mut Ui, st: &mut AppState, pal: &Pal) {
    let until = st.detailed_logging();
    let mut on = until.is_some();
    let sub = match until {
        Some(t) => format!("On until {}, then it switches itself off", crate::logs_app::until_words(t)),
        None => "Lodestar writes more about what it does, for a week".to_string(),
    };
    if rows::switch(ui, pal, "Detailed logging", &sub, None, &mut on) {
        st.set_detailed_logging(on);
    }
    row_separator(ui, pal);
    let saving = st.logs.saving();
    let mut save = false;
    rows::row(
        ui,
        pal,
        "Save logs",
        "One text file to attach to a bug report",
        Some(crate::logs::report::WHAT_IS_IN_IT),
        |ui| {
            let label = if saving { "Saving…" } else { "Save logs…" };
            save = ui.add_enabled(!saving, egui::Button::new(label)).clicked();
        },
    );
    if save {
        st.save_logs(true);
    }
    rows::note(ui, pal, crate::logs::report::WHAT_IS_LEFT_OUT);
    emulation_ui::indented(ui, |ui| saved_line(ui, st, pal));
}

/// Where the last logs went, with Open folder / Open file (or why it failed).
pub(crate) fn saved_line(ui: &mut Ui, st: &mut AppState, pal: &Pal) {
    use crate::logs_app::Saved;
    match st.logs.last.clone() {
        Some(Saved::Done(p)) => {
            ui.add_space(4.0);
            ui.label(RichText::new(format!("Saved to {}", st.tilde(&p))).color(pal.text));
            ui.horizontal(|ui| {
                if ui.button("Open folder").clicked()
                    && let Some(dir) = p.parent()
                {
                    st.open_path(dir);
                }
                if ui.button("Open file").on_hover_text("Read it before you send it").clicked() {
                    st.open_path(&p);
                }
            });
        }
        Some(Saved::Failed(e)) => {
            ui.add_space(4.0);
            ui.label(RichText::new(e).color(pal.danger));
        }
        None => {}
    }
}

/// Startup → "Start Lodestar when you log in", and how it opens then (autostart.rs). Saved in
/// the login entry itself, not the config.
fn login_start(ui: &mut Ui, st: &mut AppState, pal: &Pal) {
    use crate::autostart::{OpenIn, State};
    let state = st.autostart();
    let mut on = matches!(state, State::On(_));
    if rows::switch(ui, pal, "Start Lodestar when you log in", "", None, &mut on) {
        st.set_autostart(on.then(|| st.autostart_default()), false);
    }
    for note in st.autostart_notes() {
        rows::warning(ui, pal, note);
    }
    match state {
        State::On(open_in) => {
            let tray = st.tray_shown();
            let mut pick = open_in;
            emulation_ui::indented(ui, |ui| {
                row_separator(ui, pal);
                rows::row(ui, pal, "Open in", "", None, |ui| {
                    for v in OpenIn::choices(tray, open_in).into_iter().rev() {
                        ui.radio_value(&mut pick, v, v.label());
                    }
                });
                if let Some(note) = st.autostart_tray_note(open_in) {
                    rows::warning(ui, pal, note);
                }
            });
            if pick != open_in {
                st.set_autostart(Some(pick), false);
            }
        }
        State::Foreign => {
            rows::warning(
                ui,
                pal,
                "There is already a login entry called lodestar.desktop that Lodestar didn't make, so it \
                 was left alone.",
            );
            let mut replace = false;
            rows::row(ui, pal, "Use Lodestar's own login entry", "", None, |ui| {
                replace = ui.button("Replace it with Lodestar's").clicked();
            });
            if replace {
                st.set_autostart(Some(st.autostart_default()), true);
            }
        }
        State::Off => {}
    }
}

/// While playing: minimise, the tray, what closing does, and the Playing status. Returns
/// "changed".
fn while_playing(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::WhenClosing;
    let mut ch = false;
    // Wayland lets a window minimise itself (KWin honours it), but there is no way for it to
    // un-minimise or raise itself afterwards (winit ignores both), so Lodestar would stay
    // minimised after the game exits. The launcher only minimises when it can restore.
    let restorable = st.window_restorable;
    let mut minimise = st.config.minimize_on_launch && restorable;
    ui.add_enabled_ui(restorable, |ui| {
        if rows::switch(ui, pal, "Minimise Lodestar while a game runs", "", None, &mut minimise) && restorable {
            st.config.minimize_on_launch = minimise;
            ch = true;
        }
    });
    if !restorable {
        rows::warning(
            ui,
            pal,
            "Not available on Wayland: Lodestar could minimise, but couldn't restore itself \
             after the game exits.",
        );
    }
    row_separator(ui, pal);
    let tray = st.tray_shown();
    let hides = st.can_hide_from_taskbar();
    ch |= rows::switch(
        ui,
        pal,
        "Show Lodestar in the system tray",
        "",
        Some("Its icon shows and hides the window, stops the running game and quits Lodestar."),
        &mut st.config.tray_icon,
    );
    if st.config.tray_icon && !tray {
        rows::warning(ui, pal, "No system tray found on this desktop (yet): the icon shows once there is one.");
    }
    row_separator(ui, pal);
    let c = &mut st.config;
    let effective = WhenClosing::effective(c.when_closing, tray);
    let (text, problem) = match effective {
        _ if effective.uses_tray() && !tray => {
            ("There is no tray icon right now, so Lodestar minimises while a game runs instead.", true)
        }
        WhenClosing::TrayWhilePlaying if hides => (
            "While a game runs Lodestar keeps going in the system tray, so its play time is recorded; \
             click the tray icon to bring it back. Otherwise closing quits.",
            false,
        ),
        WhenClosing::TrayAlways if hides => (
            "Closing the window always leaves Lodestar running in the system tray. Quit in the menu, \
             Ctrl+Q or the tray icon's Quit quits.",
            false,
        ),
        WhenClosing::TrayWhilePlaying | WhenClosing::TrayAlways => (
            "This desktop can't hide windows from the taskbar: Lodestar minimises instead, and the \
             tray icon still stops the game or quits.",
            true,
        ),
        WhenClosing::MinimiseWhilePlaying => (
            "Lodestar stays in the taskbar until the game ends, so its play time is recorded. \
             Quit in the menu always quits.",
            false,
        ),
        WhenClosing::Quit => {
            ("A running game keeps running; Lodestar picks it up again the next time it starts.", false)
        }
        WhenClosing::Ask => ("While a game runs Lodestar asks whether to keep running or quit.", false),
    };
    rows::row(ui, pal, "When closing Lodestar", "", (!problem).then_some(text), |ui| {
        egui::ComboBox::from_id_salt("ls_when_closing").width(240.0).selected_text(effective.label()).show_ui(
            ui,
            |ui| {
                for v in WhenClosing::ALL {
                    if ui.selectable_label(v == effective, v.label()).clicked() && c.when_closing != Some(v) {
                        c.when_closing = Some(v);
                        ch = true;
                    }
                }
            },
        );
    });
    if problem {
        rows::warning(ui, pal, text);
    }
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Set completion status to Playing when launching",
        "",
        Some(
            "When a game's status isn't set yet, or is Not played / Plan to play. Change it any \
             time from ••• → Set completion status.",
        ),
        &mut st.config.auto_playing,
    );
    ch
}

/// General → Launchers: store clients around games and one game at a time. Returns "changed".
fn launchers(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::OneGameAtATime;
    let mut ch = false;
    let l = &mut st.config.launchers;
    ch |= rows::switch(
        ui,
        pal,
        "Hide store launchers while playing",
        "",
        Some(
            "Minimised once the game is running. Sign-in, update and error screens stay in view. Heroic starts without its window, which opens if the game doesn't come.",
        ),
        &mut l.hide_launchers,
    );
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Close launchers Lodestar opened when the game ends",
        "A launcher you opened yourself stays open",
        None,
        &mut l.close_launchers_after,
    );
    row_separator(ui, pal);
    let help = match l.one_game_at_a_time {
        OneGameAtATime::Ask => "Lodestar asks before closing the running game.",
        OneGameAtATime::CloseRunning => {
            "The running game is asked to quit, and closed if it doesn't, before the new one starts."
        }
        OneGameAtATime::AllowSeveral => "Games run side by side; nothing is closed.",
    };
    rows::row(ui, pal, "Starting a game while another runs", "", Some(help), |ui| {
        egui::ComboBox::from_id_salt("ls_one_game").width(190.0).selected_text(l.one_game_at_a_time.label()).show_ui(
            ui,
            |ui| {
                for v in OneGameAtATime::ALL {
                    ch |= ui.selectable_value(&mut l.one_game_at_a_time, v, v.label()).changed();
                }
            },
        );
    });
    ch
}

/// General → Steam: minimise, close and keep Steam around Steam games. Returns "changed".
fn steam(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    let l = &mut st.config.launchers;
    ch |= rows::switch(
        ui,
        pal,
        "Minimise Steam while a Steam game starts and runs",
        "",
        Some(
            "While Steam gets the game ready, its windows stay under Lodestar, which shows how far it is \
             (Show Steam's window brings them back; Steam's questions still come up). New ones normally don't \
             appear at all on KDE Plasma 6; on other desktops they can show for a moment, and Sway and Hyprland \
             may keep them on the screen. Once the game runs, Steam's library and pop-ups go out of sight.",
        ),
        &mut l.hide_steam,
    );
    row_separator(ui, pal);
    let mut close = l.close_steam_after;
    if rows::switch(
        ui,
        pal,
        "Close Steam when the game ends (if Lodestar started it)",
        "",
        Some(
            "Waits until Steam has finished saving to the cloud and installing an update, then quits it normally. \
             A Steam you opened yourself, or one another game still uses, stays open.",
        ),
        &mut close,
    ) {
        l.set_close_steam(close);
        ch = true;
    }
    row_separator(ui, pal);
    let mut keep = l.keep_steam_for_controller;
    if rows::switch(
        ui,
        pal,
        "Keep Steam running for controller support",
        "",
        Some(
            "Steam Input controller layouts (also for non-Steam games added to Steam) only work while Steam \
             runs. Steam is then only minimised, never closed.",
        ),
        &mut keep,
    ) {
        l.set_keep_steam(keep);
        ch = true;
    }
    ch
}

#[cfg(test)]
mod tests {
    use super::{SettingsDlg, Tab};
    use crate::app::AppState;

    /// The texts the whole page draws, in a window big enough for all of it.
    fn page_texts(st: &mut AppState, d: &mut SettingsDlg) -> Vec<String> {
        let ctx = egui::Context::default();
        let pal = crate::ui::desktop::Pal::from_palette(&crate::theme::Palette::default());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 6000.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            super::page(ui, st, d, &pal);
        });
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every setting the General page had before it was made of sections is still on it,
    /// once every section is open.
    #[test]
    fn every_general_setting_is_still_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut d = SettingsDlg::new(Tab::General);
        d.all_open = true;
        let texts = page_texts(&mut st, &mut d);
        let gone: Vec<&str> = [
            "Startup",
            "Start in",
            "Desktop mode",
            "Controller mode",
            "Start Lodestar when you log in",
            "Updates",
            "Check for updates automatically",
            "While playing",
            "Minimise Lodestar while a game runs",
            "Show Lodestar in the system tray",
            "When closing Lodestar",
            "Set completion status to Playing when launching",
            "Launchers",
            "Hide store launchers while playing",
            "Close launchers Lodestar opened when the game ends",
            "Starting a game while another runs",
            "Steam",
            "Minimise Steam while a Steam game starts and runs",
            "Close Steam when the game ends (if Lodestar started it)",
            "Keep Steam running for controller support",
            "Interface",
            "UI scale",
            "Open settings and editors in their own windows",
            "Scripts",
            "Before a game starts",
            "After a game has started",
            "After a game exits",
            "Troubleshooting",
            "Detailed logging",
            "Save logs…",
        ]
        .into_iter()
        .filter(|l| !texts.iter().any(|t| t == l))
        .collect();
        assert!(gone.is_empty(), "{gone:?} missing from {texts:?}");
    }

    /// Steam, Scripts and Troubleshooting start closed and say what they hold.
    #[test]
    fn the_rarely_changed_sections_start_closed_with_what_they_hold() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.scripts.after_exit = "notify-send done".into();
        let mut d = SettingsDlg::new(Tab::General);
        let texts = page_texts(&mut st, &mut d);
        for shown in ["Check for updates automatically", "When closing Lodestar", "UI scale", "1 of 3 set"] {
            assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
        }
        for folded in ["Keep Steam running for controller support", "Before a game starts", "Detailed logging"] {
            assert!(!texts.iter().any(|t| t == folded), "{folded} shows while its section is closed");
        }
        assert!(st.config.desktop.settings_open.is_empty(), "drawing saves nothing");
    }
}
