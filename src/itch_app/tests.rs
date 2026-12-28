use super::*;
use crate::model::{Game, ItchGame, ItchHeld, LaunchSpec, ScannedGame, Source};
use std::path::{Path, PathBuf};

/// A library with one Windows game from itch, as the scan would leave it.
pub(super) fn library(held: Option<ItchHeld>) -> (tempfile::TempDir, AppState, GameId) {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(tmp.path());
    let dir = tmp.path().join("games/valley");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.exe"), "MZ").unwrap();
    let own = Install {
        via: Install::PROTON.into(),
        install_dir: Some(dir.clone()),
        launch: LaunchSpec::Command {
            program: "umu-run".into(),
            args: vec![dir.join("a.exe").display().to_string()],
            cwd: Some(dir.clone()),
            env: vec![
                ("WINEPREFIX".into(), tmp.path().join("prefix").display().to_string()),
                ("PROTONPATH".into(), tmp.path().join("proton").display().to_string()),
            ],
        },
        size_bytes: None,
        itch: None,
    };
    let app = Install {
        via: Install::ITCH.into(),
        launch: LaunchSpec::Url("itch://caves/cave-1/launch".into()),
        itch: Some(ItchGame {
            held,
            programs: if held == Some(ItchHeld::Several) {
                ["a.exe", "b.exe"].map(|p| dir.join(p)).into()
            } else {
                vec![]
            },
            ..Default::default()
        }),
        ..own.clone()
    };
    let mut g = ScannedGame::new(Source::Itch, "cave-1", "Made-up Valley");
    g.installed = true;
    g.install_dir = Some(dir);
    g.platform = Some("windows".into());
    g.installs = if held.is_none() { vec![own, app] } else { vec![app, own] };
    g.launch = Some(g.installs[0].launch.clone());
    crate::db::Db::open(&st.paths.db_file()).unwrap().merge_scan(&[g], &[Source::Itch]).unwrap();
    st.reload_library();
    let id = st.library.games[0].id;
    (tmp, st, id)
}

pub(super) fn game(st: &AppState, id: GameId) -> &Game {
    st.library.get(id).unwrap()
}

#[test]
fn starts_with_goes_through_every_way() {
    let (_t, mut st, id) = library(Some(ItchHeld::Switch));
    let mut seen = vec![];
    for _ in 0..4 {
        seen.push((game(&st, id).starts_with(), game(&st, id).itch_with_proton()));
        st.next_launch_via(id);
    }
    let auto = ("Automatic (itch app)".to_string(), false);
    assert_eq!(seen, [auto.clone(), ("itch app".into(), false), ("Proton".into(), true), auto]);
}

#[test]
fn a_game_keeps_the_prefix_it_first_started_in() {
    let (t, mut st, id) = library(None);
    st.itch_keep_prefix(id);
    let kept = Some(t.path().join("prefix"));
    assert_eq!(game(&st, id).edits.itch.prefix, kept);
    // The next scan offers another folder, as this one is there now.
    let mut e = game(&st, id).edits.clone();
    e.itch.prefix = Some(PathBuf::from("/mine"));
    st.set_edits(id, e);
    st.itch_keep_prefix(id);
    assert_eq!(game(&st, id).edits.itch.prefix.as_deref(), Some(Path::new("/mine")));
}

#[test]
fn time_played_with_proton_is_kept_apart_from_itchs_count() {
    for (held, after) in [(None, 160), (Some(ItchHeld::Key), 100)] {
        let (_t, st, id) = library(held);
        st.count_playtime(id, 60).unwrap();
        let mut g = ScannedGame::new(Source::Itch, "cave-1", "Made-up Valley");
        g.playtime_secs = Some(100);
        let mut db = Db::open(&st.paths.db_file()).unwrap();
        db.merge_scan(&[g], &[Source::Itch]).unwrap();
        assert_eq!(db.get(id).unwrap().unwrap().playtime_secs, after);
    }
}

/// Its saves are there: a drive with the Proton builds that is away, or an update of the game, doesn't send it back.
#[test]
fn a_game_moved_to_proton_stays_with_it() {
    use crate::saves::find::GameInfo;
    let place = |g: &Game| {
        let i = GameInfo::of(g, &Default::default());
        (i.itch, i.launch_prefix)
    };
    for (held, stays) in [
        (ItchHeld::NoProton, true),
        (ItchHeld::Key, true),
        (ItchHeld::NoProgram, true),
        (ItchHeld::Switch, false),
        (ItchHeld::Sandbox, false),
        (ItchHeld::Command, false),
    ] {
        let (t, mut st, id) = library(Some(held));
        assert_eq!((game(&st, id).itch_with_proton(), place(game(&st, id))), (false, (true, None)), "{held:?}");
        let mut e = game(&st, id).edits.clone();
        e.itch.asked = true;
        e.itch.prefix = Some(t.path().join("kept"));
        st.set_edits(id, e);
        st.reload_library();
        let g = game(&st, id);
        assert_eq!(g.itch_with_proton(), stays, "{held:?}");
        assert_eq!(matches!(g.launch, Some(LaunchSpec::Url(_))), !stays);
        assert_eq!(ask::back_with_app(g).is_some(), !stays, "said when it starts");
        let kept = (false, Some(t.path().join("kept")));
        assert_eq!(place(g), if stays { kept.clone() } else { (true, None) });

        // Uninstalled: where it was played last.
        Db::open(&st.paths.db_file()).unwrap().merge_scan(&[], &[Source::Itch]).unwrap();
        st.reload_library();
        assert_eq!((game(&st, id).installs.len(), place(game(&st, id))), (0, kept));
    }
}

/// Until it is started with Proton its saves are looked for, and backed up, where the itch app runs it.
#[test]
fn a_game_not_started_with_proton_yet_has_its_saves_with_the_app() {
    let (_t, mut st, id) = library(None);
    let by_app = |st: &AppState| crate::saves::find::GameInfo::of(game(st, id), &Default::default()).itch;
    assert!(game(&st, id).itch_with_proton() && by_app(&st));
    let mut e = game(&st, id).edits.clone();
    e.itch.asked = true;
    st.set_edits(id, e);
    assert!(!by_app(&st));
}
