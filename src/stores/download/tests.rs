//! The reading, on made-up logs in the stores' formats.

use super::*;

/// Any day at noon.
const NOON: i64 = 1_767_006_000;

struct Pc {
    t: tempfile::TempDir,
    now: Instant,
}

impl Pc {
    fn new() -> Pc {
        Pc { t: tempfile::tempdir().unwrap(), now: Instant::now() }
    }

    fn at(&self, rel: &str) -> PathBuf {
        let p = self.t.path().join("drive_c").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        p
    }

    fn write(&self, rel: &str, text: &str) {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(self.at(rel)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    fn reader(&self, source: Source, id: &str, dir: &str) -> Reader {
        Reader::new(self.t.path(), source, &[id.to_string()], &self.at(dir))
    }

    /// Look, `secs` later than the last time.
    fn look(&mut self, r: &mut Reader, secs: u64) -> Download {
        self.now += Duration::from_secs(secs);
        r.look(self.now, NOON).clone()
    }
}

fn says(d: &Download) -> String {
    d.progress("Battle.net", "Battle.net").says
}

const AGENT: &str = "ProgramData/Battle.net/Agent";

#[test]
fn battle_net_says_how_much_is_done() {
    let mut pc = Pc::new();
    pc.write(&format!("{AGENT}/product.db"), "");
    let mut r = pc.reader(Source::BattleNet, "s1", "Games/SC");
    assert_eq!(says(&pc.look(&mut r, 1)), "Battle.net is downloading it", "no log yet");
    let log = format!("{AGENT}/Agent.9886/Logs/AgentUpdate-20261231T133159.log");
    pc.write(&log, "[I 2026-12-31 13:32:00.0973] agent Update Progress - 1.0000 (1.0000)\n");
    assert_eq!(pc.look(&mut r, 1).part, None, "that is the Agent itself");
    pc.write(
        &log,
        "[I 2026-12-31 13:34:28.0561] s1 Update Progress - 0.0193 (0.0193)\n[I 2026-12-31 13:34:49.0477] s1 Upd",
    );
    assert_eq!(says(&pc.look(&mut r, 1)), "Battle.net is downloading it: 1 %");
    pc.write(
        &log,
        "ate Progress - 0.5095 (0.5095)\n[I 2026-12-31 13:34:49.0477] s2 Update Progress - 0.9000 (0.9000)\n",
    );
    let d = pc.look(&mut r, 1);
    assert_eq!((says(&d), d.part), ("Battle.net is downloading it: 50 %".into(), Some(0.5095)), "a line in two pieces");
    // It isn't called an error when nothing comes.
    assert_eq!(pc.look(&mut r, 59).state, State::Loading);
    let d = pc.look(&mut r, 1);
    assert_eq!(says(&d), "Not getting further at the moment (50 %). Look in Battle.net.");
    pc.write(&log, "[I 2026-12-31 13:36:49.0477] s1 Update Progress - 0.9999 (0.9999)\n");
    assert_eq!(pc.look(&mut r, 1).state, State::Loading);
    pc.write(&log, "[I 2026-12-31 13:36:50.0477] s1 Update Progress - 1.0000 (1.0000)\n");
    assert_eq!(says(&pc.look(&mut r, 1)), "Battle.net is finishing it");
    assert_eq!(says(&pc.look(&mut r, 600)), "Battle.net is finishing it", "that may take its time");
}

/// As recorded with StarCraft: the list is written at the start, at a pause and when it goes on, not in between.
/// The log says "Cancel" at a pause, but only the list tells it from one that was given up.
#[test]
fn battle_nets_list_says_that_it_is_paused() {
    let mut pc = Pc::new();
    let list = |pc: &Pc, far, secs| {
        let db = pc.at(&format!("{AGENT}/product.db"));
        std::fs::write(&db, crate::scan::wine_launchers::tests::product_db("s1", "C:/Games/SC", false, far)).unwrap();
        let written = SystemTime::now() + Duration::from_secs(secs);
        std::fs::File::options().append(true).open(db).unwrap().set_modified(written).unwrap();
    };
    let log = |pc: &Pc, n: u32, part: &str| {
        let line = format!("[I 2026-12-31 21:22:06.0081] s1 Update Progress - {part} ({part})\n");
        pc.write(&format!("{AGENT}/Agent.{n}/Logs/AgentUpdate-{n}.log"), &line);
    };
    let mut r = pc.reader(Source::BattleNet, "s1", "Games/SC");
    list(&pc, (0.0, 0, 0), 1);
    assert_eq!(says(&pc.look(&mut r, 2)), "Battle.net is downloading it");
    log(&pc, 1, "0.0380");
    assert_eq!(says(&pc.look(&mut r, 2)), "Battle.net is downloading it: 3 %");
    list(&pc, (0.037959152594839264, 5747611241, 5610657618), 2);
    assert_eq!(says(&pc.look(&mut r, 2)), "Paused in Battle.net (3 %)");
    assert_eq!(pc.look(&mut r, 600).state, State::Paused);
    // Resume, before the log says more.
    list(&pc, (0.037959152594839264, 0, 0), 3);
    assert_eq!(pc.look(&mut r, 2).state, State::Loading);
    log(&pc, 1, "0.1618");
    log(&pc, 1, "0.1916");
    list(&pc, (0.19159794658077106, 5741742039, 4721141888), 4);
    assert_eq!(says(&pc.look(&mut r, 2)), "Paused in Battle.net (19 %)", "both since the last look");
    // Were the list not written when it goes on, the log is further.
    log(&pc, 1, "0.2000");
    assert_eq!(says(&pc.look(&mut r, 2)), "Battle.net is downloading it: 20 %");
    // Closed and opened again: a new log without a word of it, and it stays paused.
    assert_eq!(says(r.stopped(NOON)), "Stopped (20 %). Open Battle.net to go on.");
    pc.write(&format!("{AGENT}/Agent.2/Logs/AgentUpdate-2.log"), "[I x] agent Update Progress - 1.0000 (1.0000)\n");
    let f = std::fs::File::options().append(true).open(pc.at(&format!("{AGENT}/Agent.2/Logs/AgentUpdate-2.log")));
    f.unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
    assert_eq!(says(&pc.look(&mut r, 20)), "Paused in Battle.net (19 %)");
    // Lodestar was started while Battle.net was closed.
    let mut r = pc.reader(Source::BattleNet, "s1", "Games/SC");
    assert_eq!(says(r.stopped(NOON)), "Stopped (19 %). Open Battle.net to go on.");
}

/// Battle.net was closed and opened again: it goes on in a new log.
#[test]
fn a_store_app_closed_halfway_goes_on_later() {
    let mut pc = Pc::new();
    pc.write(&format!("{AGENT}/Agent.1/Logs/AgentUpdate-1.log"), "[I x] s1 Update Progress - 0.4000 (0.4000)\n");
    let mut r = pc.reader(Source::BattleNet, "s1", "Games/SC");
    pc.look(&mut r, 1);
    assert_eq!(says(r.stopped(NOON)), "Stopped (40 %). Open Battle.net to go on.");
    r.stopped(NOON);
    let newer = SystemTime::now() + Duration::from_secs(5);
    pc.write(&format!("{AGENT}/Agent.2/Logs/AgentUpdate-2.log"), "[I x] s1 Update Progress - 0.4100 (0.4100)\n");
    let f = std::fs::File::options().append(true).open(pc.at(&format!("{AGENT}/Agent.2/Logs/AgentUpdate-2.log")));
    f.unwrap().set_modified(newer).unwrap();
    let d = pc.look(&mut r, 500);
    assert_eq!((d.state, d.part), (State::Loading, Some(0.41)));
    let clock = crate::art::limits::clock(NOON);
    let lines = ["Lodestar saw it loading", "The store app was closed", "Going on"].map(|l| format!("{clock} {l}"));
    assert_eq!(d.lines, lines);
}

#[test]
fn a_download_that_was_done_long_ago_isnt_this_one() {
    let mut pc = Pc::new();
    let log = format!("{AGENT}/Agent.1/Logs/AgentUpdate-1.log");
    pc.write(&log, "[I x] s1 Update Progress - 1.0000 (1.0000)\n");
    let old = SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options().append(true).open(pc.at(&log)).unwrap().set_modified(old).unwrap();
    let mut r = pc.reader(Source::BattleNet, "s1", "Games/SC");
    assert_eq!(pc.look(&mut r, 1).part, None);
}

const EA: &str = "ProgramData/EA Desktop/Logs/EADesktopVerbose.log";

fn ea_status(installed: bool, status: &str) -> String {
    format!(
        "1\t[2026-11-21T22:24:38.675Z]\tVERBOSE\t(x)\tWe will emit onGameStatusUpdated signal to SPA: \
         [{{\"gameStatus\":{{\"installed\":{installed},\"installing\":{}}},\"installInfo\":\
         {{\"installStatusString\":\"{status}\"}},\"installPath\":\"C:\\\\Games\\\\Peggle\",\"offerId\":\"OFB-EAST:7\"}}]\r\n",
        !installed
    )
}

fn ea_far(offer: &str, loaded: u64, speed: f64, left: f64) -> String {
    format!(
        "2\t[2026-11-21T22:24:41.616Z]\tDEBUG\t(x)\treceived download progress downloaded = [{loaded}], \
         Kb/s = [{speed}], timeRemaining = [{left}], offer = [{offer}]\r\n"
    )
}

#[test]
fn the_ea_app_says_how_much_there_is_and_when_it_is_paused() {
    let mut pc = Pc::new();
    std::fs::create_dir_all(pc.at("Games/Peggle/x")).unwrap();
    // An earlier time it was loaded, then removed.
    pc.write(EA, &(ea_status(false, "ACTIVE") + &ea_far("OFB-EAST:7", 900, 1.0, 1.0) + &ea_status(true, "INSTALLED")));
    let mut r = pc.reader(Source::Ea, "77", "Games/Peggle");
    let text = |d: &Download| d.progress("the EA app", "The EA app").says;
    assert_eq!(text(&pc.look(&mut r, 1)), "The EA app is downloading it");
    pc.write(EA, &(ea_status(false, "ACTIVE") + &ea_far("OFB-EAST:7", 0, 0.0, 0.0)));
    let d = pc.look(&mut r, 1);
    assert_eq!((d.loaded, d.total, d.part), (Some(0), None, None), "no speed yet: no total");
    let gb = 1u64 << 30;
    pc.write(EA, &(ea_far("OFB-EAST:7", gb, 1e6, 3.0 * gb as f64 / 1e9) + &ea_far("OFB-EAST:8", 5, 1.0, 1.0)));
    let d = pc.look(&mut r, 1);
    assert_eq!(text(&d), "The EA app is downloading it: 25 %, 1.0 GB of 4.0 GB", "another game's line isn't its own");
    pc.write(EA, &(ea_far("OFB-EAST:7", 2 * gb, 0.0, 0.0) + &ea_status(false, "PAUSED")));
    let d = pc.look(&mut r, 1);
    assert_eq!((text(&d), d.state), ("Paused in the EA app (50 %, 2.0 GB of 4.0 GB)".into(), State::Paused));
    assert_eq!(pc.look(&mut r, 600).state, State::Paused, "still, and not \"no further\"");
    pc.write(EA, &ea_status(false, "ACTIVE"));
    assert_eq!(pc.look(&mut r, 1).state, State::Loading);
    // The app begins its log anew.
    std::fs::write(pc.at(EA), ea_far("OFB-EAST:7", 3 * gb, 1e6, gb as f64 / 1e9)).unwrap();
    assert_eq!(pc.look(&mut r, 1).loaded, Some(3 * gb));
}

/// Without a word of the store there is no total, and none is made up.
#[test]
fn what_is_in_the_folder_is_said_as_so_far() {
    let mut pc = Pc::new();
    pc.write("Games/U/data/a", &"x".repeat(3 << 20));
    std::os::unix::fs::symlink("/usr", pc.at("Games/U/elsewhere")).unwrap();
    // Room set aside, nothing in it.
    std::fs::File::create(pc.at("Games/U/b")).unwrap().set_len(1 << 40).unwrap();
    let mut r = pc.reader(Source::Ubisoft, "5595", "Games/U");
    let d = pc.look(&mut r, 1);
    assert_eq!(says(&d), "Battle.net is downloading it: 3.0 MB so far");
    assert_eq!((d.part, d.total), (None, None));
    pc.write("Games/U/data/a", &"x".repeat(1 << 20));
    assert_eq!(pc.look(&mut r, 5).loaded, d.loaded, "not counted each time");
    assert_eq!(says(&pc.look(&mut r, 5)), "Battle.net is downloading it: 4.0 MB so far");
}
