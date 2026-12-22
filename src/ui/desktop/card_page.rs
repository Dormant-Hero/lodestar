//! The gamer card page (menu → Gamer card): the card, its style and name, saving or copying
//! it, the games by tier and the rarest awards. Shown in place of the games like Statistics;
//! Esc or "Back to games" closes it. Opening it starts the card (`ui::gamer_card::open`).

use super::add::{Pick, PickKind};
use super::{DesktopUi, Pal};
use crate::achievements::card::{Card, Grade, STYLE_GAME, STYLE_PICTURE, Tier};
use crate::app::AppState;
use crate::images::ImgSize;
use crate::model::GameId;
use crate::ui::gamer_card::{self as gc, paint};
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};

/// The page's own state.
#[derive(Default)]
pub(crate) struct CardPage {
    /// The card's picture being taken.
    shot: Option<gc::Shot>,
    /// Save (false) or Copy (true) was clicked, and how many frames it has waited: the picture
    /// is taken once the whole card is in view (scrolled there first), so nothing else is in it.
    want_shot: Option<(bool, u8)>,
    /// The last save / copy / picture answer.
    message: Option<String>,
    pick: Option<Pick>,
    /// The name being typed (saved as it changes).
    name: Option<String>,
    /// "Look and icons" is open.
    choosing: bool,
}

/// Something clicked on the page (applied after drawing).
enum Click {
    Close,
    Save,
    Copy,
    Style(String),
    Icons(String),
    Game(Option<GameId>),
    ChoosePicture,
    Open(GameId),
}

impl DesktopUi {
    pub(super) fn open_card_page(&mut self, st: &mut AppState) {
        self.stats = None;
        self.backups = None;
        self.card = Some(CardPage::default());
        gc::open(st);
    }

    /// The page with "Look and icons" open.
    pub(super) fn open_card_looks(&mut self, st: &mut AppState) {
        self.open_card_page(st);
        if let Some(p) = &mut self.card {
            p.choosing = true;
        }
    }

    pub(super) fn card_page(&mut self, ui: &mut Ui, st: &mut AppState) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        // Switched off meanwhile: back to the games.
        if !gc::shown(&st.config.gamer_card, &st.config.achievements) {
            self.card = None;
            return;
        }
        let card = gc::card(st);
        let model = gc::model(st);
        let icons = gc::icons::resolve(st);
        let Some(page) = self.card.as_mut() else { return };
        // A picture being taken or chosen.
        if let Some(shot) = &page.shot
            && let Some(img) = shot.poll()
        {
            page.message = Some(gc::finish_shot(&ctx, st, shot, img));
            page.shot = None;
        }
        if let Some(pick) = &page.pick
            && let Some(paths) = pick.poll()
        {
            page.pick = None;
            if let Some(p) = paths.first() {
                page.message = gc::set_picture(st, p).err();
            }
        }
        let mut click: Option<Click> = None;
        let fonts = paint::Fonts { regular: egui::FontFamily::Proportional, bold: self.fonts.bold.clone() };
        egui::ScrollArea::vertical().id_salt("ls_card_scroll").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 18)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Gamer card").family(self.fonts.bold.clone()).size(24.0).strong().color(pal.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Back to games").size(13.5)))
                            .on_hover_text("Esc")
                            .clicked()
                        {
                            click = Some(Click::Close);
                        }
                    });
                });
                ui.add_space(10.0);
                let w = ui.available_width().min(980.0);
                let (rect, _) = ui.allocate_exact_size(vec2(w, w / paint::ASPECT), Sense::hover());
                if let Some(m) = &model {
                    paint_card(ui, st, rect, m, card.as_deref(), &fonts, &icons);
                }
                if let Some((copy, waited)) = page.want_shot {
                    match shot_step(ui.clip_rect(), rect, waited) {
                        ShotStep::Take => {
                            page.shot = Some(gc::Shot::take(&ctx, rect, copy));
                            page.want_shot = None;
                        }
                        ShotStep::TooTall => {
                            page.want_shot = None;
                            page.message = Some("Make the window taller to take a picture of the whole card".into());
                        }
                        ShotStep::GiveUp => {
                            page.want_shot = None;
                            page.message = Some("Scroll the whole card into view, then try again".into());
                        }
                        ShotStep::Scroll => {
                            // At once, not animated: an animation can take longer than the frames we wait.
                            ui.scroll_to_rect_animation(
                                rect,
                                Some(egui::Align::TOP),
                                egui::style::ScrollAnimation::none(),
                            );
                            page.want_shot = Some((copy, waited + 1));
                            ctx.request_repaint();
                        }
                    }
                }
                ui.add_space(12.0);
                controls(ui, st, &pal, page, &mut click);
                if page.choosing {
                    ui.add_space(12.0);
                    // As wide as the card.
                    ui.scope(|ui| {
                        ui.set_max_width(w);
                        choosers(ui, st, &pal, &fonts, page.pick.is_some(), card.as_deref(), &mut click);
                    });
                }
                if let Some(c) = &card {
                    ui.add_space(18.0);
                    lists(ui, st, &pal, &self.fonts.bold, c, w, &icons, &mut click);
                }
                ui.add_space(14.0);
                let a = &st.config.achievements;
                if a.retroachievements && a.ra_ready() && !a.library_counts {
                    ui.label(
                        RichText::new(
                            "RetroAchievements games show here once \"Show counts in the library\" is on \
                             (Settings → Achievements); until then only those whose page you opened.",
                        )
                        .size(12.5)
                        .color(pal.text),
                    );
                }
                ui.label(RichText::new(EXPLAIN).size(12.5).color(pal.dim));
                ui.label(RichText::new(grade_lines()).size(12.5).color(pal.dim));
            });
        });
        match click {
            Some(Click::Close) => self.card = None,
            Some(Click::Save) | Some(Click::Copy) => {
                if let Some(p) = self.card.as_mut() {
                    p.want_shot = Some((matches!(click, Some(Click::Copy)), 0));
                    p.message = None;
                }
            }
            Some(Click::Style(s)) => {
                st.config.gamer_card.style = s;
                st.save_config();
            }
            Some(Click::Icons(v)) => {
                st.config.gamer_card.icons = v;
                st.save_config();
            }
            Some(Click::Game(g)) => {
                st.config.gamer_card.game = g;
                st.config.gamer_card.style = STYLE_GAME.into();
                st.save_config();
            }
            // A double click asks once.
            Some(Click::ChoosePicture) => {
                if let Some(p) = self.card.as_mut().filter(|p| p.pick.is_none()) {
                    p.pick = Some(Pick::start(&ctx, PickKind::Image, "Choose a picture for your card", None));
                }
            }
            Some(Click::Open(id)) => {
                self.card = None;
                if !self.view.iter().any(|&i| st.library.games[i].id == id) {
                    self.bring_into_view(st, id);
                }
                self.push(super::Action::Select(id));
                self.scroll_to_sel = true;
            }
            None => {}
        }
    }
}

/// How the numbers work, under the page.
const EXPLAIN: &str = "Every achievement you earn gives points, rarer ones more (an achievement whose rarity isn't known \
     yet counts as Uncommon). Points raise your level, without end. A game's tier is the share of its points you \
     hold; Grandmaster takes every achievement. Lodestar asks Steam and RetroAchievements how rare each achievement \
     is now and then; nothing about you is sent.";

/// "Common: 10 points (40 % or more of players)", one line per grade.
fn grade_lines() -> String {
    Grade::ALL
        .iter()
        .map(|g| format!("{}: {} points ({})", g.label(), g.points(), g.range()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The card itself, over its style's art.
fn paint_card(
    ui: &Ui,
    st: &mut AppState,
    rect: Rect,
    m: &gc::Model,
    card: Option<&Card>,
    fonts: &paint::Fonts,
    icons: &gc::icons::IconSet,
) {
    let ctx = ui.ctx().clone();
    let style = gc::style(&st.config.gamer_card.style);
    let back = match style.art {
        Some(_) => gc::art(&ctx, style, false).map(|t| paint::Backdrop::Texture(t.id(), full_uv())),
        None => gc::picture_path(st, card.and_then(Card::best_game))
            .and_then(|p| st.images.get(&p, ImgSize::Full))
            .map(|t| {
                let [w, h] = t.size();
                paint::Backdrop::Texture(t.id(), paint::cover_uv(w as f32, h as f32))
            }),
    }
    .unwrap_or(paint::Backdrop::Plain);
    let frame = gc::art(&ctx, style, true).map(|t| t.id());
    paint::paint(ui.painter(), rect, m, &style.palette, &back, frame, fonts, icons);
}

fn full_uv() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// The name, "Look and icons", save and copy.
fn controls(ui: &mut Ui, st: &mut AppState, pal: &Pal, page: &mut CardPage, click: &mut Option<Click>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(RichText::new("Name").color(pal.dim));
        let auto = gc::automatic_name(&st.config.achievements.ra_username);
        let name = page.name.get_or_insert_with(|| st.config.gamer_card.name.clone());
        let r = ui.add(egui::TextEdit::singleline(name).hint_text(auto).desired_width(180.0).char_limit(40));
        if r.changed() {
            st.config.gamer_card.name = name.trim().to_string();
            st.save_config();
        }
        ui.add_space(12.0);
        if ui.selectable_label(page.choosing, "Look and icons").clicked() {
            page.choosing = !page.choosing;
        }
        ui.add_space(12.0);
        let busy = page.shot.is_some();
        if ui
            .add_enabled(!busy, egui::Button::new("Save picture"))
            .on_hover_text("As a PNG in Pictures → Lodestar")
            .clicked()
        {
            *click = Some(Click::Save);
        }
        if ui.add_enabled(!busy, egui::Button::new("Copy picture")).clicked() {
            *click = Some(Click::Copy);
        }
    });
    if let Some(m) = &page.message {
        ui.add_space(4.0);
        ui.label(RichText::new(m).size(12.5).color(pal.dim));
    }
}

/// "Look and icons": the looks (and which game or picture they show), then the icon sets.
fn choosers(
    ui: &mut Ui,
    st: &mut AppState,
    pal: &Pal,
    fonts: &paint::Fonts,
    picking: bool,
    card: Option<&Card>,
    click: &mut Option<Click>,
) {
    let cur = gc::style(&st.config.gamer_card.style).id;
    ui.label(RichText::new("Look").strong().color(pal.text));
    ui.add_space(4.0);
    if let Some(id) = super::card_choices::looks(ui, st, pal, fonts, card) {
        if id == STYLE_PICTURE && !gc::has_picture(st) {
            *click = Some(Click::ChoosePicture);
        } else if id != cur {
            *click = Some(Click::Style(id.to_string()));
        }
    }
    if cur == STYLE_GAME {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Game").color(pal.dim));
            game_choice(ui, st, card, click);
        });
    }
    if cur == STYLE_PICTURE {
        ui.add_space(6.0);
        if ui.add_enabled(!picking, egui::Button::new("Choose picture…")).clicked() {
            *click = Some(Click::ChoosePicture);
        }
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Icons").strong().color(pal.text));
        ui.add_space(8.0);
        if ui.button("Open icon folder").on_hover_text("Make your own set from pictures").clicked() {
            gc::icons::open_folder(st);
        }
    });
    ui.add_space(4.0);
    if let Some(v) = super::card_choices::icon_sets(ui, st, pal, fonts) {
        *click = Some(Click::Icons(v));
    }
}

/// Whose art the "Your game" look shows.
fn game_choice(ui: &mut Ui, st: &AppState, card: Option<&Card>, click: &mut Option<Click>) {
    let chosen = st.config.gamer_card.game.filter(|id| st.library.get(*id).is_some());
    let label = chosen.map_or_else(|| "Your best game".to_string(), |id| crate::ui::game_name(st, id));
    egui::ComboBox::from_id_salt("ls_card_game").selected_text(label).width(220.0).show_ui(ui, |ui| {
        if ui.selectable_label(chosen.is_none(), "Your best game").clicked() {
            *click = Some(Click::Game(None));
        }
        for g in card.map(|c| c.games.as_slice()).unwrap_or_default() {
            if ui.selectable_label(chosen == Some(g.id), crate::ui::game_name(st, g.id)).clicked() {
                *click = Some(Click::Game(Some(g.id)));
            }
        }
    });
}

/// "Your games" by tier and "Rarest awards", side by side.
#[allow(clippy::too_many_arguments)]
fn lists(
    ui: &mut Ui,
    st: &mut AppState,
    pal: &Pal,
    bold: &egui::FontFamily,
    c: &Card,
    w: f32,
    icons: &gc::icons::IconSet,
    click: &mut Option<Click>,
) {
    if c.games.is_empty() {
        ui.label(
            RichText::new(
                "No achievements on your card yet. Play a Steam game, or an emulated game with RetroAchievements set up \
                 in Settings → Achievements, and your card fills in.",
            )
            .color(pal.dim),
        );
        return;
    }
    let col = (w - 24.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(col);
            ui.label(RichText::new("Your games").family(bold.clone()).size(16.0).color(pal.text));
            ui.add_space(6.0);
            for g in c.games.iter().take(60) {
                let (rect, r) = ui.allocate_exact_size(vec2(col, 40.0), Sense::click());
                let p = ui.painter();
                if r.hovered() {
                    p.rect_filled(rect, 6.0, pal.hover);
                }
                paint::tier_badge(p, icons, pos2(rect.left() + 20.0, rect.center().y), 12.0, g.tier, pal.bg, 1.0);
                let name = crate::ui::game_name(st, g.id);
                let x = rect.left() + 42.0;
                let right = format!("{} of {} · {} points", g.earned, g.total, paint::grouped(g.points));
                let rg = p.layout_no_wrap(right, egui::FontId::proportional(12.5), pal.dim);
                let nw = (rect.right() - x - rg.size().x - 16.0).max(20.0);
                let ng =
                    crate::theme::render::draw::layout_line(p, &name, egui::FontId::proportional(14.0), pal.text, nw);
                p.galley(pos2(x, rect.top() + 4.0), ng, pal.text);
                p.galley(pos2(rect.right() - 6.0 - rg.size().x, rect.top() + 6.0), rg, pal.dim);
                let bar =
                    Rect::from_min_max(pos2(x, rect.bottom() - 11.0), pos2(rect.right() - 6.0, rect.bottom() - 7.0));
                p.rect_filled(bar, 2.0, crate::ui::widgets::with_alpha(pal.text, 30));
                let f = (g.points as f32 / g.possible.max(1) as f32).clamp(0.0, 1.0);
                let mut fill = bar;
                fill.set_width(bar.width() * f);
                p.rect_filled(fill, 2.0, paint::tier_colour(g.tier));
                let r = r.on_hover_text(format!("{} · {}", g.tier.label(), tier_hint(g.tier)));
                if r.clicked() {
                    *click = Some(Click::Open(g.id));
                }
            }
            if c.games.len() > 60 {
                ui.label(RichText::new(format!("and {} more", c.games.len() - 60)).size(12.5).color(pal.dim));
            }
        });
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.set_width(col);
            ui.label(RichText::new("Rarest awards").family(bold.clone()).size(16.0).color(pal.text));
            ui.add_space(6.0);
            for (id, s) in &c.rarest {
                let (rect, _) = ui.allocate_exact_size(vec2(col, 40.0), Sense::hover());
                let p = ui.painter();
                let icon = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(32.0, 32.0));
                let tex = s.icon.as_ref().and_then(|i| st.images.get(std::path::Path::new(i), ImgSize::Icon));
                let grade = Grade::of(s.rarity).unwrap_or(Grade::Uncommon);
                match tex {
                    Some(t) => {
                        p.image(t.id(), icon, full_uv(), Color32::WHITE);
                    }
                    None => paint::rarity_mark(p, icons, icon.center(), 14.0, grade, 1.0),
                }
                let x = rect.left() + 44.0;
                let pct = s.rarity.map(gc::percent).unwrap_or_default();
                let rg = p.layout_no_wrap(pct, egui::FontId::proportional(13.0), paint::grade_colour(grade));
                let nw = (rect.right() - x - rg.size().x - 16.0).max(20.0);
                let ng =
                    crate::theme::render::draw::layout_line(p, &s.name, egui::FontId::proportional(14.0), pal.text, nw);
                p.galley(pos2(x, rect.top() + 3.0), ng, pal.text);
                let gg = crate::theme::render::draw::layout_line(
                    p,
                    &crate::ui::game_name(st, *id),
                    egui::FontId::proportional(12.0),
                    pal.dim,
                    nw,
                );
                p.galley(pos2(x, rect.top() + 21.0), gg, pal.dim);
                p.galley(pos2(rect.right() - 6.0 - rg.size().x, rect.top() + 10.0), rg, paint::grade_colour(grade));
            }
            if c.rarest.is_empty() {
                ui.label(RichText::new("Rarity shows once Lodestar knows it.").size(12.5).color(pal.dim));
            }
        });
    });
}

fn tier_hint(t: Tier) -> &'static str {
    t.needs()
}

/// What a Save or Copy does this frame, the card at `rect` in the page's `view`.
#[derive(Debug, PartialEq)]
enum ShotStep {
    /// The whole card is in view: take the picture.
    Take,
    /// The card is taller than the view: it can never be all in view.
    TooTall,
    /// Scroll the card into view and look again next frame.
    Scroll,
    /// Still not in view after many frames (something else keeps moving it).
    GiveUp,
}

/// Frames to wait for the card to come into view before giving up.
const SHOT_FRAMES: u8 = 30;

fn shot_step(view: egui::Rect, rect: egui::Rect, waited: u8) -> ShotStep {
    let view = view.expand(1.0);
    if view.contains_rect(rect) {
        ShotStep::Take
    } else if rect.height() > view.height() {
        ShotStep::TooTall
    } else if waited >= SHOT_FRAMES {
        ShotStep::GiveUp
    } else {
        ShotStep::Scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    #[test]
    fn a_save_scrolls_until_the_card_is_in_view_and_says_taller_only_when_it_cant_fit() {
        let view = Rect::from_min_max(pos2(0.0, 100.0), pos2(1000.0, 700.0));
        let card = |top: f32, h: f32| Rect::from_min_size(pos2(10.0, top), egui::vec2(980.0, h));
        assert_eq!(shot_step(view, card(120.0, 523.0), 0), ShotStep::Take);
        // Exactly fitting, give or take rounding.
        assert_eq!(shot_step(view, card(99.6, 600.6), 0), ShotStep::Take);
        // Scrolled away: scroll, even after a few frames (a long way back takes no longer).
        assert_eq!(shot_step(view, card(-900.0, 523.0), 0), ShotStep::Scroll);
        assert_eq!(shot_step(view, card(-900.0, 523.0), 12), ShotStep::Scroll);
        assert_eq!(shot_step(view, card(-900.0, 523.0), SHOT_FRAMES), ShotStep::GiveUp);
        // Taller than the view: never in view, so say so at once.
        assert_eq!(shot_step(view, card(120.0, 640.0), 0), ShotStep::TooTall);
    }
}
