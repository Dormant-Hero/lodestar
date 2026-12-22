//! The pages made of sections still show every setting they had, once every section is open.

use super::*;

/// The texts a page draws in a window big enough for all of it, every section open.
fn texts(
    mut draw: impl FnMut(&mut Ui, &mut AppState, &mut SettingsDlg, &mut DesktopUi),
    st: &mut AppState,
) -> Vec<String> {
    let ctx = egui::Context::default();
    let mut d = SettingsDlg::new(Tab::General);
    d.all_open = true;
    let mut desk = DesktopUi::new();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 8000.0))),
        ..Default::default()
    };
    // egui may lay the frame out twice: draw on every pass.
    let mut out = ctx.run_ui(input, |ui| draw(ui, st, &mut d, &mut desk));
    out.textures_delta.clear();
    fn walk(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut all = vec![];
    out.shapes.iter().for_each(|c| walk(&c.shape, &mut all));
    all
}

fn missing(texts: &[String], labels: &[&str]) -> Vec<String> {
    labels.iter().filter(|l| !texts.iter().any(|t| t == *l)).map(|l| l.to_string()).collect()
}

fn pal() -> Pal {
    Pal::from_palette(&crate::theme::Palette::default())
}

/// Display: the screen pickers, Identify, both black-out switches and which screens.
#[test]
fn every_display_setting_is_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.screens.blackout_controller = true;
    let t = texts(
        |ui, st, d, _| {
            let _ = display::page(ui, st, d, &pal());
        },
        &mut st,
    );
    let gone = missing(
        &t,
        &[
            "Screens (KDE Plasma)",
            "Desktop mode opens on",
            "Controller mode opens on",
            "Games open on",
            "Identify screens",
            "Black out other screens",
            "Black out the other screens in controller mode",
            "Black out the other screens while playing",
            "Screens to black out",
        ],
    );
    assert!(gone.is_empty(), "{gone:?} in {t:?}");
}

/// Metadata: every switch, both source lists and both key sections.
#[test]
fn every_metadata_setting_is_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    st.config.metadata.wikipedia = true;
    st.config.metadata.steam_store = true;
    st.config.metadata.store_clips = true;
    let t = texts(
        |ui, st, d, _| {
            let _ = metadata::page(ui, st, d, &pal());
        },
        &mut st,
    );
    let gone = missing(
        &t,
        &[
            "Online metadata",
            "Fetch missing covers and descriptions from the Steam store",
            "Find artwork for new games without any after a scan",
            "Fill in missing descriptions, genres, release dates, scores and series from IGDB",
            "Fill in missing descriptions from Wikipedia",
            "Prefer Wikipedia's description",
            "Metadata sources",
            "Also match non-Steam games by exact title",
            "Show store descriptions with their pictures and clips",
            "Download a short store clip for each Steam game, for themes that play game videos",
            "Prefer",
            "Artwork sources",
            "SteamGridDB",
            "Open steamgriddb.com → API ↗",
            "More sources with your own key",
        ],
    );
    assert!(gone.is_empty(), "{gone:?} in {t:?}");
}
