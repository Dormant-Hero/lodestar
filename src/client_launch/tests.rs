//! Tests for the store-client helper: arguments, log markers, process tables (temp `/proc`-like
//! folders), the launch flows against a fake system, and closing a started client. Nothing here
//! starts a real client or signals a process; one test starts a shell script standing in for Wine.

use super::record::{self, CloseSys, RecordedPid, StartedClient};
use super::*;
use crate::test_support::sv;
use std::collections::HashSet;

// ---------------------------------------------------------------------------------------------
// Arguments

#[test]
fn args_roundtrip_every_kind() {
    let r = Runner::Proton { path: "/p/GE-Proton11-12".into() };
    let v = battlenet_args(
        Path::new("/home/u/Games/battlenet"),
        Path::new("/home/u/Games/battlenet/drive_c/Program Files (x86)/Battle.net/Battle.net.exe"),
        "OSI",
        &r,
    );
    assert_eq!(v[..2], sv(&["--client-launch", "battlenet"]));
    let a = parse_args(&mut v.into_iter().skip(2)).unwrap();
    assert_eq!((a.kind, a.code.as_str(), &a.runner), (Kind::BattleNet, "OSI", &r));
    assert_eq!(a.prefix, Path::new("/home/u/Games/battlenet"));
    assert_eq!(a.mains(), sv(&["Battle.net.exe"]));

    let mut ea = Args::new(Kind::Ea, Path::new("/g/ea"), Path::new("/g/ea/drive_c/EA/EALauncher.exe"), &r);
    ea.ids = sv(&["1015875", "OFB-EAST:109552408"]);
    let cli = ea.to_cli();
    assert_eq!(cli[1], "ea");
    assert_eq!(parse_kind_args(Kind::Ea, &mut cli.into_iter().skip(2)).unwrap(), ea);

    let mut g = Args::new(
        Kind::Generic,
        Path::new("/g/ubi"),
        Path::new("/g/ubi/drive_c/U/UbisoftConnect.exe"),
        &Runner::Unknown,
    );
    g.client = "ubisoft".into();
    g.args = sv(&["uplay://launch/635/0"]);
    let cli = g.to_cli();
    assert!(cli.windows(2).any(|w| w == ["--arg", "uplay://launch/635/0"]));
    assert_eq!(spec_prefix(&cli), Some(PathBuf::from("/g/ubi")));
    let back = parse_kind_args(Kind::Generic, &mut cli.into_iter().skip(2)).unwrap();
    assert_eq!(back, g);
    assert_eq!(back.mains(), sv(&["upc.exe", "UbisoftConnect.exe"]));

    let mut h =
        Args::new(Kind::Generic, Path::new("/g/h"), Path::new("/g/h/drive_c/G/GenshinImpact.exe"), &Runner::Unknown);
    h.client = "hoyoplay".into();
    h.exe_is_game = true;
    let cli = h.to_cli();
    assert_eq!(parse_kind_args(Kind::Generic, &mut cli.into_iter().skip(2)).unwrap(), h);

    // Missing / wrong options.
    assert!(parse_args(&mut sv(&["--code", "OSI"]).into_iter()).is_err());
    assert!(parse_kind_args(Kind::Ea, &mut sv(&["--prefix", "/p", "--exe", "/p/x.exe"]).into_iter()).is_err());
    assert!(parse_kind_args(Kind::Ea, &mut sv(&["--prefix", "/p", "--exe", "/e", "--code", "X"]).into_iter()).is_err());
    assert!(parse_kind_args(Kind::Generic, &mut sv(&["--prefix", "/p", "--exe"]).into_iter()).is_err());
    assert_eq!(cli_code("nope"), 2);
}

fn cli_code(kind: &str) -> i32 {
    cli(kind, &mut std::iter::empty())
}

#[test]
fn client_dirs_cover_the_clients_helpers() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path();
    std::fs::create_dir_all(pfx.join("drive_c/ProgramData/Battle.net/Agent")).unwrap();
    let b = Args::new(
        Kind::BattleNet,
        pfx,
        &pfx.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe"),
        &Runner::Unknown,
    );
    assert_eq!(
        b.client_dirs(),
        vec![pfx.join("drive_c/Program Files (x86)/Battle.net"), pfx.join("drive_c/ProgramData/Battle.net")]
    );
    let ea_dir = pfx.join("drive_c/Program Files/Electronic Arts/EA Desktop");
    let e = Args::new(Kind::Ea, pfx, &ea_dir.join("EA Desktop/EALauncher.exe"), &Runner::Unknown);
    assert_eq!(e.client_dirs(), vec![ea_dir.join("EA Desktop"), ea_dir.clone()]);
}

// ---------------------------------------------------------------------------------------------
// Log markers (lines as the real clients write them)

const EA_READY: &str = "   165\t[2026-11-21T23:59:04.647Z]\tPID:   596\tTID:   996\tINFO    \t(eax::apps::DesktopCoordinator::FsmHost::handleEntitlementCacheUpdated)\tContent is now ready (entitlement store loaded). pendingActions:[1], moreActions:[false]";
const EA_NOT_FOUND: &str = "   255\t[2026-11-21T23:59:05.183Z]\tPID:   596\tTID:   984\tWARN    \t(eax::components::launchCheck::LaunchCheckComponent::Impl::handleContentLaunchRequest)\tLaunch failed with error [EntitlementNotFound]. Request entitle and launch through SPA. IDs: offerKey.offerId=[], offerId=[], contentIds=[OFB-EAST:109552408], slug=[]";
const EA_OK: &str = "   333\t[2026-11-21T23:59:53.705Z]\tPID:   596\tTID:   984\tINFO    \t(eax::components::launchCheck::LaunchCheckComponent::Impl::handleContentLaunchRequest)\tSuccessful launch. IDs: offerKey.offerId=[OFB-EAST:109552408], offerId=[], contentIds=[], slug=[the-sims-4]";
const EA_STARTUP: &str = "     3\t[2026-11-21T22:18:19.745Z]\tPID:   632\tTID:   636\tINFO    \t(eax::apps::utils::logAppInfo)\t[STARTUP] app[EADesktop], configurable[false], buildType[opt], env[production], elevated[true], processId[632]";

#[test]
fn battle_net_log_markers() {
    assert!(is_bnet_ready("D 2026-11-21 23:30:54.773199 [GameController] {Main} Active product set to: OSI_retail"));
    assert!(is_bnet_launch(
        "I 2026-11-21 23:34:20.414335 [GameLaunchController] {Main} LaunchBinary: uid=osi selectedRegion=EU binaryType=game"
    ));
    assert!(!is_bnet_launch("D 2026-11-21 23:34:20.414213 [GameController] {Main} Selecting game family by id: OSI"));
}

#[test]
fn ea_log_markers() {
    assert!(is_ea_ready(EA_READY));
    let l = |v: &[&str]| sv(v);
    assert_eq!(ea_outcome(&l(&[EA_READY, "other"])), EaOutcome::Nothing);
    assert_eq!(
        ea_outcome(&l(&[EA_READY, EA_NOT_FOUND])),
        EaOutcome::Failed { error: "EntitlementNotFound".into(), ready_after: false }
    );
    assert_eq!(
        ea_outcome(&l(&[EA_NOT_FOUND, EA_READY])),
        EaOutcome::Failed { error: "EntitlementNotFound".into(), ready_after: true }
    );
    assert!(matches!(ea_outcome(&l(&[EA_OK])), EaOutcome::Launched(m) if m.contains("the-sims-4")));
    // Ready only counts for the current session (after the last STARTUP line).
    assert!(ea_ready_now(&l(&[EA_STARTUP, EA_READY])));
    assert!(!ea_ready_now(&l(&[EA_STARTUP, EA_READY, EA_STARTUP, "loading"])));
    assert!(!ea_ready_now(&[]));
    assert_eq!(ea_link("1015875"), "origin2://game/launch?offerIds=1015875&autoDownload=1");
}

#[test]
fn wine_complaints_about_the_wineserver() {
    for e in [
        "0024:err:fsync:fsync_init Server is running with WINEFSYNC but this process is not, please enable WINEFSYNC or restart wineserver.",
        "0024:err:esync:esync_init Server is running with WINEESYNC but this process is not, please enable WINEESYNC or restart wineserver.",
        "0024:err:esync:esync_init Failed to open esync shared memory file; make sure no stale wineserver instances are running without WINEESYNC.",
        "wine client error:0: version mismatch 790/801.\nYour wineserver binary was not upgraded correctly,",
    ] {
        assert!(unreachable_reason(e).is_some(), "{e}");
    }
    assert_eq!(unreachable_reason("0130:fixme:ntdll:NtQuerySystemInformation info_class"), None);
    assert_eq!(unreachable_reason(""), None);
}

#[test]
fn sync_candidates_start_with_the_clients_own() {
    let own = vec![("WINEESYNC".to_string(), "1".to_string())];
    let c = sync_candidates(own.clone());
    assert_eq!(c[0], own);
    // esync on is the client's own already: not tried twice.
    assert_eq!(c.len(), 3);
    assert_eq!(sync_candidates(vec![]).len(), 3);
    assert_eq!(sync_candidates(vec![]).first().unwrap(), &vec![("WINEFSYNC".to_string(), "1".to_string())]);
}

#[test]
fn logs_since_mark_reads_only_new_lines() {
    let dir = tempfile::tempdir().unwrap();
    let logs_dir = dir.path().join("drive_c/users/u/AppData/Local/Battle.net/Logs");
    std::fs::create_dir_all(&logs_dir).unwrap();
    std::fs::write(logs_dir.join("battle.net-1.log"), "old line\n").unwrap();
    let l = LogSet::new(dir.path(), LogKind::BattleNet);
    let m = l.mark();
    append(&logs_dir.join("battle.net-1.log"), "new A");
    std::fs::write(logs_dir.join("battle.net-2.log"), "new B\n").unwrap();
    std::fs::write(logs_dir.join("other.log"), "not a client log\n").unwrap();
    let mut got = l.since(&m);
    got.sort();
    assert_eq!(got, sv(&["new A", "new B"]));
    // A rotated (shorter) file is read whole.
    let m = l.mark();
    std::fs::write(logs_dir.join("battle.net-1.log"), "x\n").unwrap();
    assert_eq!(l.since(&m), sv(&["x"]));
    assert_eq!(l.all().len(), 2);
}

fn append(f: &Path, line: &str) {
    use std::io::Write;
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let mut h = std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap();
    writeln!(h, "{line}").unwrap();
}

// ---------------------------------------------------------------------------------------------
// Process tables

/// A process in a `/proc`-like fixture folder.
fn fake_proc(root: &Path, pid: i32, start: u64, cmd: &[&str], env: &[(&str, &str)]) {
    use crate::procfs::fake::{self, P};
    let env: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let env: Vec<&str> = env.iter().map(String::as_str).collect();
    fake::add(root, P::new(pid, start, cmd).env(&env));
}

#[test]
fn main_processes_of_a_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    let pfx = Path::new("/home/u/Games/bnet");
    fake_proc(
        &root,
        10,
        1,
        &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe"],
        &[("WINEPREFIX", "/home/u/Games/bnet/"), ("WINEFSYNC", "1")],
    );
    fake_proc(
        &root,
        11,
        1,
        &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe", "--type=gpu-process"],
        &[("WINEPREFIX", "/home/u/Games/bnet")],
    );
    fake_proc(
        &root,
        12,
        1,
        &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe"],
        &[("WINEPREFIX", "/home/u/Games/other")],
    );
    // umu / Proton pass the compat root; Wine loaders put the image second.
    fake_proc(
        &root,
        13,
        1,
        &["/opt/proton/files/bin/wine64", "C:\\Program Files\\Ubisoft\\upc.exe"],
        &[("WINEPREFIX", "/home/u/Games/bnet/pfx")],
    );
    fake_proc(&root, 14, 1, &["/usr/bin/bash"], &[]);
    let t = ProcTable { root: root.clone() };
    let all = t.list();
    assert_eq!(all.len(), 5);
    let ids = |v: Vec<&Proc>| v.iter().map(|p| p.pid).collect::<Vec<_>>();
    assert_eq!(ids(procs::main_procs(&all, pfx, &sv(&["battle.net.exe"]))), vec![10]);
    assert_eq!(ids(procs::main_procs(&all, &pfx.join("pfx"), &sv(&["UPC.exe"]))), vec![13]);
    let p10 = all.iter().find(|p| p.pid == 10).unwrap();
    assert_eq!(p10.sync_env(), vec![("WINEFSYNC".to_string(), "1".to_string())]);
    assert!(t.alive(10, 1));
    assert!(!t.alive(10, 2), "a reused pid isn't the same process");
    assert!(!t.alive(99, 1));
}

// ---------------------------------------------------------------------------------------------
// Flows against a fake system

type DeliverFn = Box<dyn FnMut(usize, &[String], &[(String, String)]) -> (Delivery, Vec<(u64, String)>)>;
type LaterFn = Box<dyn FnMut(&mut Fake)>;

struct Fake {
    t: Duration,
    procs: Vec<Proc>,
    log: PathBuf,
    pending: Vec<(Duration, String)>,
    /// Added when the client is started cold, with log lines (seconds after the start).
    cold_proc: Option<Proc>,
    cold_lines: Vec<(u64, String)>,
    colds: Vec<(Vec<String>, Option<String>)>,
    deliveries: Vec<DeliveryRecord>,
    on_deliver: DeliverFn,
    /// Happens at that time.
    at: Option<(Duration, LaterFn)>,
    records: PathBuf,
    /// Since when the store app has a window; and when whose was put in front.
    window: Option<Duration>,
    raised: std::cell::RefCell<Vec<(Duration, Vec<i32>)>>,
}

/// One handed-over launch: (args, env, accepted).
type DeliveryRecord = (Vec<String>, Vec<(String, String)>, bool);

impl Fake {
    fn new(log: PathBuf, records: PathBuf) -> Fake {
        Fake {
            t: Duration::ZERO,
            procs: vec![],
            log,
            pending: vec![],
            cold_proc: None,
            cold_lines: vec![],
            colds: vec![],
            deliveries: vec![],
            on_deliver: Box::new(|_, _, _| (Delivery::Exited(Some(0)), vec![])),
            at: None,
            records,
            window: Some(Duration::ZERO),
            raised: Default::default(),
        }
    }
    fn schedule(&mut self, lines: Vec<(u64, String)>) {
        for (dt, l) in lines {
            self.pending.push((self.t + Duration::from_secs(dt), l));
        }
        self.flush();
    }
    fn flush(&mut self) {
        let t = self.t;
        let (due, later): (Vec<_>, Vec<_>) = self.pending.drain(..).partition(|(at, _)| *at <= t);
        self.pending = later;
        for (_, l) in due {
            append(&self.log, &l);
        }
    }
}

impl Ops for Fake {
    fn procs(&self) -> Vec<Proc> {
        self.procs.clone()
    }
    fn cold_start(&mut self, _a: &Args, args: &[String], tag: Option<&str>) -> anyhow::Result<i32> {
        self.colds.push((args.to_vec(), tag.map(str::to_string)));
        if let Some(mut p) = self.cold_proc.clone() {
            if let Some(t) = tag {
                p.env.push((TAG_VAR.into(), t.into()));
            }
            self.procs.push(p);
        }
        let lines = std::mem::take(&mut self.cold_lines);
        self.schedule(lines);
        Ok(4242)
    }
    fn deliver(
        &mut self,
        _a: &Args,
        args: &[String],
        sync: &[(String, String)],
        keep: bool,
    ) -> anyhow::Result<Delivery> {
        self.deliveries.push((args.to_vec(), sync.to_vec(), keep));
        let (d, lines) = (self.on_deliver)(self.deliveries.len(), args, sync);
        self.schedule(lines);
        Ok(d)
    }
    fn may_miss_windows(&self) -> bool {
        false
    }
    fn raise(&self, pids: &[i32], _last: bool) -> bool {
        let up = self.window.is_some_and(|w| w <= self.t);
        if up {
            self.raised.borrow_mut().push((self.t, pids.to_vec()));
        }
        up
    }
    fn sleep(&mut self, d: Duration) {
        self.t += d;
        self.flush();
        if self.at.as_ref().is_some_and(|(t, _)| *t <= self.t)
            && let Some((_, mut f)) = self.at.take()
        {
            f(self);
        }
    }
    fn now(&self) -> Duration {
        self.t
    }
    fn records_dir(&self) -> PathBuf {
        self.records.clone()
    }
}

fn wine_proc(pid: i32, prefix: &Path, image: &str, env: &[(&str, &str)]) -> Proc {
    let mut e = vec![("WINEPREFIX".to_string(), prefix.display().to_string())];
    e.extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    Proc { pid, start: 77, cmdline: vec![image.into()], env: e, ..Default::default() }
}

const EA_EXE: &str = "C:\\Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EADesktop.exe";

struct EaSetup {
    _dir: tempfile::TempDir,
    args: Args,
    fake: Fake,
}

fn ea_setup() -> EaSetup {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("pfx");
    let logs = pfx.join("drive_c/ProgramData/EA Desktop/Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let exe = pfx.join("drive_c/Program Files/Electronic Arts/EA Desktop/EA Desktop/EALauncher.exe");
    let mut args = Args::new(Kind::Ea, &pfx, &exe, &Runner::Unknown);
    args.ids = sv(&["1015875", "OFB-EAST:109552408"]);
    let fake = Fake::new(logs.join("EADesktop.log"), dir.path().join("cache/clients"));
    EaSetup { _dir: dir, args, fake }
}

#[test]
fn ea_cold_start_retries_after_entitlement_not_found() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_STARTUP); // an earlier session
    append(&fake.log, EA_READY);
    fake.cold_proc = Some(wine_proc(500, &args.prefix, EA_EXE, &[("WINEFSYNC", "1")]));
    // Cold: the pending link is answered "no access" right at the first ready line.
    fake.cold_lines =
        vec![(1, EA_STARTUP.into()), (20, EA_READY.into()), (20, EA_NOT_FOUND.into()), (25, EA_READY.into())];
    fake.on_deliver = Box::new(|_, _, _| (Delivery::Exited(Some(0)), vec![(1, EA_OK.into())]));
    let msg = launch(&args, &mut fake).unwrap();
    assert!(msg.contains("Successful launch"), "{msg}");
    // Started with the content id link, retried once with the same id through the wineserver
    // with the client's own sync switches.
    assert_eq!(fake.colds.len(), 1);
    assert_eq!(fake.colds[0].0, vec![ea_link("1015875")]);
    assert_eq!(fake.deliveries.len(), 1);
    assert_eq!(fake.deliveries[0].0, vec![ea_link("1015875")]);
    assert_eq!(fake.deliveries[0].1, vec![("WINEFSYNC".to_string(), "1".to_string())]);
    assert!(!fake.deliveries[0].2);
    // The record of the client it started.
    let recs = record::read_records(&fake.records);
    assert_eq!(recs.len(), 1, "{recs:?}");
    let r = &recs[0];
    assert_eq!((r.kind.as_str(), r.client.as_str()), ("ea", "ea"));
    assert_eq!(r.prefix, args.prefix);
    assert_eq!(r.tag, fake.colds[0].1.clone().unwrap());
    assert!(r.pids.iter().any(|p| p.pid == 500 && p.start == 77), "{:?}", r.pids);
    assert!(r.record.file_name().unwrap().to_string_lossy().ends_with("-ea.json"));
}

#[test]
fn ea_running_and_ready_delivers_at_once() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_STARTUP);
    append(&fake.log, EA_READY);
    fake.procs.push(wine_proc(500, &args.prefix, EA_EXE, &[]));
    fake.on_deliver = Box::new(|_, _, _| (Delivery::Exited(Some(0)), vec![(2, EA_OK.into())]));
    launch(&args, &mut fake).unwrap();
    assert!(fake.colds.is_empty());
    assert_eq!(fake.deliveries.len(), 1);
    assert!(record::read_records(&fake.records).is_empty(), "no record for a client the user started");
    assert!(fake.t < Duration::from_secs(10), "{:?}", fake.t);
}

#[test]
fn ea_running_but_loading_waits_for_the_ready_line() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_STARTUP);
    append(&fake.log, EA_READY);
    append(&fake.log, EA_STARTUP); // restarted, not ready yet
    fake.procs.push(wine_proc(500, &args.prefix, EA_EXE, &[]));
    fake.schedule(vec![(40, EA_READY.into())]);
    fake.on_deliver = Box::new(|_, _, _| (Delivery::Exited(Some(0)), vec![(1, EA_OK.into())]));
    launch(&args, &mut fake).unwrap();
    assert_eq!(fake.deliveries.len(), 1);
    assert!(fake.t >= Duration::from_secs(40), "delivered before the ready line: {:?}", fake.t);
}

#[test]
fn ea_gives_up_after_three_retries() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_STARTUP);
    append(&fake.log, EA_READY);
    fake.procs.push(wine_proc(500, &args.prefix, EA_EXE, &[]));
    fake.on_deliver =
        Box::new(|_, _, _| (Delivery::Exited(Some(0)), vec![(1, EA_NOT_FOUND.into()), (3, EA_READY.into())]));
    let e = launch(&args, &mut fake).unwrap_err().to_string();
    assert!(e.contains("EntitlementNotFound") && e.contains("press Play"), "{e}");
    let sent: Vec<String> = fake.deliveries.iter().map(|d| d.0[0].clone()).collect();
    assert_eq!(
        sent,
        vec![ea_link("1015875"), ea_link("1015875"), ea_link("OFB-EAST:109552408"), ea_link("OFB-EAST:109552408")]
    );
}

#[test]
fn ea_other_errors_end_at_once() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_READY);
    fake.procs.push(wine_proc(500, &args.prefix, EA_EXE, &[]));
    fake.on_deliver = Box::new(|_, _, _| {
        (Delivery::Exited(Some(0)), vec![(1, "x Launch failed with error [GameNeedsUpdate]. IDs: …".into())])
    });
    let e = launch(&args, &mut fake).unwrap_err().to_string();
    assert!(e.contains("GameNeedsUpdate"), "{e}");
    assert_eq!(fake.deliveries.len(), 1);
}

#[test]
fn unreachable_wineserver_tries_the_next_sync_method_then_fails_clearly() {
    let EaSetup { _dir, args, mut fake } = ea_setup();
    append(&fake.log, EA_READY);
    fake.procs.push(wine_proc(500, &args.prefix, EA_EXE, &[]));
    fake.on_deliver = Box::new(|_, _, sync| {
        if sync.iter().any(|(k, v)| k == "WINEESYNC" && v == "1") {
            (Delivery::Exited(Some(0)), vec![(1, EA_OK.into())])
        } else {
            (Delivery::Unreachable("Server is running with WINEESYNC but this process is not".into()), vec![])
        }
    });
    launch(&args, &mut fake).unwrap();
    assert_eq!(fake.deliveries.len(), 2, "fsync first, then esync");

    fake.on_deliver = Box::new(|_, _, _| (Delivery::Unreachable("version mismatch".into()), vec![]));
    fake.deliveries.clear();
    let e = launch(&args, &mut fake).unwrap_err().to_string();
    assert!(e.contains("couldn't reach the EA app (running)"), "{e}");
    assert_eq!(fake.deliveries.len(), 3);
}

#[test]
fn battle_net_cold_start_waits_then_delivers() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("bnet");
    let log = pfx.join("drive_c/users/steamuser/AppData/Local/Battle.net/Logs/battle.net-1.log");
    let exe = pfx.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
    let mut a = Args::new(Kind::BattleNet, &pfx, &exe, &Runner::Unknown);
    a.code = "OSI".into();
    let mut fake = Fake::new(log, dir.path().join("records"));
    fake.cold_proc = Some(wine_proc(600, &pfx, "C:\\Program Files (x86)\\Battle.net\\Battle.net.exe", &[]));
    fake.cold_lines = vec![(30, "D [GameController] {Main} Active product set to: OSI_retail".into())];
    fake.on_deliver = Box::new(|_, args, _| {
        assert_eq!(args, ["--exec=launch OSI".to_string()]);
        (
            Delivery::Exited(Some(0)),
            vec![
                (0, "I [x] {Main} Command line: --exec=launch OSI".into()),
                (3, "I [GameLaunchController] {Main} LaunchBinary: uid=osi selectedRegion=EU binaryType=game".into()),
            ],
        )
    });
    let msg = launch(&a, &mut fake).unwrap();
    assert!(msg.contains("launched OSI"), "{msg}");
    assert_eq!(fake.colds.len(), 1);
    assert!(fake.colds[0].0.is_empty(), "Battle.net starts bare");
    assert!(fake.t >= Duration::from_secs(30));
    assert_eq!(fake.deliveries.len(), 1);
    assert_eq!(record::read_records(&fake.records).len(), 1);
}

/// Play a moment after the player opened Battle.net: it is asked once it is ready, whether or not
/// the start had to be waited for. An earlier session's log says nothing about this one.
#[test]
fn battle_net_opened_a_moment_ago_is_asked_once_it_is_ready() {
    let hz = crate::procfs::clock_ticks();
    let ready = "D [GameController] {Main} Active product set to: OSI_retail";
    // (Its start after this helper's, in seconds; ready already; is it waited for?)
    for (after, is_ready, waits) in [(-10, false, true), (20, false, true), (-10, true, false), (-3600, false, false)] {
        let dir = tempfile::tempdir().unwrap();
        let pfx = dir.path().join("bnet");
        let logs = pfx.join("drive_c/users/steamuser/AppData/Local/Battle.net/Logs");
        let mut a = Args::new(Kind::BattleNet, &pfx, &pfx.join("drive_c/B/Battle.net.exe"), &Runner::Unknown);
        a.code = "OSI".into();
        let mut fake = Fake::new(logs.join("battle.net-2.log"), dir.path().join("records"));
        let before = logs.join("battle.net-1.log");
        append(&before, ready);
        let day = std::time::SystemTime::now() - Duration::from_secs(86_400);
        std::fs::File::options().write(true).open(&before).unwrap().set_modified(day).unwrap();
        append(&fake.log, if is_ready { ready } else { "start" });
        let mut app = wine_proc(1, &pfx, "C:\\B\\Battle.net.exe", &[]);
        app.start = (10_000 * hz).saturating_add_signed(after * hz as i64);
        let me = Proc { pid: std::process::id() as i32, start: 10_000 * hz, ..Default::default() };
        fake.procs = vec![app, me];
        if !is_ready {
            fake.schedule(vec![(30, ready.into())]);
        }
        fake.on_deliver = Box::new(|_, _, _| {
            let said = |l: &str| (0, l.to_string());
            (
                Delivery::Exited(Some(0)),
                vec![
                    said("I {Main} Command line: --exec=launch OSI"),
                    said("I {Main} LaunchBinary: uid=osi selectedRegion=EU binaryType=game"),
                ],
            )
        });
        launch(&a, &mut fake).unwrap();
        assert_eq!(fake.t >= Duration::from_secs(30), waits, "{after} {is_ready}: {:?}", fake.t);
        assert_eq!((fake.colds.len(), fake.deliveries.len()), (0, 1));
    }
}

#[test]
fn battle_net_delivery_without_a_trace_tries_other_sync_methods() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("bnet");
    let log = pfx.join("drive_c/users/u/AppData/Local/Battle.net/Logs/battle.net-1.log");
    let mut a = Args::new(Kind::BattleNet, &pfx, &pfx.join("drive_c/B/Battle.net.exe"), &Runner::Unknown);
    a.code = "WOW".into();
    let mut fake = Fake::new(log.clone(), dir.path().join("records"));
    append(&log, "start");
    fake.procs.push(wine_proc(1, &pfx, "C:\\B\\Battle.net.exe", &[]));
    // Nothing ever logged: three sync methods, then a clear error (no cold start: it runs).
    let e = launch(&a, &mut fake).unwrap_err().to_string();
    assert!(e.contains("no sign of the request"), "{e}");
    assert_eq!(fake.deliveries.len(), 3);
    assert!(fake.colds.is_empty());
}

#[test]
fn a_store_app_the_player_opens_is_never_lodestars_to_close() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let exe = pfx.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe");
    let mut a = Args::new(Kind::Open, &pfx, &exe, &Runner::Unknown);
    a.client = "ubisoft".into();
    assert_eq!(parse_kind_args(Kind::Open, &mut a.to_cli().into_iter().skip(2)).unwrap(), a);

    // Not running: started bare, detached from any game's launch, and without a record.
    let upc = "C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\upc.exe";
    let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
    fake.cold_proc = Some(wine_proc(500, &pfx, upc, &[]));
    launch(&a, &mut fake).unwrap();
    assert_eq!(fake.colds.len(), 1);
    assert!(fake.colds[0].0.is_empty() && fake.colds[0].1.is_some(), "{:?}", fake.colds);
    assert!(record::read_records(&fake.records).is_empty());

    // Running, started by Lodestar for a game: asked to show itself, and the player's from now on.
    let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
    fake.procs.push(wine_proc(500, &pfx, "C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\upc.exe", &[]));
    let started = |client: &str| StartedClient { client: client.into(), prefix: pfx.clone(), ..Default::default() };
    record::write_record(&fake.records, &started("ubisoft")).unwrap();
    record::write_record(&fake.records, &started("ea")).unwrap();
    launch(&a, &mut fake).unwrap();
    assert!(fake.colds.is_empty());
    assert_eq!(fake.deliveries.len(), 1);
    assert!(fake.deliveries[0].0.is_empty(), "no game is asked for");
    let left: Vec<String> = record::read_records(&fake.records).into_iter().map(|r| r.client).collect();
    assert_eq!(left, ["ea"], "another client's record stays");
}

#[test]
fn a_store_app_that_runs_is_put_in_front_only_when_it_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let exe = pfx.join("drive_c/UbisoftConnect.exe");
    let run = |kind: Kind, window: Option<u64>| {
        let mut a = Args::new(kind, &pfx, &exe, &Runner::Unknown);
        a.client = "ubisoft".into();
        if kind == Kind::Generic {
            a.args = sv(&["uplay://launch/635/0"]);
        }
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.procs.push(wine_proc(500, &pfx, "C:\\Ubisoft\\upc.exe", &[]));
        fake.procs.push(wine_proc(501, &pfx, "C:\\games\\game.exe", &[]));
        fake.window = window.map(Duration::from_secs);
        let said = launch(&a, &mut fake).map_err(|e| e.to_string());
        assert_eq!((fake.deliveries.len(), fake.colds.len()), (1, 0));
        (fake.raised.take(), fake.t, said)
    };
    // At once; or when it is out of the tray.
    let (raised, t, _) = run(Kind::Open, Some(0));
    assert_eq!((raised, t), (vec![(Duration::ZERO, vec![500])], Duration::ZERO));
    let (raised, ..) = run(Kind::Open, Some(4));
    assert_eq!(raised, [(Duration::from_secs(4), vec![500])]);
    // It never shows one: that is no success, and not waited for long.
    let (raised, t, said) = run(Kind::Open, None);
    assert!(raised.is_empty() && t < Duration::from_secs(30), "{t:?}");
    assert!(said.unwrap_err().contains("no window"));
    // A game's start leaves it where it is.
    assert!(run(Kind::Generic, Some(0)).0.is_empty());
}

/// The installer has just started the store app, or the player did: a first start takes its time
/// before a window comes, and that is no failure.
#[test]
fn a_store_app_that_is_still_starting_is_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("bnet");
    let mut a = Args::new(Kind::Open, &pfx, &pfx.join("drive_c/Battle.net Launcher.exe"), &Runner::Unknown);
    a.client = "battlenet".into();
    let ticks = crate::procfs::clock_ticks();
    let app = |pid: i32, start: u64| {
        let p = wine_proc(pid, &pfx, "C:\\Battle.net\\Battle.net.exe", &[]);
        Proc { start: start * ticks, ..p }
    };
    // This helper began 1000 seconds after the PC, the app so many seconds before it.
    let new = |ago: u64, window: Option<u64>| {
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.procs.push(Proc { pid: std::process::id() as i32, start: 1000 * ticks, ..Default::default() });
        fake.procs.push(app(9, 1000 - ago));
        fake.window = window.map(Duration::from_secs);
        fake
    };
    let mut fake = new(3, Some(70));
    launch(&a, &mut fake).unwrap();
    assert_eq!(fake.raised.take(), [(Duration::from_secs(70), vec![9])], "in front as soon as it is there");
    // It begins anew meanwhile, for an update: not started a second time.
    let mut fake = new(3, Some(40));
    let again = app(10, 1025);
    let back = move |f: &mut Fake| f.procs.push(again.clone());
    let end = move |f: &mut Fake| {
        f.procs.retain(|p| p.pid != 9);
        f.at = Some((f.t + Duration::from_secs(5), Box::new(back.clone())));
    };
    fake.at = Some((Duration::from_secs(20), Box::new(end)));
    launch(&a, &mut fake).unwrap();
    assert_eq!((fake.colds.len(), fake.raised.take()), (0, vec![(Duration::from_secs(40), vec![10])]));
    // It never shows one: told once a start can't take that long any more.
    let mut fake = new(100, None);
    assert!(launch(&a, &mut fake).unwrap_err().to_string().contains("no window"));
    assert!(fake.t >= Duration::from_secs(200) && fake.t < Duration::from_secs(210), "{:?}", fake.t);
    // One that has been up for long is told soon.
    let mut fake = new(900, None);
    assert!(launch(&a, &mut fake).is_err() && fake.t < Duration::from_secs(20));
}

/// The player closed the store app and opens it again while it still shuts down.
#[test]
fn a_store_app_that_was_just_quitting_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let mut a = Args::new(Kind::Open, &pfx, &pfx.join("drive_c/UbisoftConnect.exe"), &Runner::Unknown);
    a.client = "ubisoft".into();
    // Its Wine may be gone before it can be asked, too. And it starts again, or fails once more.
    for (reached, starts) in [(true, true), (false, true), (true, false)] {
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.window = None;
        fake.procs.push(wine_proc(500, &pfx, "C:\\Ubisoft\\upc.exe", &[]));
        fake.at = Some((Duration::from_secs(2), Box::new(|f: &mut Fake| f.procs.clear())));
        if !reached {
            fake.on_deliver = Box::new(|_, _, _| (Delivery::Unreachable("no wineserver".into()), vec![]));
        }
        fake.cold_proc = starts.then(|| wine_proc(501, &pfx, "C:\\Ubisoft\\upc.exe", &[]));
        let said = launch(&a, &mut fake);
        assert_eq!(fake.colds.len(), 1, "once");
        assert_eq!(said.is_ok(), starts, "{said:?}");
        assert!(starts || said.unwrap_err().is::<EndedEarly>());
    }
}

/// A store app that ends before it is up is told; one that takes its time isn't.
#[test]
fn a_store_app_that_ends_at_once_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("bnet");
    let mut a = Args::new(Kind::Open, &pfx, &pfx.join("drive_c/Battle.net Launcher.exe"), &Runner::Unknown);
    a.client = "battlenet".into();
    assert_eq!(opens(&a.to_cli()), Some((pfx.clone(), "battlenet".to_string())));
    let new = || Fake::new(dir.path().join("log"), dir.path().join("clients"));

    let mut fake = new();
    let e = launch(&a, &mut fake).unwrap_err();
    assert!(e.is::<EndedEarly>(), "{e:#}");
    assert!(fake.t < Duration::from_secs(20), "told soon: {:?}", fake.t);

    // What starts it runs for a minute (a first start), ends, and a moment later the app is there.
    let mut fake = new();
    fake.cold_proc = Some(Proc { pid: 4242, ..Default::default() });
    let p = pfx.clone();
    fake.at = Some((
        Duration::from_secs(60),
        Box::new(move |f: &mut Fake| {
            f.procs.clear();
            let p = p.clone();
            let up = move |f: &mut Fake| f.procs.push(wine_proc(9, &p, "C:\\Battle.net\\Battle.net.exe", &[]));
            f.at = Some((f.t + Duration::from_secs(5), Box::new(up)));
        }),
    ));
    launch(&a, &mut fake).unwrap();
    assert!(fake.t >= Duration::from_secs(65));

    // It updates itself first: another program of the same start, for longer than it may be gone.
    let mut fake = new();
    fake.cold_proc = Some(wine_proc(7, &pfx, "C:\\ProgramData\\Battle.net\\Setup\\Updater.exe", &[]));
    let p = pfx.clone();
    let up = move |f: &mut Fake| f.procs = vec![wine_proc(9, &p, "C:\\Battle.net\\Battle.net.exe", &[])];
    fake.at = Some((Duration::from_secs(90), Box::new(up)));
    launch(&a, &mut fake).unwrap();
    assert!(fake.t >= Duration::from_secs(90));

    // Only Wine itself is left of it.
    let mut fake = new();
    fake.cold_proc = Some(wine_proc(7, &pfx, "C:\\windows\\system32\\services.exe", &[]));
    assert!(launch(&a, &mut fake).unwrap_err().is::<EndedEarly>());
}

/// A second click while the app starts, or Play on one of its games, waits for that start: a start
/// of its own would open the app again once the player closes it.
#[test]
fn a_store_app_is_started_once_however_often_it_is_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let mut a = Args::new(Kind::Open, &pfx, &pfx.join("drive_c/UbisoftConnect.exe"), &Runner::Unknown);
    a.client = "ubisoft".into();
    let mut game = Args { kind: Kind::Generic, args: sv(&["uplay://launch/635/0"]), ..a.clone() };
    game.client = "ubisoft".into();
    let helper = |a: &Args| {
        let cmdline = std::iter::once("/x/lodestar".to_string()).chain(a.to_cli()).collect();
        Proc { pid: 1, start: 1, cmdline, ..Default::default() }
    };
    for asked in [&a, &game] {
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.procs.push(helper(&a));
        let p = pfx.clone();
        let up = move |f: &mut Fake| f.procs = vec![wine_proc(9, &p, "C:\\Ubisoft\\upc.exe", &[])];
        fake.at = Some((Duration::from_secs(60), Box::new(up)));
        launch(asked, &mut fake).unwrap();
        assert!(fake.colds.is_empty(), "{:?}", asked.kind);
        assert_eq!(fake.deliveries.len(), 1, "it gets the request, or comes up");
        assert!(record::read_records(&fake.records).is_empty(), "the player's");
    }
    // The first start came to nothing, or is another folder's: this one starts it.
    let mut other = a.clone();
    other.prefix = dir.path().join("two");
    for first in [&a, &other] {
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.procs.push(helper(first));
        fake.at = Some((Duration::from_secs(20), Box::new(|f: &mut Fake| f.procs.retain(|p| p.pid != 1))));
        fake.cold_proc = Some(wine_proc(9, &pfx, "C:\\Ubisoft\\upc.exe", &[]));
        launch(&a, &mut fake).unwrap();
        assert_eq!(fake.colds.len(), 1);
        assert_eq!(fake.t >= Duration::from_secs(20), first.prefix == pfx);
    }
}

/// A wrapper has the helper's words among its own, and lasts as long as the helper.
#[test]
fn a_helper_waits_for_no_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let mut a = Args::new(Kind::Open, &pfx, &pfx.join("drive_c/UbisoftConnect.exe"), &Runner::Unknown);
    a.client = "ubisoft".into();
    let me = std::process::id() as i32;
    // (Pids no process has, so that none is this test's own.)
    let (wrap, sh, other_wrap, other) = (i32::MAX - 1, i32::MAX - 2, i32::MAX - 3, i32::MAX - 4);
    let proc = |pid: i32, parent: i32, start: u64, before: &[&str]| {
        let cmdline = sv(before).into_iter().chain(a.to_cli()).collect();
        Proc { pid, parent, start, cmdline, env: vec![] }
    };
    let shell = Proc { pid: sh, parent: wrap, start: 2, cmdline: sv(&["sh", "/x/run"]), env: vec![] };
    let mine = [proc(wrap, 1, 1, &["timeout", "60", "sh", "/x/run"]), shell, proc(me, sh, 5, &["/x/lodestar"])];
    let started = |procs: Vec<Proc>, until: Option<u64>| {
        let mut fake = Fake::new(dir.path().join("log"), dir.path().join("clients"));
        fake.procs = procs;
        fake.cold_proc = Some(wine_proc(9, &pfx, "C:\\Ubisoft\\upc.exe", &[]));
        if let Some(s) = until {
            let end = move |f: &mut Fake| f.procs.retain(|p| p.pid != other && p.pid != other_wrap);
            fake.at = Some((Duration::from_secs(s), Box::new(end)));
        }
        launch(&a, &mut fake).unwrap();
        assert_eq!(fake.colds.len(), 1);
        fake.t
    };
    assert!(started(mine.to_vec(), None) < Duration::from_secs(5), "its own parents");
    // Another one that began later waits for this one: its wrapper, which began earlier, too.
    let later = [proc(other_wrap, 1, 3, &["timeout", "60"]), proc(other, other_wrap, 6, &["/x/lodestar"])];
    assert!(started([&mine[..], &later].concat(), None) < Duration::from_secs(5), "a later one's");
    // One that began earlier is waited for, wrapped or not.
    let first = [proc(other_wrap, 1, 3, &["timeout", "60"]), proc(other, other_wrap, 4, &["/x/lodestar"])];
    let took = started([&mine[..], &first].concat(), Some(20));
    assert!(took >= Duration::from_secs(20) && took < Duration::from_secs(40), "{took:?}");
}

#[test]
fn a_circle_of_parents_ends() {
    let p = |pid, parent| Proc { pid, parent, ..Default::default() };
    let all = [p(1, 3), p(2, 1), p(3, 2), p(4, 3)];
    assert_eq!(procs::ancestors(&all, &all[3]), [3, 2, 1]);
    assert_eq!(procs::ancestors(&all, &all[0]), [3, 2]);
}

#[test]
fn generic_cold_start_or_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("ubi");
    let exe = pfx.join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe");
    let mut a = Args::new(Kind::Generic, &pfx, &exe, &Runner::Unknown);
    a.client = "ubisoft".into();
    a.args = sv(&["uplay://launch/635/0"]);
    // Not running: cold start with the args, recorded.
    let mut fake = Fake::new(dir.path().join("unused.log"), dir.path().join("records"));
    launch(&a, &mut fake).unwrap();
    assert_eq!(fake.colds.len(), 1);
    assert_eq!(fake.colds[0].0, a.args);
    assert!(fake.colds[0].1.is_some());
    assert!(fake.deliveries.is_empty());
    let recs = record::read_records(&fake.records);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].client, "ubisoft");
    assert_eq!(recs[0].main, sv(&["upc.exe", "UbisoftConnect.exe"]));
    // Running (upc.exe in that prefix): through its wineserver, left running if it stays.
    let mut fake = Fake::new(dir.path().join("unused.log"), dir.path().join("records2"));
    fake.procs.push(wine_proc(
        7,
        &pfx,
        "C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\upc.exe",
        &[("WINEFSYNC", "1")],
    ));
    fake.on_deliver = Box::new(|_, _, _| (Delivery::Running, vec![]));
    launch(&a, &mut fake).unwrap();
    assert!(fake.colds.is_empty());
    assert_eq!(fake.deliveries, vec![(a.args.clone(), vec![("WINEFSYNC".to_string(), "1".to_string())], true)]);
    assert!(record::read_records(&fake.records).is_empty());
    // The client in ANOTHER prefix doesn't count.
    let mut fake = Fake::new(dir.path().join("unused.log"), dir.path().join("records3"));
    fake.procs.push(wine_proc(7, &dir.path().join("elsewhere"), "C:\\U\\upc.exe", &[]));
    launch(&a, &mut fake).unwrap();
    assert_eq!(fake.colds.len(), 1);
}

#[test]
fn a_game_started_directly_is_not_a_client_record() {
    let dir = tempfile::tempdir().unwrap();
    let pfx = dir.path().join("hoyo");
    let mut a = Args::new(
        Kind::Generic,
        &pfx,
        &pfx.join("drive_c/Program Files/HoYoPlay/games/GenshinImpact.exe"),
        &Runner::Unknown,
    );
    a.client = "hoyoplay".into();
    a.exe_is_game = true;
    let mut fake = Fake::new(dir.path().join("unused.log"), dir.path().join("records"));
    launch(&a, &mut fake).unwrap();
    assert_eq!(fake.colds, vec![(vec![], None)]);
    assert!(record::read_records(&fake.records).is_empty());
}

// ---------------------------------------------------------------------------------------------
// Started clients: records and closing

const HOME_PFX: &str = "/home/u/Games/battlenet";

fn bnet_record(dir: &Path, tag: &str, pids: Vec<RecordedPid>) -> StartedClient {
    record_as(dir, "battlenet", tag, pids)
}

fn record_as(dir: &Path, client: &str, tag: &str, pids: Vec<RecordedPid>) -> StartedClient {
    let pfx = PathBuf::from(HOME_PFX);
    let mut c = StartedClient {
        kind: "battlenet".into(),
        client: client.into(),
        prefix: pfx.clone(),
        exe: pfx.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe"),
        client_dirs: vec![
            pfx.join("drive_c/Program Files (x86)/Battle.net"),
            pfx.join("drive_c/ProgramData/Battle.net"),
        ],
        runner: "unknown".into(),
        main: sv(&["Battle.net.exe"]),
        pids,
        tag: tag.into(),
        game_tag: None,
        started_at: 1,
        closing: None,
        record: PathBuf::new(),
    };
    c.record = record::write_record(dir, &c).unwrap();
    c
}

/// A client session, the game it launched, and processes that aren't the client's.
fn bnet_session(root: &Path) {
    let pfx = ("WINEPREFIX", HOME_PFX);
    let tag = (TAG_VAR, "T1");
    fake_proc(root, 100, 5, &["umu-run", "C:\\Program Files (x86)\\Battle.net\\Battle.net.exe"], &[pfx, tag]);
    fake_proc(root, 101, 6, &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe"], &[pfx, tag]);
    fake_proc(root, 102, 6, &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe", "--type=renderer"], &[pfx, tag]);
    fake_proc(root, 103, 6, &["C:\\ProgramData\\Battle.net\\Agent\\Agent.9000\\Agent.exe"], &[pfx]);
    fake_proc(root, 104, 6, &["C:\\windows\\system32\\services.exe"], &[pfx, tag]);
    fake_proc(root, 105, 6, &["/opt/proton/files/bin/wineserver"], &[pfx, tag]);
    // The game Battle.net started (same session, carries the tag) — never the client's.
    fake_proc(root, 106, 7, &["C:\\Games\\Overwatch\\Overwatch.exe"], &[pfx, tag]);
    // Battle.net of another prefix, and an unrelated program.
    fake_proc(
        root,
        200,
        6,
        &["C:\\Program Files (x86)\\Battle.net\\Battle.net.exe"],
        &[("WINEPREFIX", "/home/u/Games/other")],
    );
    fake_proc(root, 201, 6, &["/usr/bin/firefox"], &[]);
}

#[test]
fn started_clients_keeps_live_records_and_drops_finished_ones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    let recs = dir.path().join("clients");
    bnet_session(&root);
    let t = ProcTable { root };
    let live = bnet_record(&recs, "T1", vec![]);
    let gone = record_as(&recs, "ea", "T-old", vec![RecordedPid { pid: 101, start: 1 }]); // pid reused
    let got = record::started_clients_in(&recs, &t);
    assert_eq!(got.iter().map(|c| c.tag.as_str()).collect::<Vec<_>>(), vec!["T1"]);
    assert!(live.record.is_file());
    assert!(!gone.record.exists(), "the finished client's record is removed");
    // Recorded pid with the right start time keeps a record alive even without the tag.
    let by_pid = record_as(&dir.path().join("other"), "riot", "", vec![RecordedPid { pid: 103, start: 6 }]);
    assert!(record::is_alive(&by_pid, &t, &t.list()));
}

#[test]
fn client_processes_are_only_the_clients_own_in_its_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    bnet_session(&root);
    let t = ProcTable { root };
    let c = bnet_record(&dir.path().join("clients"), "T1", vec![]);
    let procs = t.list();
    let mut got: Vec<i32> = record::client_processes(&c, &t, &procs).iter().map(|p| p.pid).collect();
    got.sort();
    // The umu-run wrapper (100) shows the client's path as an argument, not as its image.
    assert_eq!(got, vec![101, 102, 103]);
    // Not alive (no tag, no recorded pid running): nothing is the client's.
    let stale = bnet_record(&dir.path().join("clients2"), "T-none", vec![]);
    assert!(record::client_processes(&stale, &t, &procs).is_empty());
}

#[test]
fn games_folder_inside_a_client_folder_is_spared() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    let pfx = "/g/ubi";
    let env = [("WINEPREFIX", pfx), (TAG_VAR, "U")];
    fake_proc(&root, 1, 1, &["C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\upc.exe"], &env);
    fake_proc(
        &root,
        2,
        1,
        &["C:\\Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\games\\Brawlhalla\\Brawlhalla.exe"],
        &env,
    );
    let t = ProcTable { root };
    let mut c = bnet_record(&dir.path().join("clients"), "U", vec![]);
    c.prefix = pfx.into();
    c.client_dirs = vec![PathBuf::from(pfx).join("drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher")];
    let procs = t.list();
    let got: Vec<i32> = record::client_processes(&c, &t, &procs).iter().map(|p| p.pid).collect();
    assert_eq!(got, vec![1]);
}

/// Signals by deleting fixture processes; 102 ignores SIGTERM.
struct FakeSys {
    table: ProcTable,
    polite_closes: HashSet<i32>,
    ignore_term: HashSet<i32>,
    signals: Vec<(i32, i32)>,
    polite_calls: usize,
    slept: Duration,
}

impl CloseSys for FakeSys {
    fn table(&self) -> &ProcTable {
        &self.table
    }
    fn polite(&mut self, _c: &StartedClient) -> Duration {
        self.polite_calls += 1;
        for pid in &self.polite_closes {
            let _ = std::fs::remove_dir_all(self.table.root.join(pid.to_string()));
        }
        Duration::from_secs(15)
    }
    fn signal(&mut self, p: &Proc, sig: i32) {
        self.signals.push((p.pid, sig));
        if sig == libc::SIGKILL || !self.ignore_term.contains(&p.pid) {
            let _ = std::fs::remove_dir_all(self.table.root.join(p.pid.to_string()));
        }
    }
    fn sleep(&mut self, d: Duration) {
        self.slept += d;
    }
}

#[test]
fn close_client_polite_then_term_then_kill_and_never_others() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    bnet_session(&root);
    let c = bnet_record(&dir.path().join("clients"), "T1", vec![RecordedPid { pid: 100, start: 5 }]);
    let mut sys = FakeSys {
        table: ProcTable { root: root.clone() },
        polite_closes: [103].into(),
        ignore_term: [102].into(),
        signals: vec![],
        polite_calls: 0,
        slept: Duration::ZERO,
    };
    let r = record::close_with(&c, &mut sys).unwrap();
    assert_eq!(r.found, 3);
    assert!(!r.closed_politely);
    assert_eq!(sys.polite_calls, 1);
    assert_eq!(r.terminated, vec![101, 102]);
    assert_eq!(r.killed, vec![102]);
    let touched: HashSet<i32> = sys.signals.iter().map(|(p, _)| *p).collect();
    assert_eq!(touched, [101, 102].into());
    for keep in [100, 104, 105, 106, 200, 201] {
        assert!(root.join(keep.to_string()).is_dir(), "{keep} must not be touched");
    }
    assert!(!c.record.exists());
}

/// The record says that the client closes from the polite request on, until it is gone.
#[test]
fn a_client_says_that_it_closes() {
    struct Sys(ProcTable, PathBuf, Vec<bool>);
    impl record::CloseSys for Sys {
        fn table(&self) -> &ProcTable {
            &self.0
        }
        fn polite(&mut self, _: &StartedClient) -> Duration {
            self.2.push(record::is_closing(&self.1, Path::new(HOME_PFX), "battlenet"));
            for pid in [101, 102, 103] {
                let _ = std::fs::remove_dir_all(self.0.root.join(pid.to_string()));
            }
            Duration::ZERO
        }
        fn signal(&mut self, _: &Proc, _: i32) {}
        fn sleep(&mut self, _: Duration) {}
    }
    let dir = tempfile::tempdir().unwrap();
    let (root, records) = (dir.path().join("proc"), dir.path().join("clients"));
    bnet_session(&root);
    let c = bnet_record(&records, "T1", vec![]);
    let closing = |client: &str| record::is_closing(&records, Path::new(HOME_PFX), client);
    assert!(!closing("battlenet"));
    let mut sys = Sys(ProcTable { root }, records.clone(), vec![]);
    record::close_with(&c, &mut sys).unwrap();
    assert_eq!(sys.2, [true]);
    assert!(!closing("battlenet") && !c.record.exists());
    // Left by a Lodestar that ended meanwhile.
    record::write_record(&records, &StartedClient { closing: Some(1000), ..c.clone() }).unwrap();
    assert!(!closing("battlenet"));
}

/// Its next game waits until then, and starts it anew.
#[test]
fn a_launch_waits_for_a_client_that_closes() {
    for (goes, waited) in [(true, 6), (false, CLOSING_TIMEOUT.as_secs())] {
        let EaSetup { _dir, args, mut fake } = ea_setup();
        let closing = StartedClient {
            client: "ea".into(),
            prefix: args.prefix.clone(),
            closing: Some(crate::launch::steam::now_unix()),
            ..Default::default()
        };
        let record = record::write_record(&fake.records, &closing).unwrap();
        fake.procs.push(wine_proc(400, &args.prefix, EA_EXE, &[]));
        fake.at = goes.then(|| {
            let gone: LaterFn = Box::new(move |f| {
                f.procs.clear();
                std::fs::remove_file(&record).unwrap();
            });
            (Duration::from_secs(6), gone)
        });
        wait_closed(&args, &mut fake);
        assert_eq!((fake.t.as_secs(), running(&args, &fake).is_empty()), (waited, goes));
    }
}

/// The EA app quits when asked, but its services stay: they are ended soon after, not only when
/// the app's own time is up. An app that doesn't quit gets all of that.
#[test]
fn what_stays_of_a_client_that_quit_is_ended_soon() {
    for (quits, slept) in [([101, 102].as_slice(), 1..=2), ([].as_slice(), 15..=16)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proc");
        bnet_session(&root);
        let c = bnet_record(&dir.path().join("clients"), "T1", vec![]);
        let mut sys = FakeSys {
            table: ProcTable { root },
            polite_closes: quits.iter().copied().collect(),
            ignore_term: HashSet::new(),
            signals: vec![],
            polite_calls: 0,
            slept: Duration::ZERO,
        };
        let r = record::close_with(&c, &mut sys).unwrap();
        assert_eq!(r.terminated, if quits.is_empty() { vec![101, 102, 103] } else { vec![103] });
        assert!(r.killed.is_empty() && slept.contains(&sys.slept.as_secs()), "{:?}", sys.slept);
    }
}

/// With a stand-in for Wine that notes what it is asked.
#[test]
fn a_client_is_asked_as_at_a_log_off_only_when_nothing_else_runs_there() {
    let dir = tempfile::tempdir().unwrap();
    let (root, said, wine) = (dir.path().join("proc"), dir.path().join("said"), dir.path().join("wine"));
    bnet_session(&root);
    let script = |last: &str| {
        let text = format!("#!/bin/sh\necho \"$*|$WINEPREFIX\" >> '{}'\n{last}\n", said.display());
        crate::test_support::write_exe(&wine, text);
    };
    script("");
    let mut c = bnet_record(&dir.path().join("clients"), "T1", vec![]);
    c.runner = format!("wine:{}", wine.display());
    let t = ProcTable { root: root.clone() };
    // The game still runs: it isn't to be told that the session ends.
    assert!(!record::is_alone(&c, &t, &t.list()));
    record::polite_close(&c, &t);
    std::fs::remove_dir_all(root.join("106")).unwrap();
    assert!(record::is_alone(&c, &t, &t.list()), "Wine's own programs and other prefixes don't count");
    record::polite_close(&c, &t);
    let asked = format!("taskkill /IM Battle.net.exe|{HOME_PFX}\nwineboot --end-session --shutdown|{HOME_PFX}\n");
    assert_eq!(std::fs::read_to_string(&said).unwrap(), asked);
    // A program doesn't answer: Wine would show a window about it after 5 seconds.
    script("exec sleep 30");
    let t0 = Instant::now();
    record::polite_close(&c, &t);
    assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
    // A second store app in the same folder counts as another program.
    let ea = ["C:\\Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EADesktop.exe"];
    fake_proc(&root, 107, 7, &ea, &[("WINEPREFIX", HOME_PFX)]);
    assert!(!record::is_alone(&c, &t, &t.list()));
}

/// The end of the session takes Wine's own services with it, all at once: that is a polite end, nothing is
/// waited for or signalled, and the next launch neither finds a record nor waits for one that closes.
#[test]
fn a_client_that_goes_with_all_of_its_windows_folder() {
    struct Sys(ProcTable, Duration);
    impl record::CloseSys for Sys {
        fn table(&self) -> &ProcTable {
            &self.0
        }
        fn polite(&mut self, c: &StartedClient) -> Duration {
            for p in self.0.list().iter().filter(|p| p.in_prefix(&c.prefix)) {
                std::fs::remove_dir_all(self.0.root.join(p.pid.to_string())).unwrap();
            }
            Duration::from_secs(15)
        }
        fn signal(&mut self, p: &Proc, _: i32) {
            panic!("{} is signalled", p.pid);
        }
        fn sleep(&mut self, d: Duration) {
            self.1 += d;
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let (root, records) = (dir.path().join("proc"), dir.path().join("clients"));
    bnet_session(&root);
    let c = bnet_record(&records, "T1", vec![RecordedPid { pid: 100, start: 5 }]);
    let mut sys = Sys(ProcTable { root }, Duration::ZERO);
    let r = record::close_with(&c, &mut sys).unwrap();
    assert!(r.closed_politely && sys.1.is_zero(), "{r:?}, {:?}", sys.1);
    assert!(!c.record.exists() && !record::is_closing(&records, Path::new(HOME_PFX), "battlenet"));
    assert!(record::started_clients_in(&records, &sys.0).is_empty());
}

#[test]
fn close_client_that_closed_politely_or_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proc");
    bnet_session(&root);
    let c = bnet_record(&dir.path().join("clients"), "T1", vec![]);
    let mut sys = FakeSys {
        table: ProcTable { root: root.clone() },
        polite_closes: [101, 102, 103].into(),
        ignore_term: HashSet::new(),
        signals: vec![],
        polite_calls: 0,
        slept: Duration::ZERO,
    };
    let r = record::close_with(&c, &mut sys).unwrap();
    assert!(r.closed_politely);
    assert!(sys.signals.is_empty());
    assert!(!c.record.exists());
    // A record whose client is gone: nothing is signalled, the record goes.
    let stale = bnet_record(&dir.path().join("clients"), "T-gone", vec![]);
    let r = record::close_with(&stale, &mut sys).unwrap();
    assert_eq!(r.found, 0);
    assert_eq!(sys.polite_calls, 1, "no polite close for a client that isn't there");
    assert!(!stale.record.exists());
}

// ---------------------------------------------------------------------------------------------
// The real cold start's environment

/// Run by [`a_game_the_helper_starts_keeps_the_launchs_tag`] in a test binary of its own whose
/// environment is the helper's during a launch: cold-starts the game itself (`--exe-is-game`).
#[test]
fn cold_start_environment_helper() {
    let Some(dir) = std::env::var_os("LODESTAR_TEST_COLD_START") else { return };
    let dir = PathBuf::from(dir);
    let mut a = Args::new(Kind::Generic, &dir, &dir.join("game.exe"), &Runner::Wine { path: dir.join("wine") });
    a.exe_is_game = true;
    RealOps::new().cold_start(&a, &[], None).unwrap();
}

#[test]
fn a_game_the_helper_starts_keeps_the_launchs_tag() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("env.txt");
    // Stands in for Wine: writes the environment the game would get, whole at once.
    let wine = dir.path().join("wine");
    let script = format!("#!/bin/sh\nenv > \"$0.part\" && mv \"$0.part\" '{}'\n", out.display());
    crate::test_support::write_exe(&wine, script);
    // The test binary's own library: no real Lodestar takes this stand-in for one of its games.
    let tag = format!("123-590-1700000000-{}", crate::launch::track::library_id());
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "client_launch::tests::cold_start_environment_helper", "--test-threads=1"])
        .env("LODESTAR_TEST_COLD_START", dir.path())
        .env("LODESTAR_HOME", dir.path())
        .env(crate::launch::track::TAG_VAR, &tag)
        .env(crate::awake::LAUNCH_VAR, "42")
        .env("APPDIR", "/tmp/.mount_LodestXYZ")
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
    // The script runs on after the helper returned: wait for its file (a backstop, not a bound).
    let t0 = std::time::Instant::now();
    while !out.exists() && t0.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let env = std::fs::read_to_string(&out).unwrap();
    assert!(env.lines().any(|l| l == format!("LODESTAR_GAME_TAG={tag}")), "tag lost:\n{env}");
    assert!(env.lines().any(|l| l == "LODESTAR_LAUNCH_AWAKE_MS=42"), "awake clock lost:\n{env}");
    let names: Vec<&str> = env.lines().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
    for gone in ["APPDIR", "LODESTAR_HOME", "LODESTAR_TEST_COLD_START"] {
        assert!(!names.contains(&gone), "{gone} reached the game:\n{env}");
    }
}
