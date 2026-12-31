//! Two Lodestars on this computer, each with a made-up home, connected over loopback.

use super::*;
use crate::model::{ScannedGame, Source};
use crate::saves::manifest::{self, Data, Entry, FileEntry};
use crate::sharing::identity::Identity;
use std::fs;
use std::time::{Duration, Instant};

/// A wait ends as soon as what it waits for is there; it gives up after this. (Longer than Lodestar itself waits for
/// a connection to come back.)
const GIVE_UP: Duration = Duration::from_secs(120);

pub(crate) struct Two {
    _t: tempfile::TempDir,
    pub desk: AppState,
    pub lap: AppState,
}

pub(crate) const GAMES: &[(&str, &str)] = &[("quest", "Made-up Quest"), ("racer", "Racer"), ("cards", "Cards")];

fn app(dir: &Path, games: &[(&str, &str)], prefix: &str) -> AppState {
    let mut st = AppState::for_test(dir);
    st.start_secrets(None, false);
    assert!(st.poll_until(GIVE_UP, AppState::keys_read));
    let entry = |(id, name): &(&str, &str)| Entry {
        name: name.to_string(),
        files: vec![FileEntry { path: format!("<xdgData>/{id}"), tags: vec!["save".into()], when: vec![] }],
        ..Default::default()
    };
    let list = Data { games: GAMES.iter().map(entry).collect(), ..Default::default() };
    let at = manifest::dir(&st.paths.cache_dir);
    fs::create_dir_all(&at).unwrap();
    fs::write(at.join("manifest.json"), serde_json::to_vec(&list).unwrap()).unwrap();
    // (Just checked: it isn't looked for online.)
    let meta = manifest::Meta { checked: now_unix(), failed: true, ..Default::default() };
    fs::write(at.join("manifest.meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
    // (A PC's own numbers: one more in the library first.)
    let mut scanned = vec![ScannedGame::new(Source::Desktop, format!("{prefix}.desktop"), prefix)];
    scanned.extend(games.iter().map(|(id, name)| ScannedGame::new(Source::Desktop, format!("{id}.desktop"), *name)));
    st.db.merge_scan(&scanned, &[Source::Desktop]).unwrap();
    st.reload_library();
    st.config.save_backups.enabled = true;
    let text = Identity::new_key().unwrap();
    st.db.set_sharing_key(&Identity::read(&text).unwrap().public()).unwrap();
    st.config.sharing.identity_key = Some(text);
    st
}

pub(crate) fn key(st: &AppState) -> crate::sharing::identity::PublicKey {
    st.db.sharing_key().unwrap().unwrap()
}

impl Two {
    pub fn new(desk: &[(&str, &str)], lap: &[(&str, &str)]) -> Two {
        let t = tempfile::tempdir().unwrap();
        let mut two = Two {
            desk: app(&t.path().join("desk"), desk, "Only on the desktop"),
            lap: app(&t.path().join("lap"), lap, "Only on the laptop"),
            _t: t,
        };
        two.desk.db.add_paired_pc(&key(&two.lap), "Laptop", "", now_unix()).unwrap();
        two.desk.config.sharing.enabled = true;
        two.desk.config.sharing.name = "Desktop".into();
        two.desk.sharing_switched();
        assert!(two.until(|t| place(&t.desk).is_some()));
        let at = place(&two.desk).unwrap().to_string();
        two.lap.db.add_paired_pc(&key(&two.desk), "Desktop", &at, now_unix()).unwrap();
        two.lap.config.sharing.enabled = true;
        two.lap.config.sharing.name = "Laptop".into();
        two.lap.sharing_switched();
        two.connect();
        for st in [&mut two.desk, &mut two.lap] {
            st.share_saves(pc(st).id, SavesWith::Ask);
        }
        two
    }

    pub fn connect(&mut self) {
        let on = |st: &AppState| {
            let s = st.sharing.status();
            s.is_some_and(|s| s.pcs.values().any(|p| p.connected)) && st.sharing.pcs.iter().all(|p| p.seen.is_some())
        };
        assert!(self.until(|t| on(&t.desk) && on(&t.lap)));
        // (Both ways round.)
        std::thread::sleep(Duration::from_millis(300));
    }

    /// The two, whoever else is paired.
    pub fn connect_first(&mut self) {
        let on = |st: &AppState| {
            let s = st.sharing.status();
            s.is_some_and(|s| s.pcs.get(&st.sharing.pcs[0].key).is_some_and(|p| p.connected))
        };
        assert!(self.until(|t| on(&t.desk) && on(&t.lap)));
        std::thread::sleep(Duration::from_millis(300));
    }

    pub fn until(&mut self, done: impl Fn(&Two) -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < GIVE_UP {
            for st in [&mut self.desk, &mut self.lap] {
                st.poll_saves();
                st.poll_sharing();
            }
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    pub fn settle(&mut self) {
        let idle = |st: &AppState| {
            let ex = &st.sharing.exchanges;
            st.sharing.pcs.iter().all(|p| !ex.busy(p.id)) && ex.offering.is_empty() && !st.saves.busy
        };
        assert!(self.until(|t| idle(&t.desk) && idle(&t.lap)));
        // (What was told the other one last.)
        std::thread::sleep(Duration::from_millis(100));
        assert!(self.until(|t| idle(&t.desk) && idle(&t.lap)));
    }
}

pub(crate) fn place(st: &AppState) -> Option<std::net::SocketAddr> {
    match st.sharing.status()?.place {
        crate::sharing::service::Place::On(_, at) => Some(at),
        _ => None,
    }
}

pub(crate) fn save(st: &AppState, game: &str, name: &str, text: &str) {
    let p = st.paths.home.join(".local/share").join(game).join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, text).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
}

pub(crate) fn read(st: &AppState, game: &str, name: &str) -> Option<String> {
    fs::read_to_string(st.paths.home.join(".local/share").join(game).join(name)).ok()
}

pub(crate) fn pc(st: &AppState) -> PairedPc {
    st.sharing.pcs[0].clone()
}

pub(crate) fn id(st: &AppState, name: &str) -> GameId {
    st.library.games.iter().find(|g| g.name == name).unwrap().id
}

pub(crate) fn went(st: &AppState) -> Vec<(String, Went)> {
    let r = &st.sharing.exchanges.reports[&pc(st).id];
    r.went.iter().map(|w| (w.1.clone(), w.2.clone())).collect()
}

fn line(st: &AppState) -> String {
    exchange_line(st, &pc(st)).map(|l| l.0).unwrap_or_default()
}

fn on_their_way(st: &AppState) -> usize {
    let count = |d: PathBuf| fs::read_dir(d).into_iter().flatten().count();
    let from = folder(&st.paths.data_dir).join("from").join(pc(st).id.to_string());
    count(from) + count(folder(&st.paths.data_dir).join("to"))
}

fn quest(name: &str, went: Went) -> Vec<(String, Went)> {
    vec![(name.into(), went)]
}

#[test]
fn a_games_saves_are_got_and_go_back_after_playing_there() {
    let mut t = Two::new(GAMES, &GAMES[..2]);
    let game = "Made-up Quest";
    assert_ne!(id(&t.desk, game), 0);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, which) = (pc(&t.lap).id, Which::Game(id(&t.lap, game)));
    t.lap.get_saves(from, which.clone());
    t.settle();
    assert_eq!(went(&t.lap), quest(game, Went::Got));
    assert_eq!(line(&t.lap), "Made-up Quest: got the saves from Desktop.");
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
    assert_eq!((on_their_way(&t.desk), on_their_way(&t.lap)), (0, 0));
    // Again: nothing to do.
    t.lap.get_saves(from, which);
    let quests = Some(id(&t.lap, game));
    assert!(t.until(|t| t.lap.sharing.exchanges.under_way == quests));
    t.settle();
    assert_eq!(t.lap.sharing.exchanges.under_way, None);
    assert_eq!(went(&t.lap), quest(game, Went::InStep));
    t.lap.get_saves(from, Which::Offered(vec![]));
    t.settle();
    assert_eq!(went(&t.lap)[0], (game.into(), Went::NothingNewer));
    // Played there. The desktop knows what it sent, so it takes them without a question, and keeps its own.
    save(&t.lap, "quest", "slot.sav", "two");
    let to = pc(&t.desk).id;
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.settle();
    assert_eq!(went(&t.desk)[0], (game.into(), Went::Got), "{:?}", went(&t.desk));
    assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some("two"));
    let kept = t.desk.backups_of(id(&t.desk, game));
    assert_eq!((kept.len(), kept[0].kind, kept[0].may_go), (1, crate::saves::archive::Kind::BeforeRestore, true));
    let mut totals = crate::saves::worker::Totals { all: vec![kept.clone()], ..Default::default() };
    assert_eq!(totals.of_other_pcs(), (1, kept[0].size));
    assert!(copies_line(&totals).unwrap().contains("1 copy from before"));
    totals.all[0][0].may_go = false;
    assert_eq!(copies_line(&totals), None);
    // The other game both have has no saves there: said when it is asked for alone.
    assert_eq!(went(&t.desk)[1], ("Racer".into(), Went::NothingNewer));
    assert_eq!(went(&t.desk).len(), 2);
    assert_eq!(line(&t.desk), "Got the saves of 1 game. Nothing newer for 1 game.");
    assert!(exchange_misses(&t.desk, to).is_empty());
    let racer = id(&t.desk, "Racer");
    t.desk.get_saves(to, Which::Game(racer));
    t.settle();
    assert_eq!(line(&t.desk), "Racer: There are no saves of it on Laptop.");
    // Of many, the first few are named.
    let not = |n: i64| (n, format!("Game {n}"), Went::Not("why".into()));
    let mut names = |n: i64| {
        t.desk.sharing.exchanges.reports.entry(to).or_default().went = (0..n).map(not).collect();
        exchange_misses(&t.desk, to).into_iter().map(|m| m.0).collect::<Vec<_>>()
    };
    assert_eq!(names(9).len(), 9);
    assert_eq!(names(10)[7..], ["Game 7", "2 more games"]);
}

/// A memory card is an item of the save backups with a number of its own, below zero. It holds many games' saves:
/// another PC isn't told of it, and gets nothing by asking for that number.
#[test]
fn a_memory_card_is_neither_told_of_nor_given() {
    let mut t = Two::new(GAMES, GAMES);
    let card = t.desk.pretend_card("Mcd001.ps2", "PCSX2 memory card 1", &["Quest"]);
    assert!(card < 0 && t.desk.saves_game(card).is_some());
    let (from, to) = (key(&t.lap), pc(&t.lap).id);
    let ask = |t: &mut Two, what| t.desk.answer_question(Question { from, what });
    let (reply, told) = bounded(1);
    ask(&mut t, Asked::Games { reply });
    let told = told.try_recv().unwrap();
    assert!(told.len() == 4 && told.iter().all(|g| g.id > 0));
    let (reply, said) = bounded(1);
    ask(&mut t, Asked::Saves { game: card, known: None, reply });
    assert_eq!(said.try_recv(), Ok(Err(No::NotThere)));
    let (reply, said) = bounded(1);
    ask(&mut t, Asked::Still { game: card, digest: String::new(), reply });
    assert_eq!(said.try_recv(), Ok(Err(No::NotThere)));
    let of = |t: &Two| t.desk.saves_game(card).map(|g| t.desk.game_info(g).game).unwrap();
    ask(&mut t, Asked::Settled { game: card, theirs: 1, digest: String::new(), state: Default::default() });
    let desk_pc = pc(&t.desk).id;
    assert!(t.desk.db.shared_game(desk_pc, &of(&t)).unwrap().note.is_none());
    // Offered, and always taken from there: nothing is got for it.
    let desk_key = key(&t.desk);
    t.lap.sharing.pcs[0].takes = true;
    let (reply, said) = bounded(1);
    t.lap.answer_question(Question { from: desk_key, what: Asked::Offer { games: vec![card], reply } });
    assert_eq!(said.try_recv(), Ok(Ok(())));
    t.settle();
    assert_eq!((went(&t.lap), on_their_way(&t.desk)), (vec![], 0));
    // Nor when it is asked for here.
    t.lap.get_saves(to, Which::Game(card));
    t.settle();
    assert_eq!(went(&t.lap), vec![]);
}

/// While itch's saves of a game are copied to the prefix it gets for Proton, none of another PC's go to the old one.
#[test]
fn nothing_is_put_in_place_while_a_games_saves_move_to_proton() {
    use crate::itch_app::ask::{Ask, AskKind};
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, "Made-up Quest"));
    t.lap.itch.ask = Some(Ask { id: quest, kind: AskKind::Copying });
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    assert!(matches!(&went(&t.lap)[..], [(_, Went::Not(why))] if why.contains("Proton")), "{:?}", went(&t.lap));
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None);
    t.lap.itch.ask = None;
    t.lap.get_saves(from, Which::Game(quest));
    t.settle();
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
}

/// Nothing is started while saves are being put in their place. What was to start is once they are.
#[test]
fn a_game_isnt_started_while_its_saves_are_replaced() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest, racer) = (pc(&t.lap).id, id(&t.lap, "Made-up Quest"), id(&t.lap, "Racer"));
    t.lap.get_saves(from, Which::Game(quest));
    assert!(t.until(|t| t.lap.sharing.exchanges.taking()));
    assert!(t.lap.sharing.exchanges.swap_begins());
    assert!(!t.lap.saves_gate(racer, None) && t.lap.starts_after_saves() == Some(racer));
    assert!(!t.lap.starts_with_these_saves(quest, None) && t.lap.starts_after_saves() == Some(quest));
    assert_eq!(t.lap.launch_status(quest).as_deref(), Some("Made-up Quest starts once its saves are in place."));
    t.lap.cancel_switch();
    t.settle();
    assert!(t.lap.saves_gate(quest, None) && t.lap.starts_after_saves().is_none());
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
}

/// Sharing is switched off just then: they are put in place or not, and the game can be started after.
#[test]
fn a_game_can_be_started_after_sharing_was_switched_off_while_its_saves_came() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "one");
    let (from, quest) = (pc(&t.lap).id, id(&t.lap, "Made-up Quest"));
    t.lap.get_saves(from, Which::Game(quest));
    assert!(t.until(|t| t.lap.sharing.exchanges.taking()));
    assert!(t.lap.sharing.exchanges.swap_begins());
    t.lap.config.sharing.enabled = false;
    t.lap.sharing_switched();
    assert!(!t.lap.saves_gate(quest, None));
    t.lap.cancel_switch();
    assert!(t.until(|t| !t.lap.sharing.exchanges.taking()));
    assert!(t.lap.saves_gate(quest, None));
    let noted = t.lap.game_note(from, quest, id(&t.desk, "Made-up Quest")).is_some();
    assert_eq!(noted, read(&t.lap, "quest", "slot.sav").is_some());
}

#[test]
fn played_on_both_it_asks_and_does_what_is_answered() {
    let mut t = Two::new(&GAMES[..1], &GAMES[..1]);
    let game = "Made-up Quest";
    save(&t.desk, "quest", "slot.sav", "here");
    save(&t.desk, "quest", "extra.sav", "here too");
    save(&t.lap, "quest", "slot.sav", "there");
    let (to, g) = (pc(&t.desk).id, id(&t.desk, game));
    let ask = |t: &mut Two| {
        t.desk.get_saves(to, Which::Game(g));
        t.settle();
        assert_eq!(went(&t.desk), quest(game, Went::Asked));
        let shown = t.desk.open_shown(&t.desk.sharing.exchanges.open[0]);
        assert_eq!(t.desk.sharing.exchanges.open.len(), 1);
        shown
    };
    let shown = ask(&mut t);
    assert_eq!(shown.title, "Both PCs have saves of Made-up Quest");
    assert_eq!(shown.lines[0], "This PC: today, 2 files, 12 bytes");
    assert_eq!(shown.lines[1], "Laptop: today, 1 file, 5 bytes");
    assert_eq!(shown.lines[2], "With Laptop's saves, these go from this PC: extra.sav.");
    let labels: Vec<&str> = shown.answers.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(labels, ["Use Laptop's", "Keep this PC's", "Decide later"]);
    // Later: nothing changed, and it is asked again.
    t.desk.answer_saves(to, g, &Answered::Later);
    assert_eq!((on_their_way(&t.desk), read(&t.desk, "quest", "slot.sav").as_deref()), (0, Some("here")));
    ask(&mut t);
    // This PC's: from then on the laptop's old ones are no news.
    t.desk.answer_saves(to, g, &Answered::Ours);
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.settle();
    assert_eq!(went(&t.desk), quest(game, Went::NothingNewer));
    // Asked for this game alone, the player may have them all the same.
    let shown = ask(&mut t);
    assert_eq!(
        (shown.title.as_str(), shown.answers[0].0.as_str()),
        ("Laptop has nothing newer of Made-up Quest", "Use Laptop's anyway")
    );
    t.desk.answer_saves(to, g, &Answered::Ours);
    // The laptop's go on, not from the ones kept here: never taken unasked, also under other names.
    save(&t.lap, "quest", "auto.sav", "there 1");
    save(&t.lap, "quest", "slot.sav", "there 2");
    assert_eq!(ask(&mut t).title, "Made-up Quest was played on both PCs");
    t.desk.answer_saves(to, g, &Answered::Theirs);
    t.settle();
    assert_eq!(went(&t.desk), quest(game, Went::Got));
    let now = (read(&t.desk, "quest", "slot.sav"), read(&t.desk, "quest", "extra.sav"));
    assert_eq!(now, (Some("there 2".into()), None));
    assert!(!t.desk.backups_of(g)[0].may_go, "kept for good");
}

#[test]
fn sending_asks_the_other_pc_first() {
    let mut t = Two::new(GAMES, GAMES);
    for g in ["quest", "racer"] {
        save(&t.desk, g, "slot.sav", "one");
    }
    let (to, from) = (pc(&t.desk).id, pc(&t.lap).id);
    t.desk.send_saves(to, Some(id(&t.desk, "Racer")));
    t.settle();
    assert_eq!(line(&t.desk), "Laptop was asked. If it doesn't get them by itself, say yes there.");
    assert_eq!(t.lap.sharing.exchanges.offered.len(), 1);
    assert_eq!(read(&t.lap, "racer", "slot.sav"), None, "not before a yes");
    t.lap.answer_offer(from, false, false);
    t.settle();
    assert_eq!((t.lap.sharing.exchanges.offered.len(), read(&t.lap, "racer", "slot.sav")), (0, None));
    // Yes: only what was offered.
    t.desk.send_saves(to, Some(id(&t.desk, "Racer")));
    t.settle();
    t.lap.answer_offer(from, true, true);
    t.settle();
    assert_eq!(read(&t.lap, "racer", "slot.sav").as_deref(), Some("one"));
    assert_eq!(read(&t.lap, "quest", "slot.sav"), None);
    // Always: the next ones come at once.
    assert!(pc(&t.lap).takes);
    t.desk.send_saves(to, None);
    t.settle();
    assert_eq!(read(&t.lap, "quest", "slot.sav").as_deref(), Some("one"));
    t.lap.ask_before_taking(from);
    assert!(!pc(&t.lap).takes);
}

/// Clicked on both at once: they may both refuse, but never swap.
#[test]
fn getting_on_both_at_once_never_swaps_the_saves() {
    let mut t = Two::new(&GAMES[..1], &GAMES[..1]);
    let game = "Made-up Quest";
    save(&t.desk, "quest", "slot.sav", "here");
    save(&t.lap, "quest", "slot.sav", "there");
    let (to, from) = (pc(&t.desk).id, pc(&t.lap).id);
    let (g, h) = (id(&t.desk, game), id(&t.lap, game));
    t.desk.get_saves(to, Which::Game(g));
    t.lap.get_saves(from, Which::Game(h));
    t.settle();
    t.desk.answer_saves(to, g, &Answered::Theirs);
    t.lap.answer_saves(from, h, &Answered::Theirs);
    t.settle();
    let now = (read(&t.desk, "quest", "slot.sav").unwrap(), read(&t.lap, "quest", "slot.sav").unwrap());
    assert_ne!(now, ("there".into(), "here".into()), "{:?} {:?}", went(&t.desk), went(&t.lap));
}

/// Each waits for the other to say that its saves are still the same: neither may be stuck.
#[test]
fn getting_all_on_both_at_once_brings_both_in_step() {
    let mut t = Two::new(GAMES, GAMES);
    for (g, on_desk) in [("quest", true), ("racer", false), ("cards", true)] {
        save(if on_desk { &t.desk } else { &t.lap }, g, "slot.sav", g);
    }
    let since = Instant::now();
    let (to, from) = (pc(&t.desk).id, pc(&t.lap).id);
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.lap.get_saves(from, Which::Offered(vec![]));
    t.settle();
    assert!(since.elapsed() < Duration::from_secs(15), "{:?}", since.elapsed());
    for st in [&t.desk, &t.lap] {
        for g in ["quest", "racer", "cards"] {
            assert_eq!(read(st, g, "slot.sav").as_deref(), Some(g), "{:?} {:?}", went(&t.desk), went(&t.lap));
        }
    }
}

/// A PC whose saves are switched off gets none and takes none, whoever asks.
#[test]
fn a_pc_with_saves_off_neither_gives_nor_takes() {
    let mut t = Two::new(GAMES, GAMES);
    save(&t.desk, "quest", "slot.sav", "desk");
    save(&t.lap, "racer", "slot.sav", "lap");
    let (to, from) = (pc(&t.desk).id, pc(&t.lap).id);
    let said = |st: &AppState| line(st);
    t.lap.share_saves(from, SavesWith::Off);
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.settle();
    assert_eq!(read(&t.desk, "racer", "slot.sav"), None);
    t.desk.send_saves(to, None);
    t.settle();
    assert!(said(&t.desk).starts_with("Laptop doesn't share saves now."), "{}", said(&t.desk));
    assert!(t.lap.sharing.exchanges.offered.is_empty() && read(&t.lap, "quest", "slot.sav").is_none());
    let quest = id(&t.lap, "Made-up Quest");
    assert!(crate::ui::desktop::shared_saves::of_game(&t.lap, quest).is_empty(), "nothing of it is shown");
    t.lap.share_saves(from, SavesWith::Ask);
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.settle();
    assert_eq!(read(&t.desk, "racer", "slot.sav").as_deref(), Some("lap"));
}

/// Save backups are off on both: saves go all the same, and what they replace is in the backup folder first.
#[test]
fn saves_go_without_save_backups_and_a_copy_is_kept() {
    let mut t = Two::new(GAMES, GAMES);
    let (to, quest) = (pc(&t.desk).id, id(&t.desk, "Made-up Quest"));
    for st in [&mut t.desk, &mut t.lap] {
        st.config.save_backups.enabled = false;
        st.saves_switched();
        assert!(st.saves_used() && st.saves_ctx().online, "they are looked for, with the list");
    }
    save(&t.desk, "quest", "slot.sav", "first");
    t.desk.get_saves(to, Which::Game(quest));
    t.settle();
    save(&t.lap, "quest", "slot.sav", "later there");
    for round in ["second", "the third", "and the fourth"] {
        let was = read(&t.desk, "quest", "slot.sav");
        save(&t.lap, "quest", "slot.sav", round);
        t.desk.get_saves(to, Which::Game(quest));
        t.settle();
        if let Some(o) = t.desk.sharing.exchanges.open.first().map(|o| (o.pc(), o.game())) {
            t.desk.answer_saves(o.0, o.1, &Answered::Theirs);
            t.settle();
        }
        assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some(round), "{:?}", went(&t.desk));
        // A copy of what was here. (Each is of another length: two of one second have no order.)
        let backups = crate::saves::store::list_all(&t.desk.saves_ctx().folder, &Default::default());
        let text = was.unwrap();
        let mut copies = backups.iter().flatten().filter(|b| b.saves_bytes == text.len() as u64);
        let copy = copies.next().unwrap_or_else(|| panic!("no copy of {text}"));
        assert!(copy.other_pc && copy.kind == crate::saves::archive::Kind::BeforeRestore);
    }
    // Neither: nothing is looked for or fetched, nothing is shown, and the copies stay.
    t.desk.share_saves(to, SavesWith::Off);
    assert!(!t.desk.saves_used() && !t.desk.saves_ctx().online);
    assert_eq!(t.desk.save_status(quest), Some(crate::saves_app::SaveStatus::Off));
    assert!(t.desk.saves_menu(quest).is_empty());
    assert!(!crate::saves::store::list_all(&t.desk.saves_ctx().folder, &Default::default()).is_empty());
}

#[test]
fn what_keeps_saves_from_coming_is_said() {
    let mut t = Two::new(&GAMES[..2], &GAMES[1..]);
    save(&t.lap, "racer", "slot.sav", "one");
    let (to, racer) = (pc(&t.desk).id, id(&t.desk, "Racer"));
    let get = |t: &mut Two, g| {
        t.desk.get_saves(to, Which::Game(g));
        t.settle();
        line(&t.desk)
    };
    let quest = id(&t.desk, "Made-up Quest");
    assert_eq!(get(&mut t, quest), "Made-up Quest: It isn't on Laptop.");
    let from = pc(&t.lap).id;
    t.lap.share_saves(from, SavesWith::Off);
    assert_eq!(get(&mut t, racer), "Racer: Laptop doesn't share saves now. Look there in Settings, Share between PCs.");
    t.lap.share_saves(from, SavesWith::Ask);
    // Hidden there: it isn't told of.
    let there = id(&t.lap, "Racer");
    t.lap.library.games.iter_mut().find(|g| g.id == there).unwrap().hidden = true;
    assert_eq!(get(&mut t, racer), "Racer: It isn't on Laptop.");
    t.desk.share_saves(to, SavesWith::Off);
    let off = "Saves with Laptop are off. Choose \"When I ask\" for it in Settings, Share between PCs.";
    assert_eq!(get(&mut t, racer), off);
    t.desk.share_saves(to, SavesWith::Ask);
    // Sharing off there.
    t.lap.config.sharing.enabled = false;
    t.lap.sharing_switched();
    assert!(t.until(|t| t.desk.sharing.status().unwrap().pcs.values().all(|p| !p.connected)));
    assert_eq!(get(&mut t, racer), "Laptop isn't connected any more.");
    // Removed: nothing is left of it.
    let laptop = pc(&t.desk);
    t.desk.remove_paired_pc(&laptop);
    assert!(t.desk.sharing.exchanges.reports.is_empty());
}

#[test]
fn a_game_that_may_be_another_is_asked_about_once() {
    let mut t = Two::new(&GAMES[..1], &[]);
    // From a store there, another launcher here: only the player knows.
    let g = ScannedGame::new(Source::Lutris, "12", "Made-up Quest");
    t.lap.db.merge_scan(&[g], &[Source::Lutris]).unwrap();
    t.lap.reload_library();
    let there = id(&t.lap, "Made-up Quest");
    save(&t.lap, "quest", "slot.sav", "one");
    let (to, game) = (pc(&t.desk).id, id(&t.desk, "Made-up Quest"));
    t.desk.get_saves(to, Which::Game(game));
    t.settle();
    let shown = t.desk.open_shown(&t.desk.sharing.exchanges.open[0]);
    assert_eq!(shown.title, "Is Made-up Quest the same game as Made-up Quest on Laptop?");
    assert_eq!(shown.answers[0], ("Made-up Quest".into(), Answered::Is(there)));
    t.desk.answer_saves(to, game, &Answered::Is(there));
    t.settle();
    assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some("one"), "{:?}", went(&t.desk));
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.settle();
    assert!(t.desk.sharing.exchanges.open.is_empty(), "it is kept");
}

/// Another game there under the same name: what was noted was of the one before.
#[test]
fn a_game_added_anew_there_isnt_the_one_noted() {
    let mut t = Two::new(&GAMES[..1], &GAMES[..1]);
    let game = "Made-up Quest";
    save(&t.lap, "quest", "slot.sav", "one");
    let (to, g, there) = (pc(&t.desk).id, id(&t.desk, game), id(&t.lap, game));
    t.desk.get_saves(to, Which::Game(g));
    t.settle();
    assert!(t.desk.game_note(to, g, there).is_some());
    assert!(t.desk.game_note(to, g, there + 1).is_none());
    assert!(t.lap.game_note(pc(&t.lap).id, there, g).is_some(), "the other PC knows which one it is here");
}

#[test]
fn stopping_changes_nothing() {
    let mut t = Two::new(&GAMES[..1], &GAMES[..1]);
    save(&t.lap, "quest", "slot.sav", "one");
    let to = pc(&t.desk).id;
    t.desk.get_saves(to, Which::Offered(vec![]));
    t.desk.sharing.exchanges.stop_getting(to);
    t.settle();
    assert_eq!(line(&t.desk), "Stopped. Nothing was changed.");
    // While the zip comes: it isn't kept, on either PC.
    t.desk.get_saves(to, Which::Offered(vec![]));
    assert!(t.until(|t| matches!(t.desk.sharing.exchanges.now, Some((_, Stage::Fetch(..))))));
    t.desk.sharing.exchanges.stop_getting(to);
    t.settle();
    let zips = |st: &AppState| {
        let all = [folder(&st.paths.data_dir).join("to"), folder(&st.paths.data_dir).join("from").join(to.to_string())];
        all.iter().filter_map(|d| fs::read_dir(d).ok()).flatten().count()
    };
    assert!(t.until(|t| t.desk.sharing.exchanges.unwanted.is_empty() && zips(&t.desk) + zips(&t.lap) == 0));
    assert_eq!(line(&t.desk), "Stopped. Nothing was changed.");
    assert_eq!(read(&t.desk, "quest", "slot.sav"), None);
    // While they are put in their place: they are, and that is what is said.
    // (The connection is made anew after a stop: until then there is nobody to ask.)
    for _ in 0..100 {
        if !t.desk.sharing.exchanges.busy(to) {
            t.desk.get_saves(to, Which::Offered(vec![]));
        }
        let ex = |t: &Two| (t.desk.sharing.exchanges.taking(), t.desk.sharing.exchanges.busy(to));
        assert!(t.until(|t| ex(t).0 || !ex(t).1));
        if ex(&t).0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(t.desk.sharing.exchanges.taking());
    // (Not begun yet: they aren't.)
    t.desk.sharing.exchanges.stop_getting(to);
    t.settle();
    assert_eq!(line(&t.desk), "Stopped. Nothing was changed.");
    assert_eq!(read(&t.desk, "quest", "slot.sav"), None);
    t.desk.get_saves(to, Which::Offered(vec![]));
    assert!(t.until(|t| t.desk.sharing.exchanges.taking()));
    assert!(t.desk.sharing.exchanges.swap_begins());
    t.desk.sharing.exchanges.stop_getting(to);
    t.settle();
    assert_eq!(went(&t.desk), quest("Made-up Quest", Went::Got));
    assert_eq!(read(&t.desk, "quest", "slot.sav").as_deref(), Some("one"));
}

#[test]
fn zips_left_from_before_are_removed_at_the_start() {
    let t = tempfile::tempdir().unwrap();
    let put = |p: &str| {
        let p = folder(t.path()).join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "x").unwrap();
        p
    };
    let (a, b, c, other) = (put("from/1/a.zip"), put("from/2/b.part"), put("to/1.zip"), put("from/2/notes.txt"));
    clean(t.path());
    assert!(!a.exists() && !b.exists() && !c.exists() && other.exists());
}
