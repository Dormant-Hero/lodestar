//! Settings → Appearance: the themes and their options, the app icon, and how the game page,
//! the details panel, the grid, the top bar and the sidebar look, in sections of rows.

use super::rows::{self, Section, section};
use super::*;
use crate::config::TitleShown;
use crate::theme::ThemeInfo;
use crate::theme::parts::{self, Part};
use crate::ui::desktop::emulation_ui::{self, row_separator};

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal, desk: &mut DesktopUi) -> bool {
    let mut ch = false;
    // The top bar's and the sidebar's right-click menus open Settings at their sections.
    if std::mem::take(&mut d.to_topbar) {
        d.reveal = Some("appearance.topbar".into());
    }
    if std::mem::take(&mut d.to_sidebar) {
        d.reveal = Some("appearance.sidebar".into());
    }
    ch |= section(ui, st, d, pal, Section::open("appearance.themes", "Themes"), |ui, st, d| themes(ui, st, d, pal));
    if super::theme_options::offered(st) {
        let opts = Section::open("appearance.theme_options", "Theme options").bare();
        ch |= section(ui, st, d, pal, opts, |ui, st, _| {
            super::theme_options::show(ui, st, pal);
            false
        });
    }
    if let Some(title) = super::your_choices::title_shown(st) {
        let mine = Section::open("appearance.your_choices", &title);
        ch |= section(ui, st, d, pal, mine, |ui, st, _| {
            super::your_choices::show(ui, st, pal, desk);
            false
        });
    }
    // A picture being read finishes also while its section is folded.
    super::app_icon::poll(ui.ctx(), st, &mut d.icon);
    let icon = st.app_icon_choice().name;
    ch |= section(ui, st, d, pal, Section::closed("appearance.app_icon", "App icon").summary(icon), |ui, st, d| {
        emulation_ui::indented(ui, |ui| {
            ui.add_space(8.0);
            super::app_icon::block(ui, st, &mut d.icon, pal);
        });
        false
    });
    ch |= section(ui, st, d, pal, Section::open("appearance.game_page", "Game page"), |ui, st, _| {
        let mut ch = false;
        if let Some(t) = title_choice(
            ui,
            pal,
            "ls_page_title",
            "",
            Some("To hide the logo or name for one game only, use Hide logo in Arrange mode on that game's page."),
            st.config.desktop.page_title(),
        ) {
            st.config.desktop.set_page_title(t);
            ch = true;
        }
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            "Show play sessions",
            "When you played the game and for how long",
            Some(
                "When you played the game and for how long, on its page and in the details panel. Only games \
                 played since this was added have sessions.",
            ),
            &mut st.config.desktop.show_sessions,
        );
        ch
    });
    ch |= section(ui, st, d, pal, Section::open("appearance.panel", "Details panel"), |ui, st, _| {
        let cur = st.config.desktop.panel_title;
        match title_choice(ui, pal, "ls_panel_title", "The panel beside the Grid and List views", None, cur) {
            Some(t) => {
                st.config.desktop.panel_title = t;
                true
            }
            None => false,
        }
    });
    ch |= section(ui, st, d, pal, Section::open("appearance.grid", "Grid"), |ui, st, _| grid(ui, st, pal, desk));
    let bar = super::topbar::summary(&st.config.desktop.topbar);
    ch |= section(ui, st, d, pal, Section::closed("appearance.topbar", "Top bar").summary(bar), |ui, st, _d| {
        super::topbar::block(ui, st, pal)
    });
    let side = super::sidebar::summary(st, desk);
    ch |= section(ui, st, d, pal, Section::closed("appearance.sidebar", "Sidebar").summary(side), |ui, st, _d| {
        super::sidebar::block(ui, st, pal, desk)
    });
    ch
}

/// Themes: the desktop and controller theme, their colours, the game background, more themes.
fn themes(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    let entries = |part: Part| -> Vec<(String, String, bool)> {
        theme_rows(st, part)
            .into_iter()
            .map(|(i, chosen)| (i.key.clone(), theme_choice_label(&i.meta.name, &i.meta.origin), chosen))
            .collect()
    };
    let (desktop_themes, controller_themes) = (entries(Part::Desktop), entries(Part::Controller));
    let shown = |part: Part| {
        theme_in_use_info(st, part).map_or_else(|| st.theme_key(part).to_string(), |i| i.meta.name.clone())
    };
    let (desktop_shown, controller_shown) = (shown(Part::Desktop), shown(Part::Controller));
    let mut set_desktop = None;
    let mut set_controller = None;
    let mut set_scheme: Option<(Part, Option<String>)> = None;
    rows::row(ui, pal, "Desktop theme", "Its colours and fonts", None, |ui| {
        egui::ComboBox::from_id_salt("ls_desk_theme").width(240.0).selected_text(desktop_shown).show_ui(ui, |ui| {
            for (key, label, chosen) in &desktop_themes {
                if ui.selectable_label(*chosen, label).clicked() {
                    set_desktop = Some(key.clone());
                }
            }
        });
    });
    row_separator(ui, pal);
    rows::row(ui, pal, "Controller theme", "Controller mode's whole layout", None, |ui| {
        egui::ComboBox::from_id_salt("ls_ctl_theme").width(240.0).selected_text(controller_shown).show_ui(ui, |ui| {
            for (key, label, chosen) in &controller_themes {
                if ui.selectable_label(*chosen, label).clicked() {
                    set_controller = Some(key.clone());
                }
            }
        });
    });
    for (part, theme) in [(Part::Desktop, st.desktop_theme.clone()), (Part::Controller, st.controller_theme.clone())] {
        if theme.file.color_schemes.is_empty() {
            continue;
        }
        let controller = part == Part::Controller;
        let cur =
            if controller { st.config.controller.color_scheme.clone() } else { st.config.desktop_color_scheme.clone() };
        let label = |k: &Option<String>| {
            k.as_ref()
                .and_then(|k| theme.file.color_schemes.get(k).map(|s| s.label_or(k).to_string()))
                .unwrap_or_else(|| "Theme's own".into())
        };
        row_separator(ui, pal);
        let title = if controller { "Controller colours" } else { "Desktop colours" };
        rows::row(ui, pal, title, "", None, |ui| {
            egui::ComboBox::from_id_salt(("ls_theme_scheme", controller))
                .width(240.0)
                .selected_text(label(&cur))
                .show_ui(ui, |ui| {
                    let mut opts: Vec<Option<String>> = vec![None];
                    opts.extend(theme.file.color_schemes.keys().cloned().map(Some));
                    for o in opts {
                        if ui.selectable_label(o == cur, label(&o)).clicked() {
                            set_scheme = Some((part, o));
                        }
                    }
                });
        });
    }
    if let Some((part, s)) = set_scheme {
        st.set_color_scheme(part, s);
    }
    if let Some(k) = set_desktop {
        st.use_theme(Part::Desktop, &k);
    }
    if let Some(k) = set_controller {
        st.use_theme(Part::Controller, &k);
    }
    ch |= usual_widths(ui, st, pal);
    row_separator(ui, pal);
    let cur = st.config.desktop.background_image;
    let theme_says = {
        let t = &st.desktop_theme.file.desktop;
        match (t.background_image, t.background_image_details_only) {
            (false, _) => "off",
            (true, false) => "on",
            (true, true) => "in the details view",
        }
    };
    let label = |v: Option<bool>| match v {
        None => format!("Theme default ({theme_says})"),
        Some(true) => "On".to_string(),
        Some(false) => "Off".to_string(),
    };
    let mut set_bg = None;
    rows::row(
        ui,
        pal,
        "Game background behind the window",
        "",
        Some(
            "Blends the selected game's artwork, blurred, behind the whole desktop window. \
             The \"Lodestar Ambient\" theme turns it on by default.",
        ),
        |ui| {
            egui::ComboBox::from_id_salt("ls_ambient").width(240.0).selected_text(label(cur)).show_ui(ui, |ui| {
                for v in [None, Some(true), Some(false)] {
                    if ui.selectable_label(cur == v, label(v)).clicked() {
                        set_bg = Some(v);
                    }
                }
            });
        },
    );
    if let Some(v) = set_bg {
        st.config.desktop.background_image = v;
        ch = true;
    }
    row_separator(ui, pal);
    rows::row(ui, pal, "More themes", "Browse themes made by the community and install one in a click", None, |ui| {
        if ui.button("Get more themes").clicked() {
            d.open_addons = Some(crate::ui::desktop::addons::Section::Browse);
        }
    });
    ch
}

/// The way back to the usual widths of the side panels: only for a theme in which one was
/// dragged.
fn usual_widths(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let Some(theme) = st.desktop_identity().filter(|t| st.config.desktop.keeps_panel_widths(t)).map(str::to_string)
    else {
        return false;
    };
    row_separator(ui, pal);
    let mut reset = false;
    let sub = "You made the sidebar, the game list or the details panel wider or narrower in this theme";
    rows::row(ui, pal, "Back to the usual panel widths", sub, None, |ui| {
        reset = ui.button("Reset").clicked();
    });
    if reset {
        st.config.desktop.forget_panel_widths(&theme);
    }
    reset
}

/// Grid: names under covers, the controller badge and the cover size.
fn grid(ui: &mut Ui, st: &mut AppState, pal: &Pal, desk: &mut DesktopUi) -> bool {
    let mut ch = false;
    let mut names = desk.show_names;
    if rows::switch(ui, pal, "Show game names under covers", "", None, &mut names) {
        desk.show_names = names;
        if let Err(e) = st.db.kv_set(crate::ui::desktop::KV_SHOW_NAMES, if names { "1" } else { "0" }) {
            log::warn!("saving \"show names\": {e:#}");
        }
    }
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Controller badge on covers",
        "A small gamepad on the covers of games with full controller support",
        None,
        &mut st.config.desktop.controller_badge,
    );
    row_separator(ui, pal);
    rows::row(ui, pal, "Cover size", "", Some("Ctrl + mouse wheel over the covers changes it too."), |ui| {
        ch |= ui
            .add(egui::Slider::new(&mut st.config.desktop.cover_width, 100.0..=320.0).suffix(" px").fixed_decimals(0))
            .changed();
    });
    ch
}

/// "Over the background": what a game page or the details panel shows there. Returns a new
/// choice.
fn title_choice(
    ui: &mut Ui,
    pal: &Pal,
    id: &str,
    sub: &str,
    help: Option<&str>,
    cur: TitleShown,
) -> Option<TitleShown> {
    let mut picked = None;
    rows::row(ui, pal, "Over the background", sub, help, |ui| {
        egui::ComboBox::from_id_salt(id).width(200.0).selected_text(cur.label()).show_ui(ui, |ui| {
            for t in TitleShown::ALL {
                if ui.selectable_label(t == cur, t.label()).clicked() && t != cur {
                    picked = Some(t);
                }
            }
        });
    });
    picked
}

/// The theme `part`'s mode uses now, from the list (what a closed picker shows).
pub(crate) fn theme_in_use_info(st: &AppState, part: Part) -> Option<&ThemeInfo> {
    let key = st.theme_key(part);
    st.themes.list().iter().find(|i| i.key == key)
}

/// The rows of a theme picker for `part`, each with whether it is the theme in use: the
/// themes made for that mode, and the one the mode uses now even when it isn't (a choice from
/// before the pickers were split stays as it was, and stays chosen).
pub(crate) fn theme_rows(st: &AppState, part: Part) -> Vec<(&ThemeInfo, bool)> {
    let in_use = st.theme_key(part);
    parts::offered(st.themes.list(), part, in_use).into_iter().map(|i| (i, i.key == in_use)).collect()
}

/// A theme in the theme pickers: "Classic" for Lodestar's own, "Classic · Playnite" for
/// imported ones, so an imported "Classic" isn't a second identical
/// entry next to the built-in one.
pub(crate) fn theme_choice_label(name: &str, origin: &str) -> String {
    let from = match origin.trim() {
        "" | "lodestar" => return name.to_string(),
        "playnite" => "Playnite",
        other => other,
    };
    format!("{name} · {from}")
}

#[cfg(test)]
mod tests {
    use super::{Part, theme_choice_label, theme_in_use_info, theme_rows};
    use crate::app::AppState;

    fn choices(st: &AppState, part: Part) -> Vec<String> {
        theme_rows(st, part).into_iter().map(|(i, _)| i.key.clone()).collect()
    }

    fn chosen(st: &AppState, part: Part) -> Vec<String> {
        theme_rows(st, part).into_iter().filter(|(_, on)| *on).map(|(i, _)| i.key.clone()).collect()
    }

    /// A choice saved under a key that isn't the theme's own (Top Bar's former name, other
    /// case) shows as chosen, and the closed picker names the theme.
    #[test]
    fn a_choice_saved_under_another_name_shows_as_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.config.desktop_theme = "Playnite Classic".into();
        st.desktop_theme = st.themes.load(&st.config.desktop_theme);
        st.config.controller.theme = "meridian".into();
        st.controller_theme = st.themes.load(&st.config.controller.theme);
        assert_eq!(chosen(&st, Part::Desktop), ["Top Bar"]);
        assert_eq!(theme_in_use_info(&st, Part::Desktop).map(|i| i.meta.name.as_str()), Some("Top Bar"));
        assert_eq!(chosen(&st, Part::Controller), ["Meridian"]);
        assert_eq!(st.config.desktop_theme, "Playnite Classic", "nothing is written back");
    }

    /// The desktop picker offers desktop themes, the controller picker controller themes;
    /// Lodestar has both parts and is in both.
    #[test]
    fn each_theme_picker_offers_the_themes_made_for_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        assert_eq!(choices(&st, Part::Desktop), ["Lodestar", "Lodestar Ambient"]);
        let controller = choices(&st, Part::Controller);
        assert!(controller.contains(&"Lodestar".to_string()) && controller.contains(&"Meridian".to_string()));
        assert!(!controller.contains(&"Lodestar Ambient".to_string()), "{controller:?}");
    }

    /// A desktop theme chosen before the split that is a controller theme stays chosen and
    /// listed, until something else is picked; the same the other way round.
    #[test]
    fn a_theme_chosen_before_the_split_stays_in_its_picker() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        st.use_theme(Part::Desktop, "Meridian");
        assert_eq!(st.config.desktop_theme, "Meridian");
        assert_eq!(choices(&st, Part::Desktop), ["Lodestar", "Lodestar Ambient", "Meridian"]);
        st.use_theme(Part::Desktop, "Lodestar");
        assert_eq!(choices(&st, Part::Desktop), ["Lodestar", "Lodestar Ambient"]);

        st.use_theme(Part::Controller, "Lodestar Ambient");
        assert!(choices(&st, Part::Controller).contains(&"Lodestar Ambient".to_string()));
        st.use_theme(Part::Controller, "Shelf");
        assert!(!choices(&st, Part::Controller).contains(&"Lodestar Ambient".to_string()));
    }

    /// Imported themes say where they come from, in words: an imported "Classic" is not a
    /// second identical entry next to the built-in one.
    #[test]
    fn theme_pickers_name_where_a_theme_comes_from() {
        assert_eq!(theme_choice_label("Classic", "lodestar"), "Classic");
        assert_eq!(theme_choice_label("Classic", "playnite"), "Classic · Playnite");
    }
}
