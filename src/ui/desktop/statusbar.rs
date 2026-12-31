//! Bottom status bar: counts, scan / metadata activity, controllers, running game.

use super::{Action, DesktopUi};
use crate::app::AppState;
use crate::ui::widgets::{Icon, lazy_spinner, paint_icon, truncated};
use egui::{Align, Color32, FontId, Layout, RichText, Sense, Ui, vec2};

/// A shortened collection name keeps at least this much (a letter or two and the "…").
const MIN_NAME_W: f32 = 30.0;
/// Room kept for the artwork download's progress: its bar, its text (cut to at least 120 px)
/// and its button.
const BULK_W: f32 = 300.0;
/// A copy from another PC takes at most this much, with a long name.
const COPY_W: f32 = 260.0;

impl DesktopUi {
    /// "6 of 195 games in Weekend · 2 installed": the collection is named, as it has no chip
    /// and the sidebar may be hidden.
    pub(super) fn count_text(&self, n: usize) -> String {
        let (head, name, tail) = self.count_parts(n);
        format!("{head}{name}{tail}")
    }

    /// The count text around the collection's name, which is the only part that can be long:
    /// ("6 of 195 games in ", "Weekend", " · 2 installed"), or an empty name outside one.
    fn count_parts(&self, n: usize) -> (String, &str, String) {
        let total = self.counts.all;
        let games = if n == total || self.lib_sel == super::LibSel::Hidden {
            format!("{n} game{}", if n == 1 { "" } else { "s" })
        } else {
            format!("{n} of {total} games")
        };
        let (head, name) = match self.collection_name() {
            Some(c) => (format!("{games} in "), c),
            None => (games, ""),
        };
        (head, name, format!(" · {} installed", self.view_installed))
    }

    /// The count text, its collection name shortened so that `keep` px stay free for the items
    /// after it. The whole text shows on hover when the name is shortened.
    fn count_label(&self, ui: &mut Ui, n: usize, keep: f32) {
        let (head, name, tail) = self.count_parts(n);
        let (font, color) = (FontId::proportional(12.0), self.pal.dim);
        let p = ui.painter();
        let head = p.layout_no_wrap(head, font.clone(), color);
        let tail = p.layout_no_wrap(tail, font.clone(), color);
        let room = ui.available_width() - keep - head.size().x - tail.size().x;
        let name = truncated(p, name, font, color, room.max(MIN_NAME_W));
        let size = vec2(head.size().x + name.size().x + tail.size().x, head.size().y);
        let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
        let mut at = r.min;
        let elided = name.elided;
        for g in [head, name, tail] {
            let w = g.size().x;
            ui.painter().galley(at, g, color);
            at.x += w;
        }
        if elided {
            resp.on_hover_text(self.count_text(n));
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui, st: &mut AppState, view: &[usize]) {
        let pal = self.pal;
        ui.set_height(20.0);
        ui.horizontal_centered(|ui| {
            // The right-hand items first, so that the count text is shortened to the room they
            // leave instead of running under them.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // A game's name in them takes at most this much of the bar.
                let cap = ui.available_width() * 0.4;
                if let Some(id) = crate::ui::launching::running(st) {
                    let status = crate::ui::launching::status(st, id);
                    let (stop, stop_tip) = if status.is_some() {
                        ("Cancel", "Stop waiting for it")
                    } else {
                        ("Stop", "Ask the game to quit")
                    };
                    if ui
                        .add(egui::Button::new(RichText::new(stop).size(12.0)).small())
                        .on_hover_text(stop_tip)
                        .clicked()
                    {
                        self.push(Action::Stop(id));
                    }
                    // Pause game, once turned on in Settings → Controller. A paused game keeps its
                    // Resume even if the switch was turned off meanwhile.
                    let paused = crate::ui::launching::is_paused(st, id);
                    if paused || crate::ui::launching::pause_offered(st, id) {
                        let (label, tip) = if paused {
                            ("Resume", "The game continues where it stopped.".to_string())
                        } else {
                            (
                                "Pause",
                                format!(
                                    "Freeze the game until you resume it. {}",
                                    crate::ui::controller::settings::PAUSE_GAME_WARNING
                                ),
                            )
                        };
                        if ui
                            .add(egui::Button::new(RichText::new(label).size(12.0)).small())
                            .on_hover_text(tip)
                            .clicked()
                        {
                            self.push(Action::Pause(id, !paused));
                        }
                    }
                    if let Some(text) = status {
                        if let Some(c) = crate::ui::launching::offers_client(st, id) {
                            let asks = crate::ui::launching::client_asks(st, id);
                            let label = RichText::new(format!("Show {}", c.name())).size(12.0);
                            let label = if asks { label.color(pal.accent).strong() } else { label };
                            if ui.add(egui::Button::new(label).small()).on_hover_text(c.tip()).clicked() {
                                self.push(Action::ShowClient(id));
                            }
                        }
                        // Right to left: the text, its progress, then its spinner on the left.
                        capped_label(ui, &text, pal.text, cap);
                        if let Some(f) = crate::ui::launching::progress(st, id) {
                            ui.add(egui::ProgressBar::new(f).desired_width(64.0).desired_height(6.0).fill(pal.accent));
                        }
                        lazy_spinner(ui, 12.0, pal.accent);
                    } else {
                        let name = st.library.get(id).map(|g| g.display_name()).unwrap_or("game");
                        let (text, dot) = if paused {
                            (format!("Paused {name}"), pal.dim)
                        } else {
                            (format!("Playing {name}"), pal.accent)
                        };
                        capped_label(ui, &text, pal.text, cap);
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, dot);
                    }
                    // Another game left paused (the bar shows only the newest): resume it here.
                    for other in crate::ui::launching::paused_others(st, id) {
                        let name = crate::ui::game_name(st, other);
                        let short: String = if name.chars().count() > 24 {
                            name.chars().take(23).chain(['…']).collect()
                        } else {
                            name.clone()
                        };
                        if ui
                            .add(egui::Button::new(RichText::new(format!("Resume {short}")).size(12.0)).small())
                            .on_hover_text(format!("{name} is paused. It continues where it stopped."))
                            .clicked()
                        {
                            self.push(Action::Pause(other, false));
                        }
                    }
                    ui.add_space(8.0);
                }
                let pads = st.input.gamepads();
                if !pads.is_empty() {
                    let label = if pads.len() == 1 { pads[0].clone() } else { format!("{} controllers", pads.len()) };
                    let resp = ui.label(RichText::new(label).size(12.0).color(pal.dim));
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::hover());
                    paint_icon(ui.painter(), r, Icon::Gamepad, pal.dim);
                    if pads.len() > 1 {
                        resp.on_hover_text(pads.join("\n"));
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let gap = ui.spacing().item_spacing.x;
                    let text_w = |ui: &Ui, text: &str| {
                        ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.0), pal.dim).size().x
                    };
                    let selected = (self.multi.len() > 1).then(|| format!("· {} selected", self.multi.len()));
                    let mut busy: Vec<(String, Color32)> = Vec::new();
                    if st.scan.running {
                        busy.push(("Scanning library…".into(), pal.accent));
                    }
                    let pending = st.metadata.pending();
                    if pending > 0 {
                        busy.push((format!("Fetching metadata ({pending})"), pal.dim));
                    }
                    if let Some(job) = self.dlg.theme_job.as_ref().and_then(|t| t.job.as_ref()) {
                        busy.push((job.label.clone(), pal.dim));
                    }
                    let copying = st.copying_now().map(|(name, part, pc)| (format!("Copying {name}, {part} %"), pc));
                    let mut keep = selected.as_deref().map_or(0.0, |t| gap + text_w(ui, t));
                    keep += busy.iter().map(|(t, _)| 12.0 + text_w(ui, t) + 2.0 * gap).sum::<f32>();
                    if let Some((text, _)) = &copying {
                        keep += text_w(ui, text).min(COPY_W) + 2.0 * gap;
                    }
                    if st.art_state.bulk.is_some() {
                        keep += BULK_W;
                    }
                    self.count_label(ui, view.len(), keep);
                    if let Some(text) = selected {
                        let r = ui.label(RichText::new(text).size(12.0).strong().color(pal.text));
                        r.on_hover_text("Ctrl+click / Shift+click to change, Esc to clear");
                    }
                    for (text, spinner) in busy {
                        lazy_spinner(ui, 12.0, spinner);
                        ui.label(RichText::new(text).size(12.0).color(pal.dim));
                    }
                    if let Some((text, pc)) = copying {
                        let text = truncated(ui.painter(), &text, FontId::proportional(12.0), pal.dim, COPY_W);
                        // (Laid out like the count beside it, not as a button: it is on the same line, and the bar
                        // doesn't grow when a copy begins.)
                        let (rect, r) = ui.allocate_exact_size(text.size(), Sense::click());
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.text()));
                        if r.has_focus() {
                            let ring = ui.visuals().selection.stroke;
                            ui.painter().rect_stroke(rect.expand(2.0), 4.0, ring, egui::StrokeKind::Outside);
                        }
                        ui.painter().galley(rect.min, text, pal.dim);
                        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.on_hover_text("Shows all copies, to pause or stop them").clicked() {
                            self.push(Action::GamesOn(pc));
                        }
                    }
                    self.bulk_status(ui, st);
                });
            });
        });
    }
}

/// A label cut to `max_w` with "…", its whole text on hover when cut.
fn capped_label(ui: &mut Ui, text: &str, color: Color32, max_w: f32) {
    let g = truncated(ui.painter(), text, FontId::proportional(12.0), color, max_w);
    let elided = g.elided;
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, color);
    if elided {
        resp.on_hover_text(text);
    }
}
