//! Settings → Appearance → App icon: the built-in icons and the user's own image as tiles, and
//! what Lodestar could do with the app menu's icon (app_icon_app.rs).

use super::*;
use crate::app_icon_app::{CUSTOM, Choice, MenuIcon, TEST_HOME_NOTE};
use crate::icon::custom;
use crate::ui::desktop::add::{Pick, PickKind, background};
use crossbeam_channel::{Receiver, TryRecvError};
use egui::{Color32, Sense, TextureHandle};

/// Thumbnail size (points) and tile size.
const THUMB: f32 = 48.0;
const TILE: egui::Vec2 = egui::vec2(96.0, 84.0);

/// The App icon block's state, while Settings is open.
#[derive(Default)]
pub(crate) struct IconPage {
    /// Thumbnails by choice id.
    thumbs: std::collections::HashMap<String, TextureHandle>,
    pick: Option<Pick>,
    reading: Option<Receiver<Result<std::sync::Arc<image::RgbaImage>, custom::Problem>>>,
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
    let busy = page.pick.is_some() || page.reading.is_some();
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
            "Another…"
        } else {
            "Your image…"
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

/// A picked picture is read off the UI thread; then it is the icon.
fn poll(ctx: &egui::Context, st: &mut AppState, page: &mut IconPage) {
    if let Some(paths) = page.pick.as_ref().and_then(|p| p.poll()) {
        page.pick = None;
        if let Some(path) = paths.into_iter().next() {
            page.reading = Some(background(ctx, "app-icon", move || custom::read(&path)));
        }
    }
    if let Some(done) = page.reading.as_ref().and_then(|rx| match rx.try_recv() {
        // The thread ended without an answer.
        Err(TryRecvError::Disconnected) => Some(Err(custom::Problem::NotAnImage)),
        r => r.ok(),
    }) {
        page.reading = None;
        match done.and_then(|img| st.use_own_app_icon(img)) {
            Ok(()) => {
                page.problem = None;
                page.saved = None;
                page.thumbs.remove(CUSTOM);
            }
            Err(why) => page.problem = Some(why.to_string()),
        }
    }
}

/// The thumbnail of `c`, made once.
fn thumb(
    ctx: &egui::Context,
    made: &mut std::collections::HashMap<String, TextureHandle>,
    c: &Choice,
) -> TextureHandle {
    let make = || {
        let px = (THUMB * ctx.pixels_per_point()).round().clamp(16.0, 256.0) as u32;
        let rgba = c.art.render(px).unwrap_or_else(|| vec![0; (px * px * 4) as usize]);
        let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba);
        ctx.load_texture(format!("ls_app_icon_{}", c.id), img, egui::TextureOptions::LINEAR)
    };
    made.entry(c.id.clone()).or_insert_with(make).clone()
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
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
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
        MenuIcon::Earlier => ("Your app menu still shows an earlier icon.".to_string(), Some("Use it there too")),
        MenuIcon::Missing => {
            let taskbar = if crate::app::is_wayland(|k| std::env::var_os(k)) {
                " Your taskbar shows the app menu's icon too."
            } else {
                ""
            };
            let text = "The icon in your app menu stays as it is: Lodestar didn't put one there. An AppImage tool \
                        that added Lodestar to the menu keeps its own copy.";
            (format!("{text}{taskbar}"), Some("Save the icon as a picture"))
        }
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
