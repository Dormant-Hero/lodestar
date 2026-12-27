//! Which folders are known to hold saves. Made-up games in a test home.

use super::super::doubt::Why;
use super::super::doubt::tests::{Home, home};
use super::*;
use crate::saves::find::locate;
use crate::saves::store;

fn judged(h: &Home) -> Judged {
    let list = h.list();
    let l = locate(&h.g, &h.env, list.as_ref());
    let backups = || store::list_game(&h.env.home.join("Backups"), &h.g.game, &h.g.split);
    judge(&h.g, &h.env, h.list.first(), &l, &Lists::of(backups)).unwrap()
}

fn held(h: &Home) -> Holds {
    let list = h.list();
    let l = locate(&h.g, &h.env, list.as_ref());
    holds(&h.g, &h.env, h.list.first(), &l, false).remove(0).1
}

fn right(own: &str, files: &[&str], with: impl Fn(&mut Home)) -> bool {
    let mut h = home(own);
    h.env.xdg_config = h.env.home.join(".config");
    std::fs::create_dir_all(h.env.home.join("P/drive_c")).unwrap();
    for f in files {
        h.put(f, -50);
    }
    with(&mut h);
    match judged(&h) {
        Judged::Right => true,
        Judged::Unsure(p) => {
            assert_eq!(p, h.g.own[0]);
            false
        }
        Judged::Wrong(d) => panic!("{d:?}"),
    }
}

#[test]
fn a_file_like_a_save_or_a_folder_for_saves_is_known_at_once() {
    for f in ["Odd/slot1.dat", "Odd/deep/game.sav", "Odd/hero.rpgsave", "Odd/x.sl2", "Odd/Saves/a.dat", "Odd/savedata"]
    {
        assert!(right("Odd", &[f], |_| ()), "{f}");
    }
    assert!(right("Quest/SaveGames", &["Quest/SaveGames/profile.dat"], |_| ()));
    assert!(right("Quest/saves/7", &["Quest/saves/7/profile.dat"], |_| ()));
    for f in [
        "Odd/profile.dat",
        "Odd/GameUserSettings.ini",
        "Odd/Player.log",
        // A folder for saves with nothing in it that may be one.
        "Odd/Saves/Player.log",
        "Odd/Saves/shader.cache",
        "Odd/save_icon.png",
        "Odd/ShaderCache/save.bin",
        "Odd/crash/save.dat",
    ] {
        assert!(!right("Odd", &[f], |_| ()), "{f}");
    }
    // Nothing in the file.
    assert!(!right("Odd", &[], |h| {
        std::fs::create_dir_all(h.env.home.join("Odd")).unwrap();
        std::fs::write(h.env.home.join("Odd/slot1.sav"), b"").unwrap();
    }));
    // A game called "Saves": its folder says nothing.
    assert!(!right("Saves", &["Saves/profile.dat"], |h| h.g.names = vec!["Saves".into()]));
}

#[test]
fn what_the_list_names_is_known_at_once() {
    let file = |h: &mut Home| {
        h.listed(&["<winAppData>/Studio/Quest/progress.ini"]);
    };
    assert!(right("Odd", &["Odd/progress.ini"], file));
    assert!(!right("Odd", &["Odd/other.ini"], file));
    let folder = |h: &mut Home| {
        h.listed(&["<winAppData>/Studio/Quest"]);
    };
    assert!(right("Old/Studio/Quest", &["Old/Studio/Quest/a.dat"], folder));
    assert!(!right("Old/Studio/Quest", &["Old/Studio/Quest/Player.log"], folder), "nothing there may be a save");
    assert!(!right("Old/Studio", &["Old/Studio/a.dat"], folder));
    // A folder it only names files in, or that is called as any program's may be.
    for list in ["<winAppData>/Studio/Data/*.sav", "<base>/Data"] {
        let folder = |h: &mut Home| {
            h.listed(&[list]);
        };
        assert!(!right("Old/Studio/Data", &["Old/Studio/Data/a.dat"], folder), "{list}");
    }
    let its = |h: &mut Home| {
        h.listed(&["<winAppData>/Made-up Quest"]);
    };
    assert!(right("Old/Made-up Quest", &["Old/Made-up Quest/a.dat"], its), "the game's own name");
    let data = |h: &mut Home| {
        h.listed(&["<base>/Quest/Data"]);
    };
    assert!(!right("Games/Quest/Data", &["Games/Quest/Data/textures.bin"], data), "among the game's own files");
}

#[test]
fn a_save_written_in_a_play_makes_it_known() {
    let play = |h: &mut Home| {
        h.played(&[-50]);
    };
    assert!(right("Odd", &["Odd/profile.dat"], play));
    // Written between plays, or not a save.
    assert!(!right("Odd", &["Odd/profile.dat"], |h| {
        h.played(&[-60, -40]);
    }));
    for f in [
        "Odd/GameUserSettings.ini",
        "Odd/Engine.ini",
        "Odd/user.cfg",
        "Odd/settings.json",
        "Odd/options.txt",
        "Odd/Player.log",
        "Odd/cache/a.dat",
        "Odd/crash.dmp",
        "Odd/a.tmp",
        "Odd/2026-12-27_1.png",
        "Odd/clip.mkv",
    ] {
        assert!(!right("Odd", &[f], play), "{f}");
    }
    // Only its backups have it now.
    assert!(right("Odd", &["Odd/profile.dat"], |h| {
        h.back_up(-49).played(&[-50]);
        std::fs::remove_file(h.env.home.join("Odd/profile.dat")).unwrap();
    }));
}

#[test]
fn a_save_changed_between_two_backups_makes_it_known() {
    let twice = |f: &'static str| {
        move |h: &mut Home| {
            h.change(f, "one", -20).change(f, "two", -10);
        }
    };
    assert!(right("Odd", &[], twice("Odd/profile.dat")));
    assert!(!right("Odd", &[], twice("Odd/Player.log")));
    assert!(!right("Odd", &[], twice("Odd/cache/profile.dat")));
    assert!(!right("Odd", &[], twice("Odd/Engine.ini")));
    assert!(!right("Odd", &[], |h| {
        h.change("Odd/profile.dat", "one", -20).back_up(-10);
    }));
}

/// Where the game's own files or other programs' are, a name or a change alone isn't enough.
#[test]
fn the_install_folder_and_shared_ones_need_more() {
    let appdata = "P/drive_c/users/me/AppData/Roaming";
    for own in ["Games/Quest", "Games", "Games/Quest/Data", "Documents", ".config", "P", appdata] {
        let at = |f: &str| format!("{own}/{f}");
        let play = |h: &mut Home| {
            h.played(&[-50]);
        };
        let (save, other) = (at("autosave.dat"), at("a_profile.dat"));
        assert!(!right(own, &[&save], |_| ()), "{own}: a name alone");
        assert!(!right(own, &[&other], play), "{own}: a play alone");
        assert!(right(own, &[&save], play), "{own}: both");
        assert!(right(own, &[&other], |h| h.g.check.as_mut().unwrap().fine = h.g.own.clone()), "{own}: the player");
        let changed = |h: &mut Home| {
            h.change(&other, "one", -20).change(&other, "two", -10);
        };
        assert!(!right(own, &[], changed), "{own}: a change");
        let named = |h: &mut Home| {
            h.listed(&["<storeUserId>/x/a_profile.dat"]);
        };
        assert!(right(own, &[&other], named), "{own}: the list's");
        let any = |h: &mut Home| {
            h.listed(&["<storeUserId>/x/*.dat"]);
        };
        assert!(!right(own, &[&other], any), "{own}: any .dat");
    }
    let inside = &["Games/Quest/Saves/a.dat"];
    assert!(!right("Games/Quest/Saves", inside, |_| ()), "its folder is only called so");
    assert!(
        right("Games/Quest/Saves", inside, |h| {
            h.played(&[-50]);
        }),
        "and written in a play"
    );
}

#[test]
fn the_players_word_and_a_file_they_picked_count() {
    assert!(right("Odd", &["Odd/Player.log"], |h| h.g.check.as_mut().unwrap().fine = h.g.own.clone()));
    assert!(right("Odd/profile.dat", &["Odd/profile.dat"], |_| ()));
}

#[test]
fn what_lodestar_found_itself_stays_as_it_is() {
    // In the folder the list names, whatever else the player added.
    let found = |h: &mut Home| {
        h.listed(&["<home>/Real"]).put("Real/a.dat", -50);
    };
    assert!(right("Odd", &["Odd/profile.dat"], found));
    // … and in a backup from before it was gone.
    let gone = |h: &mut Home| {
        found(h);
        h.back_up(-2);
        std::fs::remove_dir_all(h.env.home.join("Real")).unwrap();
    };
    assert!(right("Odd", &["Odd/profile.dat"], gone));
    // Not where the player left that folder out since.
    assert!(!right("Odd", &["Odd/profile.dat"], |h| {
        gone(h);
        h.g.off.push(h.env.home.join("Real"));
    }));
    assert!(!right("Odd", &["Odd/profile.dat"], |h| {
        h.back_up(-2);
    }));
}

#[test]
fn one_known_folder_is_enough_and_a_wrong_one_is_said() {
    assert!(right("Odd", &["Odd/profile.dat", "Two/slot1.sav"], |h| h.g.own.push(h.env.home.join("Two"))));
    let mut h = home("Odd");
    h.put("Odd/GameUserSettings.ini", -50).back_up(-20).played(&[-10, -5]);
    assert!(matches!(judged(&h), Judged::Wrong(Doubt { why: Why::Settings, .. })));
    h.g.check.as_mut().unwrap().busy = true;
    assert_eq!(judged(&h), Judged::Unsure(h.g.own[0].clone()), "not said while a game runs");
}

#[test]
fn what_a_folder_holds_is_said() {
    let line = |own: &str, files: &[&str]| {
        let mut h = home(own);
        std::fs::create_dir_all(&h.g.own[0]).unwrap();
        for (n, f) in files.iter().enumerate() {
            h.put(f, -24 * (n as i64 + 1));
        }
        held(&h).line(h.now)
    };
    assert_eq!(line("Odd", &["Odd/slot1.sav", "Odd/slot2.sav"]), "Looks like saves: 2 files, newest from yesterday");
    assert_eq!(line("Odd", &["Odd/slot1.sav"]), "Looks like saves: 1 file, newest from yesterday");
    let many = ["Odd/Player.log", "Odd/a.png", "Odd/slot1.sav", "Odd/b.ini"];
    let three = "Looks like saves: 1 file, newest from ";
    assert!(line("Odd", &many).starts_with(three) && !line("Odd", &many).ends_with("yesterday"), "the saves alone");
    assert_eq!(line("Odd", &["Odd/a.dat"]), "Not sure yet that these are saves: 1 file, newest from yesterday");
    assert_eq!(line("Odd", &["Odd/Player.log", "Odd/GameUserSettings.ini"]), "Only settings or logs in it so far");
    assert_eq!(line("Odd", &[]), "Nothing in it yet");
    assert_eq!(line("Games/Quest", &["Games/Quest/quest.exe"]), "This is the folder the game is installed in");
}
