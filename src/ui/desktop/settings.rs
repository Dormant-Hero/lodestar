//! Settings dialog (General, Games, Libraries, Emulation, Appearance, Display, Controller,
//! Metadata, Achievements, Save backups, Share between PCs). The
//! Emulation page lives in `emulation_ui.rs`. Edits `st.config` in place
//! and saves (debounced) through `st.save_config()`.

use super::dialogs::{Buttons, body_height, footer, hint_text, modal};
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::config::StartMode;
use crate::model::Source;
use egui::{RichText, Ui, vec2};
use std::path::PathBuf;

mod achievements;
mod app_icon;
mod app_menu;
mod appearance;
mod controller;
mod display;
mod games;
mod general;
mod metadata;
mod rows;
pub(super) mod saves;
mod sharing;
mod sidebar;
mod theme_options;
mod topbar;
mod your_choices;

pub(crate) use achievements::AchPage;
pub(crate) use appearance::theme_choice_label;
pub(crate) use general::saved_line;
pub(super) use rows::page_heading;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Tab {
    #[default]
    General,
    Games,
    Library,
    Emulation,
    Appearance,
    Display,
    Controller,
    Metadata,
    Achievements,
    SaveBackups,
    Sharing,
}

impl Tab {
    const ALL: [Tab; 11] = [
        Tab::General,
        Tab::Games,
        Tab::Library,
        Tab::Emulation,
        Tab::Appearance,
        Tab::Display,
        Tab::Controller,
        Tab::Metadata,
        Tab::Achievements,
        Tab::SaveBackups,
        Tab::Sharing,
    ];
    /// A page by the name the screenshot hook and the sections' keys use ("controller").
    pub(crate) fn named(name: &str) -> Option<Tab> {
        Some(match name {
            "general" => Tab::General,
            "games" => Tab::Games,
            "library" | "libraries" => Tab::Library,
            "emulation" => Tab::Emulation,
            "appearance" => Tab::Appearance,
            "display" => Tab::Display,
            "controller" => Tab::Controller,
            "metadata" => Tab::Metadata,
            "sharing" => Tab::Sharing,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Games => "Games",
            Tab::Library => "Libraries",
            Tab::Emulation => "Emulation",
            Tab::Appearance => "Appearance",
            Tab::Display => "Display",
            Tab::Controller => "Controller",
            Tab::Metadata => "Metadata",
            Tab::Achievements => "Achievements",
            Tab::SaveBackups => "Save backups",
            Tab::Sharing => "Share between PCs",
        }
    }
}

pub(crate) struct SettingsDlg {
    pub tab: Tab,
    /// General → UI scale while its slider is dragged (applied when it is let go); otherwise
    /// the setting, which Ctrl + / Ctrl - and Ctrl + wheel change too.
    ui_scale: f32,
    scale_drag: bool,
    /// Libraries: text in each path list's add field.
    pub(super) new_path: std::collections::HashMap<super::libraries::PathTarget, String>,
    pub(super) new_ignore: String,
    /// Libraries: a folder picker open for one of the path lists.
    pub(super) pick: Option<(super::libraries::PathTarget, super::add::Pick)>,
    /// Libraries: expanded rows.
    pub(super) expanded: Vec<Source>,
    /// Libraries: scroll to the stores' own apps once ("Set up a store app…" was clicked).
    pub(super) to_stores: bool,
    /// Libraries: the store apps that aren't here and can't be set up are shown.
    pub(super) other_stores: bool,
    /// Libraries: expanded add-on rows (add-on ids).
    pub(super) expanded_addons: Vec<String>,
    /// Libraries: where Epic's own launcher was found, looked up off the UI thread when its row
    /// opens (empty while it looks).
    pub(super) epic_found: Option<std::sync::Arc<std::sync::OnceLock<crate::scan::epic_launcher::Detection>>>,
    /// Libraries → Hidden & excluded, when that page is open.
    pub(super) hidden_page: Option<super::hidden_ui::HiddenPage>,
    /// Libraries → Missing games (`missing_ui.rs`).
    pub(super) missing_page: Option<super::missing_ui::MissingPage>,
    /// "Manage add-ons…" / "Get more themes" was clicked: close Settings and open
    /// the Add-ons window on that page.
    pub(super) open_addons: Option<super::addons::Section>,
    /// Save backups → the "Backups use …" row was clicked: close Settings and open the Save
    /// backups page.
    pub(super) open_backups: bool,
    /// Libraries: an add-on to switch on, which the Add-ons window asks about first.
    pub(super) prompt_addon: Option<String>,
    show_key: bool,
    key_edit: Option<String>,
    /// Metadata: the SteamGridDB key was edited, or Check was clicked, so whether it works is
    /// asked (never merely because the page is open).
    check_key: bool,
    pub(super) scan_changed: bool,
    /// Emulation page state (owned by `emulation_ui.rs`).
    pub(super) emu: super::emulation_ui::EmuPage,
    /// Achievements page state.
    pub(super) ach: achievements::AchPage,
    /// Save backups page state.
    pub(super) saves: saves::SavesPage,
    /// Share between PCs page state.
    pub(super) sharing: sharing::SharingPage,
    /// Appearance: scroll to the Sidebar block once (opened from the sidebar's right-click menu).
    pub(super) to_sidebar: bool,
    /// Appearance: scroll to the Top bar block once (opened from the top bar's right-click menu).
    pub(super) to_topbar: bool,
    /// Appearance → App icon.
    pub(super) icon: app_icon::IconPage,
    /// A section ("controller.categories") to open and scroll to once (a link or the
    /// screenshot hook went there).
    pub(super) reveal: Option<String>,
    /// Sections opened that way: open while the dialog is, without changing how they start.
    pub(super) opened: std::collections::HashSet<String>,
    /// Every section open (the screenshot hook's `:all`, and tests).
    pub(super) all_open: bool,
    /// General: the app menu was looked at since Settings opened.
    looked_at_menu: bool,
}

impl SettingsDlg {
    pub fn new(tab: Tab) -> SettingsDlg {
        SettingsDlg {
            tab,
            ui_scale: 1.0,
            scale_drag: false,
            new_path: Default::default(),
            new_ignore: String::new(),
            pick: None,
            expanded: vec![],
            to_stores: false,
            other_stores: false,
            expanded_addons: vec![],
            epic_found: None,
            hidden_page: None,
            missing_page: None,
            open_addons: None,
            open_backups: false,
            prompt_addon: None,
            show_key: false,
            key_edit: None,
            check_key: false,
            scan_changed: false,
            emu: Default::default(),
            ach: Default::default(),
            saves: Default::default(),
            sharing: Default::default(),
            to_sidebar: false,
            to_topbar: false,
            icon: Default::default(),
            reveal: None,
            opened: Default::default(),
            all_open: false,
            looked_at_menu: false,
        }
    }
}

impl DesktopUi {
    /// Returns false when the dialog should close.
    pub(super) fn settings_dialog(&mut self, ctx: &egui::Context, st: &mut AppState, d: &mut SettingsDlg) -> bool {
        let pal = self.pal;
        let mut keep = true;
        let mut changed = false;
        if super::libraries::poll_pick(st, d) {
            changed = true;
            d.scan_changed = true;
        }
        let fam = self.fonts.bold.clone();
        rows::set_title_font(ctx, fam.clone());
        let in_library: Vec<(Source, usize)> =
            self.counts.sources.iter().filter_map(|&(k, n)| Some((k.as_source()?, n))).collect();
        // Taller in a tall window (the Libraries list is long), never taller than it.
        let in_main = (ctx.content_rect().height() - 260.0).clamp(300.0, 640.0);
        let (_, close) = modal(ctx, "ls_settings", &pal, 760.0, |ui| {
            ui.label(RichText::new("Settings").family(fam.clone()).size(20.0).strong().color(pal.text));
            ui.add_space(10.0);
            let body_h = body_height(ui, in_main);
            ui.horizontal_top(|ui| {
                // tabs
                ui.allocate_ui_with_layout(
                    vec2(150.0, body_h),
                    egui::Layout::top_down_justified(egui::Align::Min),
                    |ui| {
                        ui.set_width(150.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for t in Tab::ALL {
                            let sel = d.tab == t;
                            let b = egui::Button::selectable(sel, RichText::new(t.label()).size(14.0))
                                .min_size(vec2(150.0, 30.0));
                            if ui.add(b).clicked() {
                                d.tab = t;
                            }
                        }
                    },
                );
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("ls_settings_scroll")
                        .max_height(body_h)
                        .min_scrolled_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let drawn = d.tab;
                            changed |= match d.tab {
                                Tab::General => general::page(ui, st, d, &pal),
                                Tab::Games => games::page(ui, st, &pal),
                                Tab::Library => {
                                    let (ch, _, addons) = super::libraries::libraries(ui, st, d, &pal, &in_library);
                                    if addons {
                                        d.open_addons = Some(super::addons::Section::All);
                                        keep = false;
                                    }
                                    ch
                                }
                                Tab::Emulation => super::emulation_ui::emulation(ui, st, d, &pal),
                                Tab::Appearance => appearance::page(ui, st, d, &pal, self),
                                Tab::Display => display::page(ui, st, d, &pal),
                                Tab::Controller => controller::page(ui, st, d, &pal),
                                Tab::Metadata => metadata::page(ui, st, d, &pal),
                                Tab::Achievements => achievements::page(ui, st, d, &pal),
                                Tab::SaveBackups => saves::page(ui, st, d, &pal),
                                Tab::Sharing => sharing::page(ui, st, d, &pal),
                            };
                            // A section to reveal that this page doesn't have is dropped, so it
                            // can't jump there later in the visit (one for another page stays).
                            if d.tab == drawn {
                                d.reveal = None;
                            }
                        });
                });
            });
            let f = footer(ui, &pal, Buttons::primary("Done", true), |ui| {
                if d.scan_changed {
                    let label = if st.scan.running { "Scanning…" } else { "Rescan now" };
                    if ui.add_enabled(!st.scan.running, egui::Button::new(label).min_size(vec2(100.0, 30.0))).clicked()
                    {
                        st.save_config();
                        st.rescan();
                        d.scan_changed = false;
                    }
                    ui.label(RichText::new("Library settings changed — rescan to apply.").size(12.0).color(pal.dim));
                }
            });
            if f.primary {
                keep = false;
            }
        });
        if changed {
            self.mark_config_dirty();
        }
        if d.open_addons.is_some() || std::mem::take(&mut d.saves.show) || d.saves.restore.is_some() {
            d.open_backups = d.open_addons.is_none();
            keep = false;
        }
        let open = keep && !close;
        if !open {
            st.stop_pairing();
        }
        if !open && self.config_dirty.is_some() {
            // Save right away when the dialog closes.
            self.config_dirty = None;
            st.save_config();
        }
        open
    }
}

/// A switch in a settings card: title, a sub-line, the switch at the right.
fn switch_row(ui: &mut Ui, title: &str, sub: &str, on: &mut bool, pal: &Pal) -> bool {
    let mut changed = false;
    super::emulation_ui::row(ui, pal, title, &[(sub.to_string(), pal.dim)], |ui| {
        changed = crate::ui::widgets::toggle_switch(ui, on, 20.0, pal.accent).changed();
    });
    changed
}

fn heading(ui: &mut Ui, text: &str, pal: &Pal) {
    rows::page_heading(ui, text, pal);
}

pub(crate) fn expand_tilde(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(h) = dirs::home_dir()
    {
        return h.join(rest);
    }
    PathBuf::from(s)
}

#[cfg(test)]
mod tests;
