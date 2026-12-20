use super::*;

#[test]
fn wayland_detection_matches_winit() {
    let env = |vars: &'static [(&'static str, &'static str)]| {
        move |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| std::ffi::OsString::from(v))
    };
    assert!(is_wayland(env(&[("WAYLAND_DISPLAY", "wayland-1"), ("DISPLAY", ":0")])));
    assert!(is_wayland(env(&[("WAYLAND_SOCKET", "5")])));
    assert!(!is_wayland(env(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")])));
    assert!(!is_wayland(env(&[("DISPLAY", ":0")])));
}

#[test]
fn screenshot_waits_for_desktop_keys() {
    assert_eq!(desktop_key_frames(None), 0);
    assert_eq!(desktop_key_frames(Some("")), 0);
    // The desktop UI injects key k at its frame 25 + 3k; the screenshot must not settle
    // (starting at app frame 20 + this) before the last one.
    for n in 1..50u64 {
        let keys = vec!["down"; n as usize].join(",");
        assert!(20 + desktop_key_frames(Some(&keys)) > 25 + 3 * n);
    }
}

#[test]
fn user_art_set_replace_and_reset() {
    use crate::art::ArtSlot;
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    use crate::model::ScannedGame;
    let scanned = |st: &mut AppState, games: &[ScannedGame], sources: &[Source]| {
        Db::open(&st.paths.db_file()).unwrap().merge_scan(games, sources).unwrap();
        st.reload_library();
    };
    let mut sg = ScannedGame::new(Source::Steam, "70", "Half-Life");
    let scan_cover = dir.path().join("scan_cover.jpg");
    sg.art.cover = Some(scan_cover.clone());
    sg.art.hero = Some(dir.path().join("scan_hero.jpg"));
    scanned(&mut st, &[sg.clone()], &[Source::Steam]);
    let id = st.library.games.iter().find(|g| g.name == "Half-Life").unwrap().id;
    let png = |w: u32| {
        let mut out = std::io::Cursor::new(vec![]);
        image::RgbImage::new(w, 3).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let src = dir.path().join("mine.png");
    std::fs::write(&src, png(2)).unwrap();
    st.set_art_from_file(id, ArtSlot::Cover, &src);
    assert!(st.art_state.is_applying(id, ArtSlot::Cover));
    let user_cover = st.paths.art_dir().join(format!("user/{id}/cover.png"));
    assert!(st.poll_until(Duration::from_secs(5), |s| s.art_state.applying.is_empty()));
    let g = st.library.get(id).unwrap();
    assert_eq!(g.art.cover.as_deref(), Some(user_cover.as_path()), "user art overrides scanner art");
    assert_eq!(g.art.hero.as_deref(), Some(dir.path().join("scan_hero.jpg").as_path()), "other slots untouched");
    // Survives a rescan.
    scanned(&mut st, &[sg], &[Source::Steam]);
    assert_eq!(st.library.get(id).unwrap().art.cover.as_deref(), Some(user_cover.as_path()));
    // A bad file: error toast, art unchanged.
    let bad = dir.path().join("bad.png");
    std::fs::write(&bad, b"nope").unwrap();
    st.set_art_from_file(id, ArtSlot::Logo, &bad);
    assert!(st.poll_until(Duration::from_secs(5), |s| s.art_state.applying.is_empty()));
    assert!(st.toasts.iter().any(|t| t.error && t.text.contains("logo")));
    assert_eq!(st.library.get(id).unwrap().art.logo, None);
    // Replacing with another format deletes the old file.
    let jpg = dir.path().join("mine.jpg");
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbImage::new(4, 4).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    std::fs::write(&jpg, out.into_inner()).unwrap();
    st.set_art_from_file(id, ArtSlot::Cover, &jpg);
    assert!(st.poll_until(Duration::from_secs(5), |s| s.art_state.applying.is_empty()));
    let user_jpg = st.paths.art_dir().join(format!("user/{id}/cover.jpg"));
    assert_eq!(st.library.get(id).unwrap().art.cover.as_deref(), Some(user_jpg.as_path()));
    assert!(!user_cover.exists());
    // Reset to default: back to the scanner's art, our file removed.
    st.set_art_slot(id, ArtSlot::Cover, None);
    assert_eq!(st.library.get(id).unwrap().art.cover.as_deref(), Some(scan_cover.as_path()));
    assert!(!user_jpg.exists());
    assert_eq!(st.db.user_art(id).unwrap(), Art::default());
    // A hand-placed background crop survives other slots changing, not a new background.
    let pl = crate::model::BackgroundPlacement { x: 0.2, y: 0.8, zoom: 2.0 };
    let mut e = st.library.get(id).unwrap().edits.clone();
    e.background_placement = Some(pl);
    st.set_edits(id, e);
    st.set_art_slot(id, ArtSlot::Logo, Some(jpg.clone()));
    assert_eq!(st.library.get(id).unwrap().edits.background_placement, Some(pl));
    st.set_art_slot(id, ArtSlot::Hero, Some(jpg.clone()));
    assert_eq!(st.library.get(id).unwrap().edits.background_placement, None);
}

/// The log says why the controller waits in desktop mode when that changes, and again once a
/// controller connects (the reason may have started before); switching away from Lodestar and
/// back says nothing.
#[test]
fn desktop_pad_log_says_each_change_and_again_after_a_connect() {
    use crate::input::gate::PadOff;
    let mut logged = None;
    let game = Some(PadOff::GameUp);
    let line = |l: &mut _, watch, off| desktop_pad_log(l, watch, off);
    assert_eq!(line(&mut logged, false, game), None, "no controller: nothing");
    assert_eq!(line(&mut logged, true, game).as_deref(), Some("the controller waits in desktop mode: a game is up"));
    assert_eq!(line(&mut logged, true, game), None, "said once");
    assert_eq!(line(&mut logged, true, None).as_deref(), Some("the controller works in desktop mode"));
    // Away and back: nothing.
    assert_eq!(line(&mut logged, true, Some(PadOff::NotActive)), None);
    assert_eq!(line(&mut logged, true, Some(PadOff::Hidden)), None);
    assert_eq!(line(&mut logged, true, None), None);
    assert_eq!(line(&mut logged, true, game).as_deref(), Some("the controller waits in desktop mode: a game is up"));
    // Unplugged and plugged in again while the same reason holds: said again.
    assert_eq!(line(&mut logged, false, game), None);
    assert!(line(&mut logged, true, game).is_some());
}

#[test]
fn a_game_that_just_ended_settles_for_a_moment() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    assert!(just_ended(Some(t0), t0, false));
    assert!(just_ended(Some(t0), at(1100), false));
    assert!(!just_ended(Some(t0), at(1300), false));
    assert!(!just_ended(None, t0, false), "no game ended this run");
    assert!(!just_ended(Some(t0), at(100), true), "a game is up again: the game's rule applies");
}

/// F11 goes to the other mode, both ways; a text field that had the keyboard in desktop mode
/// lets it go (and has typed nothing); the welcome step doesn't stop it.
#[test]
fn the_mode_key_switches_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut controller = ControllerUi::new();
    let ctx = egui::Context::default();
    let (mut text, id) = (String::new(), egui::Id::unique("search"));
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut text).id(id)).request_focus();
        })
        .textures_delta
        .clear();
    }
    assert!(ctx.text_edit_focused());
    st.mode = Mode::Desktop;
    mode_key(&mut st, &mut controller, &ctx);
    assert_eq!(st.pending_mode.take(), Some(Mode::Controller));
    assert!(!ctx.text_edit_focused(), "the field let the keyboard go");
    assert!(text.is_empty());
    st.mode = Mode::Controller;
    mode_key(&mut st, &mut controller, &ctx);
    assert_eq!(st.pending_mode.take(), Some(Mode::Desktop));
    // The first start's welcome step comes along.
    st.welcome.open = true;
    for (from, to) in [(Mode::Desktop, Mode::Controller), (Mode::Controller, Mode::Desktop)] {
        st.mode = from;
        mode_key(&mut st, &mut controller, &ctx);
        assert_eq!(st.pending_mode.take(), Some(to));
        assert!(st.welcome.open);
    }
}

/// F11 waits while something must be answered first: the in-game menu / the menu button
/// screens and "Close <game>?" stay where they are, in either mode.
#[test]
fn the_mode_key_waits_for_questions() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    for mode in [Mode::Desktop, Mode::Controller] {
        // "Which button opens Lodestar's menu?" (a menu button screen).
        let mut st = AppState::for_test(dir.path());
        st.mode = mode;
        st.config.controller.menu_button_asked = false;
        let mut controller = ControllerUi::new();
        controller.on_guide(&mut st, false, 0.0);
        assert!(controller.overlay_open());
        mode_key(&mut st, &mut controller, &ctx);
        assert_eq!(st.pending_mode, None, "{mode:?}");
        assert!(controller.overlay_open(), "the question is still asked");
    }
    // "Close <game>?": another game is running.
    let _fake = crate::ui::launching::FAKE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut st = AppState::for_test(dir.path());
    st.no_launch = true;
    let mut controller = ControllerUi::new();
    assert!(crate::ui::launching::debug_fake(&st, 7, "switch"));
    for mode in [Mode::Desktop, Mode::Controller] {
        st.mode = mode;
        mode_key(&mut st, &mut controller, &ctx);
        assert_eq!(st.pending_mode, None, "{mode:?}");
        assert!(crate::ui::launching::prompt(&st).is_some());
    }
    crate::ui::launching::answer_switch(&mut st, false);
    mode_key(&mut st, &mut controller, &ctx);
    assert_eq!(st.pending_mode, Some(Mode::Desktop), "answered: F11 works again");
}

/// A game's time-to-beat lookups end only on an answer that settles them: a time, or a
/// time-to-beat-only lookup that found none. A metadata lookup without one (its time request may
/// have failed) and anything while the Twitch app is rejected leave the game to be asked again.
#[test]
fn time_to_beat_lookups_end_only_when_settled() {
    use crate::metadata::OnlySource::{Igdb, IgdbTimeToBeat};
    assert!(time_to_beat_settled(Some(Igdb), true, false));
    assert!(!time_to_beat_settled(Some(Igdb), false, false), "the time request may have failed");
    assert!(time_to_beat_settled(Some(IgdbTimeToBeat), false, false), "IGDB has none");
    assert!(time_to_beat_settled(Some(IgdbTimeToBeat), true, false));
    assert!(!time_to_beat_settled(Some(IgdbTimeToBeat), false, true), "rejected: nothing was asked");
    assert!(!time_to_beat_settled(Some(Igdb), true, true));
}
