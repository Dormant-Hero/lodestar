//! Settings → Controller: the controllers connected, desktop and controller mode, the menu
//! button, button prompts, categories, the screen, videos and sounds, power options and the held
//! direction's repeat, as sections of rows (rows.rs).

use super::rows::{self, Section, section};
use super::*;
use crate::theme::ThemeInfo;
use crate::theme::parts::Part;
use crate::ui::desktop::dialogs::button_row;
use crate::ui::desktop::emulation_ui::{self, row_separator};

/// Settings → Controller → Menu button: "Lodestar's menu button", the combination (a preset,
/// the one in use, or "Record…" on the pad) and what the choice means; the names are the
/// controller Settings → Input ones. Returns "changed".
fn menu_button_choice(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::{MenuButton, MenuCombo};
    use crate::ui::controller::settings::{
        MENU_BUTTON_LABEL, MENU_COMBO_LABEL, combo_note, home_button_note, home_note,
    };
    let mut ch = false;
    let c = &mut st.config.controller;
    let home = c.active_menu_combo().is_none().then(home_button_note);
    rows::row(ui, pal, MENU_BUTTON_LABEL, "", home.as_deref(), |ui| {
        egui::ComboBox::from_id_salt("ls_menu_button").width(170.0).selected_text(c.menu_button.label()).show_ui(
            ui,
            |ui| {
                for b in MenuButton::ALL {
                    // Picking the one already shown counts too while the question is unanswered.
                    if ui.selectable_label(c.menu_button == b, b.label()).clicked()
                        && (c.menu_button != b || !c.menu_button_asked)
                    {
                        c.menu_button = b;
                        // Chosen here: "Which button opens Lodestar's menu?" has nothing left to ask.
                        c.menu_button_asked = true;
                        ch = true;
                    }
                }
            },
        );
    });
    let Some(combo) = c.active_menu_combo() else {
        return ch;
    };
    let mut record = false;
    let note = format!("{} {}", combo_note(c.menu_combo), home_note(c));
    rows::row(ui, pal, MENU_COMBO_LABEL, "", Some(&note), |ui| {
        record =
            ui.button("Record…").on_hover_text("Hold the buttons you want on the controller, then let go").clicked();
        let mut choices: Vec<MenuCombo> = MenuCombo::PRESETS.to_vec();
        if !choices.contains(&combo) {
            choices.insert(0, combo);
        }
        egui::ComboBox::from_id_salt("ls_menu_combo").width(170.0).selected_text(combo.label()).show_ui(ui, |ui| {
            for m in choices {
                if ui.selectable_label(combo == m, m.label()).clicked() && combo != m {
                    c.menu_combo = m;
                    ch = true;
                }
            }
        });
    });
    emulation_ui::indented(ui, |ui| ch |= combo_recorder(ui, st, record, pal));
    ch
}

/// Desktop "Record…": the pad records the buttons held together (input.rs `record_combo`, renewed
/// every frame while this shows; it lapses on its own if the page closes), then Use / Try again /
/// Cancel. Returns "changed".
fn combo_recorder(ui: &mut Ui, st: &mut AppState, start: bool, pal: &Pal) -> bool {
    use crate::input::{RecordPoll, Recorded};
    #[derive(Clone, Copy)]
    enum Step {
        Waiting,
        Took(Recorded),
    }
    let id = egui::Id::unique("ls_menu_combo_recorder");
    let mut step = ui.data(|d| d.get_temp::<Step>(id));
    if start {
        step = Some(Step::Waiting);
    }
    let mut ch = false;
    let mut next = step;
    match step {
        None => {}
        Some(Step::Waiting) => match st.input.record_combo() {
            RecordPoll::Waiting(live) => {
                let held = if live.is_empty() { "nothing yet".to_string() } else { live.label() };
                ui.horizontal(|ui| {
                    ui.label(format!("Hold the buttons you want on the controller, then let go. Held: {held}"));
                    if ui.button("Cancel").clicked() {
                        st.input.stop_recording();
                        next = None;
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            RecordPoll::Done(take) => {
                next = Some(Step::Took(take));
                ui.ctx().request_repaint();
            }
        },
        Some(Step::Took(take)) => {
            let v = crate::ui::controller::combo::take_verdict(take);
            hint_text(ui, &format!("{}: {}", v.heading, v.text), pal);
            let buttons = if v.usable { Buttons::primary("Use this combination", true) } else { Buttons::default() };
            let f = button_row(ui, pal, buttons.cancel("Cancel"), |ui| {
                if ui.button("Try again").clicked() {
                    next = Some(Step::Waiting);
                }
            });
            if f.primary {
                st.config.controller.menu_combo = take.combo;
                ch = true;
                next = None;
            }
            if f.cancel {
                next = None;
            }
        }
    }
    ui.data_mut(|d| match next {
        Some(s) => {
            d.insert_temp(id, s);
        }
        None => d.remove::<Step>(id),
    });
    ch
}

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    let pads = st.input.gamepads();
    let found = match pads.len() {
        0 => "none found".to_string(),
        1 => "1 connected".to_string(),
        n => format!("{n} connected"),
    };
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::open("controller.connected", "Connected controllers").summary(found),
        |ui, st, _| {
            if pads.is_empty() {
                rows::row(ui, pal, "None detected", "Plug one in or pair it, and it shows here", None, |_| {});
                row_separator(ui, pal);
            }
            for p in &pads {
                rows::row(ui, pal, p, "", None, |_| {});
                row_separator(ui, pal);
            }
            rows::row(ui, pal, "Controller mode", "Lodestar full screen, made for the controller", None, |ui| {
                if ui.button("Switch to controller mode now").clicked() {
                    st.switch_mode(crate::app::Mode::Controller);
                }
            });
            false
        },
    );
    ch |= section(ui, st, d, pal, Section::open("controller.desktop", "Desktop mode"), |ui, st, _| {
        let c = &mut st.config.controller;
        let name = c.menu_button_name();
        let help = format!(
            "Move around the library, its menus and windows while Lodestar is the active window and no \
             game is running. While a game runs only the menu button ({name}) reaches Lodestar."
        );
        rows::switch(
            ui,
            pal,
            "Use the controller in desktop mode",
            "Move around the library, its menus and windows",
            Some(&help),
            &mut c.desktop_navigation,
        )
    });
    ch |= section(ui, st, d, pal, Section::open("controller.mode", "Controller mode"), |ui, st, d| {
        let mut ch = false;
        controller_look(ui, st, d, pal);
        row_separator(ui, pal);
        let c = &mut st.config.controller;
        ch |= rows::switch(ui, pal, "Fullscreen", "", None, &mut c.fullscreen);
        row_separator(ui, pal);
        ch |= rows::switch(ui, pal, "Allow quitting from the controller menu", "", None, &mut c.allow_quit);
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            "Swap confirm / back",
            "Confirm on the right button, as in Nintendo games",
            None,
            &mut c.swap_ab,
        );
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            "Hide the mouse pointer in controller mode",
            "It comes back when the mouse moves",
            None,
            &mut c.hide_cursor,
        );
        row_separator(ui, pal);
        ch |= rows::switch(ui, pal, "Ask before a random game in controller mode", "", None, &mut c.random_asks);
        row_separator(ui, pal);
        let name = c.menu_button_name();
        let help = format!(
            "While a game runs, Lodestar always ignores the controller (your presses only reach the game), \
             except the menu button ({name})."
        );
        let mut fg_only = !c.background_input;
        if rows::switch(
            ui,
            pal,
            "Only use the controller when Lodestar is the active window",
            "",
            Some(&help),
            &mut fg_only,
        ) {
            c.background_input = !fg_only;
            ch = true;
        }
        ch
    });
    ch |= section(ui, st, d, pal, Section::open("controller.menu_button", "Menu button"), |ui, st, _| {
        use crate::ui::controller::settings::{
            MENU_BUTTON_DESKTOP, MENU_BUTTON_IN_GAME, PAUSE_GAME_LABEL, PAUSE_GAME_PLAY_TIME, PAUSE_GAME_WARNING,
        };
        let mut ch = menu_button_choice(ui, st, pal);
        let c = &mut st.config.controller;
        row_separator(ui, pal);
        ch |= rows::switch(ui, pal, MENU_BUTTON_IN_GAME, "", None, &mut c.guide_opens_lodestar);
        row_separator(ui, pal);
        ch |= rows::switch(ui, pal, MENU_BUTTON_DESKTOP, "", None, &mut c.guide_opens_controller_mode);
        row_separator(ui, pal);
        let help = format!("The status bar gets a Pause button too. {PAUSE_GAME_PLAY_TIME}");
        ch |= rows::switch(
            ui,
            pal,
            PAUSE_GAME_LABEL,
            "The game freezes until you resume it",
            Some(&help),
            &mut c.pause_game,
        );
        rows::warning(ui, pal, PAUSE_GAME_WARNING);
        ch
    });
    let prompts = {
        let detected = st.detected_button_style().unwrap_or_default();
        let c = &st.config.controller;
        let shown = prompts_name(c.button_prompts, detected);
        if c.prompts_follow_input { format!("{shown} · keyboard keys on") } else { shown }
    };
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::closed("controller.prompts", "Button prompts").summary(prompts),
        |ui, st, _| button_prompts(ui, st, pal),
    );
    let (shown, all) = categories_count(ui, st);
    let cats = Section::closed("controller.categories", "Categories")
        .summary(format!("{shown} of {all} shown"))
        .lead("Hiding a category never hides its games: they stay in All Games.");
    ch |= section(ui, st, d, pal, cats, |ui, st, _| categories(ui, st, pal));
    let on_screen = {
        let c = &st.config.controller;
        let on: Vec<&str> = [(c.show_clock, "clock"), (c.show_battery, "battery")]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, n)| *n)
            .collect();
        let shows = if on.is_empty() { "no clock".to_string() } else { on.join(" and ") };
        format!("{shows} · {} text", c.text_size.label().to_lowercase())
    };
    ch |= section(ui, st, d, pal, Section::closed("controller.screen", "Screen").summary(on_screen), |ui, st, _| {
        screen(ui, st, pal)
    });
    let videos = {
        let c = &st.config.controller;
        let v = if c.theme_videos { "theme videos on" } else { "theme videos off" };
        let theme = &st.controller_theme.file;
        let music_theme = !theme.music.is_empty() || st.own_songs_play();
        format!("{v} · music {}", c.music.label(music_theme).to_lowercase())
    };
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::closed("controller.videos", "Videos and sounds").summary(videos),
        |ui, st, _| videos_and_sounds(ui, st, pal),
    );
    let power = {
        let p = &st.config.controller.power;
        let on = [p.shutdown, p.restart, p.suspend, p.lock, p.logout].iter().filter(|o| **o).count();
        format!("{on} of 5 on")
    };
    let power = Section::closed("controller.power", "Power options in the controller menu")
        .summary(power)
        .lead("Each one asks before it does anything.");
    ch |= section(ui, st, d, pal, power, |ui, st, _| {
        let p = &mut st.config.controller.power;
        let mut ch = false;
        rows::pills(ui, None, |ui| {
            for (on, label) in [
                (&mut p.shutdown, "Shut down"),
                (&mut p.restart, "Restart"),
                (&mut p.suspend, "Sleep"),
                (&mut p.lock, "Lock"),
                (&mut p.logout, "Log out"),
            ] {
                if rows::pill(ui, pal, label, *on, true).clicked() {
                    *on = !*on;
                    ch = true;
                }
            }
        });
        ch
    });
    let repeat = {
        let c = &st.config.controller;
        format!("{} ms · {} ms", c.repeat_delay_ms, c.repeat_interval_ms)
    };
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::closed("controller.repeat", "Held direction repeat").summary(repeat),
        |ui, st, _| {
            let c = &mut st.config.controller;
            let mut ch = false;
            rows::row(ui, pal, "Initial delay", "Before a held direction starts repeating", None, |ui| {
                ch |= ui.add(egui::Slider::new(&mut c.repeat_delay_ms, 150..=800).suffix(" ms")).changed();
            });
            row_separator(ui, pal);
            rows::row(ui, pal, "Repeat interval", "Between the repeats", None, |ui| {
                ch |= ui.add(egui::Slider::new(&mut c.repeat_interval_ms, 30..=250).suffix(" ms")).changed();
            });
            ch
        },
    );
    ch
}

/// What "Show buttons as" calls a choice ("Automatic (Xbox)").
fn prompts_name(p: crate::config::ButtonPrompts, detected: crate::input::ButtonStyle) -> String {
    match p {
        crate::config::ButtonPrompts::Auto => format!("Automatic ({})", detected.label()),
        p => p.label().to_string(),
    }
}

/// Settings → Controller → Button prompts: which buttons the prompts show, keyboard keys, and
/// how they look now. Returns "changed".
fn button_prompts(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::ButtonPrompts;
    use crate::theme::render::draw::{Button, Hint, Prompts, hints_width, paint_hints};
    let detected = st.detected_button_style().unwrap_or_default();
    let c = &mut st.config.controller;
    let mut ch = false;
    let choices: Vec<(ButtonPrompts, String)> =
        ButtonPrompts::ALL.iter().map(|&p| (p, prompts_name(p, detected))).collect();
    ch |= rows::choice(
        ui,
        pal,
        "ls_button_prompts",
        "Show buttons as",
        "",
        Some(
            "Automatic shows the buttons of the controller you used last (Xbox without one). \
             Only the labels change: the button in the same place always does the same thing.",
        ),
        220.0,
        &mut c.button_prompts,
        &choices,
    );
    row_separator(ui, pal);
    ch |=
        rows::switch(ui, pal, crate::ui::controller::settings::KEYBOARD_PROMPTS, "", None, &mut c.prompts_follow_input);
    row_separator(ui, pal);
    let prompts = Prompts::new(c.button_prompts.resolve(|| Some(detected)), c.swap_ab);
    let hints = [
        Hint::new(Button::A, "Select"),
        Hint::new(Button::B, "Back"),
        Hint::new(Button::X, "Favourite"),
        Hint::new(Button::Y, "Search"),
        Hint::new(Button::LB, "Page"),
        Hint::new(Button::Start, "Menu"),
        Hint::new(Button::Select, "Options"),
    ];
    emulation_ui::indented(ui, |ui| {
        ui.add_space(8.0);
        let (px, fam) = (13.0, egui::FontFamily::Proportional);
        // A narrow window: two rows instead of running off the right edge.
        let all = hints_width(ui.painter(), &hints, prompts, fam.clone(), px);
        let rows: Vec<&[Hint]> =
            if all <= ui.available_width() { vec![&hints[..]] } else { vec![&hints[..4], &hints[4..]] };
        for row in rows {
            let w = hints_width(ui.painter(), row, prompts, fam.clone(), px);
            let (rect, _) = ui.allocate_exact_size(vec2(w, px * 2.0), egui::Sense::hover());
            paint_hints(
                ui.painter(),
                rect,
                row,
                prompts,
                fam.clone(),
                px,
                pal.text,
                pal.text,
                pal.bg,
                crate::theme::Align::Left,
            );
        }
    });
    ch
}

/// Settings → Controller → Screen: what controller mode's screens show. Returns "changed".
fn screen(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::{BlurredBackgrounds, TextSize};
    let c = &mut st.config.controller;
    let mut ch = false;
    ch |= rows::switch(ui, pal, "Show the clock", "", None, &mut c.show_clock);
    row_separator(ui, pal);
    ch |= rows::switch(ui, pal, "Show the battery level", "Laptops and handhelds", None, &mut c.show_battery);
    row_separator(ui, pal);
    let mut blurred = c.blurred_backgrounds();
    let choices: Vec<(BlurredBackgrounds, String)> =
        BlurredBackgrounds::ALL.iter().map(|&b| (b, b.label().to_string())).collect();
    if rows::choice(ui, pal, "ls_ctl_blurred", BlurredBackgrounds::TITLE, "", None, 150.0, &mut blurred, &choices) {
        c.set_blurred_backgrounds(blurred);
        ch = true;
    }
    row_separator(ui, pal);
    ch |= rows::switch(ui, pal, "Darken the background", "", None, &mut c.darken_background);
    row_separator(ui, pal);
    ch |= rows::switch(ui, pal, "Show game titles", "", None, &mut c.show_titles);
    row_separator(ui, pal);
    ch |= rows::switch(ui, pal, "Dim games that aren't installed", "", None, &mut c.darken_not_installed);
    row_separator(ui, pal);
    let choices: Vec<(TextSize, String)> = TextSize::ALL.iter().map(|&t| (t, t.label().to_string())).collect();
    ch |= rows::choice(ui, pal, "ls_ctl_text_size", "Text size", "", None, 150.0, &mut c.text_size, &choices);
    ch
}

type CategoryRows = std::sync::Arc<Vec<(&'static str, Vec<(crate::library::Category, String)>)>>;

/// The categories by checklist group, with their labels: counting every category's games is a
/// pass over the library each, so once per change.
fn category_rows(ui: &Ui, st: &AppState) -> CategoryRows {
    let id = egui::Id::unique("ls_ctl_categories");
    let generation = st.library.generation;
    match ui.data(|d| d.get_temp::<(u64, CategoryRows)>(id)) {
        Some((g, rows)) if g == generation => rows,
        _ => {
            let rows: CategoryRows = std::sync::Arc::new(crate::ui::controller::categories::checklist(&st.library));
            ui.data_mut(|d| d.insert_temp(id, (generation, rows.clone())));
            rows
        }
    }
}

/// How many categories controller mode shows, of how many.
fn categories_count(ui: &Ui, st: &AppState) -> (usize, usize) {
    let rows = category_rows(ui, st);
    let choice = &st.config.controller.categories;
    let all = rows.iter().flat_map(|(_, cats)| cats.iter());
    let shown = all.clone().filter(|(c, _)| !c.hideable() || choice.shows(&c.collection.key(), c.default)).count();
    (shown, all.count())
}

/// Settings → Controller → Categories: the checklist of controller Settings → General →
/// Categories, as pills by group. Returns "changed".
fn categories(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let rows = category_rows(ui, st);
    let mut ch = false;
    let choice = &mut st.config.controller.categories;
    for (i, (group, cats)) in rows.iter().enumerate() {
        if i > 0 {
            row_separator(ui, pal);
        }
        rows::pills(ui, Some(group), |ui| {
            for (c, label) in cats {
                let key = c.collection.key();
                if !c.hideable() {
                    rows::pill(ui, pal, label, true, false)
                        .on_hover_text("Always shown: every game stays one press away here");
                    continue;
                }
                let shown = choice.shows(&key, c.default);
                let mut r = rows::pill(ui, pal, label, shown, true);
                if c.collection.kind == crate::library::CollectionKind::Pc {
                    r = r.on_hover_text(crate::ui::controller::categories::PC_HELP);
                }
                if r.clicked() {
                    choice.set(&key, c.default, !shown);
                    ch = true;
                }
            }
        });
    }
    ch
}

/// Settings → Controller → Videos and sounds: the same settings, with the same choices, as
/// controller mode's Settings → Visuals (Theme videos) and Settings → Audio, so a theme import
/// report read on the desktop doesn't point at a switch only controller mode has.
fn videos_and_sounds(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::config::AudioMode;
    let mut ch = false;
    let theme = &st.controller_theme.file;
    let (sounds_theme, music_theme) = (!theme.sounds.is_empty(), !theme.music.is_empty() || st.own_songs_play());
    let songs = st.own_music.songs.len();
    let mut add_music = false;
    let c = &mut st.config.controller;
    ch |= rows::switch(
        ui,
        pal,
        "Theme videos",
        "Played behind the games",
        Some("Videos a controller theme plays behind the games. They rest while a game runs."),
        &mut c.theme_videos,
    );
    if c.theme_videos && !crate::media::videos_available() {
        rows::warning(ui, pal, &crate::media::deps::message(crate::media::deps::Need::Video));
    }
    if c.theme_videos {
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            crate::ui::controller::settings::GAME_VIDEO_SOUND,
            "The selected game's own video",
            Some("Hear the selected game's own video while it plays (not a theme's background videos)."),
            &mut c.video_sound,
        );
    }
    if c.theme_videos && c.video_sound {
        row_separator(ui, pal);
        rows::row(ui, pal, crate::ui::controller::settings::GAME_VIDEO_VOLUME, "", None, |ui| {
            ch |= ui.add(egui::Slider::new(&mut c.video_volume, 0..=100).suffix(" %")).changed();
        });
    }
    let help = "Automatic plays them when the controller theme brings its own, and music once you've added \
                songs. They play only in controller mode, never while a game runs. Volume and the music \
                folder are in controller mode: Settings → Audio.";
    let modes = |theme_has: bool| -> Vec<(AudioMode, String)> {
        [AudioMode::Auto, AudioMode::On, AudioMode::Off].iter().map(|&m| (m, m.label(theme_has).to_string())).collect()
    };
    row_separator(ui, pal);
    ch |= rows::choice(
        ui,
        pal,
        "ls_ctl_nav_sounds",
        "Navigation sounds",
        "",
        Some(help),
        150.0,
        &mut c.nav_sounds,
        &modes(sounds_theme),
    );
    row_separator(ui, pal);
    let words = match songs {
        0 => "No songs added yet".to_string(),
        1 => "1 song added".to_string(),
        n => format!("{n} songs added"),
    };
    ch |= rows::choice(
        ui,
        pal,
        "ls_ctl_music",
        "Background music",
        "",
        Some(help),
        150.0,
        &mut c.music,
        &modes(music_theme),
    );
    row_separator(ui, pal);
    rows::row(ui, pal, "Your music", &words, None, |ui| {
        add_music = ui.button("Add music…").clicked();
    });
    if add_music {
        st.desktop_open = Some(crate::app::DesktopOpen::AddMusic); // opens over Settings
    }
    ch
}

/// Settings → Controller's theme picker: what it shows closed (the theme set, named as in its
/// rows) and its rows (theme, label, chosen), the same as Appearance → Controller theme's.
fn theme_picker(st: &AppState) -> (String, Vec<(&ThemeInfo, String, bool)>) {
    let part = Part::Controller;
    let label = |t: &ThemeInfo| theme_choice_label(&t.meta.name, &t.meta.origin);
    let closed = super::appearance::theme_in_use_info(st, part)
        .map(label)
        .unwrap_or_else(|| st.controller_theme.file.theme.name.clone());
    let rows = super::appearance::theme_rows(st, part).into_iter().map(|(t, chosen)| (t, label(t), chosen)).collect();
    (closed, rows)
}

/// Settings → Controller: which theme controller mode uses (the same choice, same name and
/// same entries as Appearance → Controller theme), with each theme's description on hover,
/// and a way to that theme's options (they live under Appearance with the desktop theme's).
fn controller_look(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) {
    let mut set = None;
    let options = crate::ui::theme_options::in_use(st, Part::Controller).is_some();
    let mut to_options = false;
    rows::row(ui, pal, "Controller theme", "", None, |ui| {
        let (closed, rows) = theme_picker(st);
        egui::ComboBox::from_id_salt("ls_ctl_look").width(220.0).selected_text(closed).show_ui(ui, |ui| {
            for (t, label, chosen) in rows {
                let r = ui.selectable_label(chosen, label);
                let r = if t.meta.description.is_empty() { r } else { r.on_hover_text(&t.meta.description) };
                if r.clicked() {
                    set = Some(t.key.clone());
                }
            }
        });
        if options {
            to_options = ui
                .button("Theme options…")
                .on_hover_text("Choices this theme's author offers (Settings → Appearance)")
                .clicked();
        }
    });
    if let Some(k) = set {
        st.use_theme(Part::Controller, &k);
    }
    if to_options {
        d.tab = Tab::Appearance;
        d.reveal = Some("appearance.theme_options".into());
    }
}

#[cfg(test)]
mod tests {
    use super::{SettingsDlg, Tab, controller_look, theme_picker};
    use crate::app::AppState;

    /// Settings → Controller's picker shows a choice saved in other case as chosen, by name.
    #[test]
    fn the_controller_picker_shows_a_choice_saved_in_other_case() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.controller.theme = "meridian".into();
        st.controller_theme = st.themes.load("meridian");
        let (closed, rows) = theme_picker(&st);
        assert_eq!(closed, "Meridian");
        let chosen: Vec<&str> = rows.iter().filter(|(_, _, on)| *on).map(|(t, _, _)| t.key.as_str()).collect();
        assert_eq!(chosen, ["Meridian"]);
        assert_eq!(st.config.controller.theme, "meridian", "nothing is written back");
    }

    /// The texts the controller theme row draws.
    fn look_texts(st: &mut AppState) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut d = SettingsDlg::new(Tab::Controller);
        let pal = crate::ui::desktop::Pal::from_palette(&crate::theme::Palette::default());
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| controller_look(ui, st, &mut d, &pal));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The "Theme options…" link is there for a controller theme with options, also when it
    /// was saved in other case.
    #[test]
    fn the_theme_options_link_shows_for_a_choice_saved_in_other_case() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        assert!(!look_texts(&mut st).iter().any(|t| t == "Theme options…"), "Lodestar has none");
        crate::ui::theme_options::imported_with_options(&mut st, "Opts");
        st.config.controller.theme = "OPTS".into();
        st.controller_theme = st.themes.load("OPTS");
        assert!(look_texts(&mut st).iter().any(|t| t == "Theme options…"));
    }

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

    /// Every setting the Controller page had before it was made of sections is still on it,
    /// with Pause game's warning, once every section is open.
    #[test]
    fn every_controller_setting_is_still_there() {
        use crate::ui::controller::settings::*;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let c = &mut st.config.controller;
        c.menu_button = crate::config::MenuButton::Combo;
        c.theme_videos = true;
        c.video_sound = true;
        let mut d = SettingsDlg::new(Tab::Controller);
        d.all_open = true;
        let texts = page_texts(&mut st, &mut d);
        for label in [
            "Connected controllers",
            "Switch to controller mode now",
            "Desktop mode",
            "Use the controller in desktop mode",
            "Controller mode",
            "Controller theme",
            "Fullscreen",
            "Allow quitting from the controller menu",
            "Swap confirm / back",
            "Hide the mouse pointer in controller mode",
            "Ask before a random game in controller mode",
            "Only use the controller when Lodestar is the active window",
            "Menu button",
            MENU_BUTTON_LABEL,
            MENU_COMBO_LABEL,
            "Record…",
            MENU_BUTTON_IN_GAME,
            MENU_BUTTON_DESKTOP,
            PAUSE_GAME_LABEL,
            PAUSE_GAME_WARNING,
            "Button prompts",
            "Show buttons as",
            KEYBOARD_PROMPTS,
            "Categories",
            "Hiding a category never hides its games: they stay in All Games.",
            "Screen",
            "Show the clock",
            "Show the battery level",
            crate::config::BlurredBackgrounds::TITLE,
            "Darken the background",
            "Show game titles",
            "Dim games that aren't installed",
            "Text size",
            "Videos and sounds",
            "Theme videos",
            GAME_VIDEO_SOUND,
            GAME_VIDEO_VOLUME,
            "Navigation sounds",
            "Background music",
            "Add music…",
            "Power options in the controller menu",
            "Each one asks before it does anything.",
            "Shut down",
            "Restart",
            "Sleep",
            "Lock",
            "Log out",
            "Held direction repeat",
            "Initial delay",
            "Repeat interval",
        ] {
            assert!(texts.iter().any(|t| t == label), "{label} is missing: {texts:?}");
        }
    }

    /// As it starts, the long lists are closed and say what they hold; the short sections and
    /// Pause game's warning show.
    #[test]
    fn the_long_lists_start_closed_with_what_they_hold() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.controller.power.shutdown = true;
        st.config.controller.power.restart = false;
        st.config.controller.power.suspend = false;
        st.config.controller.power.lock = false;
        st.config.controller.power.logout = false;
        let mut d = SettingsDlg::new(Tab::Controller);
        let texts = page_texts(&mut st, &mut d);
        let has = |t: &str| texts.iter().any(|x| x == t);
        assert!(has("Fullscreen") && has(crate::ui::controller::settings::PAUSE_GAME_WARNING));
        assert!(has("1 of 5 on") && !has("Shut down"), "{texts:?}");
        let c = &st.config.controller;
        assert!(has(&format!("{} ms · {} ms", c.repeat_delay_ms, c.repeat_interval_ms)) && !has("Initial delay"));
        assert!(!has("Show the clock") && !has("Theme videos") && !has("Show buttons as"));
    }
}
