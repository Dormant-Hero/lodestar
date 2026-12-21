//! Settings → Appearance: the desktop theme, UI scale and how the library looks.

use super::*;
use crate::config::TitleShown;
use crate::theme::ThemeInfo;
use crate::theme::parts::{self, Part};

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal, desk: &mut DesktopUi) -> bool {
    let mut ch = false;
    heading(ui, "Themes", pal);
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
    let mut set_desktop = None;
    let mut set_controller = None;
    let mut set_scheme: Option<(Part, Option<String>)> = None;
    egui::Grid::new("ls_theme_grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label("Desktop theme");
        egui::ComboBox::from_id_salt("ls_desk_theme").width(260.0).selected_text(shown(Part::Desktop)).show_ui(
            ui,
            |ui| {
                for (key, label, chosen) in &desktop_themes {
                    if ui.selectable_label(*chosen, label).clicked() {
                        set_desktop = Some(key.clone());
                    }
                }
            },
        );
        ui.end_row();
        ui.label("Controller theme");
        egui::ComboBox::from_id_salt("ls_ctl_theme").width(260.0).selected_text(shown(Part::Controller)).show_ui(
            ui,
            |ui| {
                for (key, label, chosen) in &controller_themes {
                    if ui.selectable_label(*chosen, label).clicked() {
                        set_controller = Some(key.clone());
                    }
                }
            },
        );
        ui.end_row();
        for (part, theme) in
            [(Part::Desktop, st.desktop_theme.clone()), (Part::Controller, st.controller_theme.clone())]
        {
            if theme.file.color_schemes.is_empty() {
                continue;
            }
            let controller = part == Part::Controller;
            ui.label(if controller { "Controller colours" } else { "Desktop colours" });
            let cur = if controller {
                st.config.controller.color_scheme.clone()
            } else {
                st.config.desktop_color_scheme.clone()
            };
            let label = |k: &Option<String>| {
                k.as_ref()
                    .and_then(|k| theme.file.color_schemes.get(k).map(|s| s.label_or(k).to_string()))
                    .unwrap_or_else(|| "Theme's own".into())
            };
            egui::ComboBox::from_id_salt(("ls_theme_scheme", controller))
                .width(260.0)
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
            ui.end_row();
        }
    });
    if let Some((part, s)) = set_scheme {
        st.set_color_scheme(part, s);
    }
    if let Some(k) = set_desktop {
        st.use_theme(Part::Desktop, &k);
    }
    if let Some(k) = set_controller {
        st.use_theme(Part::Controller, &k);
    }
    hint_text(ui, "The desktop UI uses a theme's colours and fonts; controller mode uses its full layout.", pal);
    your_choices::show(ui, st, pal, desk);
    theme_options::show(ui, st, pal);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Game background behind the window");
        let cur = st.config.desktop.background_image;
        let d = &st.desktop_theme.file.desktop;
        let theme_says = match (d.background_image, d.background_image_details_only) {
            (false, _) => "off",
            (true, false) => "on",
            (true, true) => "in the details view",
        };
        let label = |v: Option<bool>| match v {
            None => format!("Theme default ({theme_says})"),
            Some(true) => "On".to_string(),
            Some(false) => "Off".to_string(),
        };
        egui::ComboBox::from_id_salt("ls_ambient").selected_text(label(cur)).show_ui(ui, |ui| {
            for v in [None, Some(true), Some(false)] {
                if ui.selectable_label(cur == v, label(v)).clicked() {
                    st.config.desktop.background_image = v;
                    ch = true;
                }
            }
        });
    });
    hint_text(
        ui,
        "Blends the selected game's artwork, blurred, behind the whole desktop window. \
         The \"Lodestar Ambient\" theme turns it on by default.",
        pal,
    );
    super::app_icon::block(ui, st, &mut d.icon, pal);

    ui.add_space(8.0);
    heading(ui, "Game page", pal);
    if let Some(t) = title_choice(ui, "ls_page_title", st.config.desktop.page_title()) {
        st.config.desktop.set_page_title(t);
        ch = true;
    }
    hint_text(
        ui,
        "To hide the logo or name for one game only, use Hide logo in Arrange mode on that game's page.",
        pal,
    );
    ch |= ui.checkbox(&mut st.config.desktop.show_sessions, "Show play sessions").changed();
    hint_text(
        ui,
        "When you played the game and for how long, on its page and in the details panel. Only games played \
         since this was added have sessions.",
        pal,
    );

    ui.add_space(8.0);
    heading(ui, "Details panel", pal);
    if let Some(t) = title_choice(ui, "ls_panel_title", st.config.desktop.panel_title) {
        st.config.desktop.panel_title = t;
        ch = true;
    }
    hint_text(ui, "The panel beside the Grid and List views.", pal);

    ui.add_space(8.0);
    heading(ui, "Grid", pal);
    let mut names = desk.show_names;
    if ui.checkbox(&mut names, "Show game names under covers").changed() {
        desk.show_names = names;
        if let Err(e) = st.db.kv_set(crate::ui::desktop::KV_SHOW_NAMES, if names { "1" } else { "0" }) {
            log::warn!("saving \"show names\": {e:#}");
        }
    }
    ch |= ui
        .checkbox(&mut st.config.desktop.controller_badge, "Controller badge on covers")
        .on_hover_text("A small gamepad on the covers of games with full controller support")
        .changed();
    ui.horizontal(|ui| {
        ui.label("Cover size");
        ch |= ui
            .add(egui::Slider::new(&mut st.config.desktop.cover_width, 100.0..=320.0).suffix(" px").fixed_decimals(0))
            .changed();
    });
    hint_text(ui, "Ctrl + mouse wheel over the covers changes it too.", pal);

    ch |= super::topbar::block(ui, st, d, pal);
    ch |= super::sidebar::block(ui, st, d, pal, desk);

    ui.add_space(10.0);
    heading(ui, "More themes", pal);
    hint_text(ui, "Browse themes made by the community and install one in a click.", pal);
    ui.horizontal(|ui| {
        if ui.button("Get more themes").clicked() {
            d.open_addons = Some(crate::ui::desktop::addons::Section::Browse);
        }
    });
    ch
}

/// "Over the background": what a game page or the details panel shows there. Returns a new
/// choice.
fn title_choice(ui: &mut Ui, id: &str, cur: TitleShown) -> Option<TitleShown> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.label("Over the background");
        egui::ComboBox::from_id_salt(id).selected_text(cur.label()).show_ui(ui, |ui| {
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
