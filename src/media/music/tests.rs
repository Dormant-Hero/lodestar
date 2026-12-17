use super::*;
use crate::config::{AudioMode, ControllerConfig, PlaceSongs, SongFor, SongPriority, ThemeMusic, YourSongs};
use crate::test_support::write_file;

fn names(m: &OwnMusic) -> Vec<String> {
    m.songs.iter().map(|s| m.name(s)).collect()
}

#[test]
fn adding_copies_songs_in_and_leaves_the_originals() {
    let t = tempfile::tempdir().unwrap();
    let data = t.path().join("data");
    let mine = t.path().join("Music");
    write_file(&mine.join("a.mp3"), b"song a");
    write_file(&mine.join("Album/b.FLAC"), b"song b");
    write_file(&mine.join("Album/cover.jpg"), b"picture");
    write_file(&mine.join("Other/a.mp3"), b"another a");
    let mut m = OwnMusic::at(&data);
    assert!(m.songs.is_empty(), "no folder yet: no songs");
    let r = add(&m.dir, std::slice::from_ref(&mine));
    assert_eq!((r.added.len(), r.already, r.failed.len()), (3, 0, 0), "{r:?}");
    m.refresh();
    assert_eq!(names(&m), ["a (2).mp3", "a.mp3", "b.flac"], "a taken name gets a number; only songs");
    // The originals are untouched, and nothing else appeared next to them.
    assert_eq!(std::fs::read(mine.join("a.mp3")).unwrap(), b"song a");
    assert!(mine.join("Album/b.FLAC").exists() && mine.join("Album/cover.jpg").exists());
    assert_eq!(std::fs::read(m.dir.join("b.flac")).unwrap(), b"song b");
    assert!(!std::fs::read_dir(&m.dir).unwrap().flatten().any(|e| e.path().to_string_lossy().ends_with(".part")));
    // The same songs again, one under another name: all skipped.
    write_file(&t.path().join("renamed.ogg.mp3"), b"song b");
    let r = add(&m.dir, &[mine.join("a.mp3"), mine.join("Album"), t.path().join("renamed.ogg.mp3")]);
    assert_eq!((r.added.len(), r.already), (0, 3), "{r:?}");
    // A song of the folder itself isn't copied into it again.
    let r = add(&m.dir, &[m.dir.join("a.mp3")]);
    assert_eq!((r.added.len(), r.already), (0, 1));
    m.refresh();
    assert_eq!(m.songs.len(), 3);
}

#[test]
fn removing_touches_only_lodestars_folder() {
    let t = tempfile::tempdir().unwrap();
    let mine = t.path().join("Music/a.mp3");
    write_file(&mine, b"song a");
    let mut m = OwnMusic::at(&t.path().join("data"));
    add(&m.dir, std::slice::from_ref(&mine));
    m.refresh();
    // The user's own file, or one reached through "..": refused.
    assert!(remove(&m.dir, &mine).is_err());
    assert!(remove(&m.dir, &m.dir.join("../../Music/a.mp3")).is_err());
    assert!(mine.exists());
    // A link in the folder: the link goes, what it points at stays.
    std::os::unix::fs::symlink(&mine, m.dir.join("link.mp3")).unwrap();
    remove(&m.dir, &m.dir.join("link.mp3")).unwrap();
    assert!(mine.exists());
    // A song reached through a linked folder in it: refused, the song stays.
    std::os::unix::fs::symlink(mine.parent().unwrap(), m.dir.join("linked")).unwrap();
    assert!(remove(&m.dir, &m.dir.join("linked/a.mp3")).is_err());
    assert!(mine.exists());
    std::fs::remove_file(m.dir.join("linked")).unwrap();
    // The copy.
    remove(&m.dir, &m.songs[0]).unwrap();
    m.refresh();
    assert!(m.songs.is_empty());
    assert_eq!(std::fs::read(&mine).unwrap(), b"song a", "the original stays");
}

/// A theme with music of its own (`own`), and the folder the test keeps it in.
fn theme(key: &str, own: bool) -> (tempfile::TempDir, crate::theme::Theme) {
    let d = tempfile::tempdir().unwrap();
    let mut file = crate::theme::model::ThemeFile::default();
    if own {
        file.music.push("music".into());
        write_file(&d.path().join("music/theme.ogg"), b"x");
    }
    let folder = crate::theme::paths::ThemeFolder::open(d.path().to_path_buf());
    (d, crate::theme::Theme::new(key, file, Some(folder)))
}

#[test]
fn automatic_plays_the_added_songs_and_still_the_es_de_ones() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let esde = home.join("ES-DE/music");
    let mut m = OwnMusic::at(&t.path().join("data"));
    let mut c = ControllerConfig::default();
    assert_eq!(c.music, AudioMode::Auto);
    let (_a, plain) = theme("plain", false);
    let (_b, musical) = theme("musical", true);
    let theme_song = musical.resolve_all("music").into_iter().next().unwrap();
    // Nothing added (everyone today): the same as before.
    assert!(!m.play_with(&plain, &c.theme_music("plain")));
    assert!(!c.music_enabled(&plain.file, false), "Automatic: no music for a theme without");
    assert_eq!(sources(&c, &plain, &home, &m), std::slice::from_ref(&esde));
    assert_eq!(sources(&c, &musical, &home, &m), [theme_song.clone(), esde.clone()]);
    // Songs added: a theme without music plays them all, so Automatic turns the music on.
    write_file(&t.path().join("x.mp3"), b"x");
    write_file(&t.path().join("y.mp3"), b"y");
    add(&m.dir, &[t.path().join("x.mp3"), t.path().join("y.mp3")]);
    m.refresh();
    let (x, y) = (m.dir.join("x.mp3"), m.dir.join("y.mp3"));
    assert!(m.play_with(&plain, &c.theme_music("plain")));
    assert!(c.music_enabled(&plain.file, true));
    assert_eq!(sources(&c, &plain, &home, &m), [x.clone(), y.clone(), esde.clone()]);
    // A theme with its own music keeps it.
    assert!(!m.play_with(&musical, &c.theme_music("musical")));
    assert_eq!(sources(&c, &musical, &home, &m), [theme_song.clone(), esde.clone()]);
    // ... unless your songs play instead, or as well.
    c.set_theme_music("musical", ThemeMusic { yours: YourSongs::Instead, songs: None });
    assert_eq!(sources(&c, &musical, &home, &m), [x.clone(), y.clone(), esde.clone()]);
    c.set_theme_music("musical", ThemeMusic { yours: YourSongs::AsWell, songs: None });
    assert_eq!(sources(&c, &musical, &home, &m), [theme_song, x.clone(), y.clone(), esde.clone()]);
    // Only some songs picked for a theme: just those (and not the other folders' songs).
    c.set_theme_music("plain", ThemeMusic { yours: YourSongs::No, songs: Some(vec!["y.mp3".into()]) });
    assert_eq!(sources(&c, &plain, &home, &m), [y]);
    // Songs picked once for a theme with music, then back to its own music: ES-DE's stay.
    c.set_theme_music("musical", ThemeMusic { yours: YourSongs::No, songs: Some(vec!["y.mp3".into()]) });
    assert_eq!(sources(&c, &musical, &home, &m).last(), Some(&esde));
    // None picked: nothing of yours plays with it.
    c.set_theme_music("plain", ThemeMusic { yours: YourSongs::No, songs: Some(vec![]) });
    assert!(!m.play_with(&plain, &c.theme_music("plain")));
    // Each theme keeps its own choice; the default is left out of the settings file.
    assert_eq!(c.theme_music("other"), ThemeMusic::default());
    c.set_theme_music("plain", ThemeMusic::default());
    assert!(!c.theme_music.contains_key("plain"));
    let saved = toml::to_string(&ControllerConfig::default()).unwrap();
    assert!(!saved.contains("theme_music"), "untouched settings stay as they were");
}

#[test]
fn a_theme_choice_is_read_back_from_the_settings_file() {
    let mut c = ControllerConfig::default();
    c.set_theme_music("musical", ThemeMusic { yours: YourSongs::AsWell, songs: Some(vec!["a.mp3".into()]) });
    let text = toml::to_string(&c).unwrap();
    let back: ControllerConfig = toml::from_str(&text).unwrap();
    assert_eq!(back.theme_music("musical"), c.theme_music("musical"));
    let back: ControllerConfig = toml::from_str("[theme_music.x]\n").unwrap();
    assert_eq!(back.theme_music("x"), ThemeMusic::default(), "an empty choice reads as the default");
}

#[test]
fn lengths_read_as_minutes_and_seconds() {
    assert_eq!(length_text(187.4), "3:07");
    assert_eq!(length_text(5.0), "0:05");
    assert_eq!(length_text(3725.0), "1:02:05");
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("a.wav");
    crate::media::decode::write_wav(&p, 48_000, 2, &[0; 48_000 * 2 * 3]);
    assert!(
        crate::media::decode::length(&p).is_some_and(|s| (s - 3.0).abs() < 0.01),
        "{:?}",
        crate::media::decode::length(&p)
    );
    std::fs::write(t.path().join("bad.mp3"), b"not a song").unwrap();
    assert_eq!(crate::media::decode::length(&t.path().join("bad.mp3")), None);
}

#[test]
fn a_place_plays_its_own_song_the_most_specific_first() {
    let t = tempfile::tempdir().unwrap();
    let mut m = OwnMusic::at(&t.path().join("data"));
    for n in ["all.mp3", "ps2.mp3", "game.mp3"] {
        write_file(&m.dir.join(n), n.as_bytes());
    }
    m.refresh();
    let mut s = PlaceSongs::default();
    let ps2_game = Place { category: Some("platform:sony_playstation2".into()), game: Some("steam:10".into()) };
    let ps2_other = Place { game: Some("steam:11".into()), ..ps2_game.clone() };
    let elsewhere = Place { category: Some("installed".into()), game: None };
    // Nothing chosen (everyone today): no place has a song.
    assert!(!s.any());
    assert_eq!(place_song(&s, &m, &ps2_game), None);
    s.everywhere = Some("all.mp3".into());
    s.choose(&SongFor::Category("platform:sony_playstation2".into()), Some("ps2.mp3".into()));
    s.choose(&SongFor::Game("steam:10".into()), Some("game.mp3".into()));
    let song = |p: &Place| place_song(&s, &m, p).map(|p| m.name(&p));
    assert_eq!(song(&ps2_game).as_deref(), Some("game.mp3"), "the game's own song");
    assert_eq!(song(&ps2_other).as_deref(), Some("ps2.mp3"), "else its category's");
    assert_eq!(song(&elsewhere).as_deref(), Some("all.mp3"), "else the song for everywhere");
    assert_eq!(song(&Place::default()).as_deref(), Some("all.mp3"));
    // The song for everywhere preferred: it plays everywhere.
    s.priority = SongPriority::Everywhere;
    let song = |p: &Place| place_song(&s, &m, p).map(|p| m.name(&p));
    assert_eq!(song(&ps2_game).as_deref(), Some("all.mp3"));
    // ... and with none for everywhere, the game's and category's still play.
    s.everywhere = None;
    let song = |p: &Place| place_song(&s, &m, p).map(|p| m.name(&p));
    assert_eq!(song(&ps2_game).as_deref(), Some("game.mp3"));
    assert_eq!(song(&elsewhere), None);
    // A song removed from the folder is passed over.
    s.priority = SongPriority::Specific;
    remove(&m.dir, &m.dir.join("game.mp3")).unwrap();
    m.refresh();
    assert_eq!(place_song(&s, &m, &ps2_game).map(|p| m.name(&p)).as_deref(), Some("ps2.mp3"));
    s.choose(&SongFor::Category("platform:sony_playstation2".into()), None);
    assert!(s.categories.is_empty(), "no song of its own: left out");
    assert_eq!(place_song(&s, &m, &ps2_game), None, "only a song no longer there is left");
}

#[test]
fn songs_per_place_are_left_out_until_chosen_and_read_back() {
    let saved = toml::to_string(&ControllerConfig::default()).unwrap();
    assert!(!saved.contains("place_songs"), "untouched settings stay as they were");
    let mut c = ControllerConfig::default();
    c.place_songs.everywhere = Some("all.mp3".into());
    c.place_songs.choose(&SongFor::Game("gog:12".into()), Some("Album/x.ogg".into()));
    c.place_songs.priority = SongPriority::Everywhere;
    let back: ControllerConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
    assert_eq!(back.place_songs, c.place_songs);
    let back: ControllerConfig = toml::from_str("[place_songs]\n").unwrap();
    assert!(back.place_songs.is_empty(), "an empty table reads as nothing chosen");
}

#[test]
fn a_places_song_plays_only_there_even_with_a_music_folder_chosen() {
    let t = tempfile::tempdir().unwrap();
    let mut m = OwnMusic::at(&t.path().join("data"));
    write_file(&m.dir.join("game.mp3"), b"g");
    m.refresh();
    let (_a, plain) = theme("plain", false);
    let mut c = ControllerConfig { music_folder: Some("/srv/music".into()), ..Default::default() };
    // Only some songs picked for the theme, none: with the folder chosen, Automatic was silent.
    c.set_theme_music("plain", ThemeMusic { yours: YourSongs::No, songs: Some(vec![]) });
    c.place_songs.choose(&SongFor::Game("steam:1".into()), Some("game.mp3".into()));
    let w = |place: &Place| crate::media::audio::Wanted::from(&c, &plain, t.path(), &m, place);
    let elsewhere = Place { category: Some("all".into()), game: None };
    assert!(!w(&elsewhere).music, "still silent away from the game");
    let page = Place { game: Some("steam:1".into()), ..elsewhere };
    let here = w(&page);
    assert!(here.music && here.place_song);
    assert_eq!(here.music_from, [m.dir.join("game.mp3")], "the game's song, not the folder");
}
