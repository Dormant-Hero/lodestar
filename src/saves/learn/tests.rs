use super::*;

const PREFIX: &str = "/t/prefix";
const USER: &str = "/t/prefix/drive_c/users/steamuser";

fn known(name: &str) -> Known {
    Known {
        names: vec![name.into()],
        prefix: PREFIX.into(),
        folders: vec![Path::new(PREFIX).join("drive_c/Games").join(name)],
        ..Default::default()
    }
}

/// Files that changed, by their path in the user's folder, or from `/`.
fn files(paths: &[&str]) -> Vec<Changed> {
    let one = |p: &&str| Changed { path: Path::new(USER).join(p), size: 1000, at: 60 };
    paths.iter().map(one).collect()
}

/// The folders found, by how sure it is, by their path in the user's folder.
fn found(changed: &[Changed], k: &Known, sure: Sure) -> Vec<String> {
    let all = learn(changed, k).into_iter().filter(|f| f.sure == sure);
    all.map(|f| f.folder.strip_prefix(USER).unwrap_or(&f.folder).to_str().unwrap().to_string()).collect()
}

/// `name`'s game, played while `paths` changed: the folders asked about, and those only shown.
fn asks(name: &str, paths: &[&str], clear: &[&str], unsure: &[&str]) {
    let (c, k) = (files(paths), known(name));
    assert_eq!(found(&c, &k, Sure::Clear), clear, "{name}: clear");
    assert_eq!(found(&c, &k, Sure::Unsure), unsure, "{name}: unsure");
    assert_eq!(found(&c, &k, Sure::Waiting), Vec::<String>::new(), "{name}: waiting");
}

#[test]
fn a_numbered_folder_is_found_by_what_is_in_it() {
    let dir = "AppData/Local/SomeEmu/41410/Storage";
    let changed = [
        &format!("{dir}/save0.qsd"),
        &format!("{dir}/profile.bin"),
        "Documents/Maker Works/Owlman/OkGame/Config/UserEngine.ini",
    ];
    // Whether the number is the game's id or no one's.
    let changed: Vec<&str> = changed.iter().map(|s| s.as_ref()).collect();
    asks("Bat Asylum", &changed, &[dir], &[]);
    let c = files(&changed);
    let id = HashSet::from(["41410".to_string()]);
    let own = learn(&c, &Known { ids: id.clone(), ..known("Bat Asylum") });
    assert_eq!((own.len(), own[0].by_id, own[0].files, own[0].bytes), (1, true, 2, 2000));
    // Another game's id: only shown, unless it is this one's as well.
    let others = Known { other_ids: id.clone(), ..known("Bat Asylum") };
    assert_eq!((found(&c, &others, Sure::Clear), found(&c, &others, Sure::Unsure)), (vec![], vec![dir.to_string()]));
    assert_eq!(found(&c, &Known { ids: id, ..others }, Sure::Clear), [dir]);
}

#[test]
fn two_folders_are_both_asked_about_and_three_are_none() {
    let game = "Documents/Big Games/Owl Knight";
    let changed = [
        "Documents/SomeEmu/Player/301750/BAK1Save01.qsd",
        "Documents/SomeEmu/Player/301750/profile.bin",
        &format!("{game}/77/SaveData/backup/2025-01-02 BAK1Save01.qsd"),
        &format!("{game}/GFXSettings.BatKnight.xml"),
    ];
    let two = ["Documents/SomeEmu/Player/301750", "Documents/Big Games/Owl Knight/77/SaveData"];
    asks("Owl Knight", &changed, &two, &[]);
    asks(
        "Flag Resynced",
        &[
            "AppData/Roaming/SomeEmu/70770/1.save",
            "AppData/Roaming/SomeEmu/70770/2.save",
            "AppData/Local/Publisher/x/save/manifest.json",
            "Documents/Flags/Flag.ini",
        ],
        &["AppData/Roaming/SomeEmu/70770", "AppData/Local/Publisher/x/save"],
        &[],
    );
    let many = ["Documents/A/a.sav", "Documents/B/b.sav", "Documents/C/c.sav"];
    asks("Quest", &many, &[], &["Documents/A", "Documents/B", "Documents/C"]);
}

#[test]
fn the_folder_for_saves_not_the_one_for_a_single_save() {
    // A save rotated in a folder of its own.
    let farm = "AppData/Roaming/StarFarm/Saves/Farm_1234";
    let rotated = [
        &format!("{farm}/Farm_1234"),
        &format!("{farm}/Farm_1234_old"),
        &format!("{farm}/SaveGameInfo"),
        &format!("{farm}/SaveGameInfo_old"),
        "AppData/Roaming/StarFarm/startup_preferences",
    ];
    asks("Star Farm", &rotated, &["AppData/Roaming/StarFarm/Saves"], &[]);
    // A new folder for each.
    let auto: Vec<String> = (11..15).map(|i| format!("AppData/Local/Studio/Big RPG/AutoSave-{i}/save.dat")).collect();
    let auto: Vec<&str> = auto.iter().map(String::as_str).collect();
    asks("Big RPG", &auto, &["AppData/Local/Studio/Big RPG"], &[]);
    asks("Big RPG", &["AppData/Local/Studio/Big RPG/slot1/save.bin"], &["AppData/Local/Studio/Big RPG"], &[]);
    // Never up from a bare number: that would be every game's.
    asks("Wolf", &["AppData/Roaming/Wolf/7656/Q0000.sl2"], &["AppData/Roaming/Wolf/7656"], &[]);
    asks("Wolf", &["AppData/Roaming/SomeEmu/123/1.save"], &["AppData/Roaming/SomeEmu/123"], &[]);
    for n in ["AutoSave-12", "slot1", "Save 3", "quicksave_02", "Chapter 4", "Manual-Save-7"] {
        assert!(one_slot(n), "{n}");
    }
    for n in ["123", "Saves", "Player1", "AutoSave", "save-20250102", "Farm_12", ""] {
        assert!(!one_slot(n), "{n}");
    }
}

#[test]
fn settings_logs_and_caches_are_never_a_sign() {
    let climb = "AppData/LocalLow/Studio/Watch Tower";
    let settings = [&format!("{climb}/saves/keyBind.bnd"), &format!("{climb}/output_log.txt")];
    asks("Watch Tower", &settings.map(|s| s.as_ref()), &[], &[]);
    // Beside a save, they don't count against it.
    let with = [&format!("{climb}/saves/keyBind.bnd"), &format!("{climb}/saves/a.sav")];
    asks("Watch Tower", &with.map(|s| s.as_ref()), &[&format!("{climb}/saves")], &[]);
    asks(
        "Bug Knight",
        &["AppData/LocalLow/Team/Bug Knight/AppConfig.ini", "AppData/LocalLow/Team/Bug Knight/Player.log"],
        &[],
        &[],
    );
    // Nothing in the name says it is a save: shown, never asked.
    let played = ["AppData/LocalLow/Team/Bug Knight/user1.dat", "AppData/LocalLow/Team/Bug Knight/AppConfig.ini"];
    asks("Bug Knight", &played, &[], &["AppData/LocalLow/Team/Bug Knight"]);
    asks("Shooter", &["Saved Games/Shooter/stats.bin"], &[], &["Saved Games/Shooter"]);
    asks(
        "Online Game",
        &["AppData/Local/OnlineGame/Saved/LocalStorage/x.db"],
        &[],
        &["AppData/Local/OnlineGame/Saved/LocalStorage"],
    );
    // A folder or file named for the game isn't a crash report.
    let crash = "AppData/Local/Crash Marsupial/Saved/SaveGames";
    asks("Crash Marsupial™ 4", &[&format!("{crash}/Crash.sav")], &[crash], &[]);
    asks("Other", &["AppData/Local/CrashReports/save1.dat"], &[], &[]);
}

#[test]
fn a_folder_with_a_login_in_it_is_never_offered() {
    asks("Web Game", &["AppData/Roaming/Web Game/save1.dat", "AppData/Roaming/Web Game/Cookies"], &[], &[]);
    asks("Web Game", &["AppData/Local/WG/game.sav", "AppData/Local/WG/webcache/Cookies"], &[], &[]);
    // One that didn't change in this play counts as much.
    let c = files(&["AppData/Local/WG/game.sav"]);
    let with = |d: &str| Known { logins: HashSet::from([Path::new(USER).join(d)]), ..known("Web Game") };
    assert_eq!(learn(&c, &with("AppData/Local/WG/web/profile")), []);
    assert_eq!(learn(&c, &with("AppData/Local/Other")).len(), 1);
    for n in ["Cookies", "auth.json", "accounts.xml", "refresh_token", "id.pem", "keys.txt", "Login Data", "key4.db"] {
        assert!(is_login(n), "{n}");
    }
    for n in ["keyBind.bnd", "author.dat", "monkey.sav", "save0.qsd"] {
        assert!(!is_login(n), "{n}");
    }
}

#[test]
fn other_programs_and_shared_folders_are_never_offered() {
    asks("Quest", &["AppData/Local/Steam/x/a.sav", "Documents/Quest BACKUP.sav"], &[], &[]);
    asks("Quest", &["Documents BACKUP/Quest/a.sav", "AppData/Local/Epic Games Launcher/Saved/a.sav"], &[], &[]);
    asks("Quest", &["AppData/Local/Pub/Social Club/a.sav", "/t/prefix/drive_c/windows/temp/save1.dat"], &[], &[]);
    asks("Quest", &["/t/prefix/drive_c/windows/Quest/save1.dat", "AppData/Local/Quest/IndexedDB/save1.db"], &[], &[]);
    // A store's folder deeper inside the game's is the game's.
    let deep = "AppData/Local/BIGPUB/SOMEQUEST/Steam/7656119";
    asks("SOMEQUEST", &[&format!("{deep}/a.sav")], &[deep], &[]);
    // One that holds other folders and isn't named for the game: a publisher's.
    let c = files(&["Documents/Big Games/a.sav"]);
    let mut k = known("Bat Game");
    k.with_folders.insert(Path::new(USER).join("Documents/Big Games"));
    assert_eq!(found(&c, &k, Sure::Unsure), ["Documents/Big Games"]);
    k.names = vec!["Big Games".into()];
    assert_eq!(found(&c, &k, Sure::Clear), ["Documents/Big Games"]);
    // Given to another game, or holding what is another game's.
    let c = files(&["AppData/Roaming/Thing/7656/a.sav"]);
    for theirs in ["AppData/Roaming/Thing", "AppData/Roaming/Thing/7656", "AppData/Roaming/Thing/7656/more/b.sav"] {
        assert_eq!(learn(&c, &Known { others: vec![Path::new(USER).join(theirs)], ..known("Quest") }), [], "{theirs}");
    }
}

/// A short title is in many names: only whole words count, and only a folder with the title for a name
/// is the game's above one with a number.
#[test]
fn a_short_title_in_another_folders_name_says_nothing() {
    for emu in ["SomeEmu", "Some Emu"] {
        let id = format!("AppData/Roaming/{emu}/saves/41410");
        asks("Some", &[&format!("{id}/remote/save0.qsd")], &[&id], &[]);
    }
    assert!(!titled("Maxis", &["Max: The Curse".into()]) && titled("Max", &["Max: The Curse".into()]));
    assert!(titled("Max 2", &["Max".into()]) && titled("MadeUpValley2", &["Made-up Valley".into()]));
    asks("Some", &["AppData/Roaming/Some/saves/41410/save0.qsd"], &["AppData/Roaming/Some/saves"], &[]);
}

#[test]
fn what_changes_in_other_prefixes_too_is_no_ones() {
    let at = |p: &str| place_print(Path::new("drive_c/users/steamuser").join(p).as_path());
    let c = files(&["AppData/Roaming/Thing/save-1700000001.dat"]);
    let same = |p: &str| learn(&c, &Known { everywhere: HashSet::from([at(p)]), ..known("Quest") }).is_empty();
    assert!(same("AppData/Roaming/Thing/save-1700000001.dat"));
    assert!(same("appdata/roaming/thing/Save-1699999999.dat"), "a date in its name");
    assert!(!same("AppData/Roaming/Thing/save-2.dat"));
    // Another user's name in the other prefix.
    let theirs = place_print(Path::new("drive_c/users/me/AppData/Roaming/Thing/save-1700000001.dat"));
    assert_eq!(learn(&c, &Known { everywhere: HashSet::from([theirs]), ..known("Quest") }), []);
    // Two games of one store emulator, each in its own prefix: the number is the game's.
    let c = files(&["AppData/Local/SomeEmu/300160/Storage/save0.qsd"]);
    let other = HashSet::from([at("AppData/Local/SomeEmu/414100/Storage/save0.qsd")]);
    assert_eq!(found(&c, &Known { everywhere: other, ..known("Quest") }, Sure::Clear).len(), 1);
}

#[test]
fn outside_the_user_folders_a_second_play_has_to_agree() {
    // Chapter saves a game comes with, unpacked at its first start.
    let c = files(&["/t/prefix/drive_c/Games/Hell/Content/Chapters/Chapter5start.sav"]);
    let mut k = known("Hell");
    let dir = "/t/prefix/drive_c/Games/Hell/Content/Chapters";
    assert_eq!((found(&c, &k, Sure::Waiting), found(&c, &k, Sure::Clear)), (vec![dir.to_string()], vec![]));
    k.earlier.insert(dir.into());
    assert_eq!(found(&c, &k, Sure::Clear), [dir]);
    // It changed between two plays too: another program's, perhaps.
    k.between.insert(dir.into());
    assert_eq!(found(&c, &k, Sure::Unsure), [dir]);
    // Never the game's folder itself, nor anything of no use as a sign.
    let k = known("Hell");
    assert_eq!(learn(&files(&["/t/prefix/drive_c/Games/Hell/a.sav", "/t/prefix/drive_c/a.sav"]), &k), []);
    assert_eq!(learn(&files(&["/t/prefix/drive_c/Games/Hell/data/x.bin", "/elsewhere/a/b.sav"]), &k), []);
}

#[test]
fn an_update_during_the_play_is_left_out() {
    let at =
        |i: usize, at| Changed { path: format!("/t/prefix/drive_c/Games/Hell/lvl/save{i}.dat").into(), size: 1, at };
    let mut c: Vec<Changed> = (0..INSTALL_FILES).map(|i| at(i, 600 + (i % 60) as i64)).collect();
    assert_eq!(learn(&c, &known("Hell")), []);
    c.push(at(99, 6000));
    let f = learn(&c, &known("Hell"));
    assert_eq!((f.len(), f[0].files, f[0].sure), (1, 1, Sure::Waiting));
}

#[test]
fn a_folder_many_programs_share() {
    let p = Path::new(PREFIX);
    for d in [
        "",
        "drive_c",
        "drive_c/users",
        "drive_c/users/me",
        "drive_c/users/me/appdata",
        "drive_c/users/me/AppData/Local",
        "drive_c/users/me/Documents/My Games",
    ] {
        assert!(shared_place(p, &p.join(d)), "{d}");
    }
    assert!(shared_place(p, Path::new("/t")));
    for d in [
        "drive_c/users/me/Documents/Quest",
        "drive_c/users/me/App",
        "drive_c/Games/Q",
        "drive_c/users/me/Saved Games/Q",
    ] {
        assert!(!shared_place(p, &p.join(d)), "{d}");
    }
}

/// How the common engines save.
#[test]
fn the_usual_engines() {
    let unreal = "AppData/Local/Quest/Saved/SaveGames";
    asks(
        "Quest",
        &[&format!("{unreal}/Slot1.sav"), "AppData/Local/Quest/Saved/Config/Windows/Engine.ini"],
        &[unreal],
        &[],
    );
    let godot = "AppData/Roaming/Godot/app_userdata/Quest";
    asks("Quest", &[&format!("{godot}/save_game.dat"), &format!("{godot}/shader_cache/a.bin")], &[godot], &[]);
    let renpy = "AppData/Roaming/RenPy/Quest-1612345678";
    asks("Quest", &[&format!("{renpy}/1-1-LT1.save"), &format!("{renpy}/persistent")], &[renpy], &[]);
    let java = "AppData/Roaming/.quest/saves";
    asks("Quest", &[&format!("{java}/New World/level.dat"), "AppData/Roaming/.quest/logs/latest.log"], &[java], &[]);
    let web = "AppData/Local/Quest/User Data/Default/Local Storage/leveldb/000003.log";
    asks("Quest", &[web], &[], &[]);
    let maker = files(&["/t/prefix/drive_c/Games/Quest/www/save/file1.rpgsave"]);
    assert_eq!(found(&maker, &known("Quest"), Sure::Waiting), ["/t/prefix/drive_c/Games/Quest/www/save"]);
}

#[test]
fn the_outer_of_two_clear_folders_and_nothing_too_big() {
    let pub_dir = "AppData/Local/Quest";
    let c = files(&[&format!("{pub_dir}/a.sav"), &format!("{pub_dir}/more/b.sav"), &format!("{pub_dir}/more/c.sav")]);
    assert_eq!(found(&c, &known("Quest"), Sure::Clear), [pub_dir]);
    // Without a sign, too much for saves; with one, its size says nothing.
    let big = |n: &str| Changed { size: UNSURE_MAX_BYTES, ..files(&[n]).remove(0) };
    assert_eq!(learn(&[big("AppData/Local/Quest/world.bin")], &known("Quest")), []);
    assert_eq!(found(&[big("AppData/Local/Quest/world.sav")], &known("Quest"), Sure::Clear), ["AppData/Local/Quest"]);
    // A game's data named like saves, in its own folder.
    let at = |i: usize| Changed {
        path: format!("/t/prefix/drive_c/Games/Hell/lvl/save{i}.dat").into(),
        size: 1,
        at: i as i64 * 60,
    };
    let many: Vec<Changed> = (0..ELSEWHERE_FILES).map(at).collect();
    assert_eq!(learn(&many[1..], &known("Hell")).len(), 1);
    assert_eq!(learn(&many, &known("Hell")), []);
}

/// Clear in no play, however many agree.
fn never_clear(name: &str, path: &str) {
    let c = files(&[path]);
    let mut k = known(name);
    for f in learn(&c, &k) {
        k.earlier.insert(f.folder);
    }
    assert_eq!(found(&c, &k, Sure::Clear), Vec::<String>::new(), "{path}");
}

#[test]
fn a_shared_folder_is_never_a_games() {
    let drive = "/t/prefix/drive_c";
    for d in ["users/me", "users/me/AppData", "users/me/My Documents", "users/me/Desktop", "users/Public"] {
        never_clear("Quest", &format!("{drive}/{d}/save1.dat"));
    }
    for d in ["users/Public/Documents", "ProgramData", "Program Files (x86)", "Program Files/Common Files", "Games"] {
        never_clear("Quest", &format!("{drive}/{d}/save1.dat"));
    }
    // One step up from a slot, but not to `Games`.
    let c = files(&[&format!("{drive}/Games/slot1/save.dat")]);
    assert_eq!(found(&c, &known("Quest"), Sure::Waiting), [format!("{drive}/Games/slot1")]);
}

#[test]
fn a_game_installed_into_the_prefix_itself() {
    for folder in ["/t/prefix", "/t/prefix/drive_c", "/t", "/t/prefix/drive_c/users"] {
        let k = Known { folders: vec![folder.into()], ..known("Quest") };
        let saves = "AppData/Local/Quest/Saved/SaveGames";
        assert_eq!(found(&files(&[&format!("{saves}/a.sav")]), &k, Sure::Clear), [saves], "{folder}");
        assert_eq!(learn(&files(&["Documents/save1.dat"]), &k), [], "{folder}");
        assert_eq!(learn(&files(&["/t/prefix/drive_c/windows/a/save1.dat"]), &k), [], "{folder}");
    }
}

#[test]
fn a_folder_holding_a_doubtful_one_is_doubtful() {
    let c = files(&["Documents/Foo/SomeEmu/last_save.dat", "Documents/Foo/SomeEmu/41410/save0.qsd"]);
    let k = Known { other_ids: HashSet::from(["41410".into()]), ..known("Quest") };
    assert_eq!(found(&c, &k, Sure::Clear), Vec::<String>::new());
    assert_eq!(found(&c, &k, Sure::Unsure).len(), 2);
    // Seen in it, though nothing there changed; not in a folder with the game's title.
    let c = files(&["Documents/Foo/SomeEmu/last_save.dat"]);
    let at = |d: &str| HashSet::from([Path::new(USER).join(d)]);
    let k = Known { numbered: at("Documents/Foo/SomeEmu/41410"), ..known("Quest") };
    assert_eq!(found(&c, &k, Sure::Unsure).len(), 1);
    let c = files(&["Documents/Foo/Quest/last_save.dat"]);
    let k = Known { numbered: at("Documents/Foo/Quest/41410"), ..known("Quest") };
    assert_eq!(found(&c, &k, Sure::Clear).len(), 1);
    // So is one holding a folder that changed between plays.
    let k = Known { between: at("Documents/Foo/Quest/web"), ..known("Quest") };
    assert_eq!(found(&c, &k, Sure::Unsure).len(), 1);
}

#[test]
fn every_games_saves_are_not_this_games() {
    let dir = "AppData/Roaming/SomeEmu/saves/41410";
    asks("Quest", &[&format!("{dir}/remote/save0.qsd")], &[dir], &[]);
    // `001` is a slot, not an id.
    let slots = "AppData/Roaming/Studio/saves";
    asks("Quest", &[&format!("{slots}/001/a.sav"), &format!("{slots}/002/b.sav")], &[slots], &[]);
    // In a folder with its title, the numbers are its own.
    let own = "AppData/Roaming/Star Farm/Saves";
    asks("Star Farm", &[&format!("{own}/76561190000000000/a.sav")], &[own], &[]);
}

#[test]
fn launchers_and_sdks_by_part_of_their_name() {
    asks("Quest", &["AppData/Local/Larger Studios/Launcher/savedState.json"], &[], &[]);
    asks("Quest", &["AppData/Local/5K Launcher/saved_state.json", "AppData/Local/mpay/saved_user.dat"], &[], &[]);
    // Settings named like a save by their ending only.
    asks("Quest", &["AppData/Local/Quest/options.sav", "AppData/Local/Quest/graphics.sav"], &[], &[]);
    asks("Quest", &["AppData/Local/Quest/options_save.dat"], &["AppData/Local/Quest"], &[]);
}

#[test]
fn a_publishers_name_in_the_title_is_not_the_title() {
    let sees = |name: &str, dir: &str| {
        let c = files(&[&format!("{dir}/save.dat")]);
        let with = HashSet::from([Path::new(USER).join(dir)]);
        let earlier = with.clone();
        learn(&c, &Known { with_folders: with, earlier, ..known(name) })[0].sure
    };
    assert_eq!(sees("BIGPUB Pike Fishing", "AppData/Roaming/BIGPUB"), Sure::Unsure);
    assert_eq!(sees("Quest", "/t/prefix/drive_c/ProgramData/Publisher"), Sure::Unsure);
    assert_eq!(sees("Quest", "AppData/Roaming/Publisher/OkGame"), Sure::Clear);
    assert_eq!(sees("Quest", "/t/prefix/drive_c/ProgramData/Quest"), Sure::Clear);
    assert_eq!(sees("Kunai Road: Shadows Twice", "AppData/Roaming/Kunai Road"), Sure::Clear);
    assert_eq!(sees("Kunai Road - Remastered", "AppData/Roaming/Kunai Road"), Sure::Clear);
}

#[test]
fn an_install_over_a_minutes_turn() {
    let at = |i: i64| 600 + 55 + i / 4;
    assert_eq!(installs((0..INSTALL_FILES as i64).map(at).collect()), [(655, 664)]);
    assert_eq!(installs((0..INSTALL_FILES as i64 - 1).map(at).collect()), []);
    assert_eq!(installs((0..200).map(|i| i * 2).collect()), []);
}
