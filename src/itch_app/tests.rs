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
