//! The artwork editor's Video tab: the game's own clip or trailer (`Art::video`), which
//! controller themes can play in place of a picture. A still of the game's background with a
//! play button (the clip plays in the box, without sound, once clicked), where the file is kept,
//! Choose file… / Remove, and a line on what the controller theme does with it.

use super::*;
use crate::art::video;

/// Start the native file picker for a video on its own thread (see `spawn_picker`).
fn spawn_video_picker(ctx: &egui::Context, start: Option<PathBuf>) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("video-picker".into())
        .spawn(move || {
            let mut dlg =
                rfd::FileDialog::new().set_title("Choose the game's video").add_filter("Videos", &video::EXTS);
            if let Some(dir) = start.filter(|d| d.is_dir()) {
                dlg = dlg.set_directory(dir);
            }
            let _ = tx.send(dlg.pick_file());
            ctx.request_repaint();
        })
        .map(|_| ())
        .unwrap_or_else(|e| log::warn!("file picker thread: {e}"));
    rx
}

/// The picker's answer, once it has one.
pub(super) fn poll_video_picker(st: &mut AppState, d: &mut ArtDlg) {
    let Some(rx) = &d.video_picker else { return };
    match rx.try_recv() {
        Ok(Some(p)) => {
            d.video_picker = None;
            st.add_videos(vec![(d.id, p)]);
        }
        Ok(None) | Err(TryRecvError::Disconnected) => d.video_picker = None,
        Err(TryRecvError::Empty) => {}
    }
}

/// The tab itself, after the picture slots' tabs.
pub(super) fn video_slot_tab(ui: &mut Ui, d: &mut ArtDlg, art: &Art, pal: &Pal) {
    let r = slot_tab(ui, "Video", d.video, art.video.is_some(), pal);
    if r.clicked() {
        d.video = true;
        d.input_error = None;
    }
}

/// The tab's body (in place of the picture, the file / URL field and the online search).
pub(super) fn video_panel(ui: &mut Ui, st: &mut AppState, d: &mut ArtDlg, pal: &Pal, fam: &egui::FontFamily) {
    let Some(game) = st.library.get(d.id) else { return };
    let current = game.art.video.clone();
    let still = game.art.background().cloned();
    ui.horizontal_top(|ui| {
        ui.set_min_height(212.0);
        let (r, resp) = ui.allocate_exact_size(vec2(300.0, 169.0), Sense::click());
        preview(ui, st, d, r, &resp, current.as_deref(), still.as_deref(), pal);
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Video").family(fam.clone()).size(16.0).strong().color(pal.text));
            hint_text(
                ui,
                "The game's own clip or trailer. Controller themes that show game videos play it on this \
                 game's page, in place of the background picture.",
                pal,
            );
            ui.add_space(6.0);
            origin(ui, st, d, current.as_deref(), pal);
            ui.add_space(10.0);
            buttons(ui, st, d, current.as_deref());
            ui.add_space(8.0);
            if let Some(e) = &d.input_error {
                ui.label(RichText::new(e).size(12.0).color(pal.danger));
            } else {
                hint_text(ui, "Tip: drop a video file on this window, or on the game in your library.", pal);
            }
        });
    });
    ui.add_space(12.0);
    in_controller_themes(ui, st, d.id, pal, fam);
}

/// The clip playing in the box once asked for, else the game's background with a play button.
#[allow(clippy::too_many_arguments)]
fn preview(
    ui: &mut Ui,
    st: &mut AppState,
    d: &mut ArtDlg,
    r: Rect,
    resp: &egui::Response,
    current: Option<&Path>,
    still: Option<&Path>,
    pal: &Pal,
) {
    let p = ui.painter().with_clip_rect(r);
    let base = mix(pal.surface_alt, pal.bg, 0.3);
    p.rect_filled(r, 8.0, base);
    let Some(path) = current.filter(|c| c.is_file()) else {
        d.preview = None;
        p.rect_stroke(r.shrink(1.0), 8.0, Stroke::new(1.0, with_alpha(pal.border, 200)), StrokeKind::Inside);
        let ir = Rect::from_center_size(r.center() - vec2(0.0, 12.0), vec2(30.0, 30.0));
        paint_icon(&p, ir, Icon::Image, with_alpha(pal.dim, 160));
        p.text(
            r.center() + vec2(0.0, 18.0),
            egui::Align2::CENTER_CENTER,
            "No video",
            egui::FontId::proportional(13.0),
            pal.dim,
        );
        return;
    };
    let playable = crate::media::videos_available();
    if resp.clicked() && playable {
        d.preview = if d.preview.is_some() { None } else { Some(Default::default()) };
    }
    let ppp = ui.ctx().pixels_per_point();
    let frame = d.preview.as_mut().and_then(|v| v.frame(ui.ctx(), path, [r.width() * ppp, r.height() * ppp]));
    if let Some(tex) = frame {
        p.rect_filled(r, 8.0, Color32::BLACK);
        paint_contain(&p, r, &tex, Color32::WHITE, vec2(0.5, 0.5));
    } else {
        if let Some(t) = still.and_then(|s| st.images.get(s, ImgSize::Medium)) {
            paint_cover(&p, r, &t, 8.0, Color32::from_gray(150), vec2(0.5, 0.5));
        }
        let c = r.center();
        p.circle_filled(c, 24.0, with_alpha(Color32::BLACK, 150));
        if d.preview.is_some() {
            p.circle_stroke(c, 24.0, Stroke::new(2.0, pal.accent));
        } else {
            let tri = vec![c + vec2(-7.0, -12.0), c + vec2(13.0, 0.0), c + vec2(-7.0, 12.0)];
            p.add(egui::Shape::convex_polygon(tri, Color32::WHITE, Stroke::NONE));
        }
    }
    let tip = if !playable {
        crate::media::deps::message(crate::media::deps::Need::Video)
    } else if d.preview.is_some() {
        "Click to stop".to_string()
    } else {
        "Click to play it here (no sound)".to_string()
    };
    resp.clone().on_hover_text(tip);
}

/// Where the video is kept, or that there is none yet.
fn origin(ui: &mut Ui, st: &AppState, d: &ArtDlg, current: Option<&Path>, pal: &Pal) {
    if st.videos.importing(d.id) {
        ui.horizontal(|ui| {
            lazy_spinner(ui, 12.0, pal.accent);
            ui.label(RichText::new("Adding the video…").size(12.5).color(pal.dim));
        });
        return;
    }
    let Some(p) = current else {
        ui.label(RichText::new("No video yet").size(12.5).strong().color(pal.dim));
        return;
    };
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(meta) = std::fs::metadata(p) else {
        ui.label(
            RichText::new("The video file is missing, so the pictures show instead.").size(12.5).color(pal.danger),
        );
        ui.add(
            egui::Label::new(RichText::new(p.display().to_string()).size(11.5).monospace().color(pal.dim)).truncate(),
        );
        return;
    };
    if video::is_store_clip(st.art.art_dir(), p) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Store clip").size(12.5).strong().color(pal.accent));
            ui.label(RichText::new(format!("· {}", size_text(meta.len()))).size(12.0).color(pal.dim));
        });
        hint_text(
            ui,
            "A clip from the game's Steam store page, downloaded because store clips are on \
             (Settings → Metadata). A video you choose replaces it.",
            pal,
        );
        return;
    }
    let ours = video::is_user_video(st.art.art_dir(), d.id, p);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Your video").size(12.5).strong().color(pal.accent));
        if !ours {
            ui.add(egui::Label::new(RichText::new(&name).size(12.0).monospace().color(pal.dim)).truncate());
        }
        ui.label(RichText::new(format!("· {}", size_text(meta.len()))).size(12.0).color(pal.dim));
    });
    let kept = match (ours, video::shares_space(p)) {
        (true, true) => "Kept in Lodestar's folder (it takes no extra space)".to_string(),
        (true, false) => "Kept in Lodestar's folder".to_string(),
        (false, _) => p.display().to_string(),
    };
    let r = ui.add(egui::Label::new(RichText::new(kept).size(12.0).color(mix(pal.dim, pal.bg, 0.15))).truncate());
    r.on_hover_text(p.display().to_string());
}

/// "1.2 GB", "84 MB".
pub(crate) fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} MB", mb.max(0.1))
    }
}

/// Choose file… and Remove.
fn buttons(ui: &mut Ui, st: &mut AppState, d: &mut ArtDlg, current: Option<&Path>) {
    ui.horizontal(|ui| {
        let picking = d.video_picker.is_some();
        let label = if picking { "Waiting for file…" } else { "Choose file…" };
        if ui
            .add_enabled(!picking && !st.videos.importing(d.id), egui::Button::new(label).min_size(vec2(110.0, 30.0)))
            .on_hover_text("Pick a video on this computer (Lodestar keeps its own copy)")
            .clicked()
        {
            let start = current
                .filter(|p| {
                    !video::is_user_video(st.art.art_dir(), d.id, p) && !video::is_store_clip(st.art.art_dir(), p)
                })
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(dirs::video_dir)
                .or_else(dirs::home_dir);
            d.video_picker = Some(spawn_video_picker(ui.ctx(), start));
        }
        let clip = current.is_some_and(|p| video::is_store_clip(st.art.art_dir(), p));
        let remove = ui
            .add_enabled(current.is_some() && !clip, egui::Button::new("Remove").min_size(vec2(0.0, 30.0)))
            .on_hover_text("The game goes back to its pictures. Your own file stays where it is.")
            .on_disabled_hover_text(if clip {
                "A store clip: choose your own video to replace it, or pick Pictures only below"
            } else {
                "This game has no video"
            });
        if remove.clicked() {
            d.preview = None;
            st.set_video(d.id, None);
        }
    });
}

/// What the controller theme does with the game's video, with the way forward, and this game's
/// own answer ("Show in controller themes"), kept with its edits at once.
fn in_controller_themes(ui: &mut Ui, st: &mut AppState, id: GameId, pal: &Pal, fam: &egui::FontFamily) {
    use crate::ui::game_background;
    let Some(game) = st.library.get(id) else { return };
    ui.label(RichText::new("In controller themes").family(fam.clone()).size(15.0).color(pal.text));
    let own = game.edits.theme_video;
    let mut pick = own;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Show in controller themes").size(12.5).color(pal.text));
        let shown = game_background::FOR_GAME.iter().find(|(v, _)| *v == own).map_or("", |(_, l)| l);
        egui::ComboBox::from_id_salt("theme_video").selected_text(shown).width(230.0).show_ui(ui, |ui| {
            for (v, label) in game_background::FOR_GAME {
                ui.selectable_value(&mut pick, v, label);
            }
        });
    });
    let theme = &st.controller_theme;
    let name = theme.file.theme.name.trim();
    let name = if name.is_empty() { "Your controller theme" } else { name };
    let text = if !st.config.controller.theme_videos {
        "Theme videos are turned off in Settings → Controller, so themes show pictures.".to_string()
    } else if !crate::media::videos_available() {
        crate::media::deps::message(crate::media::deps::Need::Video)
    } else {
        game_background::for_game(theme, name, game, st.game_background())
    };
    hint_text(ui, &text, pal);
    if pick != own {
        let mut e = game.edits.clone();
        e.theme_video = pick;
        st.set_edits(id, e);
    }
}
