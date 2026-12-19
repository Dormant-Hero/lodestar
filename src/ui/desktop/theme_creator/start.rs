//! The creator's start: a new theme from a template, one of your themes, or a shared .zip.

use super::super::Pal;
use super::super::dialogs::{Buttons, button_row, hint_text, primary_button};
use super::files::Template;
use super::{CreatorDlg, Done, PickFor};
use crate::app::AppState;
use crate::theme::catalog::installed;
use crate::theme::{Palette, ThemeInfo, builtin};
use crate::ui::widgets::{Icon, icon_button, with_alpha};
use egui::{RichText, Ui, vec2};

#[derive(Default)]
pub struct Start {
    pub template: Option<Template>,
    pub name: String,
    pub author: String,
    /// Re-read the list of themes.
    pub refresh: bool,
    palettes: Vec<(String, Palette, String)>,
    /// The user themes' palettes, as the theme worker last read them (asked for when the list
    /// is read).
    user_palettes: std::collections::HashMap<String, Palette>,
    /// Themes were asked to read for the cards (`AppState::request_look`).
    pub(super) reading: bool,
    /// Live pictures of the templates.
    thumbs: super::preview::Thumbs,
    /// The theme (key) whose "Delete?" question is showing.
    confirm_delete: Option<String>,
}

impl Start {
    /// The palette user theme `key`'s card shows: Lodestar's default until the theme is read.
    pub(super) fn user_palette(&self, key: &str) -> Palette {
        self.user_palettes.get(key).cloned().unwrap_or_default()
    }

    /// How many cards have their live picture.
    #[cfg(test)]
    pub(super) fn pictures(&self) -> usize {
        self.thumbs.themes().len()
    }
}

fn user_themes(st: &AppState) -> Vec<ThemeInfo> {
    st.themes.list().iter().filter(|i| i.dir.is_some() && i.meta.controller_mode).cloned().collect()
}

pub fn show(ui: &mut Ui, st: &mut AppState, d: &mut CreatorDlg, pal: &Pal, fam: &egui::FontFamily) {
    if std::mem::take(&mut d.start.refresh) || d.start.palettes.is_empty() {
        st.themes.refresh();
        d.start.palettes =
            builtin::all().into_iter().map(|(k, f)| (k.to_string(), f.palette, f.theme.description)).collect();
        // Read on the theme worker; until each lands, its card keeps what it showed.
        for u in user_themes(st) {
            st.request_look(&u.key);
            d.start.reading = true;
        }
    }
    // Each theme read gives its card its colours, and its live picture the first time. A read
    // dropped before it landed (controller mode's theme menu reads its own) is asked again.
    for u in user_themes(st) {
        if let Some(t) = st.take_look(&u.key) {
            d.start.user_palettes.insert(u.key, t.file.palette.clone());
            if let Some(dir) = &u.dir {
                d.start.thumbs.ensure(&dir.display().to_string(), || Some((t.file.clone(), t.folder().cloned())));
            }
        } else if !d.start.user_palettes.contains_key(&u.key) && !st.looking(&u.key) {
            st.request_look(&u.key);
            d.start.reading = true;
        }
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Theme creator").family(fam.clone()).size(22.0).strong().color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new("Close").min_size(vec2(80.0, 30.0))).clicked() {
                d.close = true;
            }
        });
    });
    // The templates' live pictures: load each theme once, register its fonts.
    for (k, _, _) in &d.start.palettes {
        d.start.thumbs.ensure(k, || builtin::all().into_iter().find(|(b, _)| b == k).map(|(_, f)| (f, None)));
    }
    {
        let mut all = vec![st.desktop_theme.clone(), st.controller_theme.clone()];
        all.extend(d.start.thumbs.themes());
        let refs: Vec<&crate::theme::Theme> = all.iter().map(|t| t.as_ref()).collect();
        st.fonts.ensure(ui.ctx(), &refs);
    }
    hint_text(
        ui,
        "Make your own look for controller mode. Start from any theme — Lodestar's own are never changed: you work on a copy.",
        pal,
    );
    if let Some(b) = &d.banner {
        ui.label(RichText::new(&b.text).size(12.5).color(if b.error { pal.danger } else { pal.accent }));
    }
    ui.add_space(10.0);
    let users = user_themes(st);
    let ctx = ui.ctx().clone();
    ui.horizontal_top(|ui| {
        let left_w = (ui.available_width() * 0.62).max(420.0);
        ui.allocate_ui_with_layout(
            vec2(left_w, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(left_w);
                ui.label(RichText::new("New theme").size(15.0).strong().color(pal.text));
                hint_text(ui, "Pick a theme to start from.", pal);
                ui.add_space(6.0);
                let card_w = 190.0;
                let cols = ((left_w / (card_w + 10.0)).floor() as usize).max(1);
                egui::ScrollArea::vertical()
                    .id_salt("ls_creator_templates")
                    .max_height(ui.available_height() - 140.0)
                    .show(ui, |ui| {
                        egui::Grid::new("ls_creator_template_grid").spacing([10.0, 10.0]).show(ui, |ui| {
                            let mut i = 0;
                            let mut cards: Vec<(Template, String, Palette, String)> = d
                                .start
                                .palettes
                                .iter()
                                .map(|(k, p, desc)| (Template::Builtin(k.clone()), k.clone(), p.clone(), desc.clone()))
                                .collect();
                            for u in &users {
                                if let Some(dir) = &u.dir {
                                    let pal_u = d.start.user_palette(&u.key);
                                    cards.push((
                                        Template::Folder(dir.clone()),
                                        u.meta.name.clone(),
                                        pal_u,
                                        format!("Yours · {}", u.meta.description),
                                    ));
                                }
                            }
                            for (tpl, name, p, desc) in cards {
                                let selected = d.start.template.as_ref() == Some(&tpl);
                                let frame = egui::Frame::new()
                                    .fill(if selected { pal.sel_bg } else { pal.surface_alt })
                                    .stroke(egui::Stroke::new(
                                        if selected { 2.0 } else { 1.0 },
                                        if selected { pal.accent } else { pal.border },
                                    ))
                                    .corner_radius(8)
                                    .inner_margin(8);
                                let r = frame
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width(card_w - 16.0);
                                            let tid = match &tpl {
                                                Template::Builtin(k) => k.clone(),
                                                Template::Folder(dir) => dir.display().to_string(),
                                            };
                                            let w = card_w - 16.0;
                                            let (r, _) =
                                                ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0), egui::Sense::hover());
                                            ui.painter().rect_filled(r, 4.0, p.background.to_egui());
                                            d.start.thumbs.draw(ui, st, &tid, r);
                                            ui.add(
                                                egui::Label::new(RichText::new(&name).strong().color(pal.text))
                                                    .truncate(),
                                            );
                                            let mut job = egui::text::LayoutJob::simple(
                                                desc.clone(),
                                                egui::FontId::proportional(11.5),
                                                pal.dim,
                                                card_w - 16.0,
                                            );
                                            job.wrap.max_rows = 2;
                                            job.wrap.overflow_character = Some('…');
                                            ui.allocate_ui_with_layout(
                                                vec2(card_w - 16.0, 30.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_min_height(30.0);
                                                    ui.add(egui::Label::new(job));
                                                },
                                            );
                                        });
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if r.clicked() {
                                    if d.start.name.trim().is_empty() || d.start.name.starts_with("My ") {
                                        let taken: Vec<&str> = users.iter().map(|u| u.meta.name.as_str()).collect();
                                        d.start.name = new_theme_name(&name, &taken);
                                    }
                                    d.start.template = Some(tpl);
                                }
                                i += 1;
                                if i % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Name").color(pal.dim));
                    ui.add(egui::TextEdit::singleline(&mut d.start.name).hint_text("My theme").desired_width(200.0));
                    ui.label(RichText::new("Your name").color(pal.dim));
                    ui.add(egui::TextEdit::singleline(&mut d.start.author).hint_text("optional").desired_width(140.0));
                    let busy = d.jobs.iter().any(|j| j.label.starts_with("Making"));
                    let can = d.start.template.is_some() && !d.start.name.trim().is_empty() && !busy;
                    if primary_button(ui, "Create", pal, can).clicked()
                        && let Some(tpl) = d.start.template.clone()
                    {
                        let (dir, name, author) =
                            (st.themes.themes_dir().to_path_buf(), d.start.name.clone(), d.start.author.clone());
                        d.spawn(&ctx, "Making the theme…", move || {
                            Done::Created(
                                super::files::create(&dir, &tpl, &name, &author).map_err(|e| format!("{e:#}")),
                            )
                        });
                    }
                });
            },
        );
        ui.separator();
        ui.vertical(|ui| {
            ui.label(RichText::new("Your themes").size(15.0).strong().color(pal.text));
            if users.is_empty() {
                hint_text(ui, "Themes you make or add show here.", pal);
            }
            let mut open = None;
            let mut delete = None;
            egui::ScrollArea::vertical().id_salt("ls_creator_yours").max_height(ui.available_height() - 80.0).show(
                ui,
                |ui| {
                    for u in &users {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(&u.meta.name).color(pal.text)).truncate());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let imported =
                                    u.dir.as_ref().is_some_and(|d| d.join("playnite-options.toml").is_file());
                                if imported {
                                    if ui
                                        .button("Edit a copy")
                                        .on_hover_text("Its Playnite options would undo changes to the original")
                                        .clicked()
                                        && let Some(dir) = &u.dir
                                    {
                                        d.start.template = Some(Template::Folder(dir.clone()));
                                        d.start.name = format!("{} (mine)", u.meta.name);
                                    }
                                } else if ui.button("Edit").clicked() {
                                    open = Some(u.key.clone());
                                }
                                if icon_button(ui, Icon::Trash, false, 24.0, "Delete this theme").clicked() {
                                    d.start.confirm_delete = Some(u.key.clone());
                                }
                            });
                        });
                        if d.start.confirm_delete.as_deref() == Some(u.key.as_str()) {
                            let body = delete_warning(st, &u.key);
                            match confirm_delete(ui, pal, &u.meta.name, &body) {
                                Some(true) => delete = Some((u.key.clone(), u.meta.name.clone())),
                                Some(false) => d.start.confirm_delete = None,
                                None => {}
                            }
                        }
                    }
                },
            );
            ui.add_space(8.0);
            if ui.button("Add a theme .zip…").on_hover_text("A Lodestar theme someone shared").clicked() {
                d.pick(&ctx, PickFor::ImportZip, "Choose a Lodestar theme .zip");
            }
            if let Some(k) = open {
                d.open_key(st, &k);
            }
            if let Some((key, name)) = delete {
                d.start.confirm_delete = None;
                delete_theme(d, &ctx, st, key, name);
            }
        });
    });
}

/// What deleting theme `key` does, said under its "Delete …?" question.
fn delete_warning(st: &AppState, key: &str) -> String {
    let mut body = "Its folder is deleted from Lodestar's themes folder. This can't be undone.".to_string();
    if st.uses_theme(key) {
        body.push_str(" It's in use, so Lodestar switches back to its own theme.");
    }
    body
}

/// The inline "Delete …?" question under a theme in "Your themes": Some(true) when Delete was
/// clicked, Some(false) for Cancel, None while it waits.
fn confirm_delete(ui: &mut Ui, pal: &Pal, name: &str, body: &str) -> Option<bool> {
    let mut answer = None;
    egui::Frame::new()
        .fill(with_alpha(pal.danger, 18))
        .stroke(egui::Stroke::new(1.0, with_alpha(pal.danger, 70)))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Delete “{name}”?")).strong().color(pal.text));
            hint_text(ui, body, pal);
            let f = button_row(ui, pal, Buttons::primary("Delete", true).danger().cancel("Cancel"), |_| {});
            if f.primary {
                answer = Some(true);
            } else if f.cancel {
                answer = Some(false);
            }
        });
    answer
}

/// Delete one of the user's themes on a helper thread. A theme in use is swapped for Lodestar's
/// own first, so nothing is left pointing at a folder that's gone.
fn delete_theme(d: &mut CreatorDlg, ctx: &egui::Context, st: &mut AppState, key: String, name: String) {
    st.leave_theme(&key);
    let themes_dir = st.themes.themes_dir().to_path_buf();
    d.spawn(ctx, "Deleting the theme…", move || {
        Done::Deleted(name, installed::remove(&themes_dir, &key).map_err(|e| format!("{e:#}")))
    });
}

/// The suggested name for a new theme started from `template`: "My Northline", and for a theme
/// that is already someone's ("My Northline"), the next free "My Northline 2", "My Northline 3" …
/// instead of piling up "My My …".
pub(super) fn new_theme_name(template: &str, taken: &[&str]) -> String {
    let base = if template.starts_with("My ") { template.to_string() } else { format!("My {template}") };
    if !taken.contains(&base.as_str()) {
        return base;
    }
    let stem = match base.rsplit_once(' ') {
        Some((stem, n)) if n.parse::<u32>().is_ok() => stem.to_string(),
        _ => base.clone(),
    };
    (2..).map(|n| format!("{stem} {n}")).find(|c| !taken.contains(&c.as_str())).unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::delete_warning;
    use crate::app::AppState;

    /// Deleting a theme saved in other case warns that it is in use.
    #[test]
    fn the_delete_warning_knows_a_theme_saved_in_other_case_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        crate::ui::theme_options::imported_with_options(&mut st, "Opts");
        assert!(!delete_warning(&st, "Opts").contains("in use"));
        st.config.controller.theme = "OPTS".into();
        assert!(delete_warning(&st, "Opts").contains("It's in use"));
    }
}
