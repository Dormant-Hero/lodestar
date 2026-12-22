//! "Add videos" (menu → Add videos…, or video files dropped on the main window): many videos
//! at once. The files (or every video in a folder and its subfolders) are matched to games by
//! name in the background (`art::video_match`); sure matches come ticked, close guesses
//! unticked under "Check these", the rest under "Left over". A file is placed by dragging it onto
//! a game in the "Your games" list, or by clicking Pick a game… / Change… and then the game.
//! Nothing changes until "Add N videos"; then the files are brought in on a background thread
//! (`AppState::add_videos`) and the status shows when they are in place.
//!
//! When the screen opens, ES-DE's media folder is read in the background too
//! (`video::esde_video_dirs`): its videos for games without one are offered under the drop area
//! ("Found 312 videos … Review them") and listed only when the user asks.

use super::dialogs::{Buttons, body_height, footer, modal, title};
use super::{DesktopUi, Pal};
use crate::app::AppState;
use crate::art::video_match::{self, Found, Named};
use crate::images::ImgSize;
use crate::model::GameId;
use crate::ui::widgets::{Icon, lazy_spinner, mix, paint_cover, paint_icon, with_alpha};
use crossbeam_channel::{Receiver, TryRecvError};
use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// "Check these" and "Best guess": amber, apart from the theme's accent and its danger colour.
const GUESS: Color32 = Color32::from_rgb(227, 163, 59);

/// The most files one folder brings in, and how deep it is read.
const MAX_FILES: usize = 5_000;
const MAX_DEPTH: usize = 6;

/// Where a file's game came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// Its name is the game's (or its ROM's).
    Sure,
    /// A close name: shown unticked under "Check these".
    Guess,
    /// The user placed it.
    Chosen,
    /// No game yet.
    Left,
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub path: PathBuf,
    pub size: u64,
    /// Device of the file (same as the art folder's: a link, no extra space).
    pub dev: u64,
    pub game: Option<GameId>,
    pub how: How,
    pub ticked: bool,
}

impl Row {
    fn new(path: PathBuf, size: u64, dev: u64, found: Found) -> Row {
        let (game, how) = match found {
            Found::Sure(g) => (Some(g), How::Sure),
            Found::Guess(g) => (Some(g), How::Guess),
            Found::None => (None, How::Left),
        };
        Row { path, size, dev, game, how, ticked: how == How::Sure }
    }

    fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// The user put this file on `game`.
    fn place(&mut self, game: GameId) {
        self.game = Some(game);
        self.how = How::Chosen;
        self.ticked = true;
    }
}

/// What a batch of dropped / picked paths gave (found on a background thread).
struct Scanned {
    rows: Vec<Row>,
    /// Paths given that held no video.
    skipped: usize,
    /// A folder had more than `MAX_FILES` videos.
    capped: bool,
}

pub(crate) struct AddVideosDlg {
    rows: Vec<Row>,
    /// Files and folders being read (each drop or pick reads on its own).
    scanning: Vec<Receiver<Scanned>>,
    picker: Option<Receiver<Vec<PathBuf>>>,
    /// A note under the drop area ("3 files weren't videos").
    note: Option<String>,
    /// "Your games": search text and the filter.
    search: String,
    only_without: bool,
    /// The row whose game is being picked from "Your games".
    picking: Option<usize>,
    /// The art folder's device (to say whether the videos take extra space).
    art_dev: Option<u64>,
    /// ES-DE's videos being read (see the module notes).
    looking: Option<Receiver<Scanned>>,
    /// ES-DE's videos for games without one, offered and not listed yet.
    offer: Vec<Row>,
    /// List the offer as soon as it is read (opened to review it, from controller mode).
    review_found: bool,
}

/// What the screen wants after this frame.
pub(crate) enum Outcome {
    Keep,
    Close,
}

fn device(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(p).ok().map(|m| m.dev())
}

/// Every video file among `paths` (folders read with their subfolders), not already in
/// `known`, matched against `games`.
fn scan(paths: Vec<PathBuf>, known: HashSet<PathBuf>, games: &[Named]) -> Scanned {
    use std::os::unix::fs::MetadataExt as _;
    let mut files = vec![];
    let mut skipped = 0;
    let mut capped = false;
    let mut stack: Vec<(PathBuf, usize)> = paths.into_iter().map(|p| (p, 0)).collect();
    stack.reverse();
    while let Some((p, depth)) = stack.pop() {
        if files.len() >= MAX_FILES {
            capped = true;
            break;
        }
        let Ok(meta) = std::fs::metadata(&p) else {
            skipped += 1;
            continue;
        };
        if meta.is_dir() {
            if depth >= MAX_DEPTH {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&p) else { continue };
            let mut inside: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|q| q.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.starts_with('.')))
                .collect();
            inside.sort();
            stack.extend(inside.into_iter().rev().map(|q| (q, depth + 1)));
        } else if crate::art::video::is_video_name(&p) {
            if !known.contains(&p) && !files.iter().any(|(f, _, _)| f == &p) {
                files.push((p, meta.len(), meta.dev()));
            }
        } else if depth == 0 {
            skipped += 1;
        }
    }
    let rows = files
        .into_iter()
        .map(|(p, size, dev)| {
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let found = video_match::match_file(&stem, games);
            Row::new(p, size, dev, found)
        })
        .collect();
    Scanned { rows, skipped, capped }
}

/// The library as the matcher sees it.
fn named(st: &AppState) -> Vec<Named> {
    st.library
        .games
        .iter()
        .filter(|g| !g.hidden)
        .map(|g| Named { id: g.id, name: g.display_name().to_string(), roms: crate::art::sources::rom_names(g) })
        .collect()
}

/// Two files for one game: only the biggest stays ticked (a trailer beats its short snap).
fn one_per_game(rows: &mut [Row]) {
    let mut best: std::collections::HashMap<GameId, (u64, usize)> = Default::default();
    for (i, r) in rows.iter().enumerate() {
        if let (true, Some(g)) = (r.ticked, r.game) {
            let e = best.entry(g).or_insert((r.size, i));
            if r.size > e.0 {
                *e = (r.size, i);
            }
        }
    }
    for (i, r) in rows.iter_mut().enumerate() {
        if let (true, Some(g)) = (r.ticked, r.game) {
            r.ticked = best.get(&g).is_some_and(|b| b.1 == i);
        }
    }
}

/// A game that has a video of its own (a store clip doesn't count) keeps it unless the user ticks the file: a folder of snaps never
/// replaces trailers picked by hand.
fn keep_their_videos(rows: &mut [Row], st: &AppState) {
    for r in rows {
        if r.game.and_then(|g| st.library.get(g)).is_some_and(|g| st.own_video(g).is_some()) {
            r.ticked = false;
        }
    }
}

/// The found files worth offering: those for a game (sure or a guess) that has no video yet.
fn offered(rows: Vec<Row>, st: &AppState) -> Vec<Row> {
    rows.into_iter()
        .filter(|r| r.game.and_then(|g| st.library.get(g)).is_some_and(|g| !g.hidden && st.own_video(g).is_none()))
        .collect()
}

/// "Found 312 videos for 290 games" (each game counted once).
fn offer_text(offer: &[Row]) -> String {
    let games: HashSet<GameId> = offer.iter().filter_map(|r| r.game).collect();
    let (n, g) = (offer.len(), games.len());
    if n == g {
        format!("Found {n} video{} for your games in ES-DE's media folder.", plural(n))
    } else {
        format!("Found {n} videos for {g} of your games in ES-DE's media folder.")
    }
}

/// The files that will be added, one per game.
fn chosen(rows: &[Row]) -> Vec<(GameId, PathBuf)> {
    rows.iter().filter(|r| r.ticked).filter_map(|r| Some((r.game?, r.path.clone()))).collect()
}

impl AddVideosDlg {
    pub fn new(st: &AppState) -> AddVideosDlg {
        AddVideosDlg {
            rows: vec![],
            scanning: vec![],
            picker: None,
            note: None,
            search: String::new(),
            only_without: true,
            picking: None,
            art_dev: device(st.art.art_dir()).or_else(|| st.art.art_dir().parent().and_then(device)),
            looking: None,
            offer: vec![],
            review_found: false,
        }
        .looking_in_esde(st, Some(st.paths.home.clone()))
    }

    /// Read ES-DE's videos under `home` in the background, to offer them.
    fn looking_in_esde(mut self, st: &AppState, home: Option<PathBuf>) -> AddVideosDlg {
        let Some(home) = home else { return self };
        let games = named(st);
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = st.ctx().clone();
        let started = std::thread::Builder::new().name("video-found".into()).spawn(move || {
            let dirs = crate::art::video::esde_video_dirs(&home);
            if !dirs.is_empty() {
                let _ = tx.send(scan(dirs, HashSet::new(), &games));
                ctx.request_repaint();
            }
        });
        if started.is_ok() {
            self.looking = Some(rx);
        }
        self
    }

    /// Opened to review ES-DE's videos: they are listed as soon as they are read.
    pub fn reviewing_found(mut self) -> AddVideosDlg {
        self.review_found = true;
        self
    }

    /// List the offered videos (nothing is added before "Add N videos").
    fn review(&mut self, st: &AppState) {
        let known: HashSet<PathBuf> = self.rows.iter().map(|r| r.path.clone()).collect();
        let mut rows: Vec<Row> =
            std::mem::take(&mut self.offer).into_iter().filter(|r| !known.contains(&r.path)).collect();
        keep_their_videos(&mut rows, st);
        self.rows.extend(rows);
        one_per_game(&mut self.rows);
        self.note = None;
    }

    /// Read `paths` (files or folders) in the background and add their videos.
    pub fn add_paths(&mut self, st: &AppState, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let games = named(st);
        let known: HashSet<PathBuf> = self.rows.iter().map(|r| r.path.clone()).collect();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = st.ctx().clone();
        let started = std::thread::Builder::new().name("video-match".into()).spawn(move || {
            let _ = tx.send(scan(paths, known, &games));
            ctx.request_repaint();
        });
        match started {
            Ok(_) => self.scanning.push(rx),
            Err(e) => self.note = Some(format!("Couldn't read the files: {e}")),
        }
    }

    fn poll(&mut self, st: &AppState) {
        if let Some(rx) = &self.looking {
            match rx.try_recv() {
                Ok(s) => {
                    self.looking = None;
                    self.offer = offered(s.rows, st);
                    if self.review_found {
                        self.review(st);
                    }
                }
                Err(TryRecvError::Disconnected) => self.looking = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.picker {
            match rx.try_recv() {
                Ok(paths) => {
                    self.picker = None;
                    self.add_paths(st, paths);
                }
                Err(TryRecvError::Disconnected) => self.picker = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut arrived = vec![];
        self.scanning.retain(|rx| match rx.try_recv() {
            Ok(s) => {
                arrived.push(s);
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => true,
        });
        for s in arrived {
            let known: HashSet<PathBuf> = self.rows.iter().map(|r| r.path.clone()).collect();
            let mut rows: Vec<Row> = s.rows.into_iter().filter(|r| !known.contains(&r.path)).collect();
            keep_their_videos(&mut rows, st);
            let new = rows.len();
            self.rows.extend(rows);
            one_per_game(&mut self.rows);
            self.note = match (new, s.skipped, s.capped) {
                (_, _, true) => Some(format!("Only the first {MAX_FILES} videos of that folder were read.")),
                (0, 0, _) => Some("No new videos there.".into()),
                (0, n, _) => Some(format!("No videos there ({n} other file{}).", plural(n))),
                (_, n, _) if n > 0 => Some(format!("{n} file{} weren't videos.", plural(n))),
                _ => None,
            };
        }
    }

    fn pick(&mut self, ctx: &egui::Context, folder: bool) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        let start = dirs::video_dir().or_else(dirs::home_dir);
        let started = std::thread::Builder::new().name("video-picker".into()).spawn(move || {
            let mut dlg = rfd::FileDialog::new();
            if let Some(d) = start {
                dlg = dlg.set_directory(d);
            }
            let picked = if folder {
                dlg.set_title("Choose a folder of videos").pick_folder().into_iter().collect()
            } else {
                dlg.set_title("Choose videos")
                    .add_filter("Videos", &crate::art::video::EXTS)
                    .pick_files()
                    .unwrap_or_default()
            };
            let _ = tx.send(picked);
            ctx.request_repaint();
        });
        if started.is_ok() {
            self.picker = Some(rx);
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// "1.6 GB".
fn size_text(bytes: u64) -> String {
    super::artwork::video_size_text(bytes)
}

/// Draw the screen.
pub(crate) fn add_videos_dialog(
    ctx: &egui::Context,
    st: &mut AppState,
    d: &mut AddVideosDlg,
    pal: &Pal,
    fam: &egui::FontFamily,
) -> Outcome {
    d.poll(st);
    // Files dropped on the window while the screen is open join the list.
    let dropped: Vec<PathBuf> = ctx.input(|i| {
        i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
    });
    if !dropped.is_empty() {
        d.add_paths(st, dropped);
    }
    let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
    let screen = ctx.content_rect();
    let width = (screen.width() - 80.0).clamp(760.0, 1180.0);
    let in_main = (screen.height() - 200.0).max(240.0);
    let mut out = Outcome::Keep;
    let (_, close) = modal(ctx, "ls_add_videos", pal, width, |ui| {
        title(
            ui,
            "Add videos",
            Some(
                "Lodestar matches each file to a game by its name. Check the matches, then add them. Nothing changes until you do.",
            ),
            pal,
            fam,
        );
        drop_area(ui, d, pal);
        found_offer(ui, st, d, pal);
        ui.add_space(10.0);
        let body_h = (body_height(ui, in_main) - 8.0).max(200.0);
        ui.horizontal_top(|ui| {
            let left_w = (ui.available_width() * 0.58).floor();
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(vec2(left_w, body_h), column, |ui| {
                ui.set_width(left_w);
                ui.set_min_height(body_h);
                files_column(ui, st, d, body_h, pal);
            });
            ui.add_space(14.0);
            let right_w = ui.available_width();
            ui.allocate_ui_with_layout(vec2(right_w, body_h), column, |ui| {
                ui.set_width(right_w);
                games_column(ui, st, d, body_h, pal);
            });
        });
        let add = chosen(&d.rows);
        let label = match add.len() {
            0 => "Add videos".to_string(),
            1 => "Add 1 video".to_string(),
            n => format!("Add {n} videos"),
        };
        let clicked = footer(ui, pal, Buttons::primary(&label, !add.is_empty()).cancel("Cancel"), |ui| {
            summary(ui, d, &add, pal);
        });
        if clicked.primary {
            st.add_videos(add);
            out = Outcome::Close;
        }
        if clicked.cancel {
            out = Outcome::Close;
        }
    });
    if hovering_files {
        drop_note(ctx, pal);
    }
    if close && d.picker.is_none() {
        out = Outcome::Close;
    }
    out
}

/// The dashed area: drop here, or choose files / a folder.
fn drop_area(ui: &mut Ui, d: &mut AddVideosDlg, pal: &Pal) {
    let frame = egui::Frame::new()
        .fill(mix(pal.surface_alt, pal.bg, 0.4))
        .corner_radius(6)
        .stroke(Stroke::new(1.0, with_alpha(pal.border, 230)))
        .inner_margin(egui::Margin::symmetric(14, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r, Icon::Download, pal.dim);
            ui.label(RichText::new("Drop video files or a folder here").size(14.0).color(pal.text));
            if !d.scanning.is_empty() {
                lazy_spinner(ui, 12.0, pal.accent);
                ui.label(RichText::new("Reading the files…").size(12.0).color(pal.dim));
            } else if let Some(n) = &d.note {
                ui.label(RichText::new(n).size(12.0).color(pal.dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = d.picker.is_some();
                if ui.add_enabled(!busy, egui::Button::new("Choose folder…").min_size(vec2(0.0, 28.0))).clicked() {
                    d.pick(ui.ctx(), true);
                }
                if ui.add_enabled(!busy, egui::Button::new("Choose files…").min_size(vec2(0.0, 28.0))).clicked() {
                    d.pick(ui.ctx(), false);
                }
            });
        });
    });
}

/// "Found 312 videos … in ES-DE's media folder. Review them" while there is an offer.
fn found_offer(ui: &mut Ui, st: &AppState, d: &mut AddVideosDlg, pal: &Pal) {
    if d.offer.is_empty() {
        return;
    }
    ui.add_space(6.0);
    let frame = egui::Frame::new()
        .fill(with_alpha(pal.accent, 28))
        .corner_radius(6)
        .stroke(Stroke::new(1.0, with_alpha(pal.accent, 120)))
        .inner_margin(egui::Margin::symmetric(14, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), r, Icon::Folder, pal.accent);
            let folder = d.offer[0].path.parent().and_then(Path::parent).and_then(Path::parent);
            let label = ui.label(RichText::new(offer_text(&d.offer)).size(13.5).color(pal.text));
            if let Some(f) = folder {
                label.on_hover_text(f.display().to_string());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new("Review them").min_size(vec2(0.0, 28.0))).clicked() {
                    d.review(st);
                }
            });
        });
    });
}

/// The files, in three groups.
fn files_column(ui: &mut Ui, st: &mut AppState, d: &mut AddVideosDlg, h: f32, pal: &Pal) {
    if d.rows.is_empty() {
        let msg = if !d.scanning.is_empty() {
            "Reading the files…"
        } else {
            "No videos yet. Drop some here, or choose files or a folder. Videos named after the game \
             (or, for consoles, after the ROM, as ES-DE names them) are matched at once."
        };
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(ui.available_width() * 0.85);
            ui.label(RichText::new(msg).size(13.0).color(pal.dim));
        });
        return;
    }
    egui::ScrollArea::vertical().id_salt("ls_add_videos_files").max_height(h).auto_shrink([false, false]).show(
        ui,
        |ui| {
            let groups: [(&str, &str, &[How]); 3] = [
                ("Matched", "ticked ones are added", &[How::Sure, How::Chosen]),
                ("Check these", "close guesses: tick the right ones", &[How::Guess]),
                ("Left over", "drag each onto its game, or pick it", &[How::Left]),
            ];
            for (label, note, hows) in groups {
                let idx: Vec<usize> = (0..d.rows.len()).filter(|&i| hows.contains(&d.rows[i].how)).collect();
                if idx.is_empty() {
                    continue;
                }
                let colour = if label == "Check these" { GUESS } else { pal.text };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{label} ({})", idx.len())).size(14.5).color(colour));
                    ui.label(RichText::new(note).size(12.0).color(pal.dim));
                });
                let sep = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), sep, Stroke::new(1.0, with_alpha(pal.border, 160)));
                ui.add_space(4.0);
                for i in idx {
                    file_row(ui, st, d, i, pal);
                }
                ui.add_space(10.0);
            }
        },
    );
}

/// One file: tick, name, the game it goes to (or what to do), size. Left-over and guessed files
/// can be dragged onto a game.
fn file_row(ui: &mut Ui, st: &mut AppState, d: &mut AddVideosDlg, i: usize, pal: &Pal) {
    let row = d.rows[i].clone();
    let picking = d.picking == Some(i);
    let h = 42.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    if picking {
        ui.painter().rect_filled(rect, 4.0, with_alpha(pal.accent, 40));
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, pal.accent), StrokeKind::Inside);
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(4.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    ui.horizontal_centered(|ui| {
        let mut t = row.ticked;
        let can_tick = row.game.is_some();
        if ui.add_enabled(can_tick, egui::Checkbox::without_text(&mut t)).changed() {
            d.rows[i].ticked = t;
            if t {
                // One file per game: ticking this one unticks the other.
                let g = row.game;
                for (j, r) in d.rows.iter_mut().enumerate() {
                    if j != i && r.game == g {
                        r.ticked = false;
                    }
                }
            }
        }
        // The file's name doubles as the drag handle.
        let name_w = (ui.available_width() * 0.42).max(120.0);
        let id = ui.scope_id().with(("ls_add_videos_row", i));
        ui.allocate_ui(vec2(name_w, h), |ui| {
            ui.set_width(name_w);
            ui.dnd_drag_source(id, i, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(row.file_name()).size(12.0).monospace().color(pal.dim))
                        .truncate()
                        .selectable(false),
                )
                .on_hover_text(format!("{}\nDrag onto a game to put it there", row.path.display()));
            });
        });
        ui.label(RichText::new("→").size(14.0).color(pal.dim));
        match row.game.and_then(|g| st.library.get(g)) {
            Some(g) => {
                let cover = g.art.cover.clone();
                let name = g.display_name().to_string();
                let had = st.own_video(g).is_some();
                let (cr, _) = ui.allocate_exact_size(vec2(24.0, 36.0), Sense::hover());
                if let Some(t) = cover.and_then(|c| st.images.get(&c, ImgSize::Icon)) {
                    paint_cover(ui.painter(), cr, &t, 2.0, Color32::WHITE, vec2(0.5, 0.5));
                } else {
                    ui.painter().rect_filled(cr, 2.0, pal.surface_alt);
                }
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(RichText::new(&name).size(13.5).color(pal.text)).truncate());
                    ui.horizontal(|ui| {
                        if row.how == How::Guess {
                            ui.label(RichText::new("Best guess").size(11.0).color(GUESS));
                        }
                        if had {
                            let note =
                                if row.ticked { "replaces its video" } else { "has a video: tick to replace it" };
                            ui.label(RichText::new(note).size(11.0).color(pal.dim));
                        }
                        let change = if picking { "Picking…" } else { "Change…" };
                        if ui
                            .add(
                                egui::Label::new(RichText::new(change).size(11.0).color(pal.accent))
                                    .sense(Sense::click()),
                            )
                            .clicked()
                        {
                            d.picking = if picking { None } else { Some(i) };
                        }
                    });
                });
            }
            None => {
                let label = if picking { "Now click its game →" } else { "Pick a game…" };
                if ui.add(egui::Button::new(label).min_size(vec2(150.0, 26.0))).clicked() {
                    d.picking = if picking { None } else { Some(i) };
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(size_text(row.size)).size(12.0).color(pal.dim));
        });
    });
}

/// "Your games": a search, a filter and the list; each game takes a dragged file, or the
/// file being picked for when clicked.
fn games_column(ui: &mut Ui, st: &mut AppState, d: &mut AddVideosDlg, h: f32, pal: &Pal) {
    let frame = egui::Frame::new()
        .fill(mix(pal.surface_alt, pal.bg, 0.4))
        .corner_radius(6)
        .stroke(Stroke::new(1.0, with_alpha(pal.border, 200)))
        .inner_margin(egui::Margin::same(10));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(h - 20.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Your games").size(14.5).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = match d.picking.and_then(|i| d.rows.get(i)) {
                    Some(r) => format!("Click the game for {}", r.file_name()),
                    None => "Drop a file on a game".into(),
                };
                ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(pal.dim)).truncate());
            });
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut d.search)
                .hint_text("Search your games")
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6)),
        );
        ui.add_space(4.0);
        let without = st.library.games.iter().filter(|g| !g.hidden && st.own_video(g).is_none()).count();
        ui.horizontal(|ui| {
            if ui.selectable_label(d.only_without, format!("Without a video ({without})")).clicked() {
                d.only_without = true;
            }
            if ui.selectable_label(!d.only_without, "All games").clicked() {
                d.only_without = false;
            }
        });
        ui.add_space(4.0);
        let mut list: Vec<usize> = (0..st.library.games.len())
            .filter(|&i| {
                let g = &st.library.games[i];
                !g.hidden && (!d.only_without || st.own_video(g).is_none())
            })
            .collect();
        let q = d.search.trim();
        if q.is_empty() {
            list.sort_by(|&a, &b| {
                crate::names::cmp_names(&st.library.games[a].sort_name, &st.library.games[b].sort_name)
            });
        } else {
            let mut scored: Vec<(i32, usize)> = list
                .into_iter()
                .filter_map(|i| crate::search::score(q, st.library.games[i].display_name()).map(|s| (s, i)))
                .collect();
            scored.sort_by_key(|s| std::cmp::Reverse(s.0));
            list = scored.into_iter().map(|(_, i)| i).collect();
        }
        let row_h = 46.0;
        egui::ScrollArea::vertical().id_salt("ls_add_videos_games").auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            list.len(),
            |ui, range| {
                for &gi in &list[range] {
                    game_row(ui, st, d, gi, row_h, pal);
                }
            },
        );
    });
}

fn game_row(ui: &mut Ui, st: &mut AppState, d: &mut AddVideosDlg, gi: usize, h: f32, pal: &Pal) {
    let (id, name, cover, has) = {
        let g = &st.library.games[gi];
        (g.id, g.display_name().to_string(), g.art.cover.clone(), st.own_video(g).is_some())
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let dragged = resp.dnd_hover_payload::<usize>().map(|i| *i);
    let p = ui.painter();
    if dragged.is_some() {
        p.rect_filled(rect, 5.0, with_alpha(pal.accent, 60));
        p.rect_stroke(rect, 5.0, Stroke::new(2.0, pal.accent), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, 5.0, pal.hover);
    }
    let cr = Rect::from_min_size(rect.min + vec2(8.0, 4.0), vec2(26.0, 38.0));
    if let Some(t) = cover.and_then(|c| st.images.get(&c, ImgSize::Icon)) {
        paint_cover(p, cr, &t, 2.0, Color32::WHITE, vec2(0.5, 0.5));
    } else {
        p.rect_filled(cr, 2.0, pal.surface_alt);
    }
    let tx = cr.right() + 10.0;
    let font = egui::FontId::proportional(13.5);
    let text_w = rect.right() - tx - 8.0;
    let gal = p.layout(name, font, pal.text, text_w);
    let sub = match dragged {
        Some(_) => Some(("Release to add the video here", pal.accent)),
        None if has => Some(("has a video", pal.dim)),
        None => None,
    };
    let y = if sub.is_some() { rect.center().y - 9.0 } else { rect.center().y };
    p.galley(egui::pos2(tx, y - gal.size().y / 2.0), gal, pal.text);
    if let Some((s, c)) = sub {
        p.text(
            egui::pos2(tx, rect.center().y + 10.0),
            egui::Align2::LEFT_CENTER,
            s,
            egui::FontId::proportional(11.5),
            c,
        );
    }
    let target =
        resp.dnd_release_payload::<usize>().map(|i| *i).or_else(|| resp.clicked().then_some(d.picking).flatten());
    if let Some(i) = target
        && let Some(r) = d.rows.get_mut(i)
    {
        r.place(id);
        for (j, other) in d.rows.iter_mut().enumerate() {
            if j != i && other.game == Some(id) {
                other.ticked = false;
            }
        }
        d.picking = None;
    }
}

/// "21 videos · 1.6 GB · no extra space (same drive)".
fn summary(ui: &mut Ui, d: &AddVideosDlg, add: &[(GameId, PathBuf)], pal: &Pal) {
    if add.is_empty() {
        return;
    }
    let rows: Vec<&Row> = d.rows.iter().filter(|r| r.ticked && r.game.is_some()).collect();
    let total: u64 = rows.iter().map(|r| r.size).sum();
    let other_drive: u64 = rows.iter().filter(|r| Some(r.dev) != d.art_dev).map(|r| r.size).sum();
    let space = if other_drive == 0 {
        "no extra space (same drive)".to_string()
    } else {
        format!("{} more (copied from another drive)", size_text(other_drive))
    };
    ui.vertical(|ui| {
        ui.label(RichText::new(format!("{} video{} · {}", add.len(), plural(add.len()), size_text(total))).size(13.5));
        ui.label(RichText::new(format!("Lodestar keeps its own copy: {space}")).size(11.5).color(pal.dim))
            .on_hover_text("Moving or deleting your files later changes nothing for Lodestar.");
    });
}

/// Over everything while files are dragged over the window.
fn drop_note(ctx: &egui::Context, pal: &Pal) {
    let r = ctx.content_rect();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ls_add_videos_drop")));
    p.rect_stroke(r.shrink(6.0), 10.0, Stroke::new(3.0, pal.accent), StrokeKind::Inside);
    p.text(
        egui::pos2(r.center().x, r.top() + 40.0),
        egui::Align2::CENTER_CENTER,
        "Drop to add these videos",
        egui::FontId::proportional(18.0),
        pal.text,
    );
}

impl DesktopUi {
    /// Controller mode asked for Add videos or Add music (`AppState::desktop_open`): it opens
    /// on top of whatever was open, ES-DE's videos listed when asked to review them.
    pub(super) fn opened_from_controller(&mut self, st: &mut AppState) {
        use crate::app::DesktopOpen;
        let Some(open) = st.desktop_open.take() else { return };
        let review = match open {
            DesktopOpen::AddVideos => false,
            DesktopOpen::ReviewFoundVideos => true,
            DesktopOpen::AddMusic => return self.open_add_music(st),
            DesktopOpen::GamerCardLook => return self.open_card_looks(st),
        };
        // Already open (left there by an earlier visit): it keeps its list.
        let d = self.dlg.add_videos.take().unwrap_or_else(|| AddVideosDlg::new(st));
        let mut d = if review { d.reviewing_found() } else { d };
        if d.review_found && d.looking.is_none() && !d.offer.is_empty() {
            d.review(st); // the offer came in while the screen was open
        }
        self.dlg.add_videos = Some(d);
    }

    /// Video files (or folders) dropped on the main window with no dialog open: the Add videos
    /// screen opens, and reads them itself (it takes the window's drops this same frame).
    pub(super) fn videos_dropped(&mut self, ctx: &egui::Context, st: &AppState) {
        if self.dlg.any_open() || self.dlg.add_videos.is_some() {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect()
        });
        if !dropped.iter().any(|p| p.is_dir() || crate::art::video::is_video_name(p)) {
            return;
        }
        self.dlg.add_videos = Some(AddVideosDlg::new(st));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, size: u64, found: Found) -> Row {
        Row::new(PathBuf::from(format!("/v/{name}")), size, 1, found)
    }

    #[test]
    fn sure_matches_come_ticked_guesses_and_leftovers_not() {
        let rows = [row("a.mp4", 1, Found::Sure(1)), row("b.mp4", 1, Found::Guess(2)), row("c.mp4", 1, Found::None)];
        assert_eq!(rows.iter().map(|r| r.ticked).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(chosen(&rows), vec![(1, PathBuf::from("/v/a.mp4"))]);
    }

    #[test]
    fn two_files_for_one_game_keep_the_biggest_ticked() {
        let mut rows = vec![row("snap.mp4", 5, Found::Sure(1)), row("trailer.mp4", 90, Found::Sure(1))];
        one_per_game(&mut rows);
        assert_eq!(chosen(&rows), vec![(1, PathBuf::from("/v/trailer.mp4"))]);
        // Placing a left-over file ticks it.
        let mut r = row("x.mp4", 3, Found::None);
        assert!(!r.ticked && r.game.is_none());
        r.place(7);
        assert!(r.ticked && r.game == Some(7) && r.how == How::Chosen);
    }

    #[test]
    fn esde_videos_are_offered_and_listed_only_when_asked() {
        use crate::model::{ScannedGame, Source};
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let games = ["Chrono Trigger", "Halo", "Doom"].map(|n| ScannedGame::new(Source::Steam, n, n));
        st.db.merge_scan(&games, &[Source::Steam]).unwrap();
        st.library = crate::library::Library::new(st.db.load_all().unwrap());
        let id = |n: &str| st.library.games.iter().find(|g| g.name == n).unwrap().id;
        let (chrono, halo) = (id("Chrono Trigger"), id("Halo"));
        let own = dir.path().join("own.mp4");
        std::fs::write(&own, b"x").unwrap();
        st.db.set_user_art_slot(halo, |a| a.video = Some(own.clone())).unwrap();
        st.library = crate::library::Library::new(st.db.load_all().unwrap());
        let home = dir.path().join("home");
        let videos = home.join("ES-DE/downloaded_media/snes/videos");
        std::fs::create_dir_all(&videos).unwrap();
        for f in ["Chrono Trigger (USA).mp4", "Halo.mp4", "Not In The Library.mp4"] {
            std::fs::write(videos.join(f), b"x").unwrap();
        }
        let read = |d: &mut AddVideosDlg| {
            let start = std::time::Instant::now();
            while d.looking.is_some() && start.elapsed() < std::time::Duration::from_secs(10) {
                d.poll(&st);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut d = AddVideosDlg::new(&st).looking_in_esde(&st, Some(home.clone()));
        read(&mut d);
        // Only the video for a game without one is offered, and nothing is listed yet.
        assert_eq!(d.offer.iter().map(|r| r.game).collect::<Vec<_>>(), [Some(chrono)]);
        assert!(d.rows.is_empty() && chosen(&d.rows).is_empty());
        assert_eq!(offer_text(&d.offer), "Found 1 video for your games in ES-DE's media folder.");
        d.review(&st);
        assert!(d.offer.is_empty());
        assert_eq!(chosen(&d.rows), [(chrono, videos.join("Chrono Trigger (USA).mp4"))]);
        // Opened to review them (from controller mode): listed as soon as they are read.
        let mut d = AddVideosDlg::new(&st).looking_in_esde(&st, Some(home)).reviewing_found();
        read(&mut d);
        assert_eq!(chosen(&d.rows), [(chrono, videos.join("Chrono Trigger (USA).mp4"))]);
        // Without ES-DE there is nothing to offer.
        let mut d = AddVideosDlg::new(&st).looking_in_esde(&st, Some(dir.path().join("nobody")));
        read(&mut d);
        assert!(d.offer.is_empty());
    }

    #[test]
    fn controller_mode_opens_the_screen_once() {
        use crate::app::DesktopOpen;
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(dir.path());
        let mut ui = DesktopUi::new();
        ui.opened_from_controller(&mut st);
        assert!(ui.dlg.add_videos.is_none(), "nothing asked");
        st.desktop_open = Some(DesktopOpen::ReviewFoundVideos);
        ui.opened_from_controller(&mut st);
        assert!(ui.dlg.add_videos.as_ref().is_some_and(|d| d.review_found));
        assert_eq!(st.desktop_open, None, "taken");
        // Asked again with the screen still open: the same screen, its list kept.
        ui.dlg.add_videos.as_mut().unwrap().note = Some("kept".into());
        st.desktop_open = Some(DesktopOpen::AddVideos);
        ui.opened_from_controller(&mut st);
        assert!(ui.dlg.add_videos.as_ref().is_some_and(|d| d.note.as_deref() == Some("kept")));
        ui.dlg.add_videos = None;
        st.desktop_open = Some(DesktopOpen::AddVideos);
        ui.opened_from_controller(&mut st);
        assert!(ui.dlg.add_videos.as_ref().is_some_and(|d| !d.review_found));
    }

    #[test]
    fn a_folder_is_read_with_its_subfolders_and_only_videos_count() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("downloaded_media/snes/videos");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Chrono Trigger (USA).mp4"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(tmp.path().join(".hidden")).unwrap();
        std::fs::write(tmp.path().join(".hidden/secret.mp4"), b"x").unwrap();
        let games = vec![Named { id: 4, name: "Chrono Trigger".into(), roms: vec![] }];
        let s = scan(vec![tmp.path().to_path_buf(), tmp.path().join("cover.png")], HashSet::new(), &games);
        assert_eq!(s.rows.len(), 1, "{:?}", s.rows);
        assert_eq!(s.rows[0].game, Some(4));
        assert_eq!(s.skipped, 1, "the missing picture given by name");
        // Files already listed aren't added twice.
        let known: HashSet<PathBuf> = [dir.join("Chrono Trigger (USA).mp4")].into();
        assert!(scan(vec![tmp.path().to_path_buf()], known, &games).rows.is_empty());
    }
}
