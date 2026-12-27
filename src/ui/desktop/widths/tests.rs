use super::*;
use crate::config::DesktopView;
use crate::library::Library;
use crate::model::Source;
use crate::theme::parts::Part;
use crate::ui::desktop::settings;
use crate::ui::desktop::tests::{drawn_at, fake_game, frame_of, window};
use egui::{Event, PointerButton, pos2};

/// The desktop window over a home of its own, drawn frame by frame.
struct Window {
    ui: DesktopUi,
    st: AppState,
    width: f32,
    /// What the panels' ids start from.
    root: Id,
    dir: tempfile::TempDir,
}

impl Window {
    fn new(view: DesktopView) -> Window {
        let dir = tempfile::tempdir().unwrap();
        let st = AppState::for_test(dir.path());
        let mut w = Window::over(st, dir);
        w.st.config.desktop.view = view;
        w.settle();
        w
    }

    fn over(mut st: AppState, dir: tempfile::TempDir) -> Window {
        st.library = Library::new((1..=30).map(|i| fake_game(i, &format!("Game {i}"), Source::Steam)).collect());
        Window { ui: DesktopUi::new(), st, width: 1480.0, root: Id::NULL, dir }
    }

    /// Quit and start again: only what is in the settings file is left.
    fn restart(mut self) -> Window {
        self.st.save_config();
        let Window { width, dir, st, .. } = self;
        drop(st);
        let mut w = Window { width, ..Window::over(AppState::for_test_from_saved(dir.path()), dir) };
        w.settle();
        w
    }

    fn input(&self, events: Vec<Event>) -> egui::RawInput {
        egui::RawInput { events, ..window(self.width) }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let ctx = self.st.ctx().clone();
        let mut out = ctx.run_ui(self.input(events), |ui| {
            self.root = ui.scope_id();
            self.ui.show(ui, &mut self.st);
        });
        out.textures_delta.clear();
    }

    /// Enough frames for a panel to slide in or out.
    fn settle(&mut self) {
        for _ in 0..30 {
            self.frame(vec![]);
        }
    }

    fn resize(&mut self, width: f32) {
        self.width = width;
        self.settle();
    }

    fn theme(&mut self, key: &str) {
        self.st.use_theme(Part::Desktop, key);
        assert_eq!(self.st.desktop_theme.key, key);
        self.settle();
    }

    fn drawn(&self, panel: SidePanel) -> Rect {
        let salt = match panel {
            SidePanel::Sidebar => "ls_explorer",
            SidePanel::List => "ls_details_list",
            SidePanel::Details => "ls_details_panel",
        };
        PanelState::load(self.st.ctx(), self.root.with(salt)).expect("the panel was drawn").outer_rect
    }

    /// How wide the panel was drawn.
    fn width_of(&self, panel: SidePanel) -> f32 {
        self.drawn(panel).width()
    }

    /// The width in the settings for the theme in use.
    fn kept(&self, panel: SidePanel) -> Option<f32> {
        self.st.config.desktop.panel_width(self.st.desktop_identity().unwrap(), panel)
    }

    /// Take the panel's edge, from inside it, and move it until the panel is `by` wider.
    fn pull(&mut self, panel: SidePanel, by: f32) -> Pos2 {
        let r = self.drawn(panel);
        let (edge, out) = if panel == SidePanel::Details { (r.left(), -1.0) } else { (r.right(), 1.0) };
        let at = |t: f32| pos2(edge + out * by * t, 500.0);
        let grab = pos2(edge - out * 2.0, 500.0);
        self.frame(vec![Event::PointerMoved(grab)]);
        self.frame(vec![button(grab, true)]);
        for i in 1..=8 {
            self.frame(vec![Event::PointerMoved(at(i as f32 / 8.0))]);
        }
        at(1.0)
    }

    /// Open Settings → Appearance: where the button for the usual widths is, if it is offered.
    fn reset_button(&mut self) -> Option<Rect> {
        self.ui.dlg.settings = Some(settings::SettingsDlg::new(settings::Tab::Appearance));
        self.settle();
        let input = self.input(vec![]);
        let shown = frame_of(&mut self.ui, &mut self.st, input);
        let row = drawn_at(&shown, "Back to the usual panel widths")?;
        shown.iter().find(|(r, g)| g.text() == "Reset" && r.y_range().intersects(row.y_range())).map(|(r, _)| *r)
    }

    /// Flick the panel shut: the last move and the release arrive in one frame.
    fn flick_shut(&mut self, panel: SidePanel) {
        self.pull(panel, -20.0);
        let at = pos2(if panel == SidePanel::Details { self.width - 5.0 } else { 5.0 }, 500.0);
        self.frame(vec![Event::PointerMoved(at), button(at, false)]);
        self.settle();
    }

    /// Pull the closed sidebar open from the window's edge, `step` points a frame, and let it go
    /// after `hold` more frames.
    fn pull_open(&mut self, to: f32, step: f32, hold: usize) {
        self.frame(vec![Event::PointerMoved(pos2(2.0, 500.0))]);
        self.frame(vec![button(pos2(2.0, 500.0), true)]);
        for i in 1..=(to / step).ceil() as usize {
            self.frame(vec![Event::PointerMoved(pos2((i as f32 * step).min(to), 500.0))]);
        }
        for _ in 0..hold {
            self.frame(vec![]);
        }
        self.frame(vec![button(pos2(to, 500.0), false)]);
        self.settle();
    }

    fn drag(&mut self, panel: SidePanel, by: f32) {
        let at = self.pull(panel, by);
        self.frame(vec![button(at, false)]);
        self.settle();
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0
}

#[test]
fn a_dragged_width_is_there_again_after_a_restart() {
    for (view, panel) in [
        (DesktopView::Grid, SidePanel::Sidebar),
        (DesktopView::List, SidePanel::Sidebar),
        (DesktopView::Details, SidePanel::Sidebar),
        (DesktopView::Grid, SidePanel::Details),
        (DesktopView::List, SidePanel::Details),
        (DesktopView::Details, SidePanel::List),
    ] {
        let mut w = Window::new(view);
        let usual = w.width_of(panel);
        w.drag(panel, 70.0);
        assert!(near(w.width_of(panel), usual + 70.0), "{view:?} {panel:?}: {}", w.width_of(panel));
        assert!(w.ui.config_dirty.is_some(), "the settings are saved soon after");
        let dragged = w.width_of(panel);
        let w = w.restart();
        assert_eq!(w.width_of(panel), dragged, "{view:?} {panel:?}");
        let others = [SidePanel::Sidebar, SidePanel::List, SidePanel::Details].into_iter().filter(|p| *p != panel);
        assert!(others.into_iter().all(|p| w.kept(p).is_none()), "{view:?} {panel:?}");
    }
}

/// The first frame already has the kept width: nothing jumps at the start.
#[test]
fn the_window_opens_at_the_kept_width() {
    let mut w = Window::new(DesktopView::Grid);
    w.drag(SidePanel::Sidebar, 50.0);
    let dragged = w.kept(SidePanel::Sidebar).expect("kept");
    w.st.save_config();
    let Window { dir, st, .. } = w;
    drop(st);
    let mut w = Window::over(AppState::for_test_from_saved(dir.path()), dir);
    w.frame(vec![]);
    assert_eq!(w.width_of(SidePanel::Sidebar), dragged);
}

#[test]
fn a_width_is_kept_only_once_the_edge_is_let_go() {
    let mut w = Window::new(DesktopView::Grid);
    let usual = w.width_of(SidePanel::Sidebar);
    let at = w.pull(SidePanel::Sidebar, 60.0);
    assert!(w.st.config.desktop.theme_choices.is_empty() && w.ui.config_dirty.is_none(), "while it is dragged");
    w.frame(vec![button(at, false)]);
    let kept = w.kept(SidePanel::Sidebar).expect("kept");
    assert!(near(kept, usual + 60.0), "{kept}");
}

/// Without a drag nothing is kept and no panel is anywhere but where it was, whatever the
/// window's size, the view, the theme, or a click on an edge.
#[test]
fn nothing_is_kept_without_a_drag() {
    let mut w = Window::new(DesktopView::Grid);
    w.theme("Lodestar");
    let usual = w.width_of(SidePanel::Sidebar);
    let before = toml::to_string_pretty(&w.st.config).unwrap();
    for width in [900.0, 700.0, 2400.0, 1480.0] {
        for view in [DesktopView::Grid, DesktopView::List, DesktopView::Details] {
            w.st.config.desktop.view = view;
            w.resize(width);
        }
    }
    w.theme("Lodestar Ambient");
    w.theme("Lodestar");
    w.st.config.desktop.view = DesktopView::Grid;
    w.settle();
    let edge = pos2(w.drawn(SidePanel::Sidebar).right(), 500.0);
    w.frame(vec![Event::PointerMoved(edge)]);
    w.frame(vec![button(edge, true)]);
    w.frame(vec![button(edge, false)]);
    w.settle();
    assert_eq!(w.width_of(SidePanel::Sidebar), usual);
    assert_eq!(toml::to_string_pretty(&w.st.config).unwrap(), before);
}

#[test]
fn each_theme_has_its_own_widths() {
    let mut w = Window::new(DesktopView::Grid);
    let widths = |w: &Window| (w.width_of(SidePanel::Sidebar), w.width_of(SidePanel::Details));
    let usual = widths(&w);
    w.drag(SidePanel::Sidebar, 80.0);
    w.drag(SidePanel::Details, -40.0);
    let first = widths(&w);
    assert!(near(first.0, usual.0 + 80.0) && near(first.1, usual.1 - 40.0), "{first:?}");
    w.theme("Lodestar Ambient");
    assert_eq!(widths(&w), usual);
    w.drag(SidePanel::Sidebar, 30.0);
    let second = widths(&w);
    assert!(near(second.0, usual.0 + 30.0) && second.1 == usual.1, "{second:?}");
    w.theme("Lodestar");
    assert_eq!(widths(&w), first);
    w.theme("Lodestar Ambient");
    assert_eq!(widths(&w.restart()), second);
}

/// Also when the theme changes before another frame is drawn.
#[test]
fn a_theme_changed_right_after_a_drag_has_its_usual_width() {
    let mut w = Window::new(DesktopView::Grid);
    let usual = w.width_of(SidePanel::Sidebar);
    let at = w.pull(SidePanel::Sidebar, 80.0);
    w.frame(vec![button(at, false)]);
    w.theme("Lodestar Ambient");
    assert_eq!(w.width_of(SidePanel::Sidebar), usual);
}

/// A small window draws a kept width smaller but doesn't change it, not even when the player
/// pulls at the edge without room to move it.
#[test]
fn a_width_the_window_forced_is_never_kept() {
    let mut w = Window::new(DesktopView::Grid);
    w.drag(SidePanel::Details, 200.0);
    let dragged = w.kept(SidePanel::Details).expect("kept");
    assert!(near(dragged, 580.0), "{dragged}");
    w.resize(900.0);
    let forced = 900.0 - w.width_of(SidePanel::Sidebar) - 240.0;
    assert_eq!(w.width_of(SidePanel::Details), forced, "the games keep 240");
    w.drag(SidePanel::Details, 90.0);
    assert_eq!(w.kept(SidePanel::Details), Some(dragged));
    w.resize(2400.0);
    assert_eq!(w.width_of(SidePanel::Details), dragged);
    w.resize(900.0);
    let mut w = w.restart();
    assert_eq!(w.width_of(SidePanel::Details), forced);
    w.resize(1480.0);
    assert_eq!(w.width_of(SidePanel::Details), dragged);
    // A drag there is a choice like any other.
    w.resize(900.0);
    w.drag(SidePanel::Details, -60.0);
    let chosen = w.kept(SidePanel::Details).expect("kept");
    assert!(near(chosen, forced - 60.0), "{chosen}");
}

/// The widest sidebar and list leave a page beside them in the smallest window, and an edge
/// stops there when it is dragged.
#[test]
fn wide_panels_leave_the_page_its_room_in_a_small_window() {
    let mut w = Window::new(DesktopView::Details);
    w.drag(SidePanel::Sidebar, 400.0);
    w.drag(SidePanel::List, 400.0);
    let kept = (w.kept(SidePanel::Sidebar), w.kept(SidePanel::List));
    assert_eq!(kept, (Some(380.0), Some(520.0)));
    w.resize(900.0);
    let page = |w: &Window| w.width - w.width_of(SidePanel::Sidebar) - w.width_of(SidePanel::List);
    assert_eq!(page(&w), 230.0, "the list is not under its usual width");
    w.resize(1000.0);
    assert_eq!(page(&w), 240.0);
    assert_eq!((w.kept(SidePanel::Sidebar), w.kept(SidePanel::List)), kept);
    w.drag(SidePanel::List, -20.0);
    let at = w.pull(SidePanel::List, 200.0);
    w.frame(vec![button(at, false)]);
    assert_eq!(page(&w), 240.0);
    w.settle();
    assert_eq!(page(&w), 240.0);
}

/// Beside a wide sidebar the grid keeps its room, and so does the details panel at its narrowest.
#[test]
fn a_wide_sidebar_leaves_the_games_and_the_details_panel_their_room() {
    let mut w = Window::new(DesktopView::Grid);
    w.drag(SidePanel::Sidebar, 400.0);
    w.resize(800.0);
    assert_eq!((w.width_of(SidePanel::Sidebar), w.width_of(SidePanel::Details)), (340.0, 220.0));
    assert_eq!(w.kept(SidePanel::Sidebar), Some(380.0));
}

/// Settings → Appearance has the way back, only while the theme in use has a dragged panel, and
/// it changes no other theme.
#[test]
fn settings_bring_the_usual_widths_back() {
    let mut w = Window::new(DesktopView::Grid);
    w.st.config.desktop.own_windows = false;
    let usual = (w.width_of(SidePanel::Sidebar), w.width_of(SidePanel::Details));
    w.drag(SidePanel::Sidebar, 90.0);
    w.theme("Lodestar Ambient");
    assert!(w.reset_button().is_none(), "nothing was dragged in this theme");
    w.ui.dlg.settings = None;
    w.settle();
    w.drag(SidePanel::Sidebar, 50.0);
    w.drag(SidePanel::Details, -30.0);
    let reset = w.reset_button().expect("offered").center();
    w.frame(vec![Event::PointerMoved(reset)]);
    w.frame(vec![button(reset, true)]);
    w.ui.config_dirty = None;
    w.frame(vec![button(reset, false)]);
    assert!(w.ui.config_dirty.is_some(), "the settings are saved soon after");
    assert!(w.reset_button().is_none(), "nothing left to bring back");
    w.ui.dlg.settings = None;
    w.settle();
    assert_eq!((w.width_of(SidePanel::Sidebar), w.width_of(SidePanel::Details)), usual);
    w.theme("Lodestar");
    assert!(near(w.width_of(SidePanel::Sidebar), usual.0 + 90.0));
}

/// Pulling the edge past the smallest width closes the panel, as it always did, slowly or in
/// one flick; shown again, it is as wide as before.
#[test]
fn a_panel_hidden_and_shown_again_has_its_kept_width() {
    for (panel, flick) in [
        (SidePanel::Sidebar, false),
        (SidePanel::Sidebar, true),
        (SidePanel::Details, false),
        (SidePanel::Details, true),
    ] {
        let mut w = Window::new(DesktopView::Grid);
        w.drag(panel, 60.0);
        let dragged = w.width_of(panel);
        if flick {
            w.flick_shut(panel);
        } else {
            w.drag(panel, 40.0 - dragged);
        }
        let shown = w.st.config.desktop.show_sidebar && w.st.config.desktop.show_details_panel;
        assert!(!shown, "{panel:?} is closed");
        assert_eq!(w.kept(panel), Some(dragged), "{panel:?}");
        let mut w = w.restart();
        w.st.config.desktop.show_sidebar = true;
        w.st.config.desktop.show_details_panel = true;
        w.settle();
        assert_eq!(w.width_of(panel), dragged, "{panel:?}");
    }
}

/// Without a kept width to go back to, a panel dragged shut opens at its usual one, not as
/// narrow as the drag left it.
#[test]
fn a_panel_dragged_shut_opens_at_its_usual_width() {
    for panel in [SidePanel::Sidebar, SidePanel::Details] {
        let mut w = Window::new(DesktopView::Grid);
        let usual = w.width_of(panel);
        w.flick_shut(panel);
        w.st.config.desktop.show_sidebar = true;
        w.st.config.desktop.show_details_panel = true;
        w.settle();
        assert_eq!((w.width_of(panel), w.kept(panel)), (usual, None), "{panel:?}");
    }
}

/// A sidebar pulled open from the window's edge is as wide as the pointer left it, as far as its
/// contents allow, also when it was never open since the start or is let go while it still
/// slides; that width is kept, for this theme only.
#[test]
fn a_sidebar_pulled_open_keeps_its_width() {
    for open_before in [false, true] {
        for step in [20.0, 80.0, 200.0] {
            for to in [200.0, 300.0, 380.0, 600.0] {
                for hold in [0, 3, 12] {
                    let case = format!("open before {open_before}, {step} a frame to {to}, held {hold}");
                    let mut w = Window::new(DesktopView::Grid);
                    let usual = w.width_of(SidePanel::Sidebar);
                    w.st.config.desktop.show_sidebar = false;
                    w.settle();
                    if !open_before {
                        w = w.restart();
                    }
                    w.pull_open(to, step, hold);
                    assert!(w.st.config.desktop.show_sidebar, "{case}");
                    let pulled = to.clamp(usual, 380.0);
                    assert_eq!(w.width_of(SidePanel::Sidebar), pulled, "{case}");
                    assert_eq!(w.kept(SidePanel::Sidebar).unwrap_or(usual), pulled, "{case}");
                    w.theme("Lodestar Ambient");
                    assert_eq!(w.width_of(SidePanel::Sidebar), usual, "{case}");
                    w.theme("Lodestar");
                    assert_eq!(w.restart().width_of(SidePanel::Sidebar), pulled, "{case}");
                }
            }
        }
    }
}

/// Pulled open in one quick move where the window has no room for more than the usual width, the
/// sidebar has that width, not the one the pointer went to.
#[test]
fn a_sidebar_flung_open_in_a_small_window_stays_within_its_room() {
    for width in [600.0, 640.0, 690.0] {
        for to in [300.0, 380.0, 590.0] {
            let mut w = Window::new(DesktopView::Grid);
            let usual = w.width_of(SidePanel::Sidebar);
            w.st.config.desktop.show_sidebar = false;
            w.resize(width);
            w.pull_open(to, 2000.0, 0);
            let case = format!("{width} wide, pulled to {to}");
            assert!(w.st.config.desktop.show_sidebar, "{case}");
            assert_eq!((w.width_of(SidePanel::Sidebar), w.kept(SidePanel::Sidebar)), (usual, None), "{case}");
        }
    }
}
