//! The watching, on made-up Windows folders whose registry is written the way Wine does it.

use super::*;
use crate::scan::winprefix::tests::{ctx, fixture_home};
use std::sync::atomic::{AtomicUsize, Ordering};

const QUICK: Times = Times {
    settled: Duration::from_millis(60),
    again: Duration::from_millis(60),
    loading: Duration::from_millis(60),
    look_every: Duration::from_millis(60),
    follow: [Duration::from_millis(30); 2],
};
const UBI: &str = "Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs";

struct Watched {
    _t: tempfile::TempDir,
    home: PathBuf,
    ctx: ScanContext,
    seen: Arc<AtomicUsize>,
    /// The processes that are said to run.
    runs: Arc<Mutex<Vec<Proc>>>,
    /// How often they were asked for.
    asked: Arc<AtomicUsize>,
    watch: Watch,
}

impl Watched {
    fn new(notices: Option<Notices>) -> Watched {
        let (t, home) = fixture_home();
        let ctx = ctx(&home);
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        let runs: Arc<Mutex<Vec<Proc>>> = Arc::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let procs = {
            let (runs, asked) = (runs.clone(), asked.clone());
            move || {
                asked.fetch_add(1, Ordering::SeqCst);
                runs.lock().clone()
            }
        };
        let watch = Watch::start_with(ctx.clone(), QUICK, notices, procs, move |news| {
            count.fetch_add(usize::from(news == News::Games), Ordering::SeqCst);
        })
        .unwrap();
        let w = Watched { _t: t, home, ctx, seen, runs, asked, watch };
        w.until("the first look", || w.watch.state.lock().looks == 1);
        w
    }

    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(20), "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }

    fn prefix(&self) -> PathBuf {
        self.home.join("Games/ubisoft")
    }

    /// Save the registry as Wine does: a new file put in the old one's place.
    fn save_registry(&self, change: impl Fn(String) -> String) {
        let reg = self.prefix().join("system.reg");
        let text = change(std::fs::read_to_string(&reg).unwrap());
        let new = self.prefix().join("reg0001.tmp");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(&new, &reg).unwrap();
    }

    fn install(&self, id: &str) {
        std::fs::create_dir_all(self.prefix().join("drive_c/Games/New")).unwrap();
        self.save_registry(|t| format!("{t}\n[{UBI}\\\\{id}] 1767000000\n\"InstallDir\"=\"C:\\\\Games\\\\New\\\\\"\n"));
    }

    /// The app `exe` runs in `prefix`, and nothing else does. None: nothing.
    fn run(&self, app: Option<(&str, &Path)>) {
        let proc = app.map(|(exe, prefix)| Proc {
            cmdline: vec![exe.into()],
            env: vec![("WINEPREFIX".into(), prefix.display().to_string())],
            ..Default::default()
        });
        *self.runs.lock() = proc.into_iter().collect();
    }

    /// Long enough for a change to be read, were there one.
    fn quiet(&self) {
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[test]
fn a_game_installed_in_a_store_app_is_noticed_once() {
    let w = Watched::new(Notices::new());
    // Wine saves its registry often; the games are the same.
    w.save_registry(|t| format!("{t}\n[Software\\\\Something] 1767000000\n\"a\"=\"b\"\n"));
    w.quiet();
    assert_eq!(w.seen(), 0, "no new game, no scan");
    w.install("4242");
    w.until("the new game", || w.seen() == 1);
    // The scan it asked for is done.
    assert!(w.watch.look(w.ctx.clone()));
    w.quiet();
    assert_eq!(w.seen(), 1, "noticed once");
    w.save_registry(|t| t.replace("\\\\4242]", "\\\\4242gone\\\\x]"));
    w.until("the game is gone", || w.seen() == 2);
}

#[test]
fn without_the_kernels_notices_the_files_times_tell() {
    let w = Watched::new(None);
    w.install("4242");
    w.until("the new game", || w.seen() == 1);
}

#[test]
fn battle_nets_own_list_counts_and_a_half_written_one_waits() {
    let w = Watched::new(Notices::new());
    let db = w.home.join("Faugus/battlenet/drive_c/ProgramData/Battle.net/Agent/product.db");
    let whole = std::fs::read(&db).unwrap();
    std::fs::write(&db, [0xff, 0xff, 0xff]).unwrap();
    w.quiet();
    assert_eq!(w.seen(), 0, "a list that can't be read isn't an empty one");
    std::fs::write(&db, &whole).unwrap();
    w.quiet();
    assert_eq!(w.seen(), 0, "the same games as before");
    std::fs::write(&db, []).unwrap();
    w.quiet();
    assert_eq!(w.seen(), 0, "nor is one that is empty while it is written");
    std::fs::write(&db, [0x0a, 0x02, 0x0a, 0x09]).unwrap();
    w.until("its games are gone", || w.seen() == 1);
}

/// Battle.net's broken list doesn't keep a game of another store in the same folder from showing.
#[test]
fn a_list_that_cant_be_read_holds_up_nobody_else() {
    let (_t, home) = fixture_home();
    let prefix = home.join("Faugus/battlenet");
    let had: Games = [Source::BattleNet, Source::Ubisoft].map(|s| ((s, "x".to_string()), Loading::No)).into();
    std::fs::write(prefix.join("drive_c/ProgramData/Battle.net/Agent/product.db"), [0xff, 0xff]).unwrap();
    let r = games_in(&prefix, &[], &had, &Vec::new);
    assert!(r.failed && r.open.is_empty());
    assert_eq!(
        r.games,
        [((Source::BattleNet, "x".to_string()), Loading::No)].into(),
        "Battle.net's stay, the others are read"
    );
    let r = games_in(&prefix, &[Source::BattleNet.key().to_string()], &had, &Vec::new);
    assert!(!r.failed && r.games.is_empty(), "switched off: its list doesn't matter");
}

#[test]
fn a_store_switched_off_in_settings_isnt_watched() {
    let w = Watched::new(Notices::new());
    let mut ctx = w.ctx.clone();
    ctx.config.disabled_sources.push(Source::Ubisoft.key().into());
    assert!(w.watch.look(ctx.clone()));
    w.until("the look after the scan", || w.watch.state.lock().looks == 2);
    w.install("4242");
    w.quiet();
    assert_eq!(w.seen(), 0);
}

#[test]
fn no_store_app_no_thread() {
    let t = tempfile::tempdir().unwrap();
    let ctx = ctx(t.path());
    let w = Watch::start_with(ctx.clone(), QUICK, Notices::new(), Vec::new, |_| {}).unwrap();
    let since = Instant::now();
    while !w.thread.is_finished() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!w.look(ctx), "the next scan starts another");
}

#[test]
fn reads_the_kernels_events() {
    let mut b = vec![];
    let mut add = |wd: i32, mask: u32, name: &[u8]| {
        b.extend(wd.to_ne_bytes());
        b.extend(mask.to_ne_bytes());
        b.extend(0u32.to_ne_bytes());
        b.extend((name.len() as u32).to_ne_bytes());
        b.extend(name);
    };
    add(1, libc::IN_MOVED_TO, b"system.reg\0\0\0\0\0\0");
    add(-1, libc::IN_Q_OVERFLOW, b"");
    b.extend([1, 2, 3]);
    let v = events(&b);
    assert_eq!(v, [(1, libc::IN_MOVED_TO, "system.reg".into()), (-1, libc::IN_Q_OVERFLOW, "".into())]);
}

/// Lodestar was closed while a store app was set up: once it is seen, its folder is never cleared.
#[test]
fn an_app_that_is_watched_isnt_what_a_set_up_left() {
    let (_t, home) = fixture_home();
    let folder = home.join("Games/ubisoft");
    std::fs::create_dir(folder.join(".lodestar-setup")).unwrap();
    assert!(crate::stores::set_up::only_left(&folder));
    look_up(&ctx(&home), vec![]);
    assert!(!crate::stores::set_up::only_left(&folder));
}

/// A download is followed while its store app is open, and only then.
#[test]
fn a_download_is_followed_while_its_app_is_open() {
    use crate::stores::download::State;
    let w = Watched::new(Notices::new());
    let prefix = w.home.join("Faugus/battlenet");
    let agent = prefix.join("drive_c/ProgramData/Battle.net/Agent");
    let log = agent.join("Agent.9886/Logs/AgentUpdate-20261231T133159.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let say = |part: &str| {
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&log).unwrap();
        writeln!(f, "[I 2026-12-31 13:34:28.0561] s2 Update Progress - {part} ({part})").unwrap();
    };
    let now = || w.watch.download(&prefix, Source::BattleNet, "S2");
    say("0.1000");
    w.run(Some(("C:\\Program Files (x86)\\Battle.net\\Battle.net.exe", &prefix)));
    // Battle.net writes its list when it begins.
    let list = agent.join("product.db");
    std::fs::write(&list, std::fs::read(&list).unwrap()).unwrap();
    w.until("the download", || now().is_some_and(|d| d.state == State::Loading && d.part == Some(0.1)));
    say("0.2000");
    w.until("it goes on", || now().is_some_and(|d| d.part == Some(0.2)));
    w.run(None);
    w.until("the app was closed", || now().is_some_and(|d| d.state == State::Stopped));
    w.quiet();
    let asked = w.asked.load(Ordering::SeqCst);
    w.quiet();
    assert_eq!(w.asked.load(Ordering::SeqCst), asked, "nothing is looked at any more");
    // Opened again: it shows once somebody looks.
    w.run(Some(("C:\\Program Files (x86)\\Battle.net\\Battle.net.exe", &prefix)));
    say("0.3000");
    w.watch.look_again();
    w.until("it goes on again", || now().is_some_and(|d| d.state == State::Loading && d.part == Some(0.3)));
}

/// The EA app makes a folder when it begins with a game; which game it is, is there a little later.
#[test]
fn a_game_the_ea_app_begins_with_is_noticed() {
    let w = Watched::new(Notices::new());
    let prefix = w.prefix();
    let c = prefix.join("drive_c");
    let app = c.join("Program Files/Electronic Arts/EA Desktop/EA Desktop/EADesktop.exe");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    std::fs::write(&app, "").unwrap();
    std::fs::create_dir_all(c.join("ProgramData/EA Desktop")).unwrap();
    assert!(w.watch.look(w.ctx.clone()));
    w.until("the look after the scan", || w.watch.state.lock().looks == 2);
    w.run(Some(("C:\\Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EADesktop.exe", &prefix)));
    std::fs::create_dir_all(c.join("ProgramData/EA Desktop/InstallData/Peggle")).unwrap();
    w.quiet();
    assert_eq!(w.seen(), 0, "not known yet which game it is");
    let own = c.join("Program Files/EA Games/Peggle/__Installer/installerdata.xml");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(own, "<DiPManifest><contentIDs><contentID>77</contentID></contentIDs></DiPManifest>").unwrap();
    w.until("the game", || w.seen() == 1);
    w.until("its download", || w.watch.download(&prefix, Source::Ea, "77").is_some());
}
