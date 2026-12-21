//! Settings → Appearance → App icon: the built-in icons and the user's own image as tiles, and
//! what Lodestar could do with the app menu's icon (app_icon_app.rs).

use super::*;
use crate::app_icon_app::{CUSTOM, Choice, MenuIcon, TEST_HOME_NOTE};
use crate::icon::{Art, custom};
use crate::ui::desktop::add::{Pick, PickKind, background};
use crossbeam_channel::Receiver;
use egui::{Color32, Sense, TextureHandle};

/// Thumbnail size (points) and tile size.
const THUMB: f32 = 48.0;
const TILE: egui::Vec2 = egui::vec2(96.0, 84.0);

/// The App icon block's state, while Settings is open.
#[derive(Default)]
pub(crate) struct IconPage {
    /// Thumbnails by choice id; the user's image's with the picture it was made from.
    thumbs: std::collections::HashMap<String, (usize, TextureHandle)>,
    pick: Option<Pick>,
    importing: Option<Receiver<Result<(), String>>>,
    /// Why the picked picture couldn't be the icon.
    problem: Option<String>,
    /// Where the icon was saved as a picture for a menu editor.
    saved: Option<PathBuf>,
    /// The menu icon was looked at since Settings opened.
    looked: bool,
}

/// What the tiles row did.
enum Clicked {
    Choice(String),
    Pick,
}

pub(super) fn block(ui: &mut Ui, st: &mut AppState, page: &mut IconPage, pal: &Pal) {
    ui.add_space(8.0);
    heading(ui, "App icon", pal);
    if !page.looked {
        page.looked = true;
        st.check_menu_icon(false);
    }
    poll(ui.ctx(), st, page);
    let chosen = st.app_icon_choice();
    let choices = st.app_icon_choices();
    let busy = page.pick.is_some() || page.importing.is_some();
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for c in &choices {
            let tex = thumb(ui.ctx(), &mut page.thumbs, c);
            if tile(ui, pal, Some(&tex), &c.name, c.id == chosen.id).clicked() {
                clicked = Some(Clicked::Choice(c.id.clone()));
            }
        }
        let own = choices.iter().any(|c| c.id == CUSTOM);
        let label = if busy {
            "Opening…"
        } else if own {
            "Another image…"
        } else {
            "Your own image…"
        };
        let r =
            tile(ui, pal, None, label, false).on_hover_text("A PNG or SVG picture, best square and 256 pixels or more");
        if r.clicked() && !busy {
            clicked = Some(Clicked::Pick);
        }
    });
    match clicked {
        Some(Clicked::Choice(id)) => {
            page.saved = None;
            st.set_app_icon(&id);
        }
        Some(Clicked::Pick) => {
            page.problem = None;
            page.pick = Some(Pick::start(ui.ctx(), PickKind::Image, "Choose an app icon", None));
        }
        None => {}
    }
    if let Some(p) = &page.problem {
        ui.label(RichText::new(p).size(12.0).color(pal.danger));
    }
    hint_text(
        ui,
        "Lodestar's window, taskbar button and tray icon. Your picture is copied into Lodestar's data folder.",
        pal,
    );
    menu_line(ui, st, page, &chosen, pal);
}

/// A picked picture is read off the UI thread; once taken it is the icon.
fn poll(ctx: &egui::Context, st: &mut AppState, page: &mut IconPage) {
    if let Some(paths) = page.pick.as_ref().and_then(|p| p.poll()) {
        page.pick = None;
        if let Some(path) = paths.into_iter().next() {
            let data = st.paths.data_dir.clone();
            page.importing = Some(background(ctx, "app-icon-import", move || {
                custom::import(&path, &data).map(|_| ()).map_err(|p| p.to_string())
            }));
        }
    }
    if let Some(done) = page.importing.as_ref().and_then(|rx| rx.try_recv().ok()) {
        page.importing = None;
        match done {
            Ok(()) => {
                page.problem = None;
                page.saved = None;
                st.app_icon_imported();
            }
            Err(why) => page.problem = Some(why),
        }
    }
}

/// The thumbnail of `c`, made once (the user's image again when it is a new picture).
fn thumb(
    ctx: &egui::Context,
    cache: &mut std::collections::HashMap<String, (usize, TextureHandle)>,
    c: &Choice,
) -> TextureHandle {
    let key = match &c.art {
        Art::Builtin(_) => 0,
        Art::Image(i) => std::sync::Arc::as_ptr(i) as usize,
    };
    if let Some((k, t)) = cache.get(&c.id)
        && *k == key
    {
        return t.clone();
    }
    let px = (THUMB * ctx.pixels_per_point()).round().clamp(16.0, 256.0) as u32;
    let rgba = c.art.render(px).unwrap_or_else(|| vec![0; (px * px * 4) as usize]);
    let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba);
    let t = ctx.load_texture(format!("ls_app_icon_{}", c.id), img, egui::TextureOptions::LINEAR);
    cache.insert(c.id.clone(), (key, t.clone()));
    t
}

/// One tile: the icon (or a plus for "Your own image…") over its name; the chosen one framed
/// in the accent colour.
fn tile(ui: &mut Ui, pal: &Pal, tex: Option<&TextureHandle>, name: &str, chosen: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(TILE, Sense::click());
    let p = ui.painter();
    let fill = if chosen {
        pal.sel_bg
    } else if r.hovered() {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if chosen { egui::Stroke::new(2.0, pal.accent) } else { egui::Stroke::new(1.0, pal.border) };
    p.rect(rect.shrink(1.0), 8.0, fill, stroke, egui::StrokeKind::Inside);
    let img = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 8.0 + THUMB / 2.0),
        egui::vec2(THUMB, THUMB),
    );
    match tex {
        Some(t) => {
            p.image(t.id(), img, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            p.rect_stroke(img.shrink(4.0), 10.0, egui::Stroke::new(1.5, pal.dim), egui::StrokeKind::Inside);
            p.text(img.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(26.0), pal.dim);
        }
    }
    let color = if chosen { pal.text } else { pal.dim };
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 6.0),
        egui::Align2::CENTER_BOTTOM,
        name,
        egui::FontId::proportional(12.0),
        color,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What became of the app menu's icon, with a way on when Lodestar can't change it.
fn menu_line(ui: &mut Ui, st: &mut AppState, page: &mut IconPage, chosen: &Choice, pal: &Pal) {
    let name_of = |id: &str| st.app_icon_choices().into_iter().find(|c| c.id == id).map(|c| c.name);
    let menu = st.menu_icon();
    let (text, action) = match &menu {
        MenuIcon::Checking => ("Looking at the app menu's icon…".to_string(), None),
        MenuIcon::Shows(id) if *id == chosen.id => {
            ("Your app menu shows it too. The taskbar may show it only once Lodestar starts again.".to_string(), None)
        }
        MenuIcon::Shows(id) => (
            format!("Your app menu still shows “{}”.", name_of(id).unwrap_or_else(|| id.clone())),
            Some("Use it there too"),
        ),
        MenuIcon::Missing => (
            "Lodestar can't change the icon in your app menu: its entry there was made by another program, such as \
             your AppImage tool, which keeps its own copy of the icon. On Wayland the taskbar shows that icon too."
                .to_string(),
            Some("Save the icon as a picture"),
        ),
        MenuIcon::Foreign => (
            "The Lodestar icon in your app menu wasn't put there by Lodestar, so Lodestar leaves it as it is."
                .to_string(),
            Some("Save the icon as a picture"),
        ),
        MenuIcon::Failed(why) => (format!("Lodestar couldn't change the app menu's icon: {why}"), Some("Try again")),
    };
    hint_text(ui, &text, pal);
    if let Some(label) = action
        && ui.button(label).clicked()
    {
        match menu {
            MenuIcon::Missing | MenuIcon::Foreign => match st.save_app_icon_file() {
                Ok(p) => {
                    if let Some(dir) = p.parent() {
                        st.open_path(dir);
                    }
                    page.saved = Some(p);
                }
                Err(e) => st.notify_error(e),
            },
            _ => st.check_menu_icon(true),
        }
    }
    if let Some(p) = &page.saved {
        hint_text(ui, &format!("Saved as {}. Your menu editor can use it as Lodestar's icon.", p.display()), pal);
    }
    if st.app_icon.test_home {
        hint_text(ui, TEST_HOME_NOTE, pal);
    }
}
