use super::*;
use crate::client_launch::StartedClient;
use crate::launch::hygiene::{Client, Hygiene, HygieneConfig, LaunchInfo, Msg, Sys};
use std::sync::{Arc, Mutex};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn quiet_start_argv() {
    // Native: `steam -silent steam://rungameid/570`.
    assert_eq!(with_silent("steam", &s(&["steam://rungameid/570"])), Some(s(&["-silent", "steam://rungameid/570"])));
    assert_eq!(
        with_silent("/usr/bin/steam", &s(&["-applaunch", "570", "-novid"])),
        Some(s(&["-silent", "-applaunch", "570", "-novid"]))
    );
    // Flatpak: after `run com.valvesoftware.Steam`.
    assert_eq!(
        with_silent("flatpak", &s(&["run", "com.valvesoftware.Steam", "steam://rungameid/570"])),
        Some(s(&["run", "com.valvesoftware.Steam", "-silent", "steam://rungameid/570"]))
    );
    // Already quiet, or not the Steam client.
    assert_eq!(with_silent("steam", &s(&["-silent", "steam://rungameid/570"])), None);
    assert_eq!(with_silent("xdg-open", &s(&["steam://rungameid/570"])), None);
    assert_eq!(with_silent("flatpak", &s(&["run", "org.other.App", "x"])), None);
    assert_eq!(with_silent("gamemoderun", &s(&["steam", "steam://rungameid/1"])), None);
    assert_eq!(with_silent("/opt/steam-tools/steamcmd", &s(&["+quit"])), None);
}

#[test]
fn quiet_start_of_a_resolved_steam_game() {
    // The real resolver's command for a Steam game takes `-silent` right after the client.
    let host = crate::launch::Host { steam: crate::launch::SteamCmd::Native, home: None, vars: Default::default() };
    let g = crate::model::Game {
        source_id: "570".into(),
        launch: Some(crate::model::LaunchSpec::Steam { appid: 570 }),
        ..crate::model::Game::blank("Dota 2")
    };
    let r = crate::launch::resolve_with(&g, &host).unwrap();
    assert_eq!((r.program.as_str(), r.args.clone()), ("steam", s(&["steam://rungameid/570"])));
    assert_eq!(with_silent(&r.program, &r.args), Some(s(&["-silent", "steam://rungameid/570"])));
    let host = crate::launch::Host { steam: crate::launch::SteamCmd::Flatpak, ..host };
    let r = crate::launch::resolve_with(&g, &host).unwrap();
    assert_eq!(
        with_silent(&r.program, &r.args),
        Some(s(&["run", "com.valvesoftware.Steam", "-silent", "steam://rungameid/570"]))
    );
}

#[test]
fn steams_window_is_opened_the_way_the_game_went() {
    use crate::launch::{Resolved, ResolvedKind, finish};
    use crate::model::LaunchSpec;
    let open = |program: &str, args: &[&str]| {
        let env = vec![("MANGOHUD".to_string(), "1".to_string())];
        let r: Resolved = finish(program.into(), s(args), env, None, ResolvedKind::Steam { appid: 570 }, vec![]);
        let LaunchSpec::Command { program, args, env, .. } = open_main(&r) else { panic!() };
        assert!(env.is_empty(), "the game's own options aren't Steam's");
        format!("{program} {}", args.join(" "))
    };
    assert_eq!(open("/usr/bin/steam", &["-silent", "steam://rungameid/570"]), "/usr/bin/steam steam://open/main");
    assert_eq!(
        open("flatpak", &["run", "com.valvesoftware.Steam", "steam://rungameid/570"]),
        "flatpak run com.valvesoftware.Steam steam://open/main"
    );
    assert_eq!(open("xdg-open", &["steam://rungameid/570"]), "xdg-open steam://open/main");
}

#[test]
fn shutdown_argv_native_and_flatpak() {
    assert_eq!(shutdown_argv(false), ("steam".to_string(), s(&["-shutdown"])));
    assert_eq!(shutdown_argv(true), ("flatpak".to_string(), s(&["run", "com.valvesoftware.Steam", "-shutdown"])));
}

fn p(pid: i32, cmd: &str, tag: Option<&str>) -> Proc {
    Proc {
        pid,
        ppid: 1,
        start: pid as u64 * 10,
        cmdline: cmd.split('|').map(str::to_string).collect(),
        tag: tag.map(str::to_string),
        ..Default::default()
    }
}

const STEAM: &str = "/home/u/.local/share/Steam/steamrt64/steam|-srt-logger-opened|steam://rungameid/570";
const STEAM32: &str = "/home/u/.local/share/Steam/ubuntu12_32/steam|-srt-logger-opened";
const FLATPAK_STEAM: &str = "/home/u/.var/app/com.valvesoftware.Steam/.local/share/Steam/ubuntu12_32/steam";
const WEBHELPER: &str = "./steamwebhelper|-nocrashdialog";
const REAPER: &str = "/home/u/.local/share/Steam/ubuntu12_32/reaper|SteamLaunch|AppId=570|--|/g/dota2";

#[test]
fn steam_processes() {
    assert!(is_steam_main(&s(&["/home/u/.local/share/Steam/steamrt64/steam"])));
    assert!(is_steam_main(&s(&[FLATPAK_STEAM])));
    assert!(is_steam_main(&s(&["/home/u/.steam/debian-installation/steamrt64/steam"])));
    assert!(is_steam_main(&s(&["/home/u/.local/share/Steam/ubuntu12_32/steam"])));
    assert!(!is_steam_main(&s(&["./steamwebhelper"])));
    assert!(!is_steam_main(&s(&["/usr/bin/steam"])), "the launcher script isn't the client");
    assert!(!is_steam_main(&s(&["/home/u/.local/share/Steam/ubuntu12_32/reaper", "SteamLaunch"])));
    let runs = |cmds: &[Vec<String>]| {
        closing::state(cmds.iter().map(|c| (SteamPid::default(), c.as_slice())), None, 0) != State::Gone
    };
    assert!(runs(&[s(&["/usr/bin/bash"]), STEAM32.split('|').map(str::to_string).collect()]));
    assert!(!runs(&[s(&["/usr/bin/steam-runtime-check"])]));
    // Still starting (autostart at login): its scripts count as running, so it is never ours.
    for c in [
        s(&["/bin/sh", "/usr/bin/steam", "-silent"]),
        s(&["/bin/bash", "/usr/lib/steam/steam"]),
        s(&["bash", "/home/u/.local/share/Steam/steam.sh", "-srt-logger-opened"]),
        s(&["bash", "/home/u/.steam/debian-installation/steam.sh"]),
        s(&["/usr/bin/flatpak", "run", "--branch=stable", "com.valvesoftware.Steam"]),
    ] {
        assert!(runs(std::slice::from_ref(&c)), "{c:?}");
    }
    assert!(!runs(&[s(&["/usr/bin/flatpak", "run", "org.example.App"]), s(&["vim", "steam.txt"])]));
    assert_eq!(other_game(&[p(1, STEAM, None), p(2, REAPER, None)]), Some(570));
    assert_eq!(other_game(&[p(1, STEAM, None), p(2, WEBHELPER, None)]), None);
    // Steam's setup step for a game (install scripts) isn't a game running.
    let setup = "/home/u/.local/share/Steam/steamrt64/reaper|SteamLaunch|AppId=4259190|Install=1|--|/g/x";
    assert_eq!(other_game(&[p(1, STEAM, None), p(2, setup, None)]), None);
}

#[test]
fn record_lifecycle_and_whose_steam_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = record_path(dir.path());
    assert_eq!(read_record(&path), None, "nothing recorded: Steam wasn't started by Lodestar");
    // Cold start: the record knows the launch tag and where the cloud log stood.
    let home = dir.path().join("home");
    let logs = home.join(".local/share/Steam/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join(CLOUD_LOG), "0123456789").unwrap();
    std::os::unix::fs::symlink(home.join(".local/share/Steam"), {
        std::fs::create_dir_all(home.join(".steam")).unwrap();
        home.join(".steam/steam")
    })
    .unwrap();
    let mut rec = new_record("steam", "t1", Some(&home), 1000);
    assert!(!rec.flatpak);
    assert_eq!(rec.cloud_offset, 10);
    assert!(rec.logs.as_ref().unwrap().ends_with("logs"));
    assert!(new_record("flatpak", "t1", Some(&home), 1).flatpak);
    assert_eq!(new_record("flatpak", "t1", Some(&home), 1).logs, None, "no Flatpak Steam folder here");
    write_record(&path, &rec).unwrap();
    assert_eq!(read_record(&path).as_ref(), Some(&rec));
    assert!(!std::fs::read_to_string(&path).unwrap().contains("closing"), "only once it was asked to quit");

    // The Steam that runs carries the launch's tag: ours. One without it: the user's.
    assert!(is_ours(&rec, &[p(5, STEAM, Some("t1")), p(6, WEBHELPER, Some("t1"))]));
    assert!(!is_ours(&rec, &[p(5, STEAM, None)]), "a Steam the user opened");
    assert!(!is_ours(&rec, &[p(5, STEAM, Some("t2"))]));
    assert!(!is_ours(&rec, &[p(6, WEBHELPER, Some("t1"))]), "only the client itself counts");
    // Once the game ran, its pids are known too: the tagged client only; a Steam without the tag
    // is the user's (opened while Lodestar started its own) unless it is a Flatpak one.
    assert_eq!(
        claim_pids(&rec, &[p(5, STEAM, Some("t1")), p(7, STEAM, None), p(6, WEBHELPER, Some("t1"))]),
        vec![SteamPid { pid: 5, start: 50 }]
    );
    assert_eq!(claim_pids(&rec, &[p(5, STEAM, None)]), vec![], "native Steam without the tag: not ours");
    let fp = SteamStarted { flatpak: true, ..rec.clone() };
    assert_eq!(claim_pids(&fp, &[p(5, STEAM, Some("t9")), p(7, STEAM, None)]), vec![SteamPid { pid: 7, start: 70 }]);
    rec.pids = claim_pids(&fp, &[p(5, STEAM, None), p(6, WEBHELPER, None)]);
    assert_eq!(rec.pids, vec![SteamPid { pid: 5, start: 50 }]);
    write_record(&path, &rec).unwrap();
    let rec = read_record(&path).unwrap();
    assert!(is_ours(&rec, &[p(5, STEAM, None)]));
    let mut reused = p(5, STEAM, None);
    reused.start = 999;
    assert!(!is_ours(&rec, &[reused]), "a reused pid isn't ours");
    let mut zombie = p(5, STEAM, Some("t1"));
    zombie.zombie = true;
    assert!(!is_ours(&rec, &[zombie]));
    remove_record(&path);
    assert_eq!(read_record(&path), None);
    remove_record(&path); // gone already: fine
    // A broken file counts as no record.
    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(read_record(&path), None);
}

const CLOUD: &str = "\
[2026-11-22 20:42:11] [AppID 2679460] Starting sync (up,AC Exit,)
[2026-11-22 20:42:11] [AppID 2679460] Running AutoCloud on exit. Looking for new and updated files
[2026-11-22 20:42:11] [AppID 2679460] AutoCloud complete
[2026-11-22 20:42:12] [AppID 2679460] Need to upload file SEGA/METAPHOR/save0001.sav
[2026-11-22 20:42:12] [AppID 2679460] Upload batch initiated, ID: 1, ChangeNumber: 6
[2026-11-22 20:42:13] [AppID 241100] Starting sync (up,AC Exit,)
[2026-11-22 20:42:13] [U:1:1] [AppID 2358720] Init cache request complete
";

#[test]
fn cloud_syncs_still_open() {
    let mut pending = cloud_pending(CLOUD);
    pending.sort();
    assert_eq!(pending, vec![241100, 2679460]);
    let more = format!(
        "{CLOUD}[2026-11-22 20:42:13] [AppID 2679460] Upload OK for file save0001.sav\n\
         [2026-11-22 20:42:13] [AppID 2679460] Upload complete, result OK\n\
         [2026-11-22 20:42:13] [AppID 241100] Upload complete in build list\n"
    );
    assert!(cloud_pending(&more).is_empty());
    // A download sync at launch isn't waited for; garbage is ignored.
    let down = "[t] [AppID 5] Starting sync (AC Launch,down,)\n[t] [AppID x] Starting sync (up)\nnoise\n[AppID 7";
    assert!(cloud_pending(down).is_empty());
    // An app that syncs up again after it had completed is open again.
    assert_eq!(cloud_pending(&format!("{more}[t] [AppID 241100] Starting sync (up,AC Exit,)\n")), vec![241100]);
}

#[test]
fn cloud_log_read_since_the_start_and_after_rotation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(CLOUD_LOG), "old line\nnew line\n").unwrap();
    assert_eq!(cloud_text_since(dir.path(), 9), "new line\n");
    assert_eq!(cloud_text_since(dir.path(), 0), "old line\nnew line\n");
    // Rotated (shorter than where it stood): all of it.
    assert_eq!(cloud_text_since(dir.path(), 10_000), "old line\nnew line\n");
    assert_eq!(cloud_text_since(&dir.path().join("none"), 0), "");
    let a = LogSig::read(dir.path());
    assert_eq!(a.0.len(), 2);
    assert_eq!(a.0[0].0, 18);
    assert_eq!(a.0[1], (0, None), "no content log");
}

fn sig(n: u64) -> LogSig {
    LogSig(vec![(n, None), (0, None)])
}

#[test]
fn idle_watch_with_a_fake_clock() {
    let t = SteamTiming {
        poll: Duration::from_secs(1),
        min_wait: Duration::from_secs(3),
        quiet: Duration::from_secs(5),
        max_wait: Duration::from_secs(120),
        after_install: Duration::from_secs(15),
        stuck: Duration::from_secs(600),
        retry: Duration::from_secs(600),
    };
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    // Quiet logs, nothing open: idle once both the minimum wait and the quiet time passed.
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(0), &t, sig(1), &[], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(4), &t, sig(1), &[], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(5), &t, sig(1), &[], Updates::Quiet), Idle::Ready);
    // The logs keep changing (sync running): wait until they've been quiet.
    let mut w = IdleWatch::new(t0);
    for s in 0..10 {
        assert_eq!(w.poll(at(s), &t, sig(s), &[], Updates::Quiet), Idle::Wait, "second {s}");
    }
    assert_eq!(w.poll(at(13), &t, sig(9), &[], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(14), &t, sig(9), &[], Updates::Quiet), Idle::Ready);
    // An upload still open: wait, however quiet; at most two minutes.
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(60), &t, sig(1), &[570], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(119), &t, sig(1), &[570], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(120), &t, sig(1), &[570], Updates::Quiet), Idle::TimedOut);
    // Logs that never stop changing time out too.
    let mut w = IdleWatch::new(t0);
    let mut last = Idle::Wait;
    for s in 0..=120 {
        last = w.poll(at(s), &t, sig(s), &[], Updates::Quiet);
        if last != Idle::Wait {
            assert_eq!(s, 120);
        }
    }
    assert_eq!(last, Idle::TimedOut);
}

#[test]
fn idle_watch_waits_for_an_install_that_moves() {
    let t = SteamTiming::default();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    const MB: u64 = 1 << 20;
    // An hour of installing without a word in the logs: Steam's disk use shows that it moves.
    let mut w = IdleWatch::new(t0);
    for s in 0..3600 {
        assert_eq!(w.poll(at(s), &t, sig(1), &[], Updates::Installs(s * MB)), Idle::Wait, "second {s}");
    }
    // Over: the next one in the queue gets its moment, then the usual rules count again.
    assert_eq!(w.poll(at(3613), &t, sig(1), &[], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(3614), &t, sig(1), &[], Updates::Quiet), Idle::Ready);
    // A cloud sync or a setup step that comes after it gets its two minutes; a download doesn't.
    for (working, end) in [(true, 1120), (false, 1015)] {
        let mut w = IdleWatch::new(t0);
        assert_eq!(w.poll(at(1000), &t, sig(0), &[], Updates::Installs(0)), Idle::Wait);
        for s in 1001..=end {
            // Every third second there is nothing, as between two setup steps.
            if working && s % 3 == 0 {
                w.busy(at(s));
            }
            let pending: &[u32] = if working && s % 3 == 1 { &[570] } else { &[] };
            let want = if s < end { Idle::Wait } else { Idle::TimedOut };
            assert_eq!(w.poll(at(s), &t, sig(s), pending, Updates::Quiet), want, "second {s}");
        }
    }
    // The next one takes a minute to get ready; one that turns out to download isn't waited for.
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(200), &t, sig(1), &[], Updates::Installs(0)), Idle::Wait);
    for s in 201..=264 {
        assert_eq!(w.poll(at(s), &t, sig(1), &[], Updates::Next), Idle::Wait, "second {s}");
    }
    assert_eq!(w.poll(at(265), &t, sig(1), &[], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(279), &t, sig(1), &[], Updates::Quiet), Idle::Ready);
    // One getting ready without an install before it doesn't count, nor one that never gets on.
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(0), &t, sig(1), &[], Updates::Next), Idle::Wait);
    assert_eq!(w.poll(at(5), &t, sig(1), &[], Updates::Next), Idle::Ready);
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(0), &t, sig(1), &[], Updates::Installs(0)), Idle::Wait);
    for s in 1..=613 {
        assert_eq!(w.poll(at(s), &t, sig(1), &[], Updates::Next), Idle::Wait, "second {s}");
    }
    assert_eq!(w.poll(at(614), &t, sig(1), &[], Updates::Next), Idle::Ready);
    // One follows the other: each is waited for.
    let mut w = IdleWatch::new(t0);
    for s in 0..900 {
        let on = s % 30 < 16;
        assert_eq!(
            w.poll(at(s), &t, sig(1), &[], if on { Updates::Installs(s * MB) } else { Updates::Quiet }),
            Idle::Wait,
            "second {s}"
        );
    }
    // The logs alone show it as well (its disk use can't be read).
    let mut w = IdleWatch::new(t0);
    for s in 0..3600 {
        assert_eq!(w.poll(at(s), &t, sig(s / 300), &[], Updates::Installs(0)), Idle::Wait, "second {s}");
    }
    // Neither for ten minutes, but for what an idle Steam writes: given up.
    let mut w = IdleWatch::new(t0);
    for s in 0..600 {
        assert_eq!(w.poll(at(s), &t, sig(1), &[], Updates::Installs(s * 1024)), Idle::Wait, "second {s}");
    }
    assert_eq!(w.poll(at(614), &t, sig(1), &[], Updates::Installs(614 * 1024)), Idle::TimedOut);
    // One that begins late has its own ten minutes.
    let mut w = IdleWatch::new(t0);
    assert_eq!(w.poll(at(0), &t, sig(1), &[], Updates::Installs(0)), Idle::Wait);
    assert_eq!(w.poll(at(1), &t, sig(1), &[570], Updates::Quiet), Idle::Wait);
    assert_eq!(w.poll(at(10), &t, sig(1), &[570], Updates::Installs(0)), Idle::Wait);
    assert_eq!(w.poll(at(609), &t, sig(1), &[570], Updates::Installs(0)), Idle::Wait);
}

// ---------------------------------------------------------------------------------------------
// Launcher hygiene closing Steam (a fake system).

#[derive(Default)]
struct World {
    procs: Vec<Proc>,
    rec: Option<SteamStarted>,
    sig: u64,
    cloud: String,
    /// What Steam read and wrote so far, in bytes.
    disk: u64,
    shutdowns: Vec<bool>,
    iconified: usize,
    signals: usize,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<World>>);

impl Sys for Fake {
    fn procs(&mut self) -> Vec<Proc> {
        self.0.lock().unwrap().procs.clone()
    }
    fn signal(&mut self, _: i32, _: u64, _: i32) {
        self.0.lock().unwrap().signals += 1;
    }
    fn iconify(&mut self, _: &[u32]) -> usize {
        panic!("only Steam here");
    }
    fn steam_windows(&mut self) -> Vec<crate::launch::winhide::SteamWindow> {
        vec![crate::launch::winhide::SteamWindow {
            id: 1,
            kind: windows::Kind::Main,
            title: "Steam".into(),
            minimised: false,
        }]
    }
    fn iconify_steam(&mut self, _: &[u32]) {
        self.0.lock().unwrap().iconified += 1;
    }
    fn show(&mut self, _: &[u32]) -> usize {
        0
    }
    fn started_clients(&mut self) -> Vec<StartedClient> {
        vec![]
    }
    fn close_client(&mut self, _: StartedClient) {
        panic!("no store client here");
    }
    fn steam_record(&mut self) -> Option<SteamStarted> {
        self.0.lock().unwrap().rec.clone()
    }
    fn save_steam_record(&mut self, r: &SteamStarted) {
        self.0.lock().unwrap().rec = Some(r.clone());
    }
    fn remove_steam_record(&mut self) {
        self.0.lock().unwrap().rec = None;
    }
    fn steam_logs(&mut self, _: &SteamStarted) -> (LogSig, String) {
        let w = self.0.lock().unwrap();
        (sig(w.sig), w.cloud.clone())
    }
    fn disk_use(&mut self, pids: &[SteamPid]) -> u64 {
        assert_eq!(pids, [SteamPid { pid: 50, start: 500 }], "the client's main process");
        self.0.lock().unwrap().disk
    }
    fn steam_shutdown(&mut self, flatpak: bool) {
        self.0.lock().unwrap().shutdowns.push(flatpak);
    }
}

fn cfg(close_steam: bool, keep_steam: bool) -> HygieneConfig {
    HygieneConfig { hide_steam: true, close_steam, keep_steam, ..Default::default() }
}

fn steam_hygiene(w: &Fake, c: HygieneConfig) -> Hygiene<Fake> {
    Hygiene::new(w.clone(), c)
        .with_timing(vec![Duration::ZERO], Duration::from_secs(2), Duration::from_secs(3))
        .with_steam_timing(SteamTiming {
            poll: Duration::from_secs(1),
            min_wait: Duration::from_secs(3),
            quiet: Duration::from_secs(5),
            max_wait: Duration::from_secs(120),
            after_install: Duration::from_secs(15),
            stuck: Duration::from_secs(600),
            retry: Duration::from_secs(300),
        })
}

fn hygiene_steam() -> crate::launch::hygiene::SteamLaunch {
    crate::launch::hygiene::SteamLaunch { appid: 570, logs: Default::default(), opened: Default::default() }
}

fn steam_launch(id: crate::model::GameId, tag: &str) -> LaunchInfo {
    LaunchInfo {
        id,
        tag: tag.into(),
        folder: None,
        prefix: None,
        client: Client::Steam,
        heroic_was_running: false,
        steam: Some(hygiene_steam()),
    }
}

/// Lodestar started Steam for launch t1 (it carries the tag); the game runs under the reaper.
fn started_world(w: &Fake) {
    let mut x = w.0.lock().unwrap();
    x.procs = vec![p(50, STEAM, Some("t1")), p(51, WEBHELPER, Some("t1")), p(60, REAPER, Some("t1"))];
    x.rec = Some(SteamStarted { game_tag: "t1".into(), ..Default::default() });
}

fn game_exits(w: &Fake) {
    w.0.lock().unwrap().procs.retain(|p| p.pid != 60);
}

/// Run every job up to `secs` after `t0`, a second at a time.
fn run_until(h: &mut Hygiene<Fake>, t0: Instant, from: u64, secs: u64) {
    for s in from..=secs {
        h.run_due(t0 + Duration::from_secs(s));
    }
}

#[test]
fn steam_lodestar_started_is_closed_once_idle() {
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    h.run_due(t0);
    assert_eq!(w.0.lock().unwrap().iconified, 1, "still minimised");
    assert_eq!(w.0.lock().unwrap().rec.as_ref().unwrap().pids, vec![SteamPid { pid: 50, start: 500 }], "claimed");
    game_exits(&w);
    w.0.lock().unwrap().cloud = "[t] [AppID 570] Starting sync (up,AC Exit,)\n".into();
    h.handle(Msg::Exited(1), t0 + Duration::from_secs(10));
    run_until(&mut h, t0, 10, 40);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "the cloud upload is still open");
    {
        let mut x = w.0.lock().unwrap();
        x.cloud.push_str("[t] [AppID 570] Upload complete, result OK\n");
        x.sig = 2;
    }
    run_until(&mut h, t0, 41, 45);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "the log just changed");
    run_until(&mut h, t0, 46, 47);
    let x = w.0.lock().unwrap();
    assert_eq!(x.shutdowns, vec![false], "steam -shutdown once quiet");
    // The record says that this Steam is closing, for a Play meanwhile (in any Lodestar).
    let rec = x.rec.clone().unwrap();
    assert!(rec.closing.is_some());
    assert_eq!(rec.pids, [SteamPid { pid: 50, start: 500 }]);
    assert_eq!(x.signals, 0, "never a signal");
    drop(x);
    assert!(h.next_due().is_none());
}

#[test]
fn steam_still_syncing_is_asked_to_quit_after_two_minutes() {
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    w.0.lock().unwrap().cloud = "[t] [AppID 570] Starting sync (up,AC Exit,)\n".into();
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 120);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());
    run_until(&mut h, t0, 121, 123);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false]);
}

/// Steam's content log says so.
fn content(logs: &Path, line: &str) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(logs.join(CONTENT_LOG)).unwrap();
    writeln!(f, "[2026-12-27 06:41:00] {line}").unwrap();
}

#[test]
fn steam_installing_an_update_is_closed_after_it() {
    const HOGWARTS: &str = "AppID 990080 App update changed :";
    const NIOH: &str = "AppID 3681010 App update changed :";
    let logs = tempfile::tempdir().unwrap();
    let w = Fake::default();
    started_world(&w);
    w.0.lock().unwrap().rec.as_mut().unwrap().logs = Some(logs.path().into());
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    // Begun before the game ended.
    content(logs.path(), "Client version: 1798075442");
    content(logs.path(), &format!("{HOGWARTS} Running Update,Staging,"));
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    let closed = |w: &Fake| w.0.lock().unwrap().shutdowns.len();
    for s in 0..=1200 {
        w.0.lock().unwrap().disk += 1 << 20;
        h.run_due(t0 + Duration::from_secs(s));
    }
    assert_eq!(closed(&w), 0, "still staging after 20 minutes");
    assert!(w.0.lock().unwrap().rec.as_ref().unwrap().closing.is_none(), "a Play goes to it");
    content(logs.path(), &format!("{HOGWARTS} Running Update,Committing,"));
    run_until(&mut h, t0, 1201, 1500);
    content(logs.path(), &format!("{HOGWARTS} None"));
    run_until(&mut h, t0, 1501, 1505);
    content(logs.path(), &format!("{NIOH} Running Update,Staging,"));
    run_until(&mut h, t0, 1506, 1800);
    assert_eq!(closed(&w), 0, "the next one");
    content(logs.path(), &format!("{NIOH} None"));
    run_until(&mut h, t0, 1801, 1814);
    assert_eq!(closed(&w), 0);
    run_until(&mut h, t0, 1815, 1818);
    assert_eq!(closed(&w), 1);
}

#[test]
fn a_download_or_a_waiting_update_doesnt_keep_steam_open() {
    for phases in ["Running Update,Downloading,Staging,", "Running Update,Stopping,", "None"] {
        let logs = tempfile::tempdir().unwrap();
        let w = Fake::default();
        started_world(&w);
        w.0.lock().unwrap().rec.as_mut().unwrap().logs = Some(logs.path().into());
        let mut h = steam_hygiene(&w, cfg(true, false));
        let t0 = Instant::now();
        h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
        h.handle(Msg::Started(1), t0);
        content(logs.path(), &format!("AppID 990080 App update changed : {phases}"));
        content(logs.path(), "AppID 990080 state changed : Update Required,Fully Installed,Update Queued,");
        game_exits(&w);
        h.handle(Msg::Exited(1), t0);
        run_until(&mut h, t0, 0, 10);
        assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "{phases}");
    }
}

#[test]
fn a_play_during_an_install_keeps_steam() {
    let logs = tempfile::tempdir().unwrap();
    let w = Fake::default();
    started_world(&w);
    w.0.lock().unwrap().rec.as_mut().unwrap().logs = Some(logs.path().into());
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    content(logs.path(), "AppID 990080 App update changed : Running Update,Committing,");
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    h.handle(Msg::Launch(steam_launch(2, "t2")), t0 + Duration::from_secs(200));
    content(logs.path(), "AppID 990080 App update changed : None");
    run_until(&mut h, t0, 200, 400);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "it is game 2's now");
    h.handle(Msg::Started(2), t0 + Duration::from_secs(400));
    h.handle(Msg::Exited(2), t0 + Duration::from_secs(410));
    run_until(&mut h, t0, 410, 430);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "closed after game 2");
}

#[test]
fn flatpak_steam_is_closed_through_flatpak() {
    let w = Fake::default();
    started_world(&w);
    {
        let mut x = w.0.lock().unwrap();
        x.procs[0] = p(50, FLATPAK_STEAM, None); // the tag may not reach into the sandbox
        x.rec.as_mut().unwrap().flatpak = true;
    }
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 20);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![true], "known by its pid from when the game ran");
}

#[test]
fn never_closes_a_steam_the_user_opened() {
    let w = Fake::default();
    started_world(&w);
    w.0.lock().unwrap().rec = None; // Steam was running before the launch: no record
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());

    // A record of an earlier launch (Steam stayed open then): not this launch's, stays open too.
    let w = Fake::default();
    started_world(&w);
    w.0.lock().unwrap().rec.as_mut().unwrap().game_tag = "t0".into();
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());

    // The user quit Steam meanwhile and opened their own: the record is stale, nothing closed.
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    w.0.lock().unwrap().procs = vec![p(90, STEAM, None)];
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    let x = w.0.lock().unwrap();
    assert!(x.shutdowns.is_empty());
    assert_eq!(x.rec, None, "stale record dropped");
}

#[test]
fn never_claims_a_steam_without_the_launch_tag() {
    // Lodestar started Steam, but the Steam that runs when the game does is the user's (it was
    // still starting at login): nothing claimed, nothing closed.
    let w = Fake::default();
    started_world(&w);
    w.0.lock().unwrap().procs[0] = p(50, STEAM, None);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    h.run_due(t0);
    assert!(w.0.lock().unwrap().rec.as_ref().unwrap().pids.is_empty());
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    let x = w.0.lock().unwrap();
    assert!(x.shutdowns.is_empty());
    assert_eq!(x.rec, None, "the record matched no running Steam: dropped");
}

#[test]
fn never_closes_while_another_steam_game_runs() {
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    {
        // Game 1 ends; the user started another game from Steam itself.
        let mut x = w.0.lock().unwrap();
        x.procs.retain(|p| p.pid != 60);
        x.procs.push(p(70, "/s/reaper|SteamLaunch|AppId=440|--|/g/tf2", Some("t1")));
    }
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 200);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());

    // Two Steam games from Lodestar at once: Steam stays for the other, closes after it.
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    h.handle(Msg::Launch(steam_launch(2, "t2")), t0);
    h.handle(Msg::Started(2), t0);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 60);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "game 2 still runs");
    game_exits(&w);
    h.handle(Msg::Exited(2), t0 + Duration::from_secs(60));
    run_until(&mut h, t0, 60, 80);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false]);
}

#[test]
fn a_new_steam_launch_while_waiting_keeps_steam_for_that_game() {
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    w.0.lock().unwrap().sig = 1;
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 3); // waiting now
    h.handle(Msg::Launch(steam_launch(2, "t2")), t0 + Duration::from_secs(3));
    run_until(&mut h, t0, 3, 60);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "taken over by game 2");
    h.handle(Msg::Started(2), t0 + Duration::from_secs(60));
    h.handle(Msg::Exited(2), t0 + Duration::from_secs(70));
    run_until(&mut h, t0, 70, 90);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "closed after game 2");
}

#[test]
fn never_closes_when_kept_for_controllers_or_closing_is_off() {
    for (close, keep) in [(false, false), (true, true), (false, true)] {
        let w = Fake::default();
        started_world(&w);
        let mut h = steam_hygiene(&w, cfg(close, keep));
        let t0 = Instant::now();
        h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
        h.handle(Msg::Started(1), t0);
        h.run_due(t0);
        game_exits(&w);
        h.handle(Msg::Exited(1), t0);
        run_until(&mut h, t0, 0, 200);
        let x = w.0.lock().unwrap();
        assert!(x.shutdowns.is_empty(), "close {close} keep {keep}");
        assert_eq!(x.iconified, 1, "still minimised");
    }
    // Turned off while waiting: stays.
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 3);
    h.handle(Msg::Config(cfg(true, true)), t0 + Duration::from_secs(3));
    run_until(&mut h, t0, 3, 200);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());
}

#[test]
fn a_game_that_never_ran_leaves_steam_alone() {
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    // No Started (sign-in screen, update, cancelled): Steam stays.
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 400);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());
    assert!(h.next_due().is_none(), "nothing left to do");
}

/// The player stopped the wait while Steam (started by Lodestar for it) processed the game's
/// shaders, and tries again a moment later: the same Steam serves the retry (no cold start),
/// and closes after that game as it would have after the first. A retry much later doesn't
/// take it over.
#[test]
fn a_retry_soon_after_a_launch_that_never_started_closes_steam_after_its_game() {
    let w = Fake::default();
    started_world(&w);
    game_exits(&w); // Steam set the game up and processed shaders: the game itself never ran
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Exited(1), at(60));
    run_until(&mut h, t0, 60, 70);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "kept for a retry");
    h.handle(Msg::Launch(steam_launch(1, "t2")), at(70));
    w.0.lock().unwrap().procs.push(p(61, REAPER, Some("t1")));
    h.handle(Msg::Started(1), at(80));
    game_exits(&w);
    w.0.lock().unwrap().procs.retain(|p| p.pid != 61);
    h.handle(Msg::Exited(1), at(200));
    run_until(&mut h, t0, 200, 220);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "closed after the retry's game");

    // A launch long after: Steam is the player's now, it stays.
    let w = Fake::default();
    started_world(&w);
    game_exits(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Exited(1), at(10));
    run_until(&mut h, t0, 10, 320);
    h.handle(Msg::Launch(steam_launch(2, "t2")), at(320));
    h.handle(Msg::Started(2), at(330));
    h.handle(Msg::Exited(2), at(400));
    run_until(&mut h, t0, 400, 600);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "Lodestar didn't start it for this launch");

    // Another Steam game runs while the launch that started Steam never starts: Steam closes
    // after that game.
    let w = Fake::default();
    started_world(&w);
    game_exits(&w); // the first launch's game never ran; the second's runs
    w.0.lock().unwrap().procs.push(p(61, REAPER, Some("t2")));
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Launch(steam_launch(2, "t2")), at(5));
    h.handle(Msg::Started(2), at(10));
    h.handle(Msg::Exited(1), at(60));
    run_until(&mut h, t0, 60, 100);
    assert!(w.0.lock().unwrap().shutdowns.is_empty(), "its game still runs");
    w.0.lock().unwrap().procs.retain(|p| p.pid != 61);
    h.handle(Msg::Exited(2), at(200));
    run_until(&mut h, t0, 200, 240);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "closed after the other game");

    // The same with a Flatpak Steam, whose main process shows no tag.
    let w = Fake::default();
    started_world(&w);
    {
        let mut x = w.0.lock().unwrap();
        x.procs[0] = p(50, FLATPAK_STEAM, None);
        x.rec.as_mut().unwrap().flatpak = true;
    }
    game_exits(&w);
    w.0.lock().unwrap().procs.push(p(61, REAPER, Some("t2")));
    let mut h = steam_hygiene(&w, cfg(true, false));
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Launch(steam_launch(2, "t2")), at(5));
    h.handle(Msg::Started(2), at(10));
    h.handle(Msg::Exited(1), at(60));
    run_until(&mut h, t0, 60, 100);
    w.0.lock().unwrap().procs.retain(|p| p.pid != 61);
    h.handle(Msg::Exited(2), at(200));
    run_until(&mut h, t0, 200, 240);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![true], "Flatpak Steam closed after the other game");
}

/// Steam is working on a game when its own game ends (another game's setup step, shaders in the
/// background): not idle; it is asked to quit once that is over, or after two minutes anyway.
#[test]
fn steam_busy_with_shaders_or_a_setup_step_is_not_idle() {
    let foz = "/home/u/.local/share/Steam/steamrt64/../ubuntu12_64/fossilize_replay|--master-process|/s/steamapps/shadercache/440/fozpipelinesv6/steam_pipeline_cache.foz";
    let setup = "/home/u/.local/share/Steam/steamrt64/reaper|SteamLaunch|AppId=440|Install=1|--|/g/x";
    for busy in [foz, setup] {
        let w = Fake::default();
        started_world(&w);
        let mut h = steam_hygiene(&w, cfg(true, false));
        let t0 = Instant::now();
        h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
        h.handle(Msg::Started(1), t0);
        game_exits(&w);
        w.0.lock().unwrap().procs.push(p(80, busy, None));
        h.handle(Msg::Exited(1), t0);
        run_until(&mut h, t0, 0, 30);
        assert!(w.0.lock().unwrap().shutdowns.is_empty(), "busy: {busy}");
        w.0.lock().unwrap().procs.retain(|p| p.pid != 80);
        run_until(&mut h, t0, 30, 34);
        assert!(w.0.lock().unwrap().shutdowns.is_empty(), "quiet for a while first");
        run_until(&mut h, t0, 35, 40);
        assert_eq!(w.0.lock().unwrap().shutdowns, vec![false], "{busy}");
    }
    // Busy all along: asked to quit after the longest wait anyway.
    let w = Fake::default();
    started_world(&w);
    let mut h = steam_hygiene(&w, cfg(true, false));
    let t0 = Instant::now();
    h.handle(Msg::Launch(steam_launch(1, "t1")), t0);
    h.handle(Msg::Started(1), t0);
    game_exits(&w);
    w.0.lock().unwrap().procs.push(p(80, foz, None));
    h.handle(Msg::Exited(1), t0);
    run_until(&mut h, t0, 0, 120);
    assert!(w.0.lock().unwrap().shutdowns.is_empty());
    run_until(&mut h, t0, 121, 125);
    assert_eq!(w.0.lock().unwrap().shutdowns, vec![false]);
}

#[test]
fn settings_map_to_hygiene() {
    let mut l = crate::config::LaunchersConfig::default();
    assert!(l.hide_steam && !l.close_steam_after && !l.keep_steam_for_controller, "defaults");
    l.set_close_steam(true);
    assert!(HygieneConfig::from_settings(&l).closes_steam());
    l.set_keep_steam(true);
    assert!(!l.close_steam_after, "keeping Steam turns closing off");
    let c = HygieneConfig::from_settings(&l);
    assert!(c.keep_steam && !c.closes_steam());
    l.set_close_steam(true);
    assert!(!l.keep_steam_for_controller, "and the other way round");
    // Closing alone is enough to follow Steam launches.
    let c = HygieneConfig { close_steam: true, ..Default::default() };
    assert!(c.active());
}
