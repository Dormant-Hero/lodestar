use super::*;

#[test]
fn every_built_in_drawing_renders_with_its_colours_filled_in() {
    for set in Builtin::ALL {
        for (k, svg) in set.svgs().iter().enumerate() {
            let filled = coloured(svg, Color32::from_rgb(0x5a, 0xa2, 0xff));
            assert!(!filled.contains('$'), "{} {k}: a placeholder left", set.id());
            let img = crate::ui::gamer_card::rasterize(filled.as_bytes(), 48)
                .unwrap_or_else(|| panic!("{} {k} doesn't render", set.id()));
            assert_eq!(img.size, [48, 48]);
            assert!(img.pixels.iter().any(|p| p.a() > 0), "{} {k} is empty", set.id());
        }
    }
}

#[test]
fn colours_are_filled_in_lighter_and_darker() {
    let s = coloured("$M $D $S $L $H", Color32::from_rgb(200, 100, 0));
    assert_eq!(s, "#c86400 #6e3700 #381c00 #e1aa73 #f4e0cc");
}

#[test]
fn every_mark_has_its_own_place() {
    let mut marks: Vec<Mark> = Tier::ALL.iter().map(|t| Mark::Tier(*t)).collect();
    marks.extend([Mark::Level, Mark::Chip]);
    marks.extend(Grade::ALL.iter().map(|g| Mark::Grade(*g)));
    let slots: Vec<usize> = marks.iter().map(|m| m.slot()).collect();
    assert_eq!(slots, (0..SLOTS.len()).collect::<Vec<_>>());
    assert_eq!(SLOTS[Mark::Grade(Grade::VeryRare).slot()], "very-rare");
    assert_eq!(SLOTS[Mark::Tier(Tier::Grandmaster).slot()], "grandmaster");
}

fn write(p: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

#[test]
fn a_players_sets_are_read_from_their_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(&dir.join("Knights/rookie.png"), b"x");
    write(&dir.join("Knights/rookie.svg"), b"<svg/>");
    write(&dir.join("Knights/level.svg"), b"<svg/>");
    write(&dir.join("Knights/notes.txt"), b"hi");
    write(&dir.join("aardvark/very-rare.webp"), b"x");
    write(&dir.join(".hidden/rookie.png"), b"x");
    write(&dir.join("README.txt"), b"not a set");
    // A place's name as a folder isn't a picture.
    std::fs::create_dir_all(dir.join("Knights/chip.png")).unwrap();
    let sets = scan(dir);
    let names: Vec<&str> = sets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["aardvark", "Knights"], "by name, folders only, no hidden ones");
    let k = &sets[1];
    assert_eq!(k.files.len(), SLOTS.len());
    assert!(matches!(&k.files[0], File::Found(p, _) if p.ends_with("rookie.png")), "png is looked for first");
    assert!(matches!(&k.files[LEVEL], File::Found(p, _) if p.ends_with("level.svg")));
    assert_eq!(k.files[CHIP], File::Missing);
    assert_eq!(k.found(), 2);
    assert!(matches!(&sets[0].files[Mark::Grade(Grade::VeryRare).slot()], File::Found(..)));
}

#[test]
fn a_players_pictures_are_found_in_any_case() {
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("Mine/Rookie.PNG"), b"x");
    write(&tmp.path().join("Mine/LEVEL.Svg"), b"<svg/>");
    let set = &scan(tmp.path())[0];
    assert!(matches!(&set.files[0], File::Found(p, _) if p.ends_with("Rookie.PNG")));
    assert!(matches!(&set.files[LEVEL], File::Found(p, _) if p.ends_with("LEVEL.Svg")));
}

#[test]
fn a_picture_added_back_is_loaded_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("icons");
    write(&dir.join("Mine/level.png"), b"x");
    own_sets(&dir);
    take_changed(&dir);
    // Gone, then back (another picture) at the next looks.
    let again = || scans().lock().unwrap().get_mut(&dir).unwrap().at -= RESCAN;
    std::fs::remove_file(dir.join("Mine/level.png")).unwrap();
    again();
    own_sets(&dir);
    write(&dir.join("Mine/level.png"), b"xy");
    again();
    own_sets(&dir);
    assert_eq!(take_changed(&dir), [dir.join("Mine/level.png")]);
}

#[test]
fn a_players_set_has_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for k in 0..MAX_SETS + 5 {
        std::fs::create_dir_all(dir.join(format!("set {k:03}"))).unwrap();
    }
    std::fs::create_dir_all(dir.join("x".repeat(MAX_NAME_CHARS + 1))).unwrap();
    let sets = scan(dir);
    assert_eq!(sets.len(), MAX_SETS);
    assert!(sets.iter().all(|s| s.name.starts_with("set ")), "an overlong name is left out");
    // A picture over the limit keeps the star.
    let big = dir.join("set 000/grandmaster.png");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(MAX_PICTURE_BYTES + 1).unwrap();
    assert_eq!(scan(dir)[0].files[Tier::Grandmaster.index()], File::TooBig(big));
    // No folder at all: no sets.
    assert!(scan(&dir.join("nothing here")).is_empty());
}

#[test]
fn the_choices_list_the_built_in_sets_then_the_players() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(own_dir(tmp.path()).join("My knights")).unwrap();
    let c = choices(tmp.path());
    let values: Vec<&str> = c.iter().map(|(v, _)| v.as_str()).collect();
    assert_eq!(values, ["stars", "trophies", "crests", "blades", "sigils", "dragons", "own:My knights"]);
    assert_eq!(c[6].1, "My knights (yours)");
    assert_eq!(label("own:My knights", tmp.path()), "My knights (yours)");
    assert_eq!(label("own:Gone", tmp.path()), "Stars", "a removed set falls back to the stars");
    assert_eq!(shown_value("own:My knights", tmp.path()), "own:My knights");
    assert_eq!(shown_value("own:Gone", tmp.path()), "stars");
    assert_eq!(own_name("own:My knights"), Some("My knights"));
    assert_eq!(own_name("crests"), None);
}

#[test]
fn the_icon_folder_is_written_once_with_a_readme_and_an_example() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = prepare_folder(tmp.path()).unwrap();
    assert!(dir.join("README.txt").is_file());
    let sets = scan(&dir);
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].name, "Example");
    assert_eq!(sets[0].found(), 8, "six tiers, the level and the chip");
    for f in &sets[0].files {
        if let File::Found(p, _) = f {
            let text = std::fs::read_to_string(p).unwrap();
            assert!(!text.contains('$'), "{p:?} has its colours");
            assert!(crate::ui::gamer_card::rasterize(text.as_bytes(), 32).is_some(), "{p:?} renders");
        }
    }
    // The player's own changes stay: nothing is written over them.
    std::fs::write(dir.join("README.txt"), "mine").unwrap();
    std::fs::remove_dir_all(dir.join("Example")).unwrap();
    std::fs::create_dir_all(dir.join("Mine")).unwrap();
    prepare_folder(tmp.path()).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("README.txt")).unwrap(), "mine");
    assert!(!dir.join("Example").exists(), "no example once the player has a set");
}

#[test]
fn the_folder_opens_whatever_is_already_there_by_the_examples_name() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = own_dir(tmp.path());
    write(&dir.join("Example"), b"a file of the player's");
    assert_eq!(prepare_folder(tmp.path()).unwrap(), dir);
    assert_eq!(std::fs::read(dir.join("Example")).unwrap(), b"a file of the player's", "left alone");
    assert!(dir.join("README.txt").is_file());
}

#[test]
fn the_controller_steps_from_a_set_no_longer_there_as_from_the_stars() {
    let c: Vec<(String, String)> =
        ["stars", "trophies", "own:Mine"].iter().map(|v| (v.to_string(), String::new())).collect();
    assert_eq!(next_choice(&c, "stars"), "trophies");
    assert_eq!(next_choice(&c, "own:Mine"), "stars");
    assert_eq!(next_choice(&c, "own:Gone"), "trophies", "it showed as Stars, so the next is Trophies");
    assert_eq!(next_choice(&[], "stars"), "stars");
}

#[test]
fn rendered_built_in_pictures_are_kept_for_one_set_and_up_to_a_limit() {
    let mut cache: HashMap<Key, u32> = HashMap::new();
    let mut made = 0;
    let mut get = |cache: &mut HashMap<Key, u32>, set, px| {
        remember(cache, (set, 0, [0; 4], px), || {
            made += 1;
            px
        })
    };
    get(&mut cache, Builtin::Trophies, 16);
    get(&mut cache, Builtin::Trophies, 16);
    assert_eq!(cache.len(), 1, "made once");
    get(&mut cache, Builtin::Dragons, 16);
    assert!(cache.keys().all(|k| k.0 == Builtin::Dragons), "the other set's are let go");
    for px in 0..200 {
        get(&mut cache, Builtin::Dragons, 32 + px);
        assert!(cache.len() <= KEPT);
    }
    drop(get);
    assert_eq!(made, 202);
}

#[test]
fn any_set_can_be_shown_without_choosing_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut st = AppState::for_test(tmp.path());
    write(&own_dir(&st.paths.data_dir).join("Mine/level.svg"), Builtin::Crests.svgs()[LEVEL].as_bytes());
    st.config.gamer_card.icons = "blades".into();
    let mut show = |v: &str| resolve_preview(&mut st, v, None, ImgSize::Icon);
    assert!(matches!(show("stars"), IconSet::Stars));
    assert!(matches!(show("dragons"), IconSet::Preview(Builtin::Dragons)), "drawn beside the others");
    assert!(matches!(show("own:Gone"), IconSet::Stars));
    let mine = show("own:Mine");
    assert!(matches!(mine.own(Mark::Level), Some(Slot::Loading | Slot::Ready(_))));
    assert!(matches!(mine.own(Mark::Tier(Tier::Rookie)), Some(Slot::Fallback)), "no picture: a star stands in");
    assert_eq!(st.config.gamer_card.icons, "blades", "still the chosen one");
    assert!(matches!(resolve(&mut st), IconSet::Drawn(Builtin::Blades)));
}
