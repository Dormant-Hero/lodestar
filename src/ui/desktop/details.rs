//! Game details: the right-hand panel of the Grid/List views and the large pane of the Details view.

use super::{Action, DesktopUi, FEATURES, Facet, FilterValue, Pal, SrcKey, StoreCaps, more_menu, rich};
use crate::app::AppState;
use crate::art::ArtSlot;
use crate::images::{ImageCache, ImgSize};
use crate::model::{
    BackgroundPlacement, ControllerSupport, DeckRating, Game, LogoPlacement, Source, format_last_played,
    format_playtime,
};
use crate::sharing_app::in_library::FromPc;
use crate::ui::desktop::edit;
use crate::ui::widgets::{
    Icon, gamepad_solid, icon_button, mix, name_tint, paint_contain, paint_icon, play_triangle, vgradient, with_alpha,
    wrapped,
};
use egui::{Align, Color32, FontId, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};

mod achievements;
mod arrange;
pub(crate) mod saves;
mod sessions;
pub(crate) use achievements::show_all_id;
pub(crate) use arrange::{Arrange, Layout, save_layout};
use arrange::{HeroPic, HeroTitle};

/// What the big button does for a game right now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayState {
    Play,
    Running,
    /// Launched, not seen running yet (store client starting, login …).
    Starting,
    Install,
    /// No longer in the account's Steam library: opens the game in Steam (steam_owned.rs).
    OpenInSteam,
    /// Only Epic's own launcher had it: opens that launcher to install it there.
    OpenEpicLauncher,
    /// Its store app is loading it: brings up that app.
    ShowStore(Source),
    /// A paired PC has it (sharing_app/in_library.rs).
    FromPc(FromPc),
    NotInstalled,
}

pub(crate) fn play_state(g: &Game, running: Option<crate::model::GameId>, caps: Option<&StoreCaps>) -> PlayState {
    if running == Some(g.id) {
        PlayState::Running
    } else if g.installed {
        PlayState::Play
    } else if g.downloading && caps.is_some_and(|c| c.can_install) {
        PlayState::ShowStore(g.source)
    } else if let Some(from) = caps.and_then(|c| c.from_pc) {
        PlayState::FromPc(from)
    } else if caps.is_some_and(|c| c.can_install && c.not_in_steam_library) {
        PlayState::OpenInSteam
    } else if caps.is_some_and(|c| c.can_install && c.in_epic_launcher) {
        PlayState::OpenEpicLauncher
    } else if caps.is_some_and(|c| c.can_install) {
        PlayState::Install
    } else {
        PlayState::NotInstalled
    }
}

/// The game page's Pause / Resume button beside Stop, by the status bar's rules: shown while the
/// game itself runs with Pause game on (not while it starts or closes), and while it is paused
/// even if Pause game was turned off since. Some(paused) when it shows.
pub(crate) fn pause_button(st: &AppState, g: &Game, state: PlayState) -> Option<bool> {
    let paused = crate::ui::launching::is_paused(st, g.id);
    (state == PlayState::Running && (paused || crate::ui::launching::pause_offered(st, g.id))).then_some(paused)
}

/// The big button's width for a label that names another PC: as much room behind the label as before the icon, but the
/// icons after the button stay in its row (`room` is what they leave) for as long as they can.
fn pc_width(bw: f32, label_w: f32, room: f32) -> f32 {
    bw.max(label_w + 72.0).min(room.max(label_w + 40.0))
}

/// The Play / Stop button's width in a row `avail` wide: as wide as it fits beside the three icon
/// buttons (`s` each, `gap` apart), from its label (`label_w`, ▾ included) plus room for its icon
/// up to 210. With Pause game's button beside it (`pause_w`), Stop gives up exactly that room, so
/// the icons after it keep their place, down to a compact Stop.
pub(crate) fn play_width(avail: f32, label_w: f32, s: f32, gap: f32, pause_w: Option<f32>) -> f32 {
    let min_w = label_w + 60.0;
    let bw = (avail - 3.0 * (s + gap)).clamp(min_w, 210.0_f32.max(min_w));
    match pause_w {
        Some(pw) => (bw - pw - gap).max(label_w + 44.0),
        None => bw,
    }
}

/// `play_state`, telling a launch still on its way from a running game.
fn play_state_now(
    st: &AppState,
    g: &Game,
    running: Option<crate::model::GameId>,
    caps: Option<&StoreCaps>,
) -> PlayState {
    // With "Allow several" any of the running games shows Stop, not only the latest.
    let running = if crate::ui::launching::is_active(st, g.id) { Some(g.id) } else { running };
    match play_state(g, running, caps) {
        PlayState::Running if crate::ui::launching::starting(st, g.id) => PlayState::Starting,
        s => s,
    }
}

/// Under the Play row while `id` is starting: spinner + what the launch waits for, Steam's
/// progress when its logs say, and "Show Steam's window" for a launch through Steam (its windows
/// stay under Lodestar meanwhile), or another launcher kept out of sight. True when that button was
/// clicked.
fn launch_status_line(ui: &mut Ui, st: &AppState, id: crate::model::GameId, pal: &Pal) -> bool {
    let Some(text) = crate::ui::launching::status(st, id) else {
        return false;
    };
    let mut show = false;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        crate::ui::widgets::lazy_spinner(ui, 14.0, pal.accent);
        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.text)).wrap());
    });
    if let Some(f) = crate::ui::launching::progress(st, id) {
        ui.add_space(4.0);
        let w = ui.available_width().clamp(120.0, 320.0);
        ui.add(egui::ProgressBar::new(f).desired_width(w).desired_height(8.0).fill(pal.accent));
    }
    if let Some(c) = crate::ui::launching::offers_client(st, id) {
        ui.add_space(6.0);
        let asks = crate::ui::launching::client_asks(st, id);
        let label = RichText::new(format!("Show {}'s window", c.name())).size(12.5);
        let button =
            if asks { egui::Button::new(label.color(pal.play_text)).fill(pal.play) } else { egui::Button::new(label) };
        show = ui.add(button).on_hover_text(c.tip()).clicked();
    }
    show
}

/// Human file size: "12.4 GB".
pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

impl DesktopUi {
    /// Right-hand panel (Grid / List views).
    pub(super) fn details_panel(&mut self, ui: &mut Ui, st: &mut AppState) {
        let pal = self.pal;
        // `sel_pos` is None when the selected game is not in the current view (e.g. a search
        // with no results): show nothing rather than a game that does not match.
        let shown = self.selected.filter(|_| self.sel_pos.is_some());
        let Some(gi) = shown.and_then(|id| st.library.index_of(id)) else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("No game selected").color(pal.dim)));
            return;
        };
        let running = crate::ui::launching::running(st);
        let w = ui.available_width();
        let hero_h = (w * 0.58).clamp(200.0, 330.0);
        let (hero_rect, hero_resp) = ui.allocate_exact_size(vec2(w, hero_h), Sense::click());
        let id = st.library.games[gi].id;
        let arranging = self.arranging(id);
        if hero_resp.double_clicked() && !arranging {
            self.push(Action::Edit(id, edit::Tab::General));
        }
        let pic;
        {
            let g = &st.library.games[gi];
            pic = paint_hero(
                ui.painter(),
                &mut st.images,
                g,
                hero_rect,
                &pal,
                self.fills.surface,
                true,
                self.background_of(g),
                HeroLook::of(&st.desktop_theme.file.desktop),
            );
        }
        let shown = st.config.desktop.panel_title;
        let title = if shown.logo() {
            self.paint_panel_title(ui.painter(), st, gi, hero_rect, shown.name())
        } else {
            HeroTitle::Fixed
        };
        // The panel's logo is laid out automatically: Arrange moves only the background here,
        // and hides or shows the logo (or name) as on the game page.
        self.arrange_hero(ui, st, id, hero_rect, pic, title);
        let over = (ui.rect_contains_pointer(hero_rect) || self.debug_pencil) && !arranging;
        if super::artwork::edit_art_button(ui, hero_rect, over, "panel_hero", "Edit artwork", &pal) {
            self.push(Action::EditArt(st.library.games[gi].id, ArtSlot::Hero));
        }
        {
            let g = &st.library.games[gi];
            if !g.art.is_empty()
                && super::artwork::view_art_button(ui, hero_rect, over, "panel_hero", "View artwork full size", &pal)
            {
                let slot = crate::ui::art_viewer::background_slot(&g.art);
                self.push(Action::ViewArt(g.id, slot));
            }
        }

        let saves_now = saves::Saves::of(st, ui.ctx(), id);
        egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 4, bottom: 8 }).show(ui, |ui| {
            let g = &st.library.games[gi];
            let caps = self.caps_now(st, g.id);
            let state = play_state_now(st, g, running, Some(&caps));
            self.play_row(ui, g, state, pause_button(st, g, state), 42.0);
            if launch_status_line(ui, st, g.id, &pal) {
                self.push(Action::ShowClient(g.id));
            }
            super::romm_ui::progress_line(ui, st, g.id, &pal);
            if let Some(copy) = super::copy_ask::progress_line(ui, st, g.id, &pal) {
                self.push(Action::DropCopy(copy));
            }
            super::missing_ui::page_hint(ui, g, &pal);
            super::missing_ui::steam_library_hint(ui, Some(&caps), &pal);
            super::missing_ui::epic_launcher_hint(ui, Some(&caps), &pal);
            super::progress_ui::download(ui, st, g, &pal);
            ui.add_space(10.0);
            let mut acts = vec![];
            let saved = saves_chip(st, g.id);
            if feature_chips(ui, g, saved.as_ref(), &pal, pal.surface, &mut acts) {
                ui.add_space(10.0);
            }
            let ach = crate::ui::achievements::for_game(st, id);
            let ach_look = achievements::Look {
                heading_pt: 15.0,
                text_pt: 13.5,
                bold: self.fonts.bold.clone(),
                recent: 3,
                icon: 34.0,
            };
            egui::ScrollArea::vertical().id_salt("ls_details_scroll").auto_shrink([false, false]).show(ui, |ui| {
                let g = &st.library.games[gi];
                stats_grid(ui, g, &pal, "ls_stats_panel", &mut acts);
                link_chips(ui, g, &pal, &mut acts);
                let lgen = st.library.generation;
                let desc = self.description(lgen, g).to_owned();
                let rich = self.rich_doc(st, id);
                if !desc.is_empty() || rich.is_some() {
                    let g = &st.library.games[gi];
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Description")
                            .family(self.fonts.bold.clone())
                            .size(15.0)
                            .strong()
                            .color(pal.text),
                    );
                    ui.add_space(4.0);
                    match &rich {
                        Some(doc) => {
                            let look = rich::Look {
                                text_pt: 13.5,
                                line_h: 19.0,
                                heading_pt: 14.5,
                                text: mix(pal.text, pal.dim, 0.25),
                                dim: pal.dim,
                                link: pal.accent,
                                bold: self.fonts.bold.clone(),
                            };
                            let videos = &mut self.desc_videos;
                            acts.extend(rich::show(ui, doc, &mut st.images, videos, &look).map(Action::OpenUrl));
                        }
                        None => {
                            ui.label(
                                RichText::new(desc)
                                    .size(13.5)
                                    .color(mix(pal.text, pal.dim, 0.25))
                                    .line_height(Some(19.0)),
                            );
                        }
                    }
                    if let Some(url) = wiki_credit(ui, g, &pal) {
                        acts.push(Action::OpenUrl(url));
                    }
                }
                let space = 18.0;
                if let Some(s) = &saves_now {
                    acts.extend(saves::section(ui, s, &pal, &ach_look, space));
                }
                acts.extend(achievements::section(ui, &mut st.images, id, ach.as_ref(), &pal, &ach_look, space));
                sessions::section(ui, id, sessions::shown(&st.config.desktop, &st.history, id), &pal, &ach_look, space);
            });
            self.actions.extend(acts);
        });
    }

    /// The Details view's large pane. The page scrolls as a whole (hero, Play row, description
    /// and the info card), like Playnite's: a scroll box of its own for the part below the
    /// cover cut the info card off at ordinary window sizes. Each game opens at the top.
    /// `top_inset`: an empty band at the top of the scrolled page (the hero keeps its height).
    pub(super) fn details_view(&mut self, ui: &mut Ui, st: &mut AppState, top_inset: f32) {
        let Some(id) = self.selected.filter(|&id| st.library.index_of(id).is_some()) else {
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt(("ls_dv_page", id))
            .auto_shrink([false, false])
            .show(ui, |ui| self.details_page(ui, st, top_inset));
    }

    fn details_page(&mut self, ui: &mut Ui, st: &mut AppState, top_inset: f32) {
        let Some(gi) = self.selected.and_then(|id| st.library.index_of(id)) else {
            return;
        };
        let id = st.library.games[gi].id;
        let full = ui.available_rect_before_wrap();
        let w = full.width();
        let hero_h = (full.height() * 0.44).clamp(220.0, 480.0);
        ui.add_space(top_inset);
        let (hero_rect, hero_resp) = ui.allocate_exact_size(vec2(w, hero_h), Sense::click());
        let arranging = self.arranging(id);
        if hero_resp.double_clicked() && !arranging {
            self.push(Action::Edit(id, edit::Tab::General));
        }
        let l = PageLayout::new(w, hero_h, hero_rect);
        let (pic, title) = self.paint_page_header(ui, st, gi, &l);
        self.arrange_hero(ui, st, id, hero_rect, pic, title);
        self.header_art_buttons(ui, st, gi, &l, arranging);

        // Play row + quick facts next to the cover, below the hero (both wrap when narrow).
        let row_rect = Rect::from_min_max(pos2(l.text_left, l.row_top), pos2(full.right() - l.margin, full.bottom()));
        let row_bottom = ui
            .scope_builder(UiBuilder::new().max_rect(row_rect).id_salt("ls_dv_row"), |ui| {
                self.page_play_row(ui, st, gi)
            })
            .response
            .rect
            .bottom();

        // Below: description (left) and stats (right), stacked when narrow. As tall as they
        // are: the page around them scrolls.
        let body = Rect::from_min_max(
            pos2(full.left() + l.margin, l.cover_rect.bottom().max(row_bottom) + 22.0),
            pos2(full.right() - l.margin, f32::INFINITY),
        );
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt("ls_dv_body"), |ui| {
            self.page_body(ui, st, gi);
            ui.add_space(l.margin);
        });
    }

    /// The hero with the logo (or the name) and the cover. Returns the background picture drawn
    /// and the logo, for Arrange mode.
    fn paint_page_header(
        &mut self,
        ui: &mut Ui,
        st: &mut AppState,
        gi: usize,
        l: &PageLayout,
    ) -> (Option<HeroPic>, HeroTitle) {
        let pal = self.pal;
        let PageLayout { hero_rect, narrow, cover_rect, .. } = *l;
        let g = &st.library.games[gi];
        let p = ui.painter();
        let pic = paint_hero(
            p,
            &mut st.images,
            g,
            hero_rect,
            &pal,
            self.fills.page,
            false,
            self.background_of(g),
            HeroLook::of(&st.desktop_theme.file.desktop),
        );
        let shown = st.config.desktop.page_title();
        let title = if shown.logo() { self.paint_page_title(p, st, gi, l, shown.name()) } else { HeroTitle::Fixed };
        if !narrow {
            let g = &st.library.games[gi];
            let cr = st.desktop_theme.file.desktop.cover_radius();
            crate::ui::widgets::soft_shadow(p, cover_rect, cr, 18, 6, 140);
            super::grid::paint_game_cover(p, &mut st.images, g, cover_rect, cr, &pal, ImgSize::Medium, false);
        }
        (pic, title)
    }

    /// The logo above the hero's bottom edge, right of the cover, or where the user placed it
    /// (Arrange mode: the placement being arranged right now); the name when there is no logo
    /// and `name` allows it (else nothing Arrange could hide: `HeroTitle::Fixed`). Nothing when
    /// the game's logo is hidden, except faintly while arranging.
    fn paint_page_title(
        &self,
        p: &egui::Painter,
        st: &mut AppState,
        gi: usize,
        l: &PageLayout,
        name: bool,
    ) -> HeroTitle {
        let PageLayout { w, hero_h, hero_rect, narrow, margin, text_left, row_top, .. } = *l;
        let g = &st.library.games[gi];
        let Some((p, placement)) = self.title_painter(p, g) else { return HeroTitle::Placed(None) };
        let logo_box = Rect::from_min_max(
            pos2(text_left, hero_rect.top() + hero_h * 0.18),
            pos2((text_left + w.max(500.0) * 0.42).min(hero_rect.right() - margin), row_top - 12.0),
        );
        let drawn = match placement {
            Some(pl) => paint_logo_placed(&p, &mut st.images, g, hero_rect, pl),
            None if logo_box.height() > 30.0 => paint_logo_rect(&p, &mut st.images, g, logo_box, vec2(0.0, 1.0)),
            None => LogoDraw::Missing,
        };
        let logo_rect = match drawn {
            LogoDraw::Drawn(r) => Some(r),
            _ => None,
        };
        if drawn == LogoDraw::Missing {
            if !name {
                return HeroTitle::Fixed;
            }
            let font = FontId::new(
                super::style::scaled_title(&st.desktop_theme.file.desktop, if narrow { 28.0 } else { 34.0 }),
                self.fonts.title.clone(),
            );
            let r = Rect::from_min_max(
                pos2(text_left, hero_rect.top() + 12.0),
                pos2(hero_rect.right() - margin, logo_box.bottom()),
            );
            title_text(&p, g.display_name(), font, r, &self.pal, Align::Min);
        }
        HeroTitle::Placed(logo_rect)
    }

    /// The panel's logo, centred low on the hero; the name when there is no logo and `name`
    /// allows it (else nothing Arrange could hide: `HeroTitle::Fixed`). Nothing when the game's
    /// logo is hidden, except faintly while arranging.
    fn paint_panel_title(
        &self,
        p: &egui::Painter,
        st: &mut AppState,
        gi: usize,
        hero_rect: Rect,
        name: bool,
    ) -> HeroTitle {
        let g = &st.library.games[gi];
        let Some((p, _)) = self.title_painter(p, g) else { return HeroTitle::Auto(None) };
        let (w, hero_h) = (hero_rect.width(), hero_rect.height());
        let logo_box = Rect::from_center_size(
            pos2(hero_rect.center().x, hero_rect.bottom() - hero_h * 0.26),
            vec2(w * 0.78, hero_h * 0.38),
        );
        let drawn = paint_logo_rect(&p, &mut st.images, g, logo_box, vec2(0.5, 0.5));
        if drawn == LogoDraw::Missing {
            if !name {
                return HeroTitle::Fixed;
            }
            let font =
                FontId::new(super::style::scaled_title(&st.desktop_theme.file.desktop, 24.0), self.fonts.title.clone());
            title_text(&p, g.display_name(), font, hero_rect.shrink2(vec2(16.0, 12.0)), &self.pal, Align::Center);
        }
        HeroTitle::Auto(match drawn {
            LogoDraw::Drawn(r) => Some(r),
            _ => None,
        })
    }

    /// The game's own Hide logo, for the page and the panel alike: None while it is hidden (no
    /// logo or name), else the painter for them (faint while arranging a hidden logo, so it is
    /// clear what Show logo brings back) and where the user placed the logo (live while
    /// arranging).
    fn title_painter(&self, p: &egui::Painter, g: &Game) -> Option<(egui::Painter, Option<LogoPlacement>)> {
        let (placement, hidden) = match &self.arrange {
            Some(a) if a.id == g.id => (a.live.logo, a.live.logo_hidden),
            _ if g.edits.logo_hidden => return None,
            _ => (g.edits.logo_placement.map(LogoPlacement::clamped), false),
        };
        let mut p = p.clone();
        if hidden {
            p.multiply_opacity(0.3);
        }
        Some((p, placement))
    }

    /// Pencils and magnifiers: the cover's while over the cover, the background's elsewhere on
    /// the hero. A click on the cover itself opens the viewer too (only a real cover: the
    /// placeholder keeps the hero's double-click to edit).
    fn header_art_buttons(&mut self, ui: &mut Ui, st: &AppState, gi: usize, l: &PageLayout, arranging: bool) {
        let pal = self.pal;
        let PageLayout { hero_rect, narrow, cover_rect, .. } = *l;
        let g = &st.library.games[gi];
        let id = g.id;
        let has_art = !g.art.is_empty();
        let has_cover = g.art.cover.as_ref().is_some_and(|p| !p.as_os_str().is_empty());
        // Arranging: the whole header is for dragging (no pencils, magnifiers, cover clicks).
        let over_cover = !narrow && (ui.rect_contains_pointer(cover_rect) || self.debug_pencil) && !arranging;
        let over_hero = ((ui.rect_contains_pointer(hero_rect) && !over_cover) || self.debug_pencil) && !arranging;
        if !narrow && has_cover && !arranging {
            let r = ui
                .interact(cover_rect, egui::Id::NULL.with(("ls_cover_view", id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::ZoomIn);
            if r.clicked() {
                self.push(Action::ViewArt(id, ArtSlot::Cover));
            }
        }
        if has_art
            && super::artwork::view_art_button(ui, hero_rect, over_hero, "view_hero", "View artwork full size", &pal)
        {
            let slot = crate::ui::art_viewer::background_slot(&g.art);
            self.push(Action::ViewArt(id, slot));
        }
        if !narrow
            && has_cover
            && super::artwork::view_art_button(ui, cover_rect, over_cover, "view_cover", "View cover full size", &pal)
        {
            self.push(Action::ViewArt(id, ArtSlot::Cover));
        }
        if super::artwork::edit_art_button(ui, hero_rect, over_hero, "view_hero", "Edit artwork", &pal) {
            self.push(Action::EditArt(id, ArtSlot::Hero));
        }
        if !narrow && super::artwork::edit_art_button(ui, cover_rect, over_cover, "view_cover", "Edit cover", &pal) {
            self.push(Action::EditArt(id, ArtSlot::Cover));
        }
    }

    /// The Play row, notes about launching / downloading / a missing game, the feature chips
    /// and the quick facts.
    fn page_play_row(&mut self, ui: &mut Ui, st: &AppState, gi: usize) {
        let pal = self.pal;
        let g = &st.library.games[gi];
        let running = crate::ui::launching::running(st);
        let caps = self.caps_now(st, g.id);
        let state = play_state_now(st, g, running, Some(&caps));
        self.play_row(ui, g, state, pause_button(st, g, state), 44.0);
        if launch_status_line(ui, st, g.id, &pal) {
            self.push(Action::ShowClient(g.id));
        }
        super::romm_ui::progress_line(ui, st, g.id, &pal);
        if let Some(copy) = super::copy_ask::progress_line(ui, st, g.id, &pal) {
            self.push(Action::DropCopy(copy));
        }
        super::missing_ui::page_hint(ui, g, &pal);
        super::missing_ui::steam_library_hint(ui, Some(&caps), &pal);
        super::missing_ui::epic_launcher_hint(ui, Some(&caps), &pal);
        super::progress_ui::download(ui, st, g, &pal);
        if emulator_hint(ui, g, &pal) {
            self.push(Action::Settings(super::settings::Tab::Emulation));
        }
        ui.add_space(12.0);
        let mut acts = vec![];
        let saved = saves_chip(st, g.id);
        if feature_chips(ui, g, saved.as_ref(), &pal, pal.bg, &mut acts) {
            ui.add_space(12.0);
        }
        self.actions.extend(acts);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(28.0, 8.0);
            quick_fact(ui, "Play time", &format_playtime(g.total_secs()), &pal);
            quick_fact(ui, "Last played", &format_last_played(g.last_played_anywhere()), &pal);
            // Emulated games: the console says more than "Emulators".
            match crate::emulation::source_label(g) {
                Some(console) => quick_fact(ui, "Console", &console, &pal),
                None => quick_fact_icon(ui, "Source", g.source_name(), crate::ui::addon_icons::of_game(g), &pal),
            }
            if let Some(y) = g.meta.release_year {
                quick_fact(ui, "Released", &y.to_string(), &pal);
            }
            time_to_beat_fact(ui, g, &pal);
        });
    }

    /// The description and the info card: side by side, or stacked in a narrow pane.
    fn page_body(&mut self, ui: &mut Ui, st: &mut AppState, gi: usize) {
        let pal = self.pal;
        let (card, card_border, card_radius) = (self.fills.card, self.fills.card_border, self.fills.card_radius);
        let saves_now = saves::Saves::of(st, ui.ctx(), st.library.games[gi].id);
        let ach = crate::ui::achievements::for_game(st, st.library.games[gi].id);
        let rich = self.rich_doc(st, st.library.games[gi].id);
        let g = &st.library.games[gi];
        let lgen = st.library.generation;
        let desc = self.description(lgen, g).to_owned();
        let bold = self.fonts.bold.clone();
        // The theme's text size (`font_scale`; Lodestar: 16 / 14 / 20 pt).
        let ds = &st.desktop_theme.file.desktop;
        let (h_pt, d_pt, d_lh) =
            (super::style::scaled(ds, 16.0), super::style::scaled(ds, 14.0), super::style::scaled(ds, 20.0));
        let wiki_open = std::cell::RefCell::new(None);
        let ach_look = achievements::Look {
            heading_pt: h_pt,
            text_pt: d_pt,
            bold: bold.clone(),
            recent: 5,
            icon: super::style::scaled(ds, 40.0),
        };
        let images = std::cell::RefCell::new(&mut st.images);
        let videos = &mut self.desc_videos;
        let ach_open = std::cell::RefCell::new(None);
        let saves_acts = std::cell::RefCell::new(vec![]);
        let played = sessions::shown(&st.config.desktop, &st.history, g.id);
        let achievements = |ui: &mut Ui| {
            let mut images = images.borrow_mut();
            if let Some(s) = &saves_now {
                saves_acts.borrow_mut().extend(saves::section(ui, s, &pal, &ach_look, 26.0));
            }
            *ach_open.borrow_mut() = achievements::section(ui, &mut images, g.id, ach.as_ref(), &pal, &ach_look, 26.0);
            sessions::section(ui, g.id, played, &pal, &ach_look, 26.0);
        };
        let rich_look = rich::Look {
            text_pt: d_pt,
            line_h: d_lh,
            heading_pt: h_pt,
            text: mix(pal.text, pal.dim, 0.2),
            dim: pal.dim,
            link: pal.accent,
            bold: bold.clone(),
        };
        let description = |ui: &mut Ui| {
            ui.label(RichText::new("Description").family(bold).size(h_pt).strong().color(pal.text));
            ui.add_space(6.0);
            if let Some(doc) = &rich {
                let mut images = images.borrow_mut();
                if let Some(url) = rich::show(ui, doc, &mut images, videos, &rich_look) {
                    *wiki_open.borrow_mut() = Some(url);
                }
            } else if desc.is_empty() {
                ui.label(
                    RichText::new(
                        "No description yet. Edit game details (the pencil) → \
                             Download metadata… looks one up.",
                    )
                    .color(pal.dim),
                );
            } else {
                ui.label(RichText::new(desc).size(d_pt).color(mix(pal.text, pal.dim, 0.2)).line_height(Some(d_lh)));
                if let Some(url) = wiki_credit(ui, g, &pal) {
                    *wiki_open.borrow_mut() = Some(url);
                }
            }
        };
        let mut acts = vec![];
        let mut stats = |ui: &mut Ui, w: f32| {
            let frame = egui::Frame::new().fill(card).stroke(card_border).corner_radius(card_radius);
            frame.inner_margin(14).show(ui, |ui| {
                ui.set_width(w - 28.0);
                stats_grid(ui, g, &pal, "ls_stats_view", &mut acts);
                link_chips(ui, g, &pal, &mut acts);
            });
        };
        let avail = ui.available_width();
        if avail < 620.0 {
            description(ui);
            achievements(ui);
            ui.add_space(18.0);
            stats(ui, avail.min(420.0));
        } else {
            // A wider card in a wide pane: its values wrap less, so it's shorter.
            let stats_w = (avail * 0.28).clamp(300.0, 380.0).min(avail * 0.4);
            ui.horizontal_top(|ui| {
                let desc_w = ui.available_width() - stats_w - 32.0;
                ui.allocate_ui_with_layout(vec2(desc_w, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                    ui.set_width(desc_w);
                    description(ui);
                    achievements(ui);
                });
                ui.add_space(24.0);
                ui.allocate_ui_with_layout(vec2(stats_w, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                    stats(ui, stats_w)
                });
            });
        }
        if let Some(url) = wiki_open.take() {
            acts.push(Action::OpenUrl(url));
        }
        acts.extend(ach_open.take());
        acts.extend(saves_acts.take());
        self.actions.extend(acts);
    }

    /// The action row: big Play button (with a drop-down for the game's other actions) ·
    /// pencil (Edit Game Details) · ••• (More).
    /// `pause`: the Pause / Resume button beside Stop ([`pause_button`]), Some(paused) when shown.
    fn play_row(&mut self, ui: &mut Ui, g: &Game, state: PlayState, pause: Option<bool>, h: f32) {
        // Wraps instead of clipping when the panel is very narrow (big UI scale, small window).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let s = h - 6.0;
            self.play_button(ui, g, state, h, pause.is_some());
            if let Some(paused) = pause {
                self.pause_toggle(ui, g, paused, h);
            }
            let pencil = icon_button(ui, Icon::Pencil, false, s, "Edit game details (F3)");
            if pencil.clicked() {
                self.push(Action::Edit(g.id, edit::Tab::General));
            }
            let arranging = self.arranging(g.id);
            if icon_button(ui, Icon::Arrange, arranging, s, "Arrange logo and background").clicked() {
                self.toggle_arrange(g);
            }
            self.more_button(ui, g, s, arranging);
        });
    }

    /// Pause game's button beside Stop, as tall as it and as wide as the icons after it: two bars
    /// to pause, a triangle to resume (Stop keeps its colour and place). The status bar's Pause /
    /// Resume action.
    fn pause_toggle(&mut self, ui: &mut Ui, g: &Game, paused: bool, h: f32) {
        let pal = self.pal;
        let (rect, resp) = ui.allocate_exact_size(vec2(h - 6.0, h), Sense::click());
        let br = ui.visuals().widgets.inactive.corner_radius.nw.saturating_add(1);
        let p = ui.painter();
        p.rect_filled(rect, br, pal.surface_alt);
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, br, Color32::from_black_alpha(30));
        } else if resp.hovered() || resp.has_focus() {
            p.rect_filled(rect, br, Color32::from_white_alpha(26));
        }
        let glyph = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        if paused {
            play_triangle(p, glyph.shrink(1.0), pal.text);
        } else {
            paint_icon(p, glyph, Icon::Pause, pal.text);
        }
        // The status bar's words, under the button's name (it shows no text of its own).
        let tip = if paused {
            "Resume\n\nThe game continues where it stopped.".to_string()
        } else {
            format!(
                "Pause\n\nFreeze the game until you resume it. {}",
                crate::ui::controller::settings::PAUSE_GAME_WARNING
            )
        };
        if resp.on_hover_text(tip).clicked() {
            self.push(Action::Pause(g.id, !paused));
        }
    }

    /// The Play / Stop / Install button, split with a ▾ for the other ways to start the game
    /// when there are any.
    fn play_button(&mut self, ui: &mut Ui, g: &Game, state: PlayState, h: f32, pause_beside: bool) {
        let pal = self.pal;
        let (label, fill, fg, enabled) = match state {
            PlayState::Play => ("Play", pal.play, pal.play_text, true),
            PlayState::Running => ("Stop", pal.danger, Color32::WHITE, true),
            PlayState::Starting => ("Cancel", pal.surface_alt, pal.text, true),
            PlayState::Install if g.source == Source::Romm => ("Download", pal.accent, pal.accent_text, true),
            PlayState::Install => ("Install", pal.accent, pal.accent_text, true),
            PlayState::OpenInSteam => ("Open in Steam", pal.accent, pal.accent_text, true),
            PlayState::OpenEpicLauncher => ("Open in Epic", pal.accent, pal.accent_text, true),
            PlayState::ShowStore(s) => (crate::store_app::show_store_label(s), pal.surface_alt, pal.text, true),
            PlayState::FromPc(from @ FromPc::Copy(_)) => (from.label(), pal.accent, pal.accent_text, true),
            PlayState::FromPc(from) if from.works() => (from.label(), pal.surface_alt, pal.text, true),
            PlayState::FromPc(from) => (from.label(), pal.surface_alt, pal.dim, false),
            PlayState::NotInstalled => ("Not installed", pal.surface_alt, pal.dim, false),
        };
        let plays = g.edits.actions.iter().filter(|a| a.play).count();
        let extra =
            state == PlayState::Play && (g.edits.actions.iter().any(|a| !a.play) || g.emu.is_some() || plays > 1);
        let arrow_w = if extra { 32.0 } else { 0.0 };
        // (A PC's name makes for a long label.)
        let size = match state {
            PlayState::FromPc(FromPc::Copy(_)) | PlayState::ShowStore(_) => 15.0,
            PlayState::FromPc(from) if !from.works() => 14.0,
            _ => 17.0,
        };
        let font = FontId::new(size, self.fonts.bold.clone());
        let gal = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
        let s = h - 6.0;
        let pause_w = pause_beside.then_some(s);
        let gap = ui.spacing().item_spacing.x;
        let mut bw = play_width(ui.available_width(), gal.size().x + arrow_w, s, gap, pause_w);
        if matches!(state, PlayState::FromPc(_) | PlayState::ShowStore(_)) {
            bw = pc_width(bw, gal.size().x, ui.available_width() - 3.0 * (s + gap));
        }
        // Short of room beside the Pause button: the icon and label move closer together.
        let compact = bw < gal.size().x + arrow_w + 60.0;
        let (rect, _) = ui.allocate_exact_size(vec2(bw, h), Sense::hover());
        let main_rect = Rect::from_min_max(rect.min, pos2(rect.right() - arrow_w, rect.bottom()));
        let arrow_rect = Rect::from_min_max(pos2(main_rect.right(), rect.top()), rect.max);
        let resp = ui.interact(
            main_rect,
            ui.scope_id().with("ls_play_main"),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        let arrow = extra.then(|| {
            ui.interact(arrow_rect, ui.scope_id().with("ls_play_arrow"), Sense::click())
                .on_hover_text("More ways to start it")
        });
        let p = ui.painter();
        let base = if enabled { fill } else { mix(fill, pal.bg, 0.3) };
        // One more than the theme's control radius (Lodestar: 6).
        let br = ui.visuals().widgets.inactive.corner_radius.nw.saturating_add(1);
        p.rect_filled(rect, br, base);
        // Hover / press shading on the part under the pointer.
        let shade = |r: &egui::Response, rr: Rect, cr: egui::CornerRadius| {
            let c = if r.is_pointer_button_down_on() {
                Some(Color32::from_black_alpha(30))
            } else if r.hovered() {
                Some(Color32::from_white_alpha(26))
            } else {
                None
            };
            if let Some(c) = c {
                p.rect_filled(rr, cr, c);
            }
        };
        if enabled {
            let left =
                if extra { egui::CornerRadius { nw: br, sw: br, ne: 0, se: 0 } } else { egui::CornerRadius::same(br) };
            shade(&resp, main_rect, left);
        }
        if let Some(a) = &arrow {
            shade(a, arrow_rect, egui::CornerRadius { nw: 0, sw: 0, ne: br, se: br });
            p.line_segment(
                [pos2(arrow_rect.left(), arrow_rect.top() + 8.0), pos2(arrow_rect.left(), arrow_rect.bottom() - 8.0)],
                egui::Stroke::new(1.0, with_alpha(fg, 90)),
            );
            paint_icon(p, Rect::from_center_size(arrow_rect.center(), vec2(14.0, 14.0)), Icon::ChevronDown, fg);
        }
        let (inset, gap) = if compact { (12.0, 8.0) } else { (22.0, 12.0) };
        // (A long label isn't pushed against the right edge.)
        let even = (main_rect.width() - 16.0 - gap - gal.size().x) / 2.0;
        let inset = even.clamp(8.0, inset);
        let ir = Rect::from_min_size(pos2(main_rect.left() + inset, main_rect.center().y - 8.0), vec2(16.0, 16.0));
        match state {
            PlayState::Play => play_triangle(p, ir, fg),
            PlayState::Running => paint_icon(p, ir, Icon::Stop, fg),
            PlayState::Starting => paint_icon(p, ir, Icon::Close, fg),
            PlayState::FromPc(FromPc::Coming(_)) => paint_icon(p, ir, Icon::Pause, fg),
            PlayState::FromPc(FromPc::Paused(_)) => play_triangle(p, ir, fg),
            PlayState::Install | PlayState::FromPc(_) => paint_icon(p, ir, Icon::Download, fg),
            PlayState::OpenInSteam | PlayState::OpenEpicLauncher | PlayState::ShowStore(_) => {
                paint_icon(p, ir, Icon::Link, fg)
            }
            PlayState::NotInstalled => paint_icon(p, ir, Icon::Close, fg),
        }
        p.galley(pos2(ir.right() + gap, main_rect.center().y - gal.size().y / 2.0), gal, fg);
        if state == PlayState::Play {
            super::emulation_ui::choose::note_button(ui.ctx(), g.id, main_rect.left_bottom() + vec2(0.0, 4.0));
        }
        if resp.clicked() {
            self.push(match state {
                PlayState::Running | PlayState::Starting => Action::Stop(g.id),
                PlayState::FromPc(_) => Action::FromPc(g.id),
                // Open in Steam / the Epic launcher is Install too: `install_game` opens it.
                PlayState::Install | PlayState::OpenInSteam | PlayState::OpenEpicLauncher | PlayState::ShowStore(_) => {
                    Action::Install(g.id)
                }
                _ => Action::Play(g.id),
            });
        }
        if let Some(tip) = play_tooltip(g, state) {
            resp.on_hover_text(tip);
        }
        if let Some(a) = &arrow {
            if self.debug_menu.as_deref() == Some("playmenu") {
                self.debug_menu = None;
                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(a));
            }
            let mut acts = vec![];
            egui::Popup::menu(a).show(|ui| {
                ui.set_min_width(180.0);
                if !super::emulation_ui::choose::menu_entries(ui, g, true, &mut acts)
                    && ui.button(RichText::new("Play").strong()).clicked()
                {
                    acts.push(Action::Play(g.id));
                }
                super::emulation_ui::play_menu_entries(ui, g, true, &mut acts);
                super::action_entries(ui, g, true, &mut acts);
            });
            self.actions.extend(acts);
        }
    }

    /// ••• with the More menu (a dot on it when the game has custom launch options).
    fn more_button(&mut self, ui: &mut Ui, g: &Game, s: f32, arranging: bool) {
        let custom = g.launch_override.as_ref().is_some_and(|o| !o.is_empty());
        let more =
            icon_button(ui, Icon::More, false, s, if custom { "More (custom launch options are set)" } else { "More" });
        if custom {
            ui.painter().circle_filled(more.rect.right_top() + vec2(-6.0, 6.0), 3.5, self.pal.accent);
        }
        if self.debug_menu.as_deref() == Some("menu") {
            self.debug_menu = None;
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&more));
        }
        let mut acts = vec![];
        let caps = self.caps_for(g.id).cloned();
        let mut arrange = false;
        egui::Popup::menu(&more).show(|ui| {
            more_menu(ui, g, caps.as_ref(), &mut acts);
            arrange = arrange::arrange_menu_entry(ui, arranging);
        });
        if arrange {
            self.toggle_arrange(g);
        }
        self.actions.extend(acts);
    }

    /// The rich description shown for a game instead of its plain one (`AppState::rich_description`),
    /// parsed once and kept while the game, the library and the arrived descriptions stay the
    /// same. Nothing is read while rich descriptions are off.
    pub(super) fn rich_doc(&mut self, st: &mut AppState, id: crate::model::GameId) -> Option<std::rc::Rc<rich::Doc>> {
        if !st.config.metadata.rich_descriptions {
            return None;
        }
        let (lgen, rgen) = (st.library.generation, st.rich.generation);
        let fresh = matches!(&self.rich_cache, Some((i, l, r, _)) if *i == id && *l == lgen && *r == rgen);
        if !fresh {
            let doc = st.rich_description(id).map(|md| std::rc::Rc::new(rich::Doc::new(&md, &st.paths.art_dir())));
            if doc.as_ref().is_some_and(|d| d.media_missing) {
                st.rich_media_missing(id);
            }
            self.rich_cache = Some((id, lgen, rgen, doc));
        }
        self.rich_cache.as_ref().and_then(|c| c.3.clone())
    }

    /// Plain-text description for `g` (HTML stripped), cached for the selected game.
    fn description(&mut self, generation: u64, g: &Game) -> &str {
        let fresh = matches!(&self.desc_cache, Some((id, lgen, _)) if *id == g.id && *lgen == generation);
        if !fresh {
            let text = g.meta.description.as_deref().map(super::strip_html).unwrap_or_default();
            self.desc_cache = Some((g.id, generation, text));
        }
        self.desc_cache.as_ref().map(|c| c.2.as_str()).unwrap_or("")
    }
}

/// "From Wikipedia ↗ · text under CC BY-SA 4.0 ↗" under a description taken from Wikipedia
/// (the licence asks for the credit and the licence link). The URL clicked, if any.
fn wiki_credit(ui: &mut Ui, g: &Game, pal: &Pal) -> Option<String> {
    use crate::metadata::wikipedia::LICENCE_URL;
    let url = g.meta.wikipedia.as_deref()?;
    let mut open = None;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if super::dialogs::link_text(ui, "From Wikipedia", url, pal) {
            open = Some(url.to_string());
        }
        ui.label(RichText::new("· text under").size(12.0).color(pal.dim));
        if super::dialogs::link_text(ui, "CC BY-SA 4.0", LICENCE_URL, pal) {
            open = Some(LICENCE_URL.to_string());
        }
    });
    open
}

/// Where the parts of the Details page's header go.
#[derive(Clone, Copy)]
struct PageLayout {
    w: f32,
    hero_h: f32,
    hero_rect: Rect,
    /// Narrow pane (small window, big UI scale): no cover, everything left-aligned and wrapping.
    narrow: bool,
    margin: f32,
    cover_rect: Rect,
    /// Where the logo / name and the Play row start.
    text_left: f32,
    row_top: f32,
}

impl PageLayout {
    fn new(w: f32, hero_h: f32, hero_rect: Rect) -> PageLayout {
        let narrow = w < 600.0;
        let margin = if narrow { 18.0 } else { 28.0 };
        let cover_w = if narrow { 0.0 } else { (w * 0.16).clamp(140.0, 220.0) };
        let cover_h = cover_w * 1.5;
        let cover_rect = Rect::from_min_size(
            pos2(hero_rect.left() + margin, hero_rect.bottom() - cover_h * 0.62),
            vec2(cover_w, cover_h),
        );
        let text_left = if narrow { hero_rect.left() + margin } else { cover_rect.right() + 24.0 };
        let row_top = if narrow { hero_rect.bottom() - 36.0 } else { cover_rect.top() + cover_h * 0.22 };
        PageLayout { w, hero_h, hero_rect, narrow, margin, cover_rect, text_left, row_top }
    }
}

/// The Play button's tooltip (none on Play itself).
fn play_tooltip(g: &Game, state: PlayState) -> Option<String> {
    Some(match state {
        PlayState::Running => "Ask the game to quit".into(),
        PlayState::Starting => "Stop waiting for it (a store client that opened stays open)".into(),
        PlayState::Install if g.source == Source::Romm => {
            "On your RomM server. Downloads it into its console's ROM folder; then it plays with your emulator.".into()
        }
        PlayState::Install => format!("Not installed. Opens {} to install it.", install_via(g.source)),
        PlayState::OpenInSteam => {
            "Opens the game in Steam, which shows Install when someone in your Steam Family shares it, \
             or how to get it again."
                .into()
        }
        PlayState::OpenEpicLauncher => "Opens the Epic Games Launcher. Install the game there.".into(),
        PlayState::NotInstalled => match g.source {
            Source::Manual | Source::Desktop => "Set its program in Edit… → Actions.".to_string(),
            Source::Emulator => "ROM not found — is the drive connected? (Settings → Emulation)".to_string(),
            s => format!("Install it from {} first.", s.display()),
        },
        PlayState::ShowStore(_) => "Pause it, go on with it or cancel it there.".into(),
        PlayState::FromPc(from) => from.tip(),
        PlayState::Play => return None,
    })
}

/// The theme's say on the game picture at the top of game pages.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeroLook {
    /// Extra darkening (0..1).
    dim: Option<f32>,
    /// Where the fade into the page starts (fraction of the height from the top).
    fade_top: f32,
    /// Over a see-through panel: the bottom fraction that fades out.
    see_through_fade: f32,
}

impl HeroLook {
    fn of(d: &crate::theme::DesktopStyle) -> HeroLook {
        HeroLook {
            dim: d.details_background_dim.filter(|v| v.is_finite() && *v > 0.0).map(|v| v.min(1.0)),
            fade_top: d.details_background_fade.filter(|v| v.is_finite()).map_or(0.35, |f| 1.0 - f.clamp(0.0, 1.0)),
            see_through_fade: d.details_background_fade.filter(|v| v.is_finite()).map_or(0.55, |f| f.clamp(0.0, 1.0)),
        }
    }
}

/// Background image across `rect`, fading into `fade_to` at the bottom; cropped by `crop` (the
/// game's background placement) when set. Returns the picture drawn.
#[allow(clippy::too_many_arguments)]
fn paint_hero(
    p: &egui::Painter,
    images: &mut ImageCache,
    g: &Game,
    rect: Rect,
    pal: &Pal,
    fade_to: Color32,
    emblem: bool,
    crop: Option<BackgroundPlacement>,
    look: HeroLook,
) -> Option<HeroPic> {
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let sources = [
        (&g.art.hero, ImgSize::Full, vec2(0.5, 0.3)),
        (&g.art.banner, ImgSize::Medium, vec2(0.5, 0.5)),
        (&g.art.cover, ImgSize::Medium, vec2(0.5, 0.2)),
    ];
    // Over an ambient background the panel is translucent: fade the art itself out instead of
    // painting it over with an (also translucent) colour, which would leave a hard edge.
    let see_through = fade_to.a() < 255;
    let mut drawn = None;
    for (path, size, focus) in sources {
        if let Some(path) = path
            && let Some(tex) = images.get(path, size)
        {
            let uv = crate::model::background_uv(crop, tex.size_vec2(), rect.size(), focus);
            if see_through {
                crate::ui::widgets::paint_uv_fading(&p, rect, &tex, uv, look.see_through_fade);
            } else {
                p.add(egui::epaint::RectShape::filled(rect, 0, Color32::WHITE).with_texture(tex.id(), uv));
            }
            drawn = Some(HeroPic { tex: tex.size_vec2(), align: focus });
            break;
        }
    }
    if drawn.is_none() {
        let tint = name_tint(g.display_name(), pal.surface_alt);
        vgradient(&p, rect, mix(tint, pal.bg, 0.1), mix(tint, fade_to, 0.6));
        // No artwork at all: show the game's icon as an emblem above the title.
        if emblem
            && let Some(icon) = &g.art.icon
            && let Some(tex) = images.get(icon, ImgSize::Thumb)
        {
            let s = (rect.height() * 0.34).min(rect.width() * 0.3);
            let bounds = Rect::from_center_size(pos2(rect.center().x, rect.top() + rect.height() * 0.36), vec2(s, s));
            let r = crate::ui::widgets::contain_rect(tex.size_vec2(), bounds);
            crate::ui::widgets::soft_shadow(&p, r.shrink(r.width() * 0.08), 8, 18, 4, 110);
            paint_contain(&p, bounds, &tex, Color32::WHITE, vec2(0.5, 0.5));
        }
    }
    // The theme's darkening of the picture (`details_background_dim`).
    if let (Some(d), Some(_)) = (look.dim, &drawn) {
        p.rect_filled(rect, 0.0, Color32::from_black_alpha((d * 255.0).round() as u8));
    }
    // Darken the top a little (legibility), then fade the bottom into the panel.
    vgradient(
        &p,
        Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + rect.height() * 0.35)),
        Color32::from_black_alpha(70),
        Color32::TRANSPARENT,
    );
    let fade = Rect::from_min_max(pos2(rect.left(), rect.top() + rect.height() * look.fade_top), rect.max);
    if see_through && drawn.is_some() {
        return drawn;
    }
    vgradient(&p, fade, Color32::TRANSPARENT, fade_to);
    let base = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max);
    p.rect_filled(base, 0.0, fade_to);
    drawn
}

/// What `paint_logo_rect` / `paint_logo_placed` did.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LogoDraw {
    Drawn(Rect),
    /// Still decoding: draw nothing (no flash of the text title).
    Loading,
    /// No logo (or it failed): draw the title instead.
    Missing,
}

/// The logo letterboxed in `bounds` (the automatic layout).
fn paint_logo_rect(p: &egui::Painter, images: &mut ImageCache, g: &Game, bounds: Rect, align: egui::Vec2) -> LogoDraw {
    let Some(path) = &g.art.logo else {
        return LogoDraw::Missing;
    };
    match images.get(path, ImgSize::Medium) {
        Some(tex) => {
            let r = crate::ui::widgets::contain_rect_aligned(tex.size_vec2(), bounds, align);
            crate::ui::widgets::soft_shadow(p, r.shrink(r.height() * 0.2), 30, 40, 0, 60);
            paint_contain(p, bounds, &tex, Color32::WHITE, align);
            LogoDraw::Drawn(r)
        }
        None if images.is_failed(path, ImgSize::Medium) => LogoDraw::Missing,
        None => LogoDraw::Loading,
    }
}

/// The logo where the user placed it on the header `hero`.
fn paint_logo_placed(p: &egui::Painter, images: &mut ImageCache, g: &Game, hero: Rect, pl: LogoPlacement) -> LogoDraw {
    let Some(path) = &g.art.logo else {
        return LogoDraw::Missing;
    };
    match images.get(path, ImgSize::Medium) {
        Some(tex) => {
            // Its height as placed, narrower than the header.
            let size = crate::model::fit_size(tex.size_vec2(), vec2(hero.width() * 0.95, pl.h * hero.height()));
            let c = pos2(hero.left() + pl.cx * hero.width(), hero.top() + pl.cy * hero.height());
            let r = Rect::from_center_size(c, size);
            crate::ui::widgets::soft_shadow(p, r.shrink(r.height() * 0.2), 30, 40, 0, 60);
            paint_contain(p, r, &tex, Color32::WHITE, vec2(0.5, 0.5));
            LogoDraw::Drawn(r)
        }
        None if images.is_failed(path, ImgSize::Medium) => LogoDraw::Missing,
        None => LogoDraw::Loading,
    }
}

impl DesktopUi {
    /// The background crop to draw for `g`: the one being arranged right now, else its saved one.
    fn background_of(&self, g: &Game) -> Option<BackgroundPlacement> {
        match &self.arrange {
            Some(a) if a.id == g.id => a.live.bg,
            _ => g.edits.background_placement,
        }
    }
}

/// Big title text with a drop shadow, anchored at the bottom of `rect`.
fn title_text(p: &egui::Painter, text: &str, font: FontId, rect: Rect, pal: &Pal, halign: Align) {
    let gal = wrapped(p, text, font.clone(), pal.text, rect.width(), 2, halign);
    let x = match halign {
        Align::Center => rect.center().x, // centre-aligned galleys are laid out around x = 0
        _ => rect.left(),
    };
    let pos = pos2(x, rect.bottom() - gal.size().y);
    let shadow = wrapped(p, text, font, Color32::from_black_alpha(170), rect.width(), 2, halign);
    p.galley(pos + vec2(0.0, 2.0), shadow, Color32::from_black_alpha(170));
    p.galley(pos, gal, pal.text);
}

/// Steam Deck rating colours: green-ish / amber-ish, toned for a dark or light background.
fn deck_tint(r: DeckRating, pal: &Pal) -> Color32 {
    let light = crate::ui::widgets::luminance(pal.bg) > 0.5;
    match r {
        DeckRating::Verified if light => Color32::from_rgb(46, 128, 52),
        DeckRating::Verified => mix(Color32::from_rgb(110, 205, 95), pal.text, 0.2),
        DeckRating::Playable if light => Color32::from_rgb(160, 108, 0),
        DeckRating::Playable => mix(Color32::from_rgb(235, 190, 70), pal.text, 0.2),
        DeckRating::Unsupported => pal.dim,
    }
}

/// The mark of a game's saves (`AppState::marks_page`): its label, what is known (on
/// hover), and whether the saves are as in it (the floppy's tick).
struct SavesChip {
    label: String,
    says: String,
    ok: bool,
    /// A folder the player added may be the wrong one: no tick, and no alarm either.
    plain: bool,
    /// Clicked, it opens the same menu as the page's "Saves" button.
    menu: (crate::model::GameId, crate::saves_app::menu::SavesMenu),
}

fn saves_chip(st: &AppState, id: crate::model::GameId) -> Option<SavesChip> {
    use crate::saves_app::SaveStatus;
    use crate::sharing_app::saves::card::Marked;
    if !st.marks_page() {
        return None;
    }
    // (Newer saves on another PC come before what the backups say.)
    if let Some(m) = st.newer_mark(id) {
        return Some(SavesChip {
            label: m.label,
            says: m.says,
            ok: false,
            plain: false,
            menu: (id, st.saves_menu(id)),
        });
    }
    let newest = |when: i64| format!("Newest backup: {}.", crate::saves::store::when_in_text(when));
    let (label, says, ok) = match st.save_status(id)? {
        SaveStatus::Last { when, .. } => ("Has backups".into(), newest(when), true),
        SaveStatus::BackedUp { when, .. } => ("Backed up".into(), newest(when), true),
        SaveStatus::Changed { when, .. } => ("Saves changed since backup".into(), newest(when), false),
        SaveStatus::InBackups { when, settings: true } => ("Only settings in your backups".into(), newest(when), false),
        SaveStatus::InBackups { when, .. } => ("Saves in your backups".into(), newest(when), true),
        SaveStatus::FolderAway(line) => ("Backup folder isn't there".into(), format!("{line}."), false),
        SaveStatus::NotYet if st.needs_backup(id) => {
            ("Not backed up yet".to_string(), "This game has saves and no backup.".into(), false)
        }
        SaveStatus::Synced => {
            let m = st.sync_mark(id)?;
            let plain = m.how == Marked::Plain;
            let ok = m.how != Marked::Wants;
            return Some(SavesChip { label: m.label, says: m.says, ok, plain, menu: (id, st.saves_menu(id)) });
        }
        _ => return None,
    };
    let plain = ok && st.folders(id) != crate::saves_app::doubt::Folders::Right;
    Some(SavesChip { label, says, ok, plain, menu: (id, st.saves_menu(id)) })
}

/// Said on hover of every save mark, after what is known.
const MARK_OPENS: &str = "Click for all you can do with this game's saves.";

/// The row of small feature chips under the Play row: controller support and the Steam Deck
/// rating. Draws nothing (returns false) when the game has neither. `base` is the (opaque)
/// colour behind the chips. Clicking a chip filters the library to it.
fn feature_chips(
    ui: &mut Ui,
    g: &Game,
    saved: Option<&SavesChip>,
    pal: &Pal,
    base: Color32,
    acts: &mut Vec<Action>,
) -> bool {
    let ctl = g.controller();
    let deck = g.meta.deck;
    let proton = g.meta.protondb.as_deref().and_then(ProtonTier::parse);
    if ctl.is_none() && deck.is_none() && proton.is_none() && saved.is_none() {
        return false;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if let Some(s) = saved {
            let (icon, tint) = if s.plain {
                (Icon::Save, pal.dim)
            } else if s.ok {
                (Icon::SavedCheck, mix(pal.text, pal.dim, 0.25))
            } else {
                (Icon::Save, super::emulation_ui::tone(super::emulation_ui::catalog::ChipTone::Warn, pal))
            };
            let r = chip_with(ui, ChipIcon::Icon(icon), &s.label, tint, true);
            let (id, menu) = &s.menu;
            let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
            let clicked = egui::Popup::menu(&r).show(|ui| saves::entries(ui, menu)).and_then(|r| r.inner);
            acts.extend(clicked.and_then(|what| saves::on_page(ui, *id, &what)));
            if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r)) {
                r.on_hover_text(format!("{} {MARK_OPENS}", s.says));
            }
        }
        if let Some(c) = ctl {
            let tint = if c == ControllerSupport::None { pal.dim } else { mix(pal.text, pal.dim, 0.25) };
            let icon = ChipIcon::Gamepad(c == ControllerSupport::None, base);
            let r = chip(ui, icon, c.label(), tint);
            let from = match g.meta.controller {
                Some(s) if g.source == Source::Steam => {
                    format!("Steam says: {}", super::controller_word(s))
                }
                Some(s) => format!("The store says: {}", super::controller_word(s)),
                None => "Steam has no data for this game".into(),
            };
            let tip = if g.controller_override.is_some() {
                format!("Your setting ({from}).\nChange it in ••• → Controller support.")
            } else {
                format!("{from}.\nChange it in ••• → Controller support.")
            };
            let feature = match c {
                ControllerSupport::Full => Some(FEATURES[0]),
                ControllerSupport::Partial => Some(FEATURES[1]),
                ControllerSupport::None => None,
            };
            let r = r.on_hover_text(if feature.is_some() {
                format!("{tip}\nClick to show all games with it.")
            } else {
                tip
            });
            if let Some(f) = feature
                && r.clicked()
            {
                acts.push(filter_action(ui, Facet::Feature, f));
            }
        }
        if let Some(d) = deck {
            let (icon, label) = match d {
                DeckRating::Verified => (Icon::CheckCircle, "Deck Verified"),
                DeckRating::Playable => (Icon::InfoCircle, "Deck Playable"),
                DeckRating::Unsupported => (Icon::BlockCircle, "Deck Unsupported"),
            };
            let r = chip(ui, ChipIcon::Icon(icon), label, deck_tint(d, pal)).on_hover_text(format!(
                "{}: Valve's compatibility rating, a good hint for how well it runs on \
                     Linux.",
                d.label()
            ));
            let feature = match d {
                DeckRating::Verified => Some(FEATURES[2]),
                DeckRating::Playable => Some(FEATURES[3]),
                DeckRating::Unsupported => None,
            };
            if let Some(f) = feature
                && r.clicked()
            {
                acts.push(filter_action(ui, Facet::Feature, f));
            }
        }
        if let Some(t) = proton {
            let r = chip(ui, ChipIcon::Dot(t.colour(pal)), t.label(), t.tint(pal));
            let steam_app = (g.source == Source::Steam).then(|| g.source_id.parse::<u32>().ok()).flatten();
            let tip = format!(
                "{}\n{}",
                t.explain(),
                if steam_app.is_some() { "Click to open its ProtonDB page." } else { "Rating from ProtonDB." }
            );
            let r = r.on_hover_text(tip);
            if let Some(app) = steam_app
                && r.clicked()
            {
                acts.push(Action::OpenUrl(format!("https://www.protondb.com/app/{app}")));
            }
        }
    });
    true
}

#[derive(Clone, Copy)]
enum ChipIcon {
    /// Gamepad glyph; crossed out when true ("No controller support"). The colour is the
    /// opaque background behind the chip (for the glyph's cut-outs).
    Gamepad(bool, Color32),
    Icon(Icon),
    /// A filled dot of this colour (ProtonDB medal).
    Dot(Color32),
}

/// One small, quiet chip: tinted outline + wash, icon and label in `tint`.
fn chip(ui: &mut Ui, icon: ChipIcon, label: &str, tint: Color32) -> egui::Response {
    chip_with(ui, icon, label, tint, false)
}

/// `opens`: it has a menu, which a small arrow at its end says.
fn chip_with(ui: &mut Ui, icon: ChipIcon, label: &str, tint: Color32, opens: bool) -> egui::Response {
    let font = FontId::proportional(12.0);
    let gal = ui.painter().layout_no_wrap(label.to_owned(), font, tint);
    let h = 24.0;
    let icon_w = 15.0;
    let arrow_w = if opens { 13.0 } else { 0.0 };
    let size = vec2(9.0 + icon_w + 6.0 + gal.size().x + arrow_w + 11.0, h);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, h / 2.0, with_alpha(tint, if resp.hovered() { 40 } else { 20 }));
        // (Reached with Tab, it is seen.)
        let line = if resp.has_focus() { (1.5, 200) } else { (1.0, 48) };
        p.rect_stroke(rect, h / 2.0, egui::Stroke::new(line.0, with_alpha(tint, line.1)), egui::StrokeKind::Inside);
        if opens {
            let at = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(9.0, 9.0));
            paint_icon(p, at, Icon::ChevronDown, tint);
        }
        let ir = Rect::from_center_size(pos2(rect.left() + 9.0 + icon_w / 2.0, rect.center().y), vec2(icon_w, icon_w));
        match icon {
            ChipIcon::Gamepad(crossed, base) => {
                // The wash is ~8% tint over the background: cut the glyph's holes in that.
                let behind = mix(base, tint, 20.0 / 255.0);
                gamepad_solid(p, ir.expand(1.0), tint, behind);
                if crossed {
                    let a = ir.left_top() + vec2(1.0, 1.0);
                    let b = ir.right_bottom() - vec2(1.0, 1.0);
                    p.line_segment([a, b], egui::Stroke::new(3.2, behind));
                    p.line_segment([a, b], egui::Stroke::new(1.4, tint));
                }
            }
            ChipIcon::Icon(i) => paint_icon(p, ir.shrink(0.5), i, tint),
            ChipIcon::Dot(c) => {
                p.circle_filled(ir.center(), 5.0, c);
                p.circle_stroke(ir.center(), 5.0, egui::Stroke::new(1.0, with_alpha(Color32::BLACK, 50)));
            }
        }
        p.galley(pos2(ir.right() + 6.0, rect.center().y - gal.size().y / 2.0), gal, tint);
    }
    resp
}

/// ProtonDB's rating tiers (Metadata.protondb).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProtonTier {
    Platinum,
    Gold,
    Silver,
    Bronze,
    Borked,
    Native,
}

impl ProtonTier {
    /// "platinum", "Gold" …; None for "pending" / unknown values.
    pub fn parse(s: &str) -> Option<ProtonTier> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "platinum" => ProtonTier::Platinum,
            "gold" => ProtonTier::Gold,
            "silver" => ProtonTier::Silver,
            "bronze" => ProtonTier::Bronze,
            "borked" => ProtonTier::Borked,
            "native" => ProtonTier::Native,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            ProtonTier::Platinum => "ProtonDB Platinum",
            ProtonTier::Gold => "ProtonDB Gold",
            ProtonTier::Silver => "ProtonDB Silver",
            ProtonTier::Bronze => "ProtonDB Bronze",
            ProtonTier::Borked => "ProtonDB Borked",
            ProtonTier::Native => "Native Linux",
        }
    }

    fn explain(self) -> &'static str {
        match self {
            ProtonTier::Platinum => "Platinum: runs perfectly out of the box with Proton.",
            ProtonTier::Gold => "Gold: runs perfectly after a few tweaks.",
            ProtonTier::Silver => "Silver: runs with minor issues, generally playable.",
            ProtonTier::Bronze => "Bronze: runs, but often crashes or has issues.",
            ProtonTier::Borked => "Borked: doesn't start or isn't playable with Proton.",
            ProtonTier::Native => "Has a native Linux version.",
        }
    }

    /// The medal colour (ProtonDB's own hues, a little muted).
    pub fn colour(self, pal: &Pal) -> Color32 {
        let light = crate::ui::widgets::luminance(pal.bg) > 0.5;
        let c = match self {
            ProtonTier::Platinum => Color32::from_rgb(180, 199, 220),
            ProtonTier::Gold => Color32::from_rgb(214, 182, 72),
            ProtonTier::Silver => Color32::from_rgb(170, 170, 176),
            ProtonTier::Bronze => Color32::from_rgb(196, 128, 72),
            ProtonTier::Borked => Color32::from_rgb(214, 84, 76),
            ProtonTier::Native => Color32::from_rgb(92, 190, 150),
        };
        if light { mix(c, Color32::BLACK, 0.18) } else { c }
    }

    /// Text / outline colour: the medal colour toned towards the text so it stays quiet.
    fn tint(self, pal: &Pal) -> Color32 {
        let light = crate::ui::widgets::luminance(pal.bg) > 0.5;
        let c = self.colour(pal);
        if light { mix(c, Color32::BLACK, 0.3) } else { mix(c, pal.text, 0.25) }
    }
}

/// Who installs a game ("Steam", "Heroic" …) for the Install button's tooltip.
fn install_via(s: Source) -> &'static str {
    match s {
        Source::Epic | Source::Gog | Source::Amazon | Source::Heroic => "Heroic",
        Source::Addon => "its add-on",
        Source::Itch => "the itch app",
        s => s.display(),
    }
}

fn quick_fact(ui: &mut Ui, label: &str, value: &str, pal: &Pal) {
    quick_fact_icon(ui, label, value, None, pal);
}

/// Where a game's time to beat comes from: (short credit, the hover's words, the source's page).
fn time_to_beat_source(g: &Game, t: &crate::model::TimeToBeat) -> (String, String, Option<String>) {
    const WHAT: &str = "how long players took to finish it";
    match t.source.as_deref() {
        Some("IGDB") => ("IGDB".into(), format!("From IGDB: {WHAT}"), g.meta.igdb_url.clone()),
        Some(name) => (name.to_string(), format!("From {name}: {WHAT}"), None),
        None => ("add-on".into(), format!("From an add-on: {WHAT}"), None),
    }
}

/// The quick fact of a game's time to beat (the main story, or the nearest time known), with
/// every time and its source on hover. Nothing when it has none.
fn time_to_beat_fact(ui: &mut Ui, g: &Game, pal: &Pal) {
    let Some(t) = &g.meta.time_to_beat else { return };
    let Some(main) = t.typical() else { return };
    let r = ui.scope(|ui| quick_fact(ui, "Time to beat", &crate::model::format_time_to_beat(main), pal)).response;
    let mut tip: Vec<String> =
        t.rows().into_iter().map(|(l, s)| format!("{l}: {}", crate::model::format_time_to_beat(s))).collect();
    tip.push(time_to_beat_source(g, t).1);
    r.on_hover_text(tip.join("\n"));
}

/// A quick fact whose value may lead with a small picture (an add-on game's add-on icon).
fn quick_fact_icon(ui: &mut Ui, label: &str, value: &str, icon: Option<std::path::PathBuf>, pal: &Pal) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(label.to_uppercase()).size(10.5).color(pal.dim).extra_letter_spacing(0.8));
        match icon {
            None => {
                ui.label(RichText::new(value).size(14.5).color(pal.text));
            }
            Some(icon) => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                    crate::ui::addon_icons::paint(ui.painter(), r, &icon, 255);
                    ui.label(RichText::new(value).size(14.5).color(pal.text));
                });
            }
        }
    });
}

/// Filter by a clicked value (Ctrl / Shift: add to the current filter).
fn filter_action(ui: &Ui, f: Facet, v: &str) -> Action {
    let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
    Action::FilterBy(FilterValue::Facet(f, v.to_string()), add)
}

/// One stats value: plain text, or values that filter the library when clicked.
enum Val {
    Text(String),
    /// More about the value above it.
    Dim(String),
    Links(Vec<(String, FilterValue)>),
    /// A value with its source as a dim suffix ("· IGDB", "· yours") and in full on hover;
    /// clicking opens the source's page when there is one.
    Sourced {
        text: String,
        source: String,
        from: String,
        url: Option<String>,
    },
}

fn facet_links(f: Facet, g: &Game) -> Vec<(String, FilterValue)> {
    let mut v = vec![];
    f.for_each(g, |s| {
        if !s.is_empty() && !v.iter().any(|(x, _): &(String, FilterValue)| x == s) {
            v.push((s.to_string(), FilterValue::Facet(f, s.to_string())));
        }
    });
    v
}

/// Under Play of an emulated game Lodestar can't start yet (no emulator for its console, the
/// chosen one gone or not allowed to run): the reason on one line and "Set up emulation…",
/// as Edit → Installation has, instead of a Play that only fails when pressed. True when
/// "Set up emulation…" was clicked.
fn emulator_hint(ui: &mut Ui, g: &Game, pal: &Pal) -> bool {
    if g.emu.is_none() || g.missing.is_some() {
        return false;
    }
    let Some(why) = crate::emulation::registry::missing_reason(g) else { return false };
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
        paint_icon(ui.painter(), rect, Icon::InfoCircle, pal.dim);
        // The reason gets what the link leaves; a long one ends in "…" with all of it on hover.
        let w = (ui.available_width() - 150.0).max(80.0);
        ui.scope(|ui| {
            ui.set_max_width(w);
            ui.add(egui::Label::new(RichText::new(&why).size(12.5).color(pal.dim)).truncate()).on_hover_text(&why);
        });
        ui.add(egui::Button::new(RichText::new("Set up emulation…").size(12.5).color(pal.accent)).frame(false))
            .on_hover_text("Settings → Emulation: find or add an emulator")
            .clicked()
    })
    .inner
}

/// Label/value rows for whatever the game has. Genres, developers, the platform … are links:
/// clicking one filters the library to it.
fn stats_grid(ui: &mut Ui, g: &Game, pal: &Pal, id: &str, acts: &mut Vec<Action>) {
    let mut rows: Vec<(&str, Val)> = vec![
        ("Play time", Val::Text(format_playtime(g.total_secs()))),
        ("Last played", Val::Text(format_last_played(g.last_played_anywhere()))),
    ];
    if let Some(each) = g.hours_of_each() {
        rows.insert(1, ("", Val::Dim(each)));
    }
    // Lodestar counts its own launches: "0" next to hours played through Steam says nothing.
    if g.total_count() > 0 {
        rows.push(("Play count", Val::Text(g.total_count().to_string())));
    }
    if let Some(c) = g.completion() {
        rows.push((
            "Status",
            Val::Links(vec![(c.label().into(), FilterValue::Facet(Facet::Completion, c.label().into()))]),
        ));
    }
    if let Some(s) = g.edits.user_score {
        rows.push(("Your score", Val::Text(format!("{s} / 100"))));
    }
    rows.push(("Source", Val::Links(vec![(source_label(g), FilterValue::Source(SrcKey::of(g)))])));
    let facet_rows = [
        ("Platform", Facet::Platform),
        ("Developer", Facet::Developer),
        ("Publisher", Facet::Publisher),
        ("Released", Facet::Year),
        ("Genres", Facet::Genre),
    ];
    for (label, f) in facet_rows {
        let mut links = facet_links(f, g);
        if links.is_empty() {
            continue;
        }
        let label = if f == Facet::Platform {
            // The same name and label as the Console fact above the description: "Console
            // PlayStation 2" there and "Platform Sony PlayStation 2" here read as two things.
            for (text, _) in &mut links {
                *text = super::facets::platform_display(text);
            }
            if g.emu.is_some() { "Console" } else { label }
        } else {
            label
        };
        rows.push((label, Val::Links(links)));
    }
    // The user's features, else the modes IGDB lists (edits are applied to meta).
    if !g.meta.features.is_empty() {
        rows.push((
            "Features",
            Val::Links(
                g.meta.features.iter().map(|s| (s.clone(), FilterValue::Facet(Facet::Feature, s.clone()))).collect(),
            ),
        ));
    }
    if !g.meta.themes.is_empty() {
        rows.push(("Themes", Val::Text(g.meta.themes.join(", "))));
    }
    // A store's own tags (an add-on's), apart from the user's Tags below.
    if !g.meta.tags.is_empty() {
        rows.push(("Store tags", Val::Text(g.meta.tags.join(", "))));
    }
    for (label, v, own, what) in [
        ("Critic score", g.meta.critic_score, g.edits.critic_score.is_some(), "the average of critics' reviews"),
        (
            "Community score",
            g.meta.community_score,
            g.edits.community_score.is_some(),
            "the average of IGDB users' ratings",
        ),
    ] {
        if let Some(s) = v {
            let (source, from, url) = if own {
                ("yours", "Set by you (Edit game details)".to_string(), None)
            } else {
                ("IGDB", format!("From IGDB: {what}"), g.meta.igdb_url.clone())
            };
            rows.push((label, Val::Sourced { text: format!("{s} / 100"), source: source.into(), from, url }));
        }
    }
    // How long it takes to finish, with where the times come from (IGDB or an add-on).
    if let Some(t) = &g.meta.time_to_beat {
        let (source, from, url) = time_to_beat_source(g, t);
        for (label, secs) in t.rows() {
            let text = crate::model::format_time_to_beat(secs);
            rows.push((label, Val::Sourced { text, source: source.clone(), from: from.clone(), url: url.clone() }));
        }
    }
    if !g.tags.is_empty() {
        rows.push(("Tags", Val::Links(g.tags.iter().map(|t| (t.clone(), FilterValue::Tag(t.clone()))).collect())));
    }
    // The user's age rating, else the one the game's store gave (an add-on's).
    let age_rating = g.edits.age_rating.clone().or_else(|| g.meta.age_rating.clone());
    for (label, v) in [
        ("Series", &g.meta.series),
        ("Age rating", &age_rating),
        ("Region", &g.edits.region),
        ("Version", &g.edits.version),
    ] {
        if let Some(v) = v.as_deref().filter(|v| !v.trim().is_empty()) {
            rows.push((label, Val::Text(v.to_string())));
        }
    }
    rows.push(("Installed", Val::Text(if g.installed { "Yes" } else { "No" }.into())));
    if let Some(s) = g.size_bytes.filter(|s| *s > 0) {
        rows.push(("Install size", Val::Text(format_size(s))));
    }
    // Label / value rows laid out one by one (not egui::Grid): a value that wraps onto several
    // lines makes its own row taller instead of running into the next one.
    // The label column fits the longest label shown, so none wraps ("Community score").
    let label_w = rows
        .iter()
        .map(|(k, _)| {
            ui.fonts_mut(|f| f.layout_no_wrap(k.to_string(), egui::FontId::proportional(13.0), pal.dim).size().x)
        })
        .fold(80.0_f32, f32::max)
        .ceil();
    let _ = id;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 7.0;
        for (k, v) in rows {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.allocate_ui_with_layout(vec2(label_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_width(label_w);
                    ui.label(RichText::new(k).size(13.0).color(pal.dim));
                });
                let value_w = ui.available_width().max(60.0);
                ui.allocate_ui_with_layout(vec2(value_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_max_width(value_w);
                    match v {
                        Val::Dim(t) => {
                            ui.add(egui::Label::new(RichText::new(t).size(12.0).color(pal.dim)).wrap());
                        }
                        Val::Text(t) => {
                            ui.add(
                                egui::Label::new(RichText::new(t).size(13.0).color(pal.text))
                                    .wrap_mode(egui::TextWrapMode::Wrap),
                            );
                        }
                        Val::Sourced { text, source, from, url } => {
                            let hint = match &url {
                                Some(u) => format!("{from}\nClick to open its page ({u})"),
                                None => from,
                            };
                            // Where the score comes from is on the page, not only on hover.
                            let mut job = egui::text::LayoutJob::default();
                            let fmt = |color| egui::TextFormat {
                                font_id: FontId::proportional(13.0),
                                color,
                                ..Default::default()
                            };
                            job.append(&text, 0.0, fmt(pal.text));
                            job.append(&format!("  · {source}"), 0.0, fmt(pal.dim));
                            let mut r = ui.add(egui::Label::new(job).sense(Sense::click()));
                            if url.is_some() && r.hovered() {
                                let y = r.rect.bottom() - 1.0;
                                ui.painter().hline(
                                    r.rect.x_range(),
                                    y,
                                    egui::Stroke::new(1.0, with_alpha(pal.text, 160)),
                                );
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            r = r.on_hover_text(hint);
                            if let (true, Some(u)) = (r.clicked(), url) {
                                acts.push(Action::OpenUrl(u));
                            }
                        }
                        Val::Links(links) => {
                            // Text height, not a button's (set before the row is laid out): the
                            // values line up with their label.
                            ui.spacing_mut().interact_size.y = 0.0;
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                                let n = links.len();
                                for (i, (text, fv)) in links.into_iter().enumerate() {
                                    if value_link(ui, &text, pal).clicked() {
                                        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                                        acts.push(Action::FilterBy(fv, add));
                                    }
                                    if i + 1 < n {
                                        ui.label(RichText::new(", ").size(13.0).color(pal.dim));
                                    }
                                }
                            });
                        }
                    }
                });
            });
        }
    });
}

/// A detail value that filters the library when clicked (underlined on hover).
fn value_link(ui: &mut Ui, text: &str, pal: &Pal) -> egui::Response {
    // One value never breaks inside itself: whole values move to the next line, so the row is
    // measured right (a value split mid-label ran into the next row).
    let r = ui.add(
        egui::Label::new(RichText::new(text).size(13.0).color(pal.text))
            .wrap_mode(egui::TextWrapMode::Truncate)
            .sense(Sense::click()),
    );
    if r.hovered() {
        let y = r.rect.bottom() - 1.0;
        ui.painter().hline(r.rect.x_range(), y, egui::Stroke::new(1.0, with_alpha(pal.text, 160)));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.on_hover_text("Show the games with this (Ctrl+click: add to the filter)")
}

/// Links as one compact row of small chips (at most six, then "+N" with the rest).
fn link_chips(ui: &mut Ui, g: &Game, pal: &Pal, acts: &mut Vec<Action>) {
    let links = g.links();
    if links.is_empty() {
        return;
    }
    const MAX: usize = 6;
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let tint = mix(pal.text, pal.dim, 0.35);
        for l in links.iter().take(MAX) {
            if chip(ui, ChipIcon::Icon(Icon::Link), &l.name, tint).on_hover_text(&l.url).clicked() {
                acts.push(Action::OpenUrl(l.url.clone()));
            }
        }
        if links.len() > MAX {
            let rest = &links[MAX..];
            let more = small_chip(ui, &format!("+{}", rest.len()), tint);
            egui::Popup::menu(&more).show(|ui| {
                for l in rest {
                    if ui.button(&l.name).on_hover_text(&l.url).clicked() {
                        acts.push(Action::OpenUrl(l.url.clone()));
                    }
                }
            });
        }
    });
}

/// A chip with just a short label ("+3").
fn small_chip(ui: &mut Ui, label: &str, tint: Color32) -> egui::Response {
    let gal = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(12.0), tint);
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 20.0, h), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, h / 2.0, with_alpha(tint, if resp.hovered() { 40 } else { 20 }));
    p.rect_stroke(rect, h / 2.0, egui::Stroke::new(1.0, with_alpha(tint, 48)), egui::StrokeKind::Inside);
    p.galley(rect.center() - gal.size() / 2.0, gal, tint);
    resp
}

fn source_label(g: &Game) -> String {
    match g.source {
        Source::Steam => format!("Steam  ·  {}", g.source_id),
        _ => g.source_name().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(50 * 1024 * 1024 * 1024), "50.0 GB");
        assert_eq!(format_size(150 * 1024 * 1024 * 1024), "150 GB");
    }

    #[test]
    fn a_label_with_a_pc_in_it_leaves_the_icons_in_their_row() {
        // (The room is what three icons leave in the side panel.)
        assert_eq!(pc_width(191.0, 131.0, 213.0), 203.0, "Copy from Desktop: even on both sides");
        assert_eq!(pc_width(228.0, 168.0, 213.0), 213.0, "Desktop isn't connected: not one pixel over");
        assert_eq!(pc_width(260.0, 200.0, 213.0), 240.0, "a longer name: the label stays whole");
        assert_eq!(pc_width(210.0, 131.0, 700.0), 210.0, "as wide as Play where there is room");
    }

    const NAME: &str = "Hollow Pines";

    /// The Details view at `width` × 800 with the game `NAME` (in the DB, so edits save) selected.
    struct Page {
        st: AppState,
        ui: DesktopUi,
        width: f32,
        id: crate::model::GameId,
        dir: tempfile::TempDir,
    }

    impl Page {
        fn new(width: f32) -> Page {
            let dir = tempfile::tempdir().unwrap();
            let mut st = AppState::for_test(dir.path());
            st.db.merge_scan(&[crate::model::ScannedGame::new(Source::Steam, "1", NAME)], &[Source::Steam]).unwrap();
            st.library = crate::library::Library::new(st.db.load_all().unwrap());
            st.config.desktop.view = crate::config::DesktopView::Details;
            let id = st.library.games[0].id;
            let mut page = Page { st, ui: DesktopUi::new(), width, id, dir };
            // The first frame restores the last session's selection (none here).
            page.frame(vec![]);
            page.ui.selected = Some(id);
            page
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(self.width, 800.0))),
                events,
                ..Default::default()
            };
            let ctx = self.st.ctx().clone();
            let mut out = ctx.run_ui(input, |eui| {
                // As the app does every frame: pictures decoded in the background show up.
                self.st.images.begin_frame();
                self.ui.show(eui, &mut self.st)
            });
            out.textures_delta.clear();
            out
        }

        /// The game's name in title-sized text (the hero's; the games list's rows are far
        /// smaller), once the page has settled: the strongest alpha of each.
        fn titles(&mut self) -> Vec<u8> {
            fn visit(s: &egui::Shape, found: &mut Vec<u8>) {
                match s {
                    egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, found)),
                    egui::Shape::Text(t)
                        if t.galley.text() == NAME
                            && t.galley.job.sections.iter().any(|s| s.format.font_id.size > 20.0) =>
                    {
                        let rows = t.galley.rows.iter().flat_map(|r| &r.row.visuals.mesh.vertices);
                        found.push(rows.map(|v| v.color.a()).max().unwrap_or(0));
                    }
                    _ => {}
                }
            }
            self.frame(vec![]);
            let out = self.frame(vec![]);
            let mut found = vec![];
            out.shapes.iter().for_each(|c| visit(&c.shape, &mut found));
            found
        }

        /// Where the text `label` (a button's) is drawn, once the page has settled.
        fn find(&mut self, label: &str) -> Option<egui::Pos2> {
            fn visit(s: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match s {
                    egui::Shape::Vec(v) => v.iter().find_map(|s| visit(s, label)),
                    egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.rect.center().to_vec2()),
                    _ => None,
                }
            }
            self.frame(vec![]);
            self.frame(vec![]).shapes.iter().find_map(|c| visit(&c.shape, label))
        }

        /// Click the button labelled `label`.
        fn press(&mut self, label: &str) {
            let pos = self.find(label).unwrap_or_else(|| panic!("no {label} button"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn edits(&self) -> &crate::model::UserEdits {
            &self.st.library.get(self.id).unwrap().edits
        }

        /// Give the game a logo picture; returns its path.
        fn give_logo(&mut self) -> std::path::PathBuf {
            let logo = self.dir.path().join("logo.png");
            image::RgbaImage::from_pixel(300, 100, image::Rgba([240, 240, 240, 255])).save(&logo).unwrap();
            let art = crate::model::Art { logo: Some(logo.clone()), ..Default::default() };
            self.st.db.set_user_art(self.id, &art).unwrap();
            self.st.library = crate::library::Library::new(self.st.db.load_all().unwrap());
            logo
        }

        /// The picture at `logo` is drawn, once it has decoded and the page has settled.
        fn logo_shown(&mut self, logo: &std::path::Path) -> bool {
            let start = std::time::Instant::now();
            let tex = loop {
                self.frame(vec![]);
                if let Some(t) = self.st.images.get(logo, ImgSize::Medium) {
                    break t;
                }
                assert!(start.elapsed().as_secs() < 20, "the logo never decoded");
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            fn visit(s: &egui::Shape, id: egui::TextureId) -> bool {
                match s {
                    egui::Shape::Vec(v) => v.iter().any(|s| visit(s, id)),
                    s => s.texture_id() == id,
                }
            }
            self.frame(vec![]);
            self.frame(vec![]).shapes.iter().any(|c| visit(&c.shape, tex.id()))
        }

        /// Frames until the text `label` shows (pictures decode in the background).
        fn wait_for(&mut self, label: &str) {
            let start = std::time::Instant::now();
            while self.find(label).is_none() {
                assert!(start.elapsed().as_secs() < 20, "{label} never showed");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        fn arrange(&mut self) {
            self.ui.arrange = Some(Arrange::new(self.st.library.get(self.id).unwrap()));
        }

        /// Arrange's frame around the logo is there, once the page has settled.
        fn logo_frame(&mut self) -> bool {
            self.frame(vec![]);
            self.frame(vec![]);
            self.st.ctx().read_response(egui::Id::NULL.with(("ls_arrange_logo", self.id))).is_some()
        }
    }

    /// Settings → Appearance → Game page → Neither (or the old switch off): the hero shows no
    /// name (wide and narrow pages).
    #[test]
    fn page_logo_setting_hides_the_name() {
        for width in [1400.0, 760.0] {
            let mut page = Page::new(width);
            assert!(!page.titles().is_empty(), "{width}");
            page.st.config.desktop.show_page_logo = false;
            assert!(page.titles().is_empty(), "{width}");
            page.st.config.desktop.show_page_logo = true;
            assert!(!page.titles().is_empty(), "{width}");
            page.st.config.desktop.set_page_title(crate::config::TitleShown::Neither);
            assert!(page.titles().is_empty(), "{width}");
        }
    }

    /// Settings → Appearance → Details panel: the Grid and List views' panel shows the name of
    /// a game without a logo unless Logo only or Neither is chosen; the game page keeps its own.
    #[test]
    fn panel_title_setting() {
        use crate::config::{DesktopView, TitleShown};
        for view in [DesktopView::Grid, DesktopView::List] {
            let mut page = Page::new(1400.0);
            page.st.config.desktop.view = view;
            assert!(!page.titles().is_empty(), "{view:?}");
            for t in [TitleShown::LogoOnly, TitleShown::Neither] {
                page.st.config.desktop.panel_title = t;
                assert!(page.titles().is_empty(), "{view:?} {t:?}");
            }
            page.st.config.desktop.view = DesktopView::Details;
            assert!(!page.titles().is_empty(), "{view:?}");
        }
    }

    /// A game with a logo: Neither hides it on the page and in the Grid and List views' panel,
    /// Logo only and the logo or name show it; the page's Arrange has no logo to hide under
    /// Neither.
    #[test]
    fn neither_hides_a_games_logo() {
        use crate::config::{DesktopView, TitleShown};
        let mut page = Page::new(1400.0);
        let logo = page.give_logo();
        for view in [DesktopView::Details, DesktopView::Grid, DesktopView::List] {
            page.st.config.desktop.view = view;
            for t in TitleShown::ALL {
                if view == DesktopView::Details {
                    page.st.config.desktop.set_page_title(t);
                } else {
                    page.st.config.desktop.panel_title = t;
                }
                assert_eq!(page.logo_shown(&logo), t != TitleShown::Neither, "{view:?} {t:?}");
            }
        }
        page.st.config.desktop.view = DesktopView::Details;
        page.st.config.desktop.set_page_title(TitleShown::Neither);
        page.arrange();
        assert!(!page.logo_frame());
        assert!(page.find("Reset background").is_some() && page.find("Hide logo").is_none());
        page.st.config.desktop.set_page_title(TitleShown::LogoOnly);
        page.wait_for("Hide logo");
        assert!(page.logo_frame());
    }

    /// Logo only: a game without a logo shows no name, and Arrange has no name to hide; a game
    /// with one shows it, and Arrange still offers Hide logo.
    #[test]
    fn page_logo_only_never_shows_the_name() {
        for width in [1400.0, 760.0] {
            let mut page = Page::new(width);
            page.st.config.desktop.set_page_title(crate::config::TitleShown::LogoOnly);
            assert!(page.titles().is_empty(), "{width}");
            page.arrange();
            assert!(page.find("Reset background").is_some(), "{width}");
            assert!(page.find("Hide name").is_none() && page.find("Show name").is_none(), "{width}");
            page.press("Done");
        }
        let mut page = Page::new(1400.0);
        page.st.config.desktop.set_page_title(crate::config::TitleShown::LogoOnly);
        page.give_logo();
        page.arrange();
        page.wait_for("Hide logo");
        assert!(page.logo_frame());
        assert!(page.titles().is_empty());
    }

    /// Arrange → Hide name: saved at once, faint while arranging, gone after Done; Show name
    /// brings it back.
    #[test]
    fn arrange_hides_one_games_name() {
        for width in [1400.0, 760.0] {
            let mut page = Page::new(width);
            page.arrange();
            page.press("Hide name");
            assert!(page.edits().logo_hidden, "{width}");
            let faint = page.titles();
            assert!(!faint.is_empty() && faint.iter().all(|&a| a < 100), "{width}: {faint:?}");
            page.press("Show name");
            assert!(!page.edits().logo_hidden, "{width}");
            assert!(page.titles().iter().any(|&a| a > 200), "{width}");
            page.press("Hide name");
            page.press("Done");
            assert!(page.ui.arrange.is_none(), "{width}");
            assert!(page.titles().is_empty(), "{width}");
            assert!(page.edits().logo_hidden, "{width}");
        }
    }

    /// With the setting off, Arrange has nothing to hide or reset, and keeps the game's own
    /// choice for when the setting is turned on again.
    #[test]
    fn arrange_keeps_the_games_choice_while_the_setting_is_off() {
        let mut page = Page::new(1400.0);
        let e = crate::model::UserEdits { logo_hidden: true, ..page.edits().clone() };
        page.st.set_edits(page.id, e);
        page.st.config.desktop.show_page_logo = false;
        page.arrange();
        assert!(page.titles().is_empty());
        assert!(page.find("Show name").is_none() && page.find("Reset logo").is_none());
        page.press("Done");
        assert!(page.ui.arrange.is_none());
        assert!(page.edits().logo_hidden);
        page.st.config.desktop.show_page_logo = true;
        assert!(page.titles().is_empty());
    }

    /// A hidden logo keeps no frame or handle in Arrange, and Reset logo shows it again.
    #[test]
    fn reset_logo_brings_a_hidden_logo_back() {
        let mut page = Page::new(1400.0);
        page.give_logo();
        page.arrange();
        page.wait_for("Hide logo");
        assert!(page.logo_frame());
        page.press("Hide logo");
        assert!(page.edits().logo_hidden);
        assert!(!page.logo_frame());
        page.press("Reset logo");
        assert!(!page.edits().logo_hidden && page.edits().logo_placement.is_none());
        assert!(page.logo_frame() && page.find("Hide logo").is_some());
    }

    /// A hidden logo starts loading only when Arrange starts: the bar still goes to the corner
    /// away from it once it shows.
    #[test]
    fn arrange_bar_keeps_clear_of_a_hidden_logo() {
        let mut page = Page::new(1400.0);
        page.give_logo();
        let high = crate::model::LogoPlacement { cx: 0.7, cy: 0.2, h: 0.3 };
        let e = crate::model::UserEdits { logo_hidden: true, logo_placement: Some(high), ..page.edits().clone() };
        page.st.set_edits(page.id, e);
        assert!(page.titles().is_empty());
        page.arrange();
        page.wait_for("Show logo");
        // The hero is about 320 px tall under the 40 px top bar: the bar sits at its bottom.
        assert!(page.find("Done").unwrap().y > 200.0);
    }

    /// The Grid and List views' panel honours the game's own Hide logo (or name), set on the
    /// game page or in the panel, while the setting shows one.
    #[test]
    fn panel_honours_a_games_hidden_logo() {
        use crate::config::{DesktopView, TitleShown};
        for view in [DesktopView::Grid, DesktopView::List] {
            let mut page = Page::new(1400.0);
            page.st.config.desktop.view = view;
            assert!(!page.titles().is_empty(), "{view:?}");
            let e = crate::model::UserEdits { logo_hidden: true, ..page.edits().clone() };
            page.st.set_edits(page.id, e);
            assert!(page.titles().is_empty(), "{view:?}");
            let logo = page.give_logo();
            assert!(!page.logo_shown(&logo), "{view:?}");
            for t in [TitleShown::LogoOrName, TitleShown::LogoOnly] {
                page.st.config.desktop.panel_title = t;
                assert!(!page.logo_shown(&logo), "{view:?} {t:?}");
            }
            let e = crate::model::UserEdits { logo_hidden: false, ..page.edits().clone() };
            page.st.set_edits(page.id, e);
            assert!(page.logo_shown(&logo), "{view:?}");
        }
    }

    /// The panel's Arrange bar stays inside the hero, in a narrow window too (the panel gives
    /// way down to 220 pt there): it wraps rather than run over the games or off the window.
    #[test]
    fn panel_arrange_bar_stays_inside_the_hero() {
        use crate::config::DesktopView;
        for (width, view) in [(600.0, DesktopView::Grid), (600.0, DesktopView::List), (1400.0, DesktopView::Grid)] {
            let mut page = Page::new(width);
            page.st.config.desktop.view = view;
            page.give_logo();
            page.arrange();
            page.wait_for("Hide logo");
            assert!(page.find("Reset background").is_some(), "{width} {view:?}");
            let ctx = page.st.ctx().clone();
            let hero = ctx.read_response(egui::Id::NULL.with(("ls_arrange_bg", page.id))).expect("the hero").rect;
            let bar = ctx.memory(|m| m.area_rect(egui::Id::NULL.with(("ls_arrange_bar", page.id)))).expect("the bar");
            if width < 1000.0 {
                assert!(hero.width() < 240.0, "the narrowest panel: {hero:?}");
            }
            assert!(hero.contains_rect(bar), "{width} {view:?}: {bar:?} outside {hero:?}");
        }
    }

    /// The panel's Arrange offers Hide name / Hide logo (never Reset logo or a logo frame: the
    /// panel lays its logo out itself); a hide made there shows on the game page too.
    #[test]
    fn panel_arrange_hides_the_logo_for_the_page_too() {
        use crate::config::{DesktopView, TitleShown};
        for view in [DesktopView::Grid, DesktopView::List] {
            let mut page = Page::new(1400.0);
            page.st.config.desktop.view = view;
            page.arrange();
            page.press("Hide name");
            assert!(page.edits().logo_hidden, "{view:?}");
            let faint = page.titles();
            assert!(!faint.is_empty() && faint.iter().all(|&a| a < 100), "{view:?}: {faint:?}");
            page.press("Show name");
            assert!(!page.edits().logo_hidden, "{view:?}");
            page.press("Done");

            let logo = page.give_logo();
            page.arrange();
            page.wait_for("Hide logo");
            assert!(!page.logo_frame() && page.find("Reset logo").is_none(), "{view:?}");
            page.press("Hide logo");
            assert!(page.edits().logo_hidden, "{view:?}");
            assert!(page.find("Show logo").is_some(), "{view:?}");
            page.press("Done");
            assert!(page.ui.arrange.is_none(), "{view:?}");
            assert!(!page.logo_shown(&logo), "{view:?}");
            page.st.config.desktop.view = DesktopView::Details;
            assert!(!page.logo_shown(&logo), "{view:?}");
            assert!(page.titles().is_empty(), "{view:?}");

            // Logo only, a game without a logo: no name to hide.
            page.st.config.desktop.view = view;
            page.st.config.desktop.panel_title = TitleShown::LogoOnly;
            page.st.db.set_user_art(page.id, &crate::model::Art::default()).unwrap();
            page.st.library = crate::library::Library::new(page.st.db.load_all().unwrap());
            page.arrange();
            assert!(page.find("Reset background").is_some(), "{view:?}");
            assert!(page.find("Show name").is_none() && page.find("Hide name").is_none(), "{view:?}");
        }
    }
}

#[cfg(test)]
mod hero_look_tests {
    use super::HeroLook;
    use crate::theme::DesktopStyle;

    #[test]
    fn hero_look_defaults_and_theme_values() {
        let d = HeroLook::of(&DesktopStyle::default());
        assert_eq!(d, HeroLook { dim: None, fade_top: 0.35, see_through_fade: 0.55 });
        let t = HeroLook::of(&DesktopStyle {
            details_background_dim: Some(0.6),
            details_background_fade: Some(0.8),
            ..Default::default()
        });
        assert_eq!(t.dim, Some(0.6));
        assert!((t.fade_top - 0.2).abs() < 1e-5 && (t.see_through_fade - 0.8).abs() < 1e-5);
    }
}
