use super::*;
use crate::test_support::write_file;

/// One frame of the screen, Esc pressed when `esc`.
fn frame(ctx: &egui::Context, st: &mut AppState, d: &mut AddMusicDlg, esc: bool) -> Outcome {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0))),
        ..Default::default()
    };
    if esc {
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        });
    }
    let pal = Pal::default();
    let mut out = Outcome::Keep;
    let _ = ctx.run_ui(input, |ui| {
        out = add_music_dialog(ui.ctx(), st, d, &pal, &egui::FontFamily::Proportional);
    });
    out
}

#[test]
fn controller_mode_opens_add_music() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let mut ui = DesktopUi::new();
    st.desktop_open = Some(crate::app::DesktopOpen::AddMusic);
    ui.opened_from_controller(&mut st);
    assert!(ui.dlg.add_music.is_some() && ui.dlg.add_videos.is_none());
    assert_eq!(st.desktop_open, None, "taken");
}

/// Let the app finish copying.
fn copied(st: &mut AppState) {
    let t = std::time::Instant::now();
    while st.adding_songs() && t.elapsed() < std::time::Duration::from_secs(10) {
        st.poll_music();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn songs_are_copied_in_and_the_preview_stops_when_the_screen_closes() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let song = dir.path().join("Music/tune.ogg");
    write_file(&song, b"x");
    let mut d = AddMusicDlg::default();
    d.add_paths(&mut st, vec![song.clone()]);
    copied(&mut st);
    assert_eq!(st.own_music.songs, [st.own_music.dir.join("tune.ogg")]);
    assert_eq!(st.music_note.as_deref(), Some("Added 1 song"));
    assert!(song.exists(), "copied, not moved");
    // Listening to it, then the screen closes (Esc): the preview stops.
    let copy = st.own_music.songs[0].clone();
    st.preview_song(Some(&copy));
    let ctx = egui::Context::default();
    assert!(matches!(frame(&ctx, &mut st, &mut d, false), Outcome::Keep));
    assert!(matches!(frame(&ctx, &mut st, &mut d, false), Outcome::Keep));
    assert!(st.music_preview.is_some());
    assert!(matches!(frame(&ctx, &mut st, &mut d, true), Outcome::Close));
    assert_eq!(st.music_preview, None);
    // Removing the copy stops its preview too, and leaves the user's file.
    st.preview_song(Some(&copy));
    st.remove_song(&copy).unwrap();
    assert_eq!(st.music_preview, None);
    assert!(st.own_music.songs.is_empty() && song.exists());
}

#[test]
fn songs_copied_after_the_screen_closed_still_arrive_and_join_a_themes_picks() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    write_file(&dir.path().join("Music/a.mp3"), b"a");
    write_file(&dir.path().join("Music/b.mp3"), b"b");
    // Only some songs play with the theme in use: none so far.
    let key = st.controller_theme.key.clone();
    st.pick_songs(&key, Some(vec![]));
    let mut d = AddMusicDlg::default();
    d.add_paths(&mut st, vec![dir.path().join("Music")]);
    drop(d); // the screen closed while copying
    copied(&mut st);
    assert_eq!(st.own_music.songs.len(), 2, "listed without the screen");
    assert_eq!(st.theme_music().songs.map(|v| v.len()), Some(2), "the new songs are ticked for the theme");
    assert!(st.own_songs_play());
}

#[test]
fn songs_chosen_while_others_copy_follow_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    write_file(&dir.path().join("One/a.mp3"), b"a");
    write_file(&dir.path().join("Two/b.mp3"), b"b");
    let mut d = AddMusicDlg::default();
    d.add_paths(&mut st, vec![dir.path().join("One")]);
    d.add_paths(&mut st, vec![dir.path().join("Two")]); // dropped while the first copies
    assert!(st.adding_songs());
    copied(&mut st);
    assert_eq!(st.own_music.songs.len(), 2, "neither batch lost");
}

#[test]
fn the_note_says_what_adding_did() {
    use crate::music_app::added_text;
    let a = music::Added { added: vec!["a".into(), "b".into()], already: 1, failed: vec![] };
    assert_eq!(added_text(&a), "Added 2 songs (1 already there)");
    let a = music::Added { already: 2, ..Default::default() };
    assert_eq!(added_text(&a), "No new songs (2 already there)");
    assert_eq!(added_text(&Default::default()), "No songs (mp3, ogg, flac, wav) found there");
}

#[test]
fn a_games_song_opens_add_music_ready_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let g = crate::model::Game {
        id: 7,
        source: crate::model::Source::Gog,
        source_id: "42".into(),
        ..crate::model::Game::blank("Celeste")
    };
    st.library = crate::library::Library::new(vec![g]);
    write_file(&st.own_music.dir.join("tune.ogg"), b"x");
    st.own_music.refresh();
    let mut ui = DesktopUi::new();
    let ctx = egui::Context::default();
    ui.actions.push(super::super::actions::Action::GameSong(7));
    ui.apply_actions(&ctx, &mut st);
    let d = ui.dlg.add_music.as_mut().expect("Add music open");
    let place = crate::config::SongFor::Game("gog:42".into());
    assert_eq!(d.pending, std::slice::from_ref(&place));
    assert_eq!(d.names.get("gog:42").map(String::as_str), Some("Celeste"));
    // Drawn with its row waiting for a song; choosing one keeps it.
    assert!(matches!(frame(&ctx, &mut st, d, false), Outcome::Keep));
    st.choose_song(&place, Some("tune.ogg".into()));
    assert!(matches!(frame(&ctx, &mut st, d, false), Outcome::Keep));
    assert_eq!(crate::config::Config::load(&st.paths).controller.place_songs.get(&place), Some("tune.ogg"));
}
