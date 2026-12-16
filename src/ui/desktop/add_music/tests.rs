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

#[test]
fn songs_are_copied_in_and_the_preview_stops_when_the_screen_closes() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(dir.path());
    let song = dir.path().join("Music/tune.ogg");
    write_file(&song, b"x");
    let mut d = AddMusicDlg::default();
    d.add_paths(&st, vec![song.clone()]);
    let t = std::time::Instant::now();
    while d.copying.is_some() && t.elapsed() < std::time::Duration::from_secs(10) {
        d.poll(&mut st);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(st.own_music.songs, [st.own_music.dir.join("tune.ogg")]);
    assert_eq!(d.note.as_deref(), Some("Added 1 song"));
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
fn the_note_says_what_adding_did() {
    let a = music::Added { added: vec!["a".into(), "b".into()], already: 1, failed: vec![] };
    assert_eq!(added_text(&a), "Added 2 songs (1 already there)");
    let a = music::Added { already: 2, ..Default::default() };
    assert_eq!(added_text(&a), "No new songs (2 already there)");
    assert_eq!(added_text(&Default::default()), "No songs (mp3, ogg, flac, wav) found there");
}
