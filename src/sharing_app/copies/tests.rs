use super::super::games::tests::{QUEST, rom_here};
use super::super::saves::tests::{GAMES, Two, id, pc};
use super::*;

const FILES: [&str; 2] = ["ps1/Quest/q.cue", "ps1/Quest/q.bin"];

/// The desktop has a game the laptop may copy, and the laptop a folder for ROMs.
fn two() -> (Two, GameId) {
    let mut t = Two::new(GAMES, GAMES);
    let quest = rom_here(&mut t.desk, QUEST, "sony_playstation", &FILES);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, true);
    rom_here(&mut t.lap, "Another", "sony_playstation", &["psx/another.chd"]);
    (t, quest)
}

pub(in crate::sharing_app) fn copies(t: &Two) -> &Copies {
    &t.lap.sharing.copies
}

impl Two {
    /// The laptop's page: which games the desktop has.
    fn shelf(&mut self) -> Vec<Shown> {
        let desk = pc(&self.lap).id;
        self.lap.look_at_games(desk);
        assert!(self.until(|t| !matches!(copies(t).shelves[&desk], Shelf::Asked(_))));
        match &copies(self).shelves[&desk] {
            Shelf::Here(games) => games.clone(),
            Shelf::Not(not, _) => panic!("{not:?}"),
            Shelf::Asked(_) => unreachable!(),
        }
    }

    /// The player picks the game there, and looks at what would come.
    pub(super) fn pick(&mut self, game: GameId) {
        let games = self.shelf().into_iter().filter(|s| s.told.id == game).collect();
        let desk = pc(&self.lap).id;
        self.lap.look_into(desk, games);
        assert!(self.until(|t| !copies(t).look.as_ref().unwrap().looking()));
    }

    fn copy(&mut self, game: GameId) {
        self.pick(game);
        self.lap.copy_games();
        assert!(self.until(|t| !copies(t).beginning()));
    }

    fn here(&self, file: &str) -> Option<String> {
        std::fs::read_to_string(self.lap.paths.home.join("roms").join(file)).ok()
    }

    /// Nothing of a copy is left, but what is in its place.
    fn no_trace(&self) {
        assert!(Journal::all(&self.lap.paths.data_dir).is_empty());
        assert!(self.lap.db.copies().unwrap().is_empty() && copies(self).rows.is_empty());
        let all = std::fs::read_dir(self.lap.paths.home.join("roms/psx")).unwrap();
        assert!(all.flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".lodestar")));
    }

    /// The laptop's Lodestar ends, and starts again.
    pub(super) fn restart(&mut self) {
        self.lap.config.sharing.enabled = false;
        self.lap.sharing_switched();
        assert!(self.until(|t| copies(t).now.is_none()));
        self.lap.sharing.copies = Copies::default();
        self.lap.config.sharing.enabled = true;
        self.lap.sharing_switched();
        // (On another port, in tests: the laptop calls.)
        self.connect();
    }
}

#[test]
fn a_picked_game_is_shown_first_and_then_copied() {
    let (mut t, quest) = two();
    let shelf = t.shelf();
    let here = t.lap.games_here_of(&shelf);
    assert!(!here.contains_key(&quest));
    let racer = shelf.iter().find(|s| s.told.name == "Racer").unwrap().told.id;
    assert_eq!(here[&racer], Match::Same(id(&t.lap, "Racer")));
    t.pick(quest);
    let look = copies(&t).look.as_ref().unwrap();
    let found = look.plans[0].found.as_ref().unwrap();
    assert_eq!(found.into, t.lap.paths.home.join("roms/psx"), "the folder this PC has for that console");
    let size = |f: &str| f.len() as u64;
    assert_eq!(found.files().collect::<Vec<_>>(), [("Quest/q.cue", size(FILES[0])), ("Quest/q.bin", size(FILES[1]))]);
    assert_eq!(found.size(), size(FILES[0]) + size(FILES[1]));
    assert_eq!(t.here("psx/Quest/q.cue"), None, "nothing before the player said so");
    t.lap.copy_games();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(t.here("psx/Quest/q.cue").as_deref(), Some(FILES[0]));
    assert_eq!(t.here("psx/Quest/q.bin").as_deref(), Some(FILES[1]));
    let done = &copies(&t).done[0];
    assert_eq!((done.game, done.main.clone()), (quest, t.lap.paths.home.join("roms/psx/Quest/q.cue")));
    t.no_trace();
    assert_eq!(t.lap.config.emulation.rom_folders.len(), 1, "it is found there already");
}

/// Where nothing was set up for ROMs, or the player wants another folder, that folder is looked through from now on.
#[test]
fn a_game_goes_into_the_folder_the_player_chose() {
    let (mut t, quest) = two();
    t.lap.config.emulation.rom_folders.clear();
    t.pick(quest);
    let into = |t: &Two| copies(t).look.as_ref().unwrap().plans[0].found.as_ref().unwrap().into.clone();
    let home = t.lap.paths.home.clone();
    assert!(into(&t).starts_with(home.join("ROMs")), "{:?}", into(&t));
    t.lap.copy_into(&home.join("big drive"));
    assert!(t.until(|t| !copies(t).look.as_ref().unwrap().looking()));
    let console = into(&t);
    assert_eq!(console.parent(), Some(&*home.join("big drive")));
    t.lap.copy_games();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert!(console.join("Quest/q.bin").is_file());
    let folders: Vec<_> = t.lap.config.emulation.rom_folders.values().map(|f| f.path.clone()).collect();
    assert_eq!(folders, [home.join("big drive")]);
}

/// With nothing set up for ROMs, Lodestar looks for a folder on its own: in a test never on this PC's drives.
#[test]
fn a_copy_in_a_test_finds_no_folder_of_this_pc() {
    let (mut t, quest) = two();
    t.lap.config.emulation = Default::default();
    assert!(t.lap.config.emulation.auto_folders && t.lap.config.emulation.rom_folders.is_empty());
    t.pick(quest);
    let into = copies(&t).look.as_ref().unwrap().plans[0].found.as_ref().unwrap().into.clone();
    assert!(into.starts_with(&t.lap.paths.home), "{}", into.display());
    t.lap.copy_games();
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert!(copies(&t).done[0].main.starts_with(&t.lap.paths.home));
}

#[test]
fn copying_waits_while_a_game_runs_on_either_pc() {
    let (mut t, quest) = two();
    let racer = (id(&t.desk, "Racer"), id(&t.lap, "Racer"));
    t.desk.launcher.pretend_running(racer.0);
    t.copy(quest);
    assert!(t.until(|t| matches!(copies(t).rows[0].stands, Stands::Until(_, Not::No(No::Running)))));
    assert_eq!(t.lap.copy_line(&copies(&t).rows[0]).0, "Waits while a game runs on Desktop");
    t.lap.launcher.pretend_running(racer.1);
    t.desk.launcher.pretend_ended(racer.0);
    let since = Instant::now();
    t.until(|_| since.elapsed() > 3 * PLAYED);
    assert!(copies(&t).now.is_none() && copies(&t).done.is_empty());
    assert!(t.lap.copy_line(&copies(&t).rows[0]).0.starts_with("Waits while you play"));
    t.lap.launcher.pretend_ended(racer.1);
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.no_trace();
}

#[test]
fn what_is_paused_or_cut_goes_on_after_a_restart() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    t.lap.pause_copy(&copy, true);
    t.desk.launcher.pretend_ended(racer);
    t.restart();
    assert!(t.until(|t| !copies(t).rows.is_empty()));
    let since = Instant::now();
    t.until(|_| since.elapsed() > 3 * PLAYED);
    let r = &copies(&t).rows[0];
    assert!(r.paused && r.id == copy && copies(&t).now.is_none());
    assert_eq!(t.lap.copy_line(r), ("Paused".into(), false));
    t.lap.pause_copy(&copy, false);
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.no_trace();
}

/// Notes a newer Lodestar made: said, and left alone.
#[test]
fn notes_that_cant_be_read_are_told_of() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    let notes = t.lap.paths.data_dir.join("sharing/copies").join(format!("{copy}.json"));
    t.lap.pause_copy(&copy, true);
    assert!(t.until(|t| copies(t).now.is_none()));
    let good = std::fs::read(&notes).unwrap();
    std::fs::write(&notes, "{}").unwrap();
    t.restart();
    assert!(t.until(|t| copies(t).read));
    assert!(copies(&t).rows.is_empty() && copies(&t).unread == 1 && notes.is_file());
    assert!(super::super::games_page::unread_line(1).unwrap().contains(".lodestar-copy-"));
    // They can be read again (the newer Lodestar is back): it goes on where it was.
    std::fs::write(&notes, good).unwrap();
    t.desk.launcher.pretend_ended(racer);
    t.restart();
    assert!(t.until(|t| copies(t).read));
    assert!(copies(&t).rows[0].paused && copies(&t).left_over.is_empty());
    t.lap.pause_copy(&copy, false);
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.no_trace();
}

/// A console's folder in there keeps its name, whatever that is.
#[test]
fn a_chosen_folder_is_used_as_it_is() {
    let (mut t, quest) = two();
    let root = t.lap.paths.home.join("big drive");
    std::fs::create_dir_all(root.join("PlayStation")).unwrap();
    t.pick(quest);
    t.lap.copy_into(&root);
    assert!(t.until(|t| !copies(t).look.as_ref().unwrap().looking()));
    assert_eq!(copies(&t).look.as_ref().unwrap().plans[0].found.as_ref().unwrap().into, root.join("PlayStation"));
}

/// The page was open before the other PC was there.
#[test]
fn a_pc_that_comes_later_is_asked_for_its_games() {
    let (mut t, quest) = two();
    let desk = pc(&t.lap).id;
    t.shelf();
    t.lap.sharing.copies.shelves.insert(desk, Shelf::Not(Not::Connected, Instant::now()));
    assert!(t.until(|t| copies(t).has_games(desk)));
    // Why it isn't said stays, when it is something else.
    t.lap.sharing.copies.shelves.insert(desk, Shelf::Not(Not::Older, Instant::now() - ASK_AGAIN));
    t.settle();
    assert!(matches!(copies(&t).shelves[&desk], Shelf::Not(Not::Older, _)));
    assert!(t.shelf().iter().any(|s| s.told.id == quest));
}

#[test]
fn a_game_that_isnt_wanted_any_more_leaves_nothing() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    t.lap.drop_copy(&copy);
    assert!(t.until(|t| copies(t).rows.is_empty()));
    t.no_trace();
    assert_eq!(t.here("psx/Quest/q.cue"), None);
}

/// The other PC doesn't give its games any more: said, and tried again only when the player wants that.
#[test]
fn what_is_in_the_way_is_said_and_nothing_goes_by_itself() {
    let (mut t, quest) = two();
    t.pick(quest);
    let lap = pc(&t.desk).id;
    t.desk.give_games_to(lap, false);
    t.lap.copy_games();
    let off = End::There(Not::No(No::Off));
    assert!(t.until(|t| copies(t).rows.first().is_some_and(|r| r.stands == Stands::Stuck(off.clone()))));
    assert!(t.lap.copy_line(&copies(&t).rows[0]).0.starts_with("Desktop doesn't give this PC such games."));
    let copy = copies(&t).rows[0].id.clone();
    t.desk.give_games_to(lap, true);
    t.lap.copy_again(&copy, false);
    assert!(t.until(|t| copies(t).done.len() == 1));
    // The same once more: its name is taken by now, and what is there stays.
    std::fs::write(t.lap.paths.home.join("roms/psx/Quest/q.cue"), "mine").unwrap();
    t.copy(quest);
    let failed = &copies(&t).failed;
    assert!(matches!(&failed[..], [Failed { end: End::Here(Stop::Taken(_)), name, .. }] if name == QUEST));
    assert_eq!(t.here("psx/Quest/q.cue").as_deref(), Some("mine"));
}

/// The PC it came from is gone: also when that one is paired again, a half copy never goes on by itself.
#[test]
fn a_half_copy_of_a_removed_pc_only_waits_to_be_removed() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let (desk, copy) = (pc(&t.lap), copies(&t).rows[0].id.clone());
    t.lap.remove_paired_pc(&desk);
    let left = [LeftOver { id: copy.clone(), name: QUEST.into(), why: None }];
    assert!(copies(&t).rows.is_empty() && copies(&t).left_over == left);
    assert!(t.until(|t| copies(t).now.is_none()));
    t.lap.sharing.copies = Copies::default();
    t.lap.db.add_paired_pc(&desk.key, "Another", "", now_unix()).unwrap();
    assert!(t.until(|t| copies(t).read));
    assert!(copies(&t).rows.is_empty() && copies(&t).left_over == left);
    t.lap.drop_copy(&copy);
    assert!(t.until(|t| copies(t).left_over.is_empty()));
    t.no_trace();
}

/// Lodestar ended after a copy was begun and before the library knew of it.
#[test]
fn a_copy_that_wasnt_noted_yet_goes_on() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    t.lap.db.forget_copy(&copy).unwrap();
    t.desk.launcher.pretend_ended(racer);
    t.restart();
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.no_trace();
}

#[test]
fn a_pc_removed_while_its_copy_begins_leaves_nothing_that_waits() {
    let (mut t, quest) = two();
    t.pick(quest);
    assert!(t.lap.copy_games() && copies(&t).beginning());
    let desk = pc(&t.lap);
    t.lap.remove_paired_pc(&desk);
    assert!(t.until(|t| !copies(t).beginning()));
    assert!(copies(&t).rows.is_empty() && t.lap.db.copies().unwrap().is_empty());
    assert_eq!((copies(&t).left_over.len(), t.lap.copying_line()), (1, None));
    let copy = copies(&t).left_over[0].id.clone();
    t.lap.drop_copy(&copy);
    assert!(t.until(|t| copies(t).left_over.is_empty()));
    t.no_trace();
}

/// "Make a new key" forgets all PCs.
#[test]
fn a_new_key_leaves_no_copy_that_waits() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    t.lap.replace_sharing_key();
    assert!(copies(&t).rows.is_empty() && copies(&t).left_over.len() == 1);
}

/// Its PC is removed in the moment the last file gets to its place.
#[test]
fn a_game_that_got_here_is_here_though_its_pc_is_gone() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    assert!(t.until(|t| copies(t).now.is_none() && copies(t).rows[0].stands != Stands::Next));
    let (desk, copy) = (pc(&t.lap), copies(&t).rows[0].id.clone());
    t.lap.remove_paired_pc(&desk);
    let drive = t.lap.paths.home.join("big drive");
    std::fs::create_dir_all(&drive).unwrap();
    t.lap.copy_ended(&copy, Ended { copy: None, end: Ok(drive.join("psx/q.cue")), add: Some(drive.clone()) });
    assert!(copies(&t).left_over.is_empty() && copies(&t).unseen);
    assert!(t.lap.config.emulation.rom_folders.values().any(|f| f.path == drive));
}

/// A drive that is taken out while a copy waits, and plugged in again.
#[test]
fn a_copy_goes_on_once_its_drive_is_back() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    assert!(t.until(|t| copies(t).now.is_none() && copies(t).open.is_some()));
    t.lap.pause_copy(&copy, true);
    assert!(copies(&t).open.is_none(), "the drive is free");
    let (psx, away) = (t.lap.paths.home.join("roms/psx"), t.lap.paths.home.join("away"));
    std::fs::rename(&psx, &away).unwrap();
    t.desk.launcher.pretend_ended(racer);
    t.lap.pause_copy(&copy, false);
    let gone = Stands::Stuck(End::Here(Stop::NoFolder(psx.clone())));
    assert!(t.until(|t| copies(t).rows[0].stands == gone));
    // Not wanted any more, and tried again without the drive: it doesn't turn into copying.
    t.lap.drop_copy(&copy);
    assert!(t.until(|t| copies(t).dropping.is_empty()));
    assert!(copies(&t).rows[0].stands == gone);
    assert!(t.lap.copy_line(&copies(&t).rows[0]).0.starts_with("It couldn't be removed: "));
    std::fs::rename(&away, &psx).unwrap();
    t.lap.copy_again(&copy, false);
    assert!(t.until(|t| copies(t).rows.is_empty()));
    assert!(copies(&t).done.is_empty());
    t.no_trace();
    // One that is wanted goes on.
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    t.lap.pause_copy(&copy, true);
    assert!(t.until(|t| copies(t).now.is_none()));
    std::fs::rename(&psx, &away).unwrap();
    t.desk.launcher.pretend_ended(racer);
    t.lap.pause_copy(&copy, false);
    assert!(t.until(|t| copies(t).rows[0].stands == gone));
    std::fs::rename(&away, &psx).unwrap();
    t.lap.copy_again(&copy, false);
    assert!(t.until(|t| copies(t).done.len() == 1));
    t.no_trace();
}

#[test]
fn a_half_copy_on_a_drive_that_is_gone_can_be_forgotten() {
    let (mut t, quest) = two();
    let racer = id(&t.desk, "Racer");
    t.desk.launcher.pretend_running(racer);
    t.copy(quest);
    let (desk, copy) = (pc(&t.lap), copies(&t).rows[0].id.clone());
    t.lap.remove_paired_pc(&desk);
    assert!(t.until(|t| copies(t).now.is_none()));
    std::fs::remove_dir_all(t.lap.paths.home.join("roms/psx")).unwrap();
    assert!(!copies(&t).left_over[0].may_be_forgotten());
    t.lap.drop_copy(&copy);
    assert!(t.until(|t| copies(t).left_over[0].why.is_some()));
    let left = &copies(&t).left_over[0];
    assert!(left.may_be_forgotten() && left.line().contains("can't be reached"), "{}", left.line());
    t.lap.forget_copy(&copy);
    assert!(copies(&t).left_over.is_empty() && Journal::all(&t.lap.paths.data_dir).is_empty());
}

#[test]
fn a_copy_paused_half_way_goes_on_from_there() {
    let (mut t, quest) = two();
    let large = "x".repeat(60_000);
    std::fs::write(t.desk.paths.home.join("roms").join(FILES[1]), &large).unwrap();
    t.copy(quest);
    let copy = copies(&t).rows[0].id.clone();
    assert!(t.until(|t| copies(t).progress(&copy).is_some_and(|(bytes, _)| bytes > 1_000)));
    t.lap.pause_copy(&copy, true);
    assert!(t.until(|t| copies(t).now.is_none()));
    let r = &copies(&t).rows[0];
    let got = r.got.unwrap();
    assert!(got > 1_000 && got < r.size && copies(&t).open.is_none(), "{got}");
    assert!(t.lap.copy_line(r).0.starts_with("Paused ("));
    t.lap.pause_copy(&copy, false);
    assert!(t.until(|t| copies(t).done.len() == 1));
    assert_eq!(t.here("psx/Quest/q.bin").as_deref(), Some(large.as_str()));
    t.no_trace();
}

/// The saves of games that were copied are asked for once that can be, together, and what came of it is said.
#[test]
fn the_saves_of_copied_games_are_asked_for_when_they_can_be() {
    let (mut t, quest) = two();
    t.copy(quest);
    assert!(t.until(|t| copies(t).done.len() == 1));
    let desk = pc(&t.lap);
    assert_eq!(t.lap.saves_line(&desk), None);
    let says = |t: &Two| t.lap.saves_line(&desk).unwrap();
    let wait = |t: &mut Two| {
        let n = std::cell::Cell::new(0);
        t.until(|_| n.replace(n.get() + 1) > 5);
        assert!(!t.lap.sharing.exchanges.busy(desk.id) && !t.lap.saves_are_over(desk.id));
    };
    t.lap.scan.running = true;
    t.lap.saves_of_copied(desk.id, quest);
    // (The other one is here, but its saves were wanted too.)
    t.lap.saves_of_copied(desk.id, id(&t.desk, "Racer"));
    // The player is done with the row: the wish stays.
    t.lap.sharing.copies.done.clear();
    wait(&mut t);
    assert!(says(&t).0.contains("as soon as the game is in your library"));
    t.lap.scan.running = false;
    t.lap.share_saves(desk.id, SavesWith::Off);
    let off = PairedPc { saves: SavesWith::Off, ..desk.clone() };
    wait(&mut t);
    let (line, warns) = t.lap.saves_line(&off).unwrap();
    assert!(line.starts_with("To get the saves, choose \"When I ask\" for Desktop") && warns, "{line}");
    t.lap.share_saves(desk.id, SavesWith::Ask);
    assert!(t.until(|t| t.lap.saves_are_over(desk.id)));
    assert!(copies(&t).saves_of.is_empty() && !says(&t).0.is_empty());
    t.lap.saves_seen(desk.id);
    assert_eq!(t.lap.saves_line(&desk), None);
}

#[test]
fn a_percentage_never_says_more_than_there_is() {
    assert_eq!([percent(0, 0), percent(1, 3), percent(5, 5), percent(u64::MAX, u64::MAX)], [0, 33, 100, 100]);
}
