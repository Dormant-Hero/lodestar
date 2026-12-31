//! Settings → Libraries: one row per library integration (Steam, the stores Heroic manages, the
//! Windows store apps found in Wine prefixes, game managers, Minecraft, Moonlight, desktop
//! entries, add-ons) with the last scan's result, an on / off switch and, where it applies,
//! manual paths. Detection is automatic; the paths only add to what is found.

use super::Pal;
use super::add::{Pick, PickKind};
use super::dialogs::hint_text;
use super::settings::{SettingsDlg, expand_tilde};
use super::store_apps;
use crate::app::AppState;
use crate::model::Source;
use crate::scan::Part;
use crate::scan::epic_launcher::Detection;
use crate::stores_app::{EXPERIMENTAL_NOTE, Listed, known_for};
use crate::ui::widgets::{Icon, lazy_spinner, mix, paint_icon, toggle_switch, with_alpha};
use egui::{Align, Layout, RichText, Sense, Ui, pos2, vec2};
use std::path::{Path, PathBuf};

/// Manual paths a row can add to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PathTarget {
    SteamRoots,
    DesktopDirs,
    PrefixDirs,
    EpicDirs,
}

/// Extra settings shown when a row is expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    None,
    /// Extra .desktop folders and the ignore list.
    Desktop,
    /// "Manage add-ons…".
    Addons,
    /// "Set up emulation…" (Settings → Emulation).
    Emulation,
    /// RomM server: address, token, Test connection (romm_ui.rs).
    Romm,
    /// Extra Steam libraries and the optional Steam Web API key.
    Steam,
    /// Whether Epic's own launcher was found, and its data folder by hand.
    Epic,
    /// Whether its Windows games start with Proton.
    Itch,
}

struct Row {
    source: Source,
    name: &'static str,
    /// Where it reads from ("Heroic, Legendary").
    via: &'static str,
    extra: Extra,
}

struct Group {
    title: &'static str,
    hint: Option<&'static str>,
    rows: &'static [Row],
    /// A path list for the whole group (Wine prefixes for the Windows store apps).
    footer: Option<PathTarget>,
    /// Its rows are the stores' own Windows apps: each says where it is and can be opened.
    apps: bool,
}

const fn row(source: Source, name: &'static str, via: &'static str, extra: Extra) -> Row {
    Row { source, name, via, extra }
}

const GROUPS: &[Group] = &[
    Group {
        title: "Stores",
        hint: None,
        rows: &[
            row(Source::Steam, "Steam", "Steam client libraries, owned games from its local data", Extra::Steam),
            row(Source::Epic, "Epic Games", "Heroic, Legendary, Epic Games Launcher", Extra::Epic),
            row(Source::Gog, "GOG", "Heroic", Extra::None),
            row(Source::Amazon, "Amazon Games", "Heroic, nile", Extra::None),
            row(Source::Heroic, "Heroic sideloaded", "Apps and games added to Heroic by hand", Extra::None),
            row(Source::Itch, "itch.io", "itch app", Extra::Itch),
        ],
        footer: None,
        apps: false,
    },
    Group {
        title: "More stores",
        hint: Some(
            "These stores have an app for Windows only, which runs here like a Windows game. Lodestar sets it up for \
             you, or finds the one from Lutris, Bottles, Faugus, Heroic or Steam. Sign in and install games there: they \
             appear in Lodestar by themselves.",
        ),
        rows: &[
            row(Source::BattleNet, "Battle.net", "Wine prefixes", Extra::None),
            row(Source::Ea, "EA app", "Wine prefixes", Extra::None),
            row(Source::Ubisoft, "Ubisoft Connect", "Wine prefixes", Extra::None),
            row(Source::Rockstar, "Rockstar Games Launcher", "Wine prefixes", Extra::None),
            row(Source::Riot, "Riot Client", "Wine prefixes", Extra::None),
            row(Source::HoYoPlay, "HoYoPlay", "Wine prefixes", Extra::None),
        ],
        footer: Some(PathTarget::PrefixDirs),
        apps: true,
    },
    Group {
        title: "Game managers",
        hint: None,
        rows: &[
            row(Source::Lutris, "Lutris", "Lutris library", Extra::None),
            row(Source::Bottles, "Bottles", "Programs in your bottles", Extra::None),
            row(Source::Faugus, "Faugus Launcher", "Faugus games", Extra::None),
        ],
        footer: None,
        apps: false,
    },
    Group {
        title: "Emulation",
        hint: None,
        rows: &[
            row(Source::Emulator, "Emulators", "ROM folders set up in Settings → Emulation", Extra::Emulation),
            row(Source::Romm, "RomM server", "Games on your own RomM server", Extra::Romm),
        ],
        footer: None,
        apps: false,
    },
    Group {
        title: "More",
        hint: None,
        rows: &[
            row(Source::Minecraft, "Minecraft", "Prism Launcher, MultiMC, ATLauncher instances", Extra::None),
            row(Source::Moonlight, "Moonlight", "Apps of paired Sunshine / Apollo hosts", Extra::None),
            row(
                Source::Desktop,
                "Shortcuts",
                "Game shortcuts in the app menu that belong to no other library",
                Extra::Desktop,
            ),
            row(Source::Addon, "Add-ons", "Games from external library add-ons", Extra::Addons),
        ],
        footer: None,
        apps: false,
    },
];

/// The built-in library integrations, for the Add-ons window: (source, name, where it reads from).
pub(crate) fn builtin_libraries() -> impl Iterator<Item = (Source, &'static str, &'static str)> {
    GROUPS.iter().flat_map(|g| g.rows.iter()).filter(|r| r.source != Source::Addon).map(|r| (r.source, r.name, r.via))
}

/// Every source that has a row (used by tests: no store is left out).
#[cfg(test)]
pub(crate) fn listed_sources() -> Vec<Source> {
    GROUPS.iter().flat_map(|g| g.rows.iter().map(|r| r.source)).collect()
}

/// What a row's status says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    Off,
    Scanning,
    Found(usize),
    NotFound,
    /// No games of its own: the ones it lists are these libraries' games (Lutris's Steam games).
    ListedElsewhere(Vec<Source>),
    Error(String),
    /// Scanned, but a part of it failed (Epic's own launcher): what was found, and why.
    PartFailed(usize, String),
    /// No scan this session: what the library holds.
    InLibrary(usize),
    NotScanned,
}

pub(crate) fn status_for(
    s: Source,
    enabled: bool,
    scanning: bool,
    last: Option<&[(Source, usize, Option<String>)]>,
    in_library: &[(Source, usize)],
) -> Status {
    if !enabled {
        return Status::Off;
    }
    if scanning {
        return Status::Scanning;
    }
    if let Some(last) = last {
        return match last.iter().find(|(src, _, _)| *src == s) {
            Some((_, _, Some(e))) => Status::Error(e.clone()),
            Some((_, 0, None)) => Status::NotFound,
            Some((_, n, None)) => Status::Found(*n),
            // Enabled since the last scan.
            None => Status::NotScanned,
        };
    }
    match in_library.iter().find(|(src, _)| *src == s) {
        Some(&(_, n)) if n > 0 => Status::InLibrary(n),
        _ => Status::NotScanned,
    }
}

/// `status`, telling a library one of whose parts failed (`ScanSummary::part_errors`).
pub(crate) fn with_part_errors(status: Status, s: Source, parts: &[crate::scan::PartError]) -> Status {
    let Some(e) = parts.iter().find(|e| e.part.source() == s) else { return status };
    match status {
        Status::Found(n) => Status::PartFailed(n, format!("{}: {}", e.part.name(), e.error)),
        Status::NotFound => Status::PartFailed(0, format!("{}: {}", e.part.name(), e.error)),
        other => other,
    }
}

/// `status`, telling a library that found no games of its own because its games are other
/// libraries' (`ScanSummary::elsewhere`) from one that found none at all.
pub(crate) fn with_elsewhere(status: Status, s: Source, elsewhere: &[(Source, Vec<Source>)]) -> Status {
    match (status, elsewhere.iter().find(|(src, _)| *src == s)) {
        (Status::NotFound, Some((_, libs))) => Status::ListedElsewhere(libs.clone()),
        (status, _) => status,
    }
}

/// The tooltip of a library whose games are listed under `libs`: "Its games are listed under Steam."
pub(crate) fn listed_under(libs: &[Source]) -> String {
    let names: Vec<&str> = libs.iter().map(|s| s.display()).collect();
    let list = match names.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    format!("Its games are listed under {list}.")
}

pub(super) fn games(n: usize) -> String {
    if n == 1 { "1 game".into() } else { format!("{n} games") }
}

/// Draws the tab. Returns (config changed, scan settings changed, open the add-ons window).
pub(crate) fn libraries(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    pal: &Pal,
    in_library: &[(Source, usize)],
) -> (bool, bool, bool) {
    // Room for the scroll bar on the right (it floats over the content).
    egui::Frame::new()
        .inner_margin(egui::Margin { left: 0, right: 14, top: 0, bottom: 0 })
        .show(ui, |ui| {
            if let Some(page) = &mut d.hidden_page {
                if super::hidden_ui::hidden_page(ui, st, page, pal) {
                    d.hidden_page = None;
                }
                return (false, false, false);
            }
            if let Some(page) = &mut d.missing_page {
                if super::missing_ui::missing_page(ui, st, page, pal) {
                    d.missing_page = None;
                }
                return (false, false, false);
            }
            libraries_inner(ui, st, d, pal, in_library)
        })
        .inner
}

/// What a part of the Libraries page changed or asked for.
#[derive(Clone, Copy, Default)]
struct Changes {
    /// A setting changed.
    config: bool,
    /// A setting that needs a rescan changed.
    scan: bool,
    /// "Manage add-ons…" was clicked.
    open_addons: bool,
}

impl std::ops::BitOrAssign for Changes {
    fn bitor_assign(&mut self, o: Changes) {
        self.config |= o.config;
        self.scan |= o.scan;
        self.open_addons |= o.open_addons;
    }
}

fn libraries_inner(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    pal: &Pal,
    in_library: &[(Source, usize)],
) -> (bool, bool, bool) {
    let mut c = Changes::default();
    scan_header(ui, st, d, pal);
    ui.add_space(6.0);
    c.config |= ui.checkbox(&mut st.config.scan.on_startup, "Scan for games on startup").changed();
    c.scan |= ui
        .checkbox(&mut st.config.scan.include_uninstalled, "Include owned games that are not installed")
        .on_hover_text(
            "Steam, Epic, GOG, Amazon and itch.io know what you own. Those games show dimmed, \
             with an Install button that hands over to the store's app.",
        )
        .changed();
    let last: Option<Vec<(Source, usize, Option<String>)>> = st.scan.last.as_ref().map(|l| l.per_source.clone());
    for group in GROUPS {
        c |= library_group(ui, st, d, group, last.as_deref(), in_library, pal);
    }

    super::settings::page_heading(ui, "Hidden & excluded", pal);
    if super::hidden_ui::summary_card(ui, st, pal) {
        d.hidden_page = Some(Default::default());
    }
    ui.add_space(4.0);
    c.config |= ui.checkbox(&mut st.config.desktop.show_hidden, "Show hidden games in the library").changed();
    super::settings::page_heading(ui, "Missing games", pal);
    if super::missing_ui::summary(ui, st, pal) {
        d.missing_page = Some(Default::default());
    }
    ui.add_space(6.0);
    if c.scan {
        d.scan_changed = true;
    }
    (c.config || c.scan, c.scan, c.open_addons)
}

/// "Libraries", what the last scan found, and Rescan now.
fn scan_header(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            super::settings::page_heading(ui, "Libraries", pal);
            let line = match &st.scan.last {
                _ if st.scan.running && st.scan.addons_pending => "Waiting for library add-ons…".to_string(),
                _ if st.scan.running => "Scanning your libraries…".to_string(),
                Some(l) => format!(
                    "Last scan: {} in {:.1} s{}",
                    games(l.total),
                    l.elapsed.as_secs_f32(),
                    if l.added > 0 { format!(", {} new", l.added) } else { String::new() }
                ),
                None => "Found automatically. Switch off what you don't use.".to_string(),
            };
            ui.label(RichText::new(line).size(12.0).color(pal.dim));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if st.scan.running { "Scanning…" } else { "Rescan now" };
            if ui.add_enabled(!st.scan.running, egui::Button::new(label).min_size(vec2(104.0, 30.0))).clicked() {
                st.save_config();
                st.rescan();
                d.scan_changed = false;
            }
            if st.scan.running {
                lazy_spinner(ui, 16.0, pal.dim);
            }
        });
    });
}

/// One group of libraries (stores, launchers …): a card with a row per library, expandable
/// for its folders / options, and the group's own folders at the bottom.
fn library_group(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    group: &Group,
    last: Option<&[(Source, usize, Option<String>)]>,
    in_library: &[(Source, usize)],
    pal: &Pal,
) -> Changes {
    let mut c = Changes::default();
    let title = super::settings::page_heading(ui, group.title, pal);
    if group.apps {
        if std::mem::take(&mut d.to_stores) {
            title.scroll_to_me(Some(Align::Min));
        }
        super::emulation_ui::experimental_tag(ui, title.rect, EXPERIMENTAL_NOTE, pal);
        store_apps::keep_fresh(ui);
        st.set_up_rows_shown();
    }
    if let Some(h) = group.hint {
        hint_text(ui, h, pal);
    }
    if group.apps {
        hint_text(ui, EXPERIMENTAL_NOTE, pal);
    }
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(mix(pal.surface, pal.surface_alt, 0.55))
        .stroke(egui::Stroke::new(1.0, with_alpha(pal.border, 160)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(0, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut first = true;
            let mut others: Vec<&Row> = vec![];
            for r in group.rows {
                // Library add-ons: one row each, in the generic row's place.
                if r.source == Source::Addon {
                    let libs: Vec<crate::addons::AddonInfo> = st
                        .addons
                        .list()
                        .iter()
                        .filter(|a| a.manifest.has(crate::addons::manifest::CAP_LIBRARY))
                        .cloned()
                        .collect();
                    if !libs.is_empty() {
                        for info in &libs {
                            if !std::mem::take(&mut first) {
                                row_separator(ui, pal);
                            }
                            c |= addon_row(ui, st, d, info, pal);
                        }
                        continue;
                    }
                }
                if group.apps && can_fold(st, r, last, in_library) {
                    others.push(r);
                    continue;
                }
                if !std::mem::take(&mut first) {
                    row_separator(ui, pal);
                }
                c |= library_row(ui, st, d, group, r, last, in_library, pal);
            }
            if !others.is_empty() {
                row_separator(ui, pal);
                let names: Vec<&str> = others.iter().map(|r| r.name).collect();
                if store_apps::others_row(ui, &names.join(", "), d.other_stores, pal) {
                    d.other_stores = !d.other_stores;
                }
            }
            if d.other_stores {
                for r in others {
                    row_separator(ui, pal);
                    c |= library_row(ui, st, d, group, r, last, in_library, pal);
                }
            }
            if let Some(t) = group.footer {
                row_separator(ui, pal);
                egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 8, bottom: 10 }).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        c.scan |= paths_block(ui, st, d, t, pal);
                    },
                );
            }
        });
    c
}

/// What the last scan says about a row.
fn row_status(
    st: &AppState,
    r: &Row,
    last: Option<&[(Source, usize, Option<String>)]>,
    in_library: &[(Source, usize)],
) -> Status {
    let enabled = st.config.source_enabled(r.source);
    let status = status_for(r.source, enabled, st.scan.scanning(r.source), last, in_library);
    let parts = st.scan.last.as_ref().map_or(&[][..], |l| &l.part_errors[..]);
    let status = with_part_errors(status, r.source, parts);
    let elsewhere = st.scan.last.as_ref().map_or(&[][..], |l| &l.elsewhere[..]);
    with_elsewhere(status, r.source, elsewhere)
}

/// A store app Lodestar can only find, never set up, and that isn't here: it goes behind "Others".
/// One with games or an error stays in sight.
fn can_fold(
    st: &AppState,
    r: &Row,
    last: Option<&[(Source, usize, Option<String>)]>,
    in_library: &[(Source, usize)],
) -> bool {
    matches!(r.source, Source::Riot | Source::HoYoPlay)
        && st.apps_of(r.source).next().is_none()
        && !in_library.iter().any(|&(s, n)| s == r.source && n > 0)
        && matches!(
            row_status(st, r, last, in_library),
            Status::Off | Status::Scanning | Status::NotFound | Status::NotScanned
        )
}

/// A library's row, and what is below it while it is open.
#[allow(clippy::too_many_arguments)]
fn library_row(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    group: &Group,
    r: &Row,
    last: Option<&[(Source, usize, Option<String>)]>,
    in_library: &[(Source, usize)],
    pal: &Pal,
) -> Changes {
    let mut c = Changes::default();
    let status = row_status(st, r, last, in_library);
    let known = group.apps && st.store_apps().is_some();
    let apps: Vec<Listed> = if group.apps { st.apps_of(r.source).cloned().collect() } else { vec![] };
    // Lodestar's own is what the row itself is about; the others are below it.
    let own = apps.first().filter(|l| l.ours).cloned();
    let below = if own.is_some() { &apps[1..] } else { &apps[..] };
    let expandable = r.extra != Extra::None || apps.len() > 1;
    let expanded = expandable && d.expanded.contains(&r.source);
    let trouble: Vec<Option<String>> = apps.iter().map(|l| st.store_trouble(l).map(str::to_string)).collect();
    let failed = trouble.iter().skip(own.is_some().into()).flatten().count();
    let absent = format!("{}. Not on this PC", known_for(r.source));
    let enabled = st.config.source_enabled(r.source);
    let line = match (&own, &apps[..]) {
        (Some(own), [_, ..]) if below.is_empty() || expanded => store_apps::place_line(st, own, enabled),
        (Some(own), _) => match st.next_after_set_up(own) {
            Some(next) => next,
            None => store_apps::others_line("Set up by Lodestar", below),
        },
        (None, [one]) => store_apps::place_line(st, one, enabled),
        _ => store_apps::several_line(&apps, failed),
    };
    let set_up = (st.can_set_up(r.source) && st.set_up_failed(r.source).is_none()).then(|| {
        let own = format!("Lodestar sets up {} for you", crate::stores_app::set_up::said(r.source).0);
        if apps.is_empty() { own } else { format!("{own}, beside the one you have, which stays as it is") }
    });
    let one = own.as_ref().or(if let [one] = &apps[..] { Some(one) } else { None });
    let look = RowLook {
        enabled,
        status: &status,
        expandable,
        expanded,
        via: match (&apps[..], group.apps) {
            (_, false) => r.via,
            ([], _) if known => &absent,
            ([], _) => known_for(r.source),
            _ => &line,
        },
        apps: group.apps,
        // (Unfolded, each of several has a button of its own.)
        here: match &own {
            Some(own) => std::slice::from_ref(own),
            None if expanded && apps.len() > 1 => &[],
            None => &apps,
        },
        one,
        set_up: set_up.as_deref(),
        open: apps.iter().any(|l| l.open),
        failed: failed > 0 && apps.len() > 1 && own.is_none(),
        there: !known || !apps.is_empty(),
    };
    let out = source_row(ui, st, r, &look, pal);
    if let (Some(_), Some(Some(why))) = (one, trouble.first()) {
        store_apps::why_line(ui, why, 40, pal);
    }
    if let Some(click) = out.app {
        store_apps::act(st, r.source, click, look.here, one);
    }
    if group.apps {
        store_apps::set_up_block(ui, st, r.source, pal);
    }
    if let Some(on) = out.toggled {
        let key = r.source.key().to_string();
        st.config.scan.disabled_sources.retain(|k| *k != key);
        if !on {
            st.config.scan.disabled_sources.push(key);
        }
        c.scan = true;
    }
    if out.expand_clicked {
        if expanded {
            d.expanded.retain(|s| *s != r.source);
        } else {
            d.expanded.push(r.source);
        }
    }
    if expanded && apps.len() > 1 {
        for l in below {
            row_separator(ui, pal);
            if let Some(click) = store_apps::app_row(ui, st, l, 14.0 + SWITCH_H * 1.8 + 14.0, pal) {
                store_apps::act(st, r.source, click, std::slice::from_ref(l), Some(l));
            }
        }
    }
    if expanded && r.extra != Extra::None {
        egui::Frame::new()
            .inner_margin(egui::Margin { left: 40, right: 14, top: 0, bottom: 10 })
            .show(ui, |ui| c |= expanded_row(ui, st, d, r.extra, pal));
    }
    c
}

/// What an expanded library row shows: its folders, words to ignore, or a way on.
fn expanded_row(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, extra: Extra, pal: &Pal) -> Changes {
    let mut c = Changes::default();
    ui.spacing_mut().item_spacing.y = 4.0;
    match extra {
        Extra::Steam => {
            c.scan |= paths_block(ui, st, d, PathTarget::SteamRoots, pal);
            ui.add_space(8.0);
            c.config |= steam_key_block(ui, st, pal);
        }
        Extra::Desktop => {
            c.scan |= paths_block(ui, st, d, PathTarget::DesktopDirs, pal);
            ui.add_space(6.0);
            c.scan |= ignore_words(ui, st, d, pal);
        }
        Extra::Addons => {
            hint_text(
                ui,
                "Library add-ons are small programs that list games \
                 from somewhere Lodestar doesn't know.",
                pal,
            );
            ui.add_space(4.0);
            if ui.button("Manage add-ons…").clicked() {
                c.open_addons = true;
            }
        }
        Extra::Emulation => {
            hint_text(
                ui,
                "Console games from ROM folders, started with the \
                 emulators installed here.",
                pal,
            );
            ui.add_space(4.0);
            if ui.button("Set up emulation…").clicked() {
                d.tab = super::settings::Tab::Emulation;
            }
        }
        Extra::Romm => {
            c.config |= super::romm_ui::settings_block(ui, st, pal);
        }
        Extra::Epic => {
            epic_launcher_status(ui, st, d, pal);
            ui.add_space(6.0);
            let changed = paths_block(ui, st, d, PathTarget::EpicDirs, pal);
            if changed {
                d.epic_found = None;
            }
            c.scan |= changed;
        }
        Extra::Itch => {
            c.scan |= ui.checkbox(&mut st.config.scan.itch_proton, "Start Windows games with Proton").changed();
            hint_text(
                ui,
                &format!(
                    "The itch app isn't opened to play. {} Edit → Installation sets it for one game.",
                    crate::model::ITCH_UPDATES
                ),
                pal,
            );
        }
        Extra::None => {}
    }
    c
}

/// What the Epic row says about Epic's own launcher (None: still looking).
pub(crate) fn epic_launcher_line(found: Option<&Detection>, home: &Path) -> String {
    let Some(found) = found else {
        return "Epic Games Launcher: looking for it…".to_string();
    };
    match (&found.data_dir, &found.app) {
        (Some(dir), _) => {
            let how = if found.set_by_hand { "set by you" } else { "found automatically" };
            format!("Epic Games Launcher: {how} ({}).", crate::scan::winprefix::tilde(dir, home))
        }
        (None, Some(_)) => "Epic Games Launcher: found automatically. No games installed with it yet.".to_string(),
        (None, None) => "Epic Games Launcher: not found. If you use it, add its data folder below.".to_string(),
    }
}

/// Whether Epic's own launcher was found: looked up once on a thread of its own when the row
/// opens (it may read every menu entry), again after its folders change.
fn epic_launcher_status(ui: &mut Ui, st: &AppState, d: &mut SettingsDlg, pal: &Pal) {
    let found = d.epic_found.get_or_insert_with(|| {
        let slot = std::sync::Arc::new(std::sync::OnceLock::new());
        let (out, ctx) = (slot.clone(), ui.ctx().clone());
        let mut sctx = crate::scan::ScanContext::from_config(&st.config);
        sctx.home = st.paths.home.clone();
        let spawned = std::thread::Builder::new().name("epic-detect".into()).spawn(move || {
            let _ = out.set(crate::scan::epic_launcher::detect(&sctx));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            let _ = slot.set(Detection::default());
        }
        slot
    });
    let line = epic_launcher_line(found.get(), &st.paths.home);
    // A long folder is cut short, never widening the dialog (a cut label shows all of it on hover).
    ui.add(egui::Label::new(RichText::new(line).size(12.5).color(pal.text)).truncate());
    let part = st.scan.last.as_ref().and_then(|l| l.part_errors.iter().find(|e| e.part == Part::EpicLauncher));
    if let Some(e) = part {
        let why = e.error.replace(&format!("{}/", st.paths.home.display()), "~/");
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "The last scan {why}. Its games keep what an earlier scan found; the rest are up to date."
                ))
                .size(12.5)
                .color(pal.danger),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
    }
    hint_text(
        ui,
        "A game installed in both Heroic and the Epic Games Launcher shows once. \
         Edit → Installation picks which one starts it.",
        pal,
    );
}

const STEAM_KEY_URL: &str = "https://steamcommunity.com/dev/apikey";

/// The optional Steam Web API key (the same one as in Settings → Achievements).
fn steam_key_block(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    ui.label(RichText::new("Steam Web API key (optional)").size(13.0).strong().color(pal.text));
    hint_text(
        ui,
        "Lets Lodestar list every Steam game you own, including ones you never started on this PC. \
         Achievements use the same key.",
        pal,
    );
    if super::dialogs::link_text(ui, "Get a key on steamcommunity.com", STEAM_KEY_URL, pal) {
        st.open_url(STEAM_KEY_URL);
    }
    let w = (ui.available_width() - 200.0).clamp(160.0, 340.0);
    let ch = super::sources_ui::value_field(
        ui,
        "Web API key",
        &mut st.config.achievements.steam_web_api_key,
        "optional",
        Some(&mut false),
        w,
    );
    let status = if st.steam_names.running {
        Some("Asking Steam for your games…".to_string())
    } else {
        st.steam_names.status.clone()
    };
    if let Some(s) = status.filter(|_| crate::config::secret(&st.config.achievements.steam_web_api_key).is_some()) {
        hint_text(ui, &s, pal);
    }
    super::sources_ui::keys_place(ui, st, pal);
    ch
}

fn row_separator(ui: &mut Ui, pal: &Pal) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        (r.left() + 14.0)..=(r.right() - 14.0),
        r.center().y,
        egui::Stroke::new(1.0, with_alpha(pal.border, 200)),
    );
}

/// The height of a row's on / off switch.
const SWITCH_H: f32 = 20.0;

/// How a library's row looks now.
struct RowLook<'a> {
    enabled: bool,
    status: &'a Status,
    expandable: bool,
    expanded: bool,
    /// The line under its name.
    via: &'a str,
    /// A Windows store app's row: with room for a button, which opens one of `here`.
    apps: bool,
    here: &'a [Listed],
    /// The one its ••• is about.
    one: Option<&'a Listed>,
    /// "Set up…" is offered: what that does.
    set_up: Option<&'a str>,
    /// A store app of it runs.
    open: bool,
    /// One didn't come up when it was last opened: the line says why.
    failed: bool,
    /// Its app is on this computer (always true of the other libraries).
    there: bool,
}

struct RowOut {
    toggled: Option<bool>,
    expand_clicked: bool,
    /// A button of its store app.
    app: Option<store_apps::Click>,
}

/// One integration: chevron (when it has settings) · name + where it reads from · status ·
/// switch. Clicking the row (outside the switch) expands it.
fn source_row(ui: &mut Ui, st: &AppState, r: &Row, look: &RowLook, pal: &Pal) -> RowOut {
    let &RowLook { enabled, status, expandable, expanded, .. } = look;
    let mut out = RowOut { toggled: None, expand_clicked: false, app: None };
    let h = 46.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let id = ui.scope_id().with(("ls_lib_row", r.source.key()));
    let row_resp = ui.interact(rect, id, if expandable { Sense::click() } else { Sense::hover() });
    // switch first (it sits on top of the row's click area)
    let sw_h = SWITCH_H;
    let sw_rect = egui::Rect::from_min_size(
        pos2(rect.right() - 14.0 - sw_h * 1.8, rect.center().y - sw_h / 2.0),
        vec2(sw_h * 1.8, sw_h),
    );
    let mut on = enabled;
    // A child Ui (not a scope): placing it must not move the parent's cursor.
    let sw = toggle_switch(&mut ui.new_child(egui::UiBuilder::new().max_rect(sw_rect)), &mut on, sw_h, pal.accent);
    let sw = sw.on_hover_text(if enabled {
        format!("Scanning {}. Click to switch it off.", r.name)
    } else {
        format!("{} is off. Click to scan it again.", r.name)
    });
    if sw.changed() {
        out.toggled = Some(on);
    }
    if expandable && row_resp.clicked() && !sw.hovered() {
        out.expand_clicked = true;
    }

    let p = ui.painter();
    if expandable && row_resp.hovered() && !sw.hovered() {
        p.rect_filled(rect.shrink2(vec2(3.0, 1.0)), 6.0, with_alpha(pal.text, 8));
    }
    let left = rect.left() + 14.0;
    if expandable {
        let ir = egui::Rect::from_center_size(pos2(left + 7.0, rect.center().y), vec2(13.0, 13.0));
        paint_icon(p, ir, if expanded { Icon::ChevronDown } else { Icon::ChevronRight }, pal.dim);
    }
    let mut text_x = left + 26.0;
    if look.open {
        text_x += store_apps::open_dot(p, pos2(text_x, rect.center().y), pal);
    }
    // the store app's button, before the switch
    let mut status_right = sw_rect.left() - 14.0;
    if look.apps {
        let at = pos2(status_right, rect.center().y);
        (out.app, status_right) = store_apps::buttons(ui, at, st, look.here, look.one, look.set_up);
    }
    let p = ui.painter();
    // status (right, before the switch)
    let (status_text, status_color, status_icon) = match status {
        Status::Off => ("Off".to_string(), mix(pal.dim, pal.bg, 0.25), None),
        Status::Scanning => ("Scanning…".to_string(), pal.dim, None),
        Status::Found(n) => (games(*n), mix(pal.text, pal.dim, 0.2), None),
        // ("Not on this PC" says it.)
        Status::NotFound | Status::NotScanned if !look.there => (String::new(), pal.dim, None),
        Status::NotFound | Status::ListedElsewhere(_) => ("No games".to_string(), pal.dim, None),
        Status::Error(_) => ("Error".to_string(), pal.danger, Some(Icon::Warning)),
        Status::PartFailed(0, _) => ("No games".to_string(), pal.danger, Some(Icon::Warning)),
        Status::PartFailed(n, _) => (games(*n), pal.danger, Some(Icon::Warning)),
        Status::InLibrary(n) => (format!("{} in library", games(*n)), pal.dim, None),
        Status::NotScanned => ("No games yet".to_string(), pal.dim, None),
    };
    let sfont = egui::FontId::proportional(12.5);
    let sg = p.layout_no_wrap(status_text, sfont, status_color);
    let sx = status_right - sg.size().x;
    let status_rect = egui::Rect::from_min_size(
        pos2(sx - if status_icon.is_some() { 20.0 } else { 0.0 }, rect.center().y - 10.0),
        vec2(sg.size().x + if status_icon.is_some() { 20.0 } else { 0.0 }, 20.0),
    );
    if matches!(status, Status::Scanning) {
        // a small spinner in front of the text
        let c = pal.dim;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_center_size(pos2(sx - 12.0, rect.center().y), vec2(14.0, 14.0))),
        );
        lazy_spinner(&mut child, 14.0, c);
    }
    let p = ui.painter();
    if let Some(icon) = status_icon {
        paint_icon(
            p,
            egui::Rect::from_center_size(pos2(sx - 10.0, rect.center().y), vec2(14.0, 14.0)),
            icon,
            status_color,
        );
    }
    p.galley(pos2(sx, rect.center().y - sg.size().y / 2.0), sg, status_color);
    // name + via (truncated to the room left)
    let name_w = (status_rect.left() - 16.0 - text_x).max(40.0);
    let name_color = if enabled { pal.text } else { pal.dim };
    let ng = crate::ui::widgets::truncated(p, r.name, egui::FontId::proportional(14.0), name_color, name_w);
    let via_color = if look.failed { pal.danger } else { mix(pal.dim, pal.bg, if enabled { 0.0 } else { 0.25 }) };
    let vg = crate::ui::widgets::truncated(p, look.via, egui::FontId::proportional(11.5), via_color, name_w);
    let total = ng.size().y + 1.0 + vg.size().y;
    let y0 = rect.center().y - total / 2.0;
    p.galley(pos2(text_x, y0), ng.clone(), name_color);
    p.galley(pos2(text_x, y0 + ng.size().y + 1.0), vg, pal.dim);
    if look.failed {
        let line = egui::Rect::from_min_max(pos2(text_x, rect.top()), pos2(text_x + name_w, rect.bottom()));
        ui.interact(line, id.with("failed"), Sense::hover()).on_hover_text(look.via);
    }
    if let Status::Error(e) = status {
        ui.interact(status_rect, id.with("err"), Sense::hover()).on_hover_text(format!("The last scan failed:\n{e}"));
    } else if let Status::PartFailed(_, e) = status {
        ui.interact(status_rect, id.with("part"), Sense::hover()).on_hover_text(format!(
            "Part of the last scan failed:\n{e}\nIts games keep what an earlier scan found. The rest is up to date."
        ));
    } else if matches!(status, Status::NotFound) {
        ui.interact(status_rect, id.with("nf"), Sense::hover()).on_hover_text(
            "The last scan found no games here: the launcher isn't installed, or has no games installed yet.",
        );
    } else if let Status::ListedElsewhere(libs) = status {
        ui.interact(status_rect, id.with("nf"), Sense::hover()).on_hover_text(listed_under(libs));
    }
    out
}

/// One library add-on: its icon, label and description, how many of its games are in the
/// library, and its own switch (the add-on's `enabled` entry; switching it on also switches
/// the add-on source back on). Clicking the row shows its description and a way to the
/// Add-ons window.
fn addon_row(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut SettingsDlg,
    info: &crate::addons::AddonInfo,
    pal: &Pal,
) -> Changes {
    let mut c = Changes::default();
    let m = &info.manifest;
    let id = m.id.as_str();
    let enabled = crate::addons::is_enabled(id, &st.config.addons) && st.config.source_enabled(Source::Addon);
    let h = 46.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let row_id = ui.scope_id().with(("ls_lib_addon", id));
    let row_resp = ui.interact(rect, row_id, Sense::click());
    let sw_h = 20.0;
    let sw_rect = egui::Rect::from_min_size(
        pos2(rect.right() - 14.0 - sw_h * 1.8, rect.center().y - sw_h / 2.0),
        vec2(sw_h * 1.8, sw_h),
    );
    let mut on = enabled;
    let usable = info.is_usable();
    let sw = {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sw_rect));
        child.add_enabled_ui(usable, |ui| toggle_switch(ui, &mut on, sw_h, pal.accent)).inner
    };
    let sw = if usable {
        sw.on_hover_text(if enabled {
            format!("Scanning {}. Click to switch it off.", m.label())
        } else {
            format!("{} is off. Click to scan it again.", m.label())
        })
    } else {
        sw.on_disabled_hover_text("This add-on has a problem (see Add-ons).")
    };
    if sw.changed() {
        if on && !super::addons::acknowledged(st, info) {
            // Never switched on before (or changed since): the Add-ons window asks first.
            d.prompt_addon = Some(id.to_string());
            c.open_addons = true;
        } else {
            set_addon_on(&mut st.config, id, on, |a| {
                st.addons.get(a).is_some_and(|i| i.manifest.has(crate::addons::manifest::CAP_LIBRARY))
            });
            c.scan = true;
        }
    }
    let expanded = d.expanded_addons.iter().any(|e| e == id);
    if row_resp.clicked() && !sw.hovered() {
        if expanded {
            d.expanded_addons.retain(|e| e != id);
        } else {
            d.expanded_addons.push(id.to_string());
        }
    }
    let p = ui.painter();
    if row_resp.hovered() && !sw.hovered() {
        p.rect_filled(rect.shrink2(vec2(3.0, 1.0)), 6.0, with_alpha(pal.text, 8));
    }
    let left = rect.left() + 14.0;
    let tile = egui::Rect::from_center_size(pos2(left + 11.0, rect.center().y), vec2(22.0, 22.0));
    let painted = info.icon_path.as_deref().is_some_and(|i| crate::ui::addon_icons::paint(p, tile, i, 255));
    if !painted {
        paint_icon(p, tile.shrink(2.0), Icon::Puzzle, if enabled { pal.dim } else { mix(pal.dim, pal.bg, 0.25) });
    }
    let text_x = left + 30.0;
    // status (right, before the switch)
    let n = st
        .library
        .games
        .iter()
        .filter(|g| {
            g.source == Source::Addon && crate::addons::split_source_id(&g.source_id).is_some_and(|(a, _)| a == id)
        })
        .count();
    let problem = info.error.clone().or_else(|| st.addons.last_error(id));
    let (status_text, status_color, warn) = match (&problem, enabled) {
        (Some(_), _) => ("Error".to_string(), pal.danger, true),
        (None, false) => ("Off".to_string(), mix(pal.dim, pal.bg, 0.25), false),
        (None, true) if st.scan.scanning(Source::Addon) => ("Scanning…".to_string(), pal.dim, false),
        (None, true) if n > 0 => (games(n), mix(pal.text, pal.dim, 0.2), false),
        (None, true) => ("No games yet".to_string(), pal.dim, false),
    };
    let sg = p.layout_no_wrap(status_text, egui::FontId::proportional(12.5), status_color);
    let status_right = sw_rect.left() - 14.0;
    let sx = status_right - sg.size().x;
    if warn {
        paint_icon(
            p,
            egui::Rect::from_center_size(pos2(sx - 10.0, rect.center().y), vec2(14.0, 14.0)),
            Icon::Warning,
            status_color,
        );
    }
    p.galley(pos2(sx, rect.center().y - sg.size().y / 2.0), sg.clone(), status_color);
    let status_rect = egui::Rect::from_min_size(
        pos2(sx - if warn { 20.0 } else { 0.0 }, rect.center().y - 10.0),
        vec2(sg.size().x + if warn { 20.0 } else { 0.0 }, 20.0),
    );
    // label + "Add-on · <name>"
    let name_w = (status_rect.left() - 16.0 - text_x).max(40.0);
    let name_color = if enabled { pal.text } else { pal.dim };
    let ng = crate::ui::widgets::truncated(p, m.label(), egui::FontId::proportional(14.0), name_color, name_w);
    let via = if m.label() == m.name { "Add-on".to_string() } else { format!("Add-on · {}", m.name) };
    let vg = crate::ui::widgets::truncated(
        p,
        &via,
        egui::FontId::proportional(11.5),
        mix(pal.dim, pal.bg, if enabled { 0.0 } else { 0.25 }),
        name_w,
    );
    let total = ng.size().y + 1.0 + vg.size().y;
    let y0 = rect.center().y - total / 2.0;
    p.galley(pos2(text_x, y0), ng.clone(), name_color);
    p.galley(pos2(text_x, y0 + ng.size().y + 1.0), vg, pal.dim);
    if let Some(e) = &problem {
        ui.interact(status_rect, row_id.with("err"), Sense::hover())
            .on_hover_text(format!("The add-on reported:\n{e}"));
    }
    if expanded {
        egui::Frame::new().inner_margin(egui::Margin { left: 44, right: 14, top: 0, bottom: 10 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if !m.description.is_empty() {
                hint_text(ui, &m.description, pal);
            }
            let by = if m.author.is_empty() { String::new() } else { format!(" by {}", m.author) };
            hint_text(ui, &format!("{}{by}, version {}.", m.name, m.version), pal);
            if ui.button("Manage add-ons…").clicked() {
                c.open_addons = true;
            }
        });
    }
    c
}

/// Switch library add-on `id` on or off from its row. While the whole add-on source is off
/// (an older Lodestar's single Add-ons row), every library add-on's row shows off: switching
/// one on turns the source back on with only that library add-on on (`is_library` tells them
/// apart), so the others stay off as they were shown.
pub(crate) fn set_addon_on(cfg: &mut crate::config::Config, id: &str, on: bool, is_library: impl Fn(&str) -> bool) {
    crate::addons::metadata::forget_reach(id);
    let key = Source::Addon.key();
    let source_off = cfg.scan.disabled_sources.iter().any(|k| k == key);
    let list = &mut cfg.addons.enabled;
    list.retain(|e| e != id);
    if on {
        if source_off {
            list.retain(|e| !is_library(e));
            cfg.scan.disabled_sources.retain(|k| k != key);
        }
        list.push(id.to_string());
    }
}

fn target_list(st: &mut AppState, t: PathTarget) -> &mut Vec<PathBuf> {
    let s = &mut st.config.scan;
    match t {
        PathTarget::SteamRoots => &mut s.extra_steam_roots,
        PathTarget::DesktopDirs => &mut s.extra_desktop_dirs,
        PathTarget::PrefixDirs => &mut s.extra_prefix_dirs,
        PathTarget::EpicDirs => &mut s.extra_epic_dirs,
    }
}

fn target_texts(t: PathTarget) -> (&'static str, &'static str, &'static str) {
    match t {
        PathTarget::SteamRoots => (
            "Extra Steam libraries",
            "/mnt/games/SteamLibrary",
            "Steam's own library folders are always found; add ones it doesn't list.",
        ),
        PathTarget::DesktopDirs => (
            "Extra folders with .desktop shortcuts",
            "~/Games/shortcuts",
            "The usual application folders are always scanned.",
        ),
        PathTarget::EpicDirs => (
            "Epic Games Launcher data folder",
            "~/.local/share/com.epicgames.eglv2",
            "Found by itself in ~/.local/share. Add the folder only if it is somewhere else.",
        ),
        PathTarget::PrefixDirs => (
            "Extra Wine prefixes",
            "~/Games/battlenet  or a folder of prefixes",
            "Prefixes of Lutris, Bottles, Faugus, Heroic, Steam and ~/Games are found by \
             themselves. Add a prefix, or a folder that holds several.",
        ),
    }
}

/// `path` shortened in the middle until it `fits`, keeping its first folder and as much of its
/// end as there is room for: `~/…ncher copied/com.epicgames.eglv2`. None when it fits whole.
pub(crate) fn fit_path(path: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    if fits(path) {
        return None;
    }
    // The start kept: `~/`, `/` or the first folder of a relative path, with its slash.
    let head_len = match path.find('/') {
        Some(0) => path[1..].find('/').map_or(1, |i| i + 2),
        Some(i) => i + 1,
        None => 0,
    };
    let (head, rest) = path.split_at(head_len);
    // Letters dropped from the front of the rest; with no room for the start, from the front
    // of the whole path.
    let cut = |keep: &str, from: &str| {
        from.char_indices().skip(1).map(|(i, _)| format!("{keep}…{}", &from[i..])).find(|t| fits(t))
    };
    Some(cut(head, rest).or_else(|| cut("", path)).unwrap_or_else(|| "…".to_string()))
}

/// Title, hint, the list with Remove buttons, and an add row (text field, Add, Browse…).
fn paths_block(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, t: PathTarget, pal: &Pal) -> bool {
    let (title, hint, help) = target_texts(t);
    ui.label(RichText::new(title).size(13.0).strong().color(pal.text));
    hint_text(ui, help, pal);
    ui.add_space(2.0);
    let mut ch = false;
    let mut remove = None;
    {
        let home = st.paths.home.clone();
        let list = target_list(st, t);
        for (i, p) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                paint_icon(
                    ui.painter(),
                    egui::Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(14.0, 14.0)),
                    Icon::Folder,
                    pal.dim,
                );
                ui.add_space(20.0);
                let exists = p.exists();
                let color = if exists { pal.text } else { pal.danger };
                let full = crate::scan::winprefix::tilde(p, &home);
                // A long folder loses its middle in the room left of Remove, never widening the
                // dialog: its start and the end that tells folders apart stay (all of it on hover).
                let w = (ui.available_width() - 80.0).max(60.0);
                let font = egui::FontId::monospace(12.5);
                let painter = ui.painter().clone();
                let fits = |t: &str| painter.layout_no_wrap(t.to_owned(), font.clone(), color).size().x <= w;
                let shown = fit_path(&full, fits);
                let r = ui
                    .allocate_ui_with_layout(vec2(w, 18.0), Layout::left_to_right(Align::Center), |ui| {
                        let text = RichText::new(shown.as_deref().unwrap_or(&full)).font(font.clone()).color(color);
                        ui.add(egui::Label::new(text).truncate())
                    })
                    .inner;
                let missing = (!exists).then_some("This folder doesn't exist (any more).");
                let hover: Vec<&str> = shown.is_some().then_some(full.as_str()).into_iter().chain(missing).collect();
                if !hover.is_empty() {
                    r.on_hover_text(hover.join("\n"));
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
    }
    if let Some(i) = remove {
        target_list(st, t).remove(i);
        ch = true;
    }
    let new = d.new_path.entry(t).or_default();
    let mut add: Option<PathBuf> = None;
    let mut browse = false;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(new)
                .id_salt(("ls_path_add", t as u8))
                .hint_text(hint)
                .desired_width((ui.available_width() - 150.0).clamp(160.0, 340.0))
                .font(egui::TextStyle::Monospace),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Add").clicked() || enter) && !new.trim().is_empty() {
            add = Some(expand_tilde(new.trim()));
            new.clear();
        }
        let picking = d.pick.as_ref().is_some_and(|(pt, _)| *pt == t);
        if ui.add_enabled(!picking, egui::Button::new("Browse…")).on_hover_text("Pick a folder").clicked() {
            browse = true;
        }
    });
    if browse {
        let start = target_list(st, t).last().cloned();
        d.pick = Some((t, Pick::start(ui.ctx(), PickKind::Folder, title, start)));
    }
    if let Some(p) = add {
        let list = target_list(st, t);
        if !list.contains(&p) {
            list.push(p);
            ch = true;
        }
    }
    ch
}

/// A folder picked with Browse… arrived: add it to its list. Returns true when added.
pub(crate) fn poll_pick(st: &mut AppState, d: &mut SettingsDlg) -> bool {
    let Some((t, pick)) = &d.pick else {
        return false;
    };
    let Some(paths) = pick.poll() else {
        return false;
    };
    let t = *t;
    d.pick = None;
    let mut ch = false;
    let list = target_list(st, t);
    for p in paths {
        if !list.contains(&p) {
            list.push(p);
            ch = true;
        }
    }
    ch
}

fn ignore_words(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    ui.label(RichText::new("Ignore entries whose name contains").size(13.0).strong().color(pal.text));
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (i, w) in st.config.scan.desktop_ignore.iter().enumerate() {
            if ui
                .add(egui::Button::new(RichText::new(format!("{w}  ×")).size(12.5)).corner_radius(12))
                .on_hover_text("Remove")
                .clicked()
            {
                remove = Some(i);
            }
        }
    });
    if let Some(i) = remove {
        st.config.scan.desktop_ignore.remove(i);
        ch = true;
    }
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut d.new_ignore).hint_text("word").desired_width(200.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Add").clicked() || enter) && !d.new_ignore.trim().is_empty() {
            let w = d.new_ignore.trim().to_lowercase();
            if !st.config.scan.desktop_ignore.contains(&w) {
                st.config.scan.desktop_ignore.push(w);
                ch = true;
            }
            d.new_ignore.clear();
        }
    });
    ch
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long folder in a Libraries list is drawn from `~` and cut in its middle to the room
    /// left of Remove (`fit_path`), so the dialog never widens.
    #[test]
    fn a_long_folder_in_a_list_is_drawn_from_home_and_cut_to_fit() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let home = st.paths.home.clone();
        let long = home.join("Games/Launchers/Epic Games Launcher copied from the old laptop/com.epicgames.eglv2");
        st.config.scan.extra_epic_dirs = vec![long];
        let mut d = SettingsDlg::new(super::super::settings::Tab::Library);
        let pal = Pal::default();
        let ctx = egui::Context::default();
        let width = 420.0;
        let mut drawn = vec![];
        for _ in 0..2 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 300.0));
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                paths_block(ui, &mut st, &mut d, PathTarget::EpicDirs, &pal);
            });
            out.textures_delta.clear();
            fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            drawn.clear();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut drawn));
        }
        let (text, rect) = drawn.iter().find(|(t, _)| t.ends_with("eglv2")).expect("the folder is listed");
        assert!(text.starts_with("~/…") && text.len() < 60, "{text}");
        assert!(rect.right() <= width, "{rect:?}");
    }
}
