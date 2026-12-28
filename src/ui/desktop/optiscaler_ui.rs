//! A game's OptiScaler dialog (right-click → OptiScaler…, or Launch options → OptiScaler…). Off:
//! the warning the player must accept (and, for a game with anti-cheat, a second, stronger
//! one), where it goes, the few settings and what FSR 4 still needs; Continue downloads and
//! unpacks it (nothing in the game's folder yet) and lists every file that will be added or
//! replaced; only "Turn on" writes. On: what is in place, the settings, and Turn off.
//! Also the question before a launch whose OptiScaler files changed.

use super::dialogs::{Buttons, body_height, footer, hint_text, modal, modal_esc_only, mono_box, title};
use super::emulation_ui::group_title;
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::model::GameId;
use crate::optiscaler::{self as os, Choices, Settings, Upscaler, fetch, prereq};
use crate::optiscaler_app::{Answer, Busy};
use egui::{Color32, RichText, Ui, vec2};
use std::path::Path;
use std::sync::atomic::Ordering;

use crate::optiscaler::{ACCEPT, WARNING, WHAT};

pub(crate) struct OptiDlg {
    pub id: GameId,
    name: String,
    settings: Settings,
    accepted: bool,
    /// The anti-cheat "turn it on anyway" box.
    anti_cheat_ok: bool,
    /// What FSR 4 needs, checked when the dialog opens.
    fsr4: prereq::Fsr4,
    /// Testing hook: accept the warning at once (screenshots of the filled-in dialog).
    pub debug_accept: bool,
    /// The link to OptiScaler's own page was clicked.
    open_source: bool,
    /// For a game Steam starts: the launch options to paste into Steam, worked out once per
    /// state (true = worked out while OptiScaler was in place).
    steam_paste: Option<(bool, Option<String>)>,
}

impl OptiDlg {
    pub fn open(st: &mut AppState, id: GameId) -> Option<OptiDlg> {
        let g = st.library.get(id)?;
        let name = g.display_name().to_string();
        let fsr4 = fsr4_checks(g);
        st.opti_survey(id);
        Some(OptiDlg {
            id,
            name,
            settings: st.opti_settings(id),
            accepted: false,
            anti_cheat_ok: false,
            fsr4,
            debug_accept: false,
            open_source: false,
            steam_paste: None,
        })
    }
}

/// What FSR 4 needs for this game, from its resolved launch and the detected GPUs.
pub(crate) fn fsr4_checks(g: &crate::model::Game) -> prereq::Fsr4 {
    let env = crate::game_options::launch_env();
    let r = crate::launch::resolve(g).ok();
    let steam = r
        .as_ref()
        .is_some_and(|r| r.steam_string.is_some() || matches!(r.kind, crate::launch::ResolvedKind::Steam { .. }));
    let state = r.as_ref().and_then(|r| {
        r.options.iter().find(|(id, _, _)| *id == crate::game_options::OptionId::Fsr4Upgrade).map(|(_, _, s)| s.clone())
    });
    prereq::Fsr4 {
        gpu: prereq::gpu(env.caps.rendering_gpu(false), &env.caps.gpus),
        mesa: prereq::mesa(prereq::mesa_version()),
        proton: prereq::proton(steam, state.as_ref()),
    }
}

#[derive(Default)]
struct Asked {
    close: bool,
    prepare: bool,
    install: bool,
    back: bool,
    off: bool,
    reapply: bool,
    cancel_job: bool,
    save: bool,
    forget: bool,
}

impl DesktopUi {
    pub(super) fn optiscaler_dialog(&mut self, ctx: &egui::Context, st: &mut AppState) {
        let pal = self.pal;
        let fam = self.fonts.bold.clone();
        if let Some(mut d) = self.dlg.optiscaler.take()
            && st.library.get(d.id).is_some()
            && show(ctx, st, &mut d, &pal, &fam)
        {
            self.dlg.optiscaler = Some(d);
        }
        launch_question(ctx, st, &pal, &fam);
        super::itch_ui::launch_question(ctx, st, &pal, &fam);
        super::before_play_ui::question(ctx, st, &pal, &fam);
    }
}

/// True while open.
fn show(ctx: &egui::Context, st: &mut AppState, d: &mut OptiDlg, pal: &Pal, fam: &egui::FontFamily) -> bool {
    let on = st.opti_on(d.id);
    let busy = st.optiscaler.busy.filter(|(id, _)| *id == d.id).map(|(_, b)| b);
    let survey = st.optiscaler.survey.as_ref().filter(|(id, _)| *id == d.id).map(|(_, s)| s.clone());
    let prepared = st.optiscaler.prepared.as_ref().filter(|(id, _)| *id == d.id).map(|(_, p)| p.clone());
    let outcome = st.optiscaler.outcome.as_ref().filter(|(id, _)| *id == d.id).map(|(_, o)| o.clone());
    if d.debug_accept {
        d.accepted = true;
    }
    let mut asked = Asked::default();
    let reviewing = !on && matches!(prepared, Some(Ok(_))) && busy.is_none();
    let (_, close) = modal(ctx, "ls_optiscaler", pal, 640.0, |ui| {
        title(ui, "OptiScaler (experimental)", Some(&d.name), pal, fam);
        let body_h = body_height(ui, 560.0);
        egui::ScrollArea::vertical()
            .id_salt("ls_optiscaler_scroll")
            .max_height(body_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                if let Some(Ok(t)) = &outcome {
                    note_box(ui, t, pal.accent, pal);
                } else if let Some(Err(t)) = &outcome {
                    note_box(ui, t, pal.danger, pal);
                }
                if let Some(b) = busy {
                    busy_box(ui, st, b, pal);
                } else if reviewing {
                    if let Some(Ok(p)) = &prepared {
                        review(ui, p, pal);
                    }
                } else if on {
                    on_page(ui, st, d, pal, &mut asked);
                } else {
                    setup(ui, d, survey.as_ref(), prepared.as_ref(), pal);
                }
            });
        let f = if busy.is_some() {
            let cancel = matches!(busy, Some(Busy::Downloading));
            footer(ui, pal, if cancel { Buttons::default().cancel("Cancel") } else { Buttons::default() }, |_| {})
        } else if reviewing {
            footer(ui, pal, Buttons::primary("Turn on", true).cancel("Back"), |ui| {
                hint_text(ui, "Nothing has been changed yet.", pal);
            })
        } else if on {
            footer(ui, pal, Buttons::primary("Close", true), |ui| {
                asked.off = ui
                    .add(egui::Button::new(RichText::new("Turn off").color(pal.danger)).min_size(vec2(90.0, 30.0)))
                    .on_hover_text("Takes OptiScaler out and puts the game's folder back as it was")
                    .clicked();
            })
        } else {
            let s = survey.as_ref();
            let blocked = s.is_none_or(|s| !s.blockers.is_empty());
            let ac = s.is_some_and(|s| !s.anti_cheat.is_empty());
            let ready = d.accepted && !blocked && (!ac || d.anti_cheat_ok);
            let why = if blocked {
                "OptiScaler can't go into this game (see above)"
            } else if !d.accepted {
                "Tick the box under the warning first"
            } else {
                "Tick the anti-cheat box first"
            };
            footer(ui, pal, Buttons::primary("Continue", ready).cancel("Cancel").disabled_hint(why), |ui| {
                let size = if fetch::looks_cached(&st.paths.cache_dir, &fetch::PINNED) {
                    "already downloaded".to_string()
                } else {
                    format!("{}, downloaded from GitHub", crate::game_files::size_text(fetch::PINNED.size))
                };
                hint_text(ui, &format!("OptiScaler {} ({}, {size})", fetch::PINNED.version, fetch::LICENCE), pal);
            })
        };
        match (busy.is_some(), reviewing, on) {
            (true, _, _) => asked.cancel_job = f.cancel,
            (_, true, _) => {
                asked.install = f.primary;
                asked.back = f.cancel;
            }
            (_, _, true) => asked.close = f.primary,
            _ => {
                asked.prepare = f.primary;
                asked.close = f.cancel;
            }
        }
    });
    if close && busy.is_none() {
        asked.close = true;
    }
    // Another program picked in the list: keep it and look again (the free name and graphics
    // may differ).
    if !on
        && busy.is_none()
        && let (Some(s), Some(exe)) = (&survey, &d.settings.exe)
        && s.exe.as_ref() != Some(exe)
        && s.candidates.iter().any(|c| &c.exe == exe)
    {
        asked.save = true;
    }
    if asked.save || asked.prepare || asked.reapply {
        st.opti_save_settings(d.id, &d.settings);
    }
    if asked.save && !asked.prepare {
        st.opti_survey(d.id);
    }
    if std::mem::take(&mut d.open_source) {
        st.open_url(fetch::SOURCE_URL);
    }
    if asked.cancel_job {
        st.opti_cancel();
    }
    if asked.prepare
        && let Some(s) = survey
    {
        st.opti_prepare(d.id, s, d.settings.choices.clone());
    }
    if asked.install {
        st.opti_install(d.id);
    }
    if asked.back {
        st.optiscaler.prepared = None;
    }
    if asked.off {
        st.opti_turn_off(d.id);
    }
    if asked.reapply {
        st.opti_reapply(d.id);
    }
    if asked.forget {
        st.opti_forget(d.id);
    }
    !asked.close
}

fn note_box(ui: &mut Ui, text: &str, color: Color32, pal: &Pal) {
    egui::Frame::new()
        .fill(crate::ui::widgets::mix(pal.surface, color, 0.12))
        .stroke(egui::Stroke::new(1.0, color))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).color(pal.text));
        });
    ui.add_space(8.0);
}

fn busy_box(ui: &mut Ui, st: &AppState, b: Busy, pal: &Pal) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(b.label()).color(pal.text));
    });
    if b == Busy::Downloading {
        let (n, total) =
            (st.optiscaler.progress.0.load(Ordering::Relaxed), st.optiscaler.progress.1.load(Ordering::Relaxed));
        if total > 0 {
            ui.add(egui::ProgressBar::new(n as f32 / total as f32).show_percentage());
        }
    }
}

/// Off: the warning, where it goes, the settings.
fn setup(
    ui: &mut Ui,
    d: &mut OptiDlg,
    survey: Option<&os::Survey>,
    prepared: Option<&Result<os::Prepared, String>>,
    pal: &Pal,
) {
    hint_text(ui, WHAT, pal);
    d.open_source |= super::dialogs::link_text(ui, "OptiScaler on GitHub", fetch::SOURCE_URL, pal);
    if let Some(Err(e)) = prepared {
        ui.add_space(6.0);
        note_box(ui, e, pal.danger, pal);
    }
    group_title(ui, "BEFORE YOU TURN IT ON", pal);
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(crate::ui::widgets::mix(pal.surface, pal.fav, 0.10))
        .stroke(egui::Stroke::new(1.0, pal.fav))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for w in WARNING {
                ui.label(RichText::new(format!("•  {w}")).color(pal.text));
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.checkbox(&mut d.accepted, RichText::new(ACCEPT).strong().color(pal.text));
        });
    let Some(s) = survey else {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spinner();
            hint_text(ui, "Looking at the game's folder…", pal);
        });
        return;
    };
    if !s.anti_cheat.is_empty() {
        ui.add_space(10.0);
        egui::Frame::new()
            .fill(crate::ui::widgets::mix(pal.surface, pal.danger, 0.14))
            .stroke(egui::Stroke::new(1.5, pal.danger))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!("This game has {}.", s.anti_cheat.join(" and "))).strong().color(pal.danger),
                );
                ui.label(
                    RichText::new(
                        "Lodestar blocks OptiScaler for games with anti-cheat: the anti-cheat is likely to see it, and \
                         bans are often permanent. Even offline, the game may report it the next time it goes online.",
                    )
                    .color(pal.text),
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut d.anti_cheat_ok,
                    RichText::new("Turn it on anyway. I accept that my account can be banned for good.")
                        .color(pal.text),
                );
            });
    }
    group_title(ui, "WHERE IT GOES", pal);
    ui.add_space(4.0);
    for b in &s.blockers {
        ui.label(RichText::new(b).color(pal.danger));
    }
    if let Some(exe) = &s.exe {
        let root = s.game_root.as_deref().unwrap_or(Path::new("/"));
        let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Game program").color(pal.text));
            egui::ComboBox::from_id_salt("ls_opti_exe").width(380.0).selected_text(rel(exe)).show_ui(ui, |ui| {
                for c in &s.candidates {
                    if ui.selectable_label(&c.exe == exe, rel(&c.exe)).clicked() {
                        d.settings.exe = Some(c.exe.clone());
                    }
                }
            });
        });
        if s.candidates.len() > 1 && !s.candidates.first().is_some_and(|c| c.sure) {
            hint_text(ui, "Lodestar isn't sure which program is the game: check it's the right one.", pal);
        }
        let api = s.info.as_ref().map(|i| i.api.label()).unwrap_or("not known");
        let dll = s.dll.unwrap_or("—");
        hint_text(ui, &format!("Graphics: {api}  ·  OptiScaler goes in as {dll}, beside the program"), pal);
    }
    group_title(ui, "SETTINGS", pal);
    ui.add_space(4.0);
    choices_ui(ui, &mut d.settings.choices, &d.fsr4, pal);
}

fn choices_ui(ui: &mut Ui, c: &mut Choices, fsr4: &prereq::Fsr4, pal: &Pal) -> bool {
    let before = c.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Upscaler").color(pal.text));
        ui.radio_value(&mut c.upscaler, Upscaler::Fsr, "FSR 3.1 / FSR 4");
        ui.radio_value(&mut c.upscaler, Upscaler::Xess, "XeSS");
        ui.radio_value(&mut c.upscaler, Upscaler::Auto, "OptiScaler decides");
    });
    if c.upscaler == Upscaler::Fsr {
        ui.checkbox(&mut c.fsr4, RichText::new("Use FSR 4 where the graphics card can").color(pal.text));
        if c.fsr4 {
            for (what, status) in fsr4.all() {
                let (mark, color) = match status {
                    prereq::Status::Ok(_) => ("✔", pal.accent),
                    prereq::Status::Missing(_) => ("✖", pal.danger),
                    prereq::Status::Unknown(_) => ("?", pal.fav),
                };
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.label(RichText::new(mark).color(color));
                    ui.label(RichText::new(format!("{what}: {}", status.text())).size(12.0).color(pal.dim));
                });
            }
            if !fsr4.ready() {
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    hint_text(
                        ui,
                        "Until then the game uses FSR 3.1. Lodestar never changes your drivers or Proton.",
                        pal,
                    );
                });
            }
        }
    }
    ui.checkbox(
        &mut c.frame_gen,
        RichText::new("Frame generation (OptiScaler's own, DirectX 12 only)").color(pal.text),
    );
    if c.frame_gen {
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.checkbox(
                &mut c.keep_overlays,
                RichText::new("Keep Steam's overlay and controller working").color(pal.text),
            )
            .on_hover_text("With frame generation OptiScaler hides overlays, and with them Steam Input: the controller can stop working in some games.");
        });
    }
    *c != before
}

/// The list the player agrees to before anything is written.
fn review(ui: &mut Ui, p: &os::Prepared, pal: &Pal) {
    group_title(ui, "THESE CHANGES WILL BE MADE", pal);
    ui.add_space(4.0);
    ui.label(RichText::new(format!("In {}", p.preview.target.display())).color(pal.text));
    ui.add_space(6.0);
    let list = |ui: &mut Ui, head: &str, items: &[std::path::PathBuf]| {
        if items.is_empty() {
            return;
        }
        ui.label(RichText::new(head).strong().color(pal.text));
        for i in items {
            ui.label(RichText::new(format!("    {}", i.display())).monospace().size(12.0).color(pal.dim));
        }
        ui.add_space(6.0);
    };
    list(ui, &format!("Added ({})", p.preview.added.len()), &p.preview.added);
    list(
        ui,
        &format!(
            "Replaced ({}): Lodestar keeps the originals and puts them back when you turn this off",
            p.preview.replaced.len()
        ),
        &p.preview.replaced,
    );
    list(ui, "New folders", &p.preview.new_dirs);
    hint_text(
        ui,
        &format!(
            "OptiScaler goes in as {}. Lodestar tells Wine to load it (WINEDLLOVERRIDES) when it starts the game.",
            p.dll
        ),
        pal,
    );
    if !p.ini_missing.is_empty() {
        hint_text(
            ui,
            &format!(
                "This OptiScaler's settings file has no {}, so those choices keep OptiScaler's own value.",
                p.ini_missing.join(", ")
            ),
            pal,
        );
    }
}

/// On: what is in place, the settings, the changes.
/// Steam starts the game with its own launch options, so the library override that loads
/// OptiScaler has to be pasted there.
fn steam_note(ui: &mut Ui, st: &AppState, d: &mut OptiDlg, pal: &Pal) {
    let on = os::launch_info(d.id).is_some();
    if d.steam_paste.as_ref().is_none_or(|(was_on, _)| *was_on != on) {
        let paste = st.library.get(d.id).and_then(|g| crate::launch::resolve(g).ok()).and_then(|r| r.steam_string);
        d.steam_paste = Some((on, paste));
    }
    let Some((_, Some(s))) = &d.steam_paste else { return };
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "Steam starts this game, so OptiScaler only loads with this in the game's launch options in Steam \
             (Properties → General):",
        )
        .size(12.0)
        .color(pal.fav),
    );
    mono_box(ui, s, pal.text, pal);
    if ui.small_button("Copy").clicked() {
        ui.ctx().copy_text(s.clone());
    }
    hint_text(
        ui,
        "After turning OptiScaler off, Launch options shows the text without it (left in, it does no harm).",
        pal,
    );
}

fn on_page(ui: &mut Ui, st: &AppState, d: &mut OptiDlg, pal: &Pal, asked: &mut Asked) {
    let j = os::store(&st.paths.data_dir, d.id).installed();
    let problem = os::problem(&st.paths.data_dir, d.id);
    group_title(ui, "IN PLACE", pal);
    ui.add_space(4.0);
    if j.is_none()
        && let Some(p) = &problem
    {
        ui.label(RichText::new(&p.why).color(pal.danger));
    }
    if let Some(j) = &j {
        let dll = j.meta.get("dll").map(String::as_str).unwrap_or("dxgi.dll");
        let ver = j.meta.get("version").map(String::as_str).unwrap_or("?");
        ui.label(RichText::new(format!("OptiScaler {ver}, as {dll}")).strong().color(pal.text));
        hint_text(ui, &format!("In {}", j.target.display()), pal);
        match &problem {
            None => hint_text(ui, "All its files are as Lodestar put them.", pal),
            Some(p) => {
                ui.label(RichText::new(&p.why).color(pal.danger));
            }
        }
        steam_note(ui, st, d, pal);
        let replaced = j.entries.iter().filter(|e| e.action == crate::game_files::Action::Replaced).count();
        egui::CollapsingHeader::new(RichText::new(format!(
            "The changes: {} files added, {replaced} replaced",
            j.entries.len() - replaced
        )))
        .id_salt("ls_opti_changes")
        .show(ui, |ui| {
            for e in &j.entries {
                let what = match e.action {
                    crate::game_files::Action::Added => "added",
                    crate::game_files::Action::Replaced => "replaced (original kept)",
                };
                ui.label(
                    RichText::new(format!("{}  ·  {what}", e.rel.display())).monospace().size(12.0).color(pal.dim),
                );
            }
        });
    }
    // Nothing can be changed in a folder that isn't there: the record can only be set aside.
    if problem.as_ref().is_some_and(|p| !p.kind.can_fix()) {
        ui.add_space(8.0);
        hint_text(
            ui,
            "If the game is uninstalled for good, Lodestar can set its record aside. Its copies of the game's \
             original files are kept in Lodestar's folder, never deleted.",
            pal,
        );
        asked.forget = ui.button("Forget OptiScaler for this game").clicked();
        return;
    }
    if j.as_ref().is_none_or(|j| j.unfinished) {
        return;
    }
    group_title(ui, "SETTINGS", pal);
    ui.add_space(4.0);
    choices_ui(ui, &mut d.settings.choices, &d.fsr4, pal);
    let saved = st.opti_settings(d.id);
    if saved.choices != d.settings.choices {
        ui.add_space(6.0);
        if ui.button("Apply the new settings").on_hover_text("Puts OptiScaler in again with these settings").clicked() {
            asked.reapply = true;
        }
    }
}

/// Before a launch: OptiScaler's files changed (reinstall, play without it, or cancel), or its
/// folder or record can't be found (play anyway, or cancel).
fn launch_question(ctx: &egui::Context, st: &mut AppState, pal: &Pal, fam: &egui::FontFamily) {
    let Some(ask) = st.optiscaler.ask.clone() else { return };
    let name = crate::ui::game_name(st, ask.id);
    let fixable = ask.kind.can_fix();
    let mut answer = None;
    let (_, close) = modal_esc_only(ctx, "ls_opti_launch_ask", pal, 520.0, |ui| {
        title(ui, if fixable { "OptiScaler changed" } else { "OptiScaler" }, Some(&name), pal, fam);
        ui.label(RichText::new(&ask.why).color(pal.text));
        ui.add_space(6.0);
        if !fixable {
            let f = footer(ui, pal, Buttons::primary("Play anyway", true).cancel("Cancel"), |_| {});
            if f.primary {
                answer = Some(Answer::PlayAnyway);
            } else if f.cancel {
                answer = Some(Answer::Cancel);
            }
            return;
        }
        hint_text(ui, "Lodestar doesn't start a game with half of OptiScaler in place.", pal);
        let f = footer(ui, pal, Buttons::primary("Reinstall and play", true).cancel("Cancel"), |ui| {
            if ui.add(egui::Button::new("Play without it").min_size(vec2(110.0, 30.0))).clicked() {
                answer = Some(Answer::PlayWithout);
            }
        });
        if f.primary {
            answer = Some(Answer::Reinstall);
        } else if f.cancel {
            answer = Some(Answer::Cancel);
        }
    });
    if close && answer.is_none() {
        answer = Some(Answer::Cancel);
    }
    if let Some(a) = answer {
        st.opti_answer(a);
    }
}
