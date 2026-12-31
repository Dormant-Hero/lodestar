//! Set-ups with a stand-in for umu that makes a Windows folder and plays the installer. Its
//! processes are real, so that ending them is tested too; they are found by their folder, which
//! is a temporary one.

use super::*;
use crate::authenticode::tests::NOW;
use crate::stores::installer::tests::{FakeNet, URL, made_up, online};
use crate::test_support::write_exe;
use std::fs;

const T: Times = Times {
    look: Duration::from_millis(20),
    folder: Duration::from_secs(20),
    closed: Duration::from_secs(3),
    helpers: Duration::from_secs(5),
    settle: Duration::from_secs(1),
    end: Duration::from_secs(2),
};

const PREFIX: &str = r#"mkdir -p "$WINEPREFIX/drive_c/windows" "$WINEPREFIX/dosdevices"
ln -sfn / "$WINEPREFIX/dosdevices/z:"; ln -sfn "$WINEPREFIX/../../mine" "$WINEPREFIX/drive_c/Documents"
touch "$WINEPREFIX/system.reg" "$WINEPREFIX/user.reg""#;
/// A program of the folder: `runs <Windows path> <seconds>`.
const RUNS: &str = r#"runs() { bash -c 'exec -a "$0" sleep "$1"' "$@"; }
here="S:${1//\//\\}"; at="$WINEPREFIX/drive_c/Program Files (x86)/Battle.net"
app() { mkdir -p "$at"; touch "$at/Battle.net Launcher.exe" "$at/Battle.net.exe"; }"#;

struct Pc {
    dir: tempfile::TempDir,
    installer: Installer,
    program: Vec<u8>,
}

impl Pc {
    /// `setup`: what the installer does.
    fn new(setup: &str) -> Pc {
        let dir = tempfile::tempdir().unwrap();
        let (program, installer) = made_up();
        fs::create_dir(dir.path().join("mine")).unwrap();
        fs::write(dir.path().join("mine/save"), "mine").unwrap();
        let pc = Pc { dir, installer, program };
        pc.plays(PREFIX, setup);
        pc
    }

    fn plays(&self, prefix: &str, setup: &str) {
        let said = self.at("said").display().to_string();
        let text = format!(
            "#!/bin/bash\necho \"$*|$STORE|$WINEDLLOVERRIDES|$PROTONPATH|${{DISPLAY-none}}\" >> '{said}'\n\
             if [ \"$1\" = createprefix ]; then\n{prefix}\nexit 0; fi\n{RUNS}\n{setup}\n"
        );
        write_exe(&self.at("umu-run"), text);
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn folder(&self) -> PathBuf {
        self.at("Games/Battle.net")
    }

    fn set_up(&self) -> SetUp<'_> {
        SetUp {
            installer: &self.installer,
            folder: self.folder(),
            proton: self.at("GE-Proton"),
            lang: "de_AT.UTF-8".into(),
            again: false,
        }
    }

    fn net(&self) -> Arc<dyn Net> {
        online(FakeNet(vec![(URL, 200, None, self.program.clone())]))
    }

    /// Run it; cancelled at `stop` (at the installer: once it really runs).
    fn run(&self, s: &SetUp, stop: Option<Step>) -> (Result<PathBuf, Ended>, Vec<Step>) {
        let (cancel, mut steps) = (AtomicBool::new(false), vec![]);
        let umu = Some(self.at("umu-run").display().to_string());
        let mut step = |now: Step| {
            if Some(now) == stop && now != Step::Window {
                cancel.store(true, Ordering::Relaxed);
            }
            let s = now;
            if !matches!(s, Step::Installer(n) if n > 0) {
                steps.push(s);
            }
        };
        let over = AtomicBool::new(false);
        let real = SetUp { folder: real(&s.folder), ..self.set_up() };
        let r = std::thread::scope(|t| {
            if stop == Some(Step::Window) {
                t.spawn(|| {
                    while !over.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                        let runs = real.inside(&ProcTable::real().list()).iter().any(|p| is_setup(p));
                        cancel.store(runs, Ordering::Relaxed);
                        std::thread::sleep(T.look);
                    }
                });
            }
            let r = s.run_with(&self.net(), NOW, &cancel, &mut step, umu, T);
            over.store(true, Ordering::Relaxed);
            r
        });
        (r, steps)
    }

    fn said(&self) -> Vec<String> {
        fs::read_to_string(self.at("said")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// Nothing of a set-up is left, neither files nor programs; and nothing else is gone.
    fn untouched(&self) {
        assert!(
            !self.at("Games").exists(),
            "{:?}",
            fs::read_dir(self.at("Games")).unwrap().flatten().collect::<Vec<_>>()
        );
        assert_eq!(fs::read_to_string(self.at("mine/save")).unwrap(), "mine");
        self.quiet();
    }

    fn quiet(&self) {
        let (s, procs) = (self.set_up(), ProcTable::real().list());
        assert!(s.inside(&procs).is_empty(), "{:?}", s.inside(&procs));
    }
}

fn stopped(why: Stop) -> Result<PathBuf, Ended> {
    Err(Ended { why, left: None })
}

#[test]
fn a_store_app_is_set_up_in_a_folder_of_its_own() {
    let pc = Pc::new("runs \"$here\" 0.3; app");
    let (r, steps) = pc.run(&pc.set_up(), None);
    let exe = r.unwrap();
    assert!(exe.starts_with(pc.folder()) && exe.is_file(), "{exe:?}");
    assert_eq!(steps, [Step::Installer(0), Step::Folder, Step::Checking, Step::Window]);
    let said = pc.said();
    let proton = pc.at("GE-Proton").display().to_string();
    assert_eq!(said[0], format!("createprefix|battlenet|winemenubuilder.exe=d|{proton}|none"));
    let setup = pc.folder().join(".lodestar-setup/setup.exe");
    let args = r"--installpath=C:\Program Files (x86)\Battle.net --lang=deDE";
    assert!(said[1].starts_with(&format!("{} {args}|battlenet|", setup.display())), "{said:?}");
    // The installer is gone; the record stays.
    assert!(!pc.folder().join(BUSY).exists());
    let record = Record { store: "battlenet".into(), proton: pc.at("GE-Proton") };
    assert_eq!(Record::of(&pc.folder()), Some(record));
    pc.quiet();
    // It is there now: not a second time over it.
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Taken));
    assert!(exe.is_file());
    assert_eq!(folder_for(&pc.at("Games"), "Battle.net"), pc.at("Games/Battle.net 2"));
}

#[test]
fn it_is_done_when_the_app_is_open_though_its_installer_stays() {
    let pc =
        Pc::new("runs \"$here\" 30 & sleep 0.2; app; runs 'C:\\Program Files (x86)\\Battle.net\\Battle.net.exe' 30");
    let t0 = Instant::now();
    pc.run(&pc.set_up(), None).0.unwrap();
    assert!(t0.elapsed() < Duration::from_secs(15));
    // It goes on: the player signs in.
    let (s, procs) = (pc.set_up(), ProcTable::real().list());
    assert!(!main_procs(&procs, &pc.folder(), &["Battle.net.exe".into()]).is_empty());
    assert!(s.end(T, &|_| true));
    pc.quiet();
}

#[test]
fn a_cancel_leaves_nothing_at_any_step() {
    for step in [Step::Installer(0), Step::Folder, Step::Checking, Step::Window] {
        // Its files are there already, but it isn't done; and one program won't end when asked.
        let pc = Pc::new("trap '' TERM; app; runs \"$here\" 30");
        let (r, steps) = pc.run(&pc.set_up(), Some(step));
        assert_eq!(r, stopped(Stop::CANCELLED), "{step:?}");
        assert_eq!(steps.last(), Some(&step));
        pc.untouched();
    }
}

#[test]
fn a_cancel_stops_a_folder_that_takes_long() {
    let pc = Pc::new("");
    pc.plays("sleep 30", "");
    let t0 = Instant::now();
    assert_eq!(pc.run(&pc.set_up(), Some(Step::Folder)).0, stopped(Stop::CANCELLED));
    assert!(t0.elapsed() < Duration::from_secs(15));
    pc.untouched();
}

#[test]
fn trouble_leaves_nothing_and_says_what_it_was() {
    // The player closed the installer.
    let pc = Pc::new("runs \"$here\" 0.2");
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Closed));
    pc.untouched();
    // Proton makes no folder; Proton isn't there.
    pc.plays("exit 1", "");
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Proton));
    pc.untouched();
    let r = pc.set_up().run_with(&pc.net(), NOW, &AtomicBool::new(false), &mut |_| {}, Some("/none".into()), T);
    assert_eq!(r, stopped(Stop::Proton));
    pc.untouched();
    // No connection.
    let r = pc.set_up().run_with(&online(FakeNet(vec![])), NOW, &AtomicBool::new(false), &mut |_| {}, None, T);
    assert_eq!(r, stopped(Stop::Installer(Trouble::Download)));
    pc.untouched();
}

#[test]
fn an_installer_that_goes_on_in_another_program_is_waited_for() {
    let pc = Pc::new("(runs 'C:\\users\\me\\Temp\\is-1\\setup.tmp' 1; app) & runs \"$here\" 0.1");
    pc.run(&pc.set_up(), None).0.unwrap();
}

#[test]
fn an_installer_changed_after_its_check_never_runs() {
    let pc = Pc::new("app");
    pc.plays(&format!("{PREFIX}\necho x >> \"$WINEPREFIX/.lodestar-setup/setup.exe\""), "app");
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Installer(Trouble::NotTheirs)));
    assert_eq!(pc.said().len(), 1);
    pc.untouched();
}

#[test]
fn a_folder_that_isnt_ours_stays_as_it_is() {
    let pc = Pc::new("app");
    fs::create_dir_all(pc.folder()).unwrap();
    fs::write(pc.folder().join("game"), "mine").unwrap();
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Taken));
    assert_eq!(fs::read_dir(pc.folder()).unwrap().count(), 1);
    // Nor through a link.
    let link = pc.at("Games/Link");
    std::os::unix::fs::symlink(pc.at("mine"), &link).unwrap();
    assert_eq!(pc.run(&SetUp { folder: link, ..pc.set_up() }, None).0, stopped(Stop::Taken));
    assert_eq!(fs::read_dir(pc.at("mine")).unwrap().count(), 1);
    // A folder on the way that was there stays, even empty.
    fs::create_dir(pc.at("Games/more")).unwrap();
    let s = SetUp { folder: pc.at("Games/more/new/Battle.net"), ..pc.set_up() };
    assert_eq!(pc.run(&s, Some(Step::Folder)).0, stopped(Stop::CANCELLED));
    assert!(pc.at("Games/more").is_dir() && !pc.at("Games/more/new").exists());
}

#[test]
fn a_set_up_that_was_cut_off_is_begun_anew() {
    let pc = Pc::new("app");
    fs::create_dir_all(pc.folder().join(BUSY)).unwrap();
    fs::create_dir_all(pc.folder().join("drive_c/half")).unwrap();
    assert_eq!(folder_for(&pc.at("Games"), "Battle.net"), pc.folder());
    pc.run(&pc.set_up(), None).0.unwrap();
    assert!(!pc.folder().join("drive_c/half").exists());
}

/// The app was there, but not all of the rest: the player may have signed in and loaded games.
#[test]
fn an_app_that_is_there_is_never_taken_away() {
    let pc = Pc::new("app; mkdir -p \"$WINEPREFIX/lodestar-store.json/x\"");
    let game = pc.folder().join("drive_c/game");
    // The record can't be written.
    let kept = Err(Ended { why: Stop::Disk, left: Some(pc.folder()) });
    assert_eq!(pc.run(&pc.set_up(), None).0, kept);
    fs::write(&game, "100 GB").unwrap();
    fs::remove_dir_all(pc.folder().join(RECORD)).unwrap();
    // With the app gone meanwhile, it isn't cleared away for a new one either.
    let exe = pc.set_up().app().unwrap();
    let other = pc.folder().join("drive_c/other");
    fs::rename(exe.parent().unwrap(), &other).unwrap();
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Taken));
    assert_eq!(folder_for(&pc.at("Games"), "Battle.net"), pc.at("Games/Battle.net 2"));
    fs::rename(&other, exe.parent().unwrap()).unwrap();
    // A game that runs there goes on.
    let mut open = Command::new("sleep").arg("30").env("WINEPREFIX", pc.folder()).spawn().unwrap();
    assert_eq!(pc.run(&pc.set_up(), None), (Ok(exe), vec![]));
    assert!(open.try_wait().unwrap().is_none());
    open.kill().unwrap();
    open.wait().unwrap();
    assert!(game.is_file() && Record::of(&pc.folder()).is_some());
    assert!(!pc.folder().join(BUSY).exists());
}

/// Lodestar was closed while the installer ran, and the player went on without it.
#[test]
fn an_app_finished_without_lodestar_is_kept_once_it_was_found() {
    let pc = Pc::new("");
    let ctx = crate::scan::desktop::test_support::ctx(&pc.at(""));
    let folder = pc.at("Games/Lodestar/Battle.net");
    let at = folder.join("drive_c/Program Files (x86)/Battle.net");
    for d in [folder.join(BUSY), at.clone()] {
        fs::create_dir_all(d).unwrap();
    }
    for f in ["system.reg", ".lodestar-setup/hold"] {
        fs::write(folder.join(f), "").unwrap();
    }
    assert!(unused(&folder));
    let exe = at.join("Battle.net.exe");
    fs::write(&exe, "").unwrap();
    let hold = fs::File::open(folder.join(BUSY).join(HOLD)).unwrap();
    hold.lock().unwrap();
    assert_eq!(crate::stores::windows_apps(&ctx).len(), 1);
    assert!(!folder.join(BUSY).join(DONE).exists(), "one at work sees it itself");
    drop(hold);
    crate::stores::windows_apps(&ctx);
    fs::remove_file(&exe).unwrap();
    assert!(!unused(&folder));
}

/// Cut off while the installer ran again, and the app is broken: that is what it was run for.
#[test]
fn a_folder_with_a_record_is_never_cleared() {
    let pc = Pc::new("app");
    let exe = pc.run(&pc.set_up(), None).0.unwrap();
    fs::remove_file(&exe).unwrap();
    for left in [AGAIN, BUSY] {
        fs::create_dir(pc.folder().join(left)).unwrap();
        assert_eq!(folder_for(&pc.at("Games"), "Battle.net"), pc.at("Games/Battle.net 2"));
        assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Taken));
    }
    // An unreadable record counts too.
    fs::write(pc.folder().join(RECORD), "").unwrap();
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Taken));
    assert!(pc.folder().join("drive_c/windows").is_dir());
}

#[test]
fn a_linked_way_there_hides_no_program() {
    let pc = Pc::new("runs \"$here\" 30");
    fs::create_dir(pc.at("disk")).unwrap();
    std::os::unix::fs::symlink(pc.at("disk"), pc.at("Link")).unwrap();
    let s = || SetUp { folder: pc.at("Link/new/Battle.net"), ..pc.set_up() };
    assert_eq!(pc.run(&s(), Some(Step::Window)).0, stopped(Stop::CANCELLED));
    assert_eq!(fs::read_dir(pc.at("disk")).unwrap().count(), 0);
    let real = SetUp { folder: pc.at("disk/new/Battle.net"), ..pc.set_up() };
    assert!(real.inside(&ProcTable::real().list()).is_empty());
}

#[test]
fn a_helper_that_stays_holds_nothing_up_for_good() {
    let agent = r"(runs 'C:\ProgramData\Battle.net\Agent\Agent.exe' 60 &)";
    let pc = Pc::new(&format!("{agent}; runs \"$here\" 0.2; app"));
    pc.run(&pc.set_up(), None).0.unwrap();
    assert!(pc.set_up().end(T, &|_| true));
    // The player closed the installer.
    let pc = Pc::new(&format!("{agent}; runs \"$here\" 0.2"));
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::Closed));
    pc.untouched();
}

#[test]
fn set_up_again_takes_nothing_away() {
    let pc = Pc::new("app");
    pc.run(&pc.set_up(), None).0.unwrap();
    let game = pc.folder().join("drive_c/game");
    fs::write(&game, "100 GB").unwrap();
    let again = || SetUp { again: true, proton: pc.at("Newer"), ..pc.set_up() };
    pc.plays("exit 1", "runs \"$here\" 30");
    assert_eq!(pc.run(&again(), Some(Step::Window)).0, stopped(Stop::CANCELLED));
    assert!(game.is_file() && !pc.folder().join(BUSY).exists());
    pc.quiet();
    assert!(!pc.folder().join(AGAIN).exists());
    pc.plays("exit 1", "runs \"$here\" 0.2");
    pc.run(&again(), None).0.unwrap();
    assert!(game.is_file());
    assert_eq!(Record::of(&pc.folder()).unwrap().proton, pc.at("Newer"));
    // Not while it is open, nor in a folder Lodestar didn't set up.
    let mut open = Command::new("sleep").arg("30").env("WINEPREFIX", pc.folder()).spawn().unwrap();
    assert_eq!(pc.run(&again(), None).0, stopped(Stop::InUse));
    open.kill().unwrap();
    open.wait().unwrap();
    fs::remove_file(pc.folder().join(RECORD)).unwrap();
    assert_eq!(pc.run(&again(), None).0, stopped(Stop::Taken));
    assert!(game.is_file());
}

#[test]
fn two_set_ups_of_one_folder_dont_meet() {
    let pc = Pc::new("app");
    fs::create_dir_all(pc.folder().join(BUSY)).unwrap();
    let other = fs::File::create(pc.folder().join(BUSY).join("hold")).unwrap();
    other.lock().unwrap();
    assert_eq!(pc.run(&pc.set_up(), None).0, stopped(Stop::InUse));
    assert!(pc.folder().join(BUSY).join(HOLD).is_file());
}

#[test]
fn only_lodestars_own_store_apps_start_with_more() {
    let pc = Pc::new("app");
    pc.run(&pc.set_up(), None).0.unwrap();
    let get = |v: &[(String, String)], k: &str| v.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
    let own = env_of(&pc.folder(), Some("dxgi=n,b"));
    assert_eq!(get(&own, OVERRIDES).unwrap(), "dxgi=n,b;winemenubuilder.exe=d");
    assert_eq!(get(&own, "STORE").unwrap(), "battlenet");
    assert_eq!(get(&own, "WINE_SIMULATE_WRITECOPY").unwrap(), "1");
    assert!(env_of(&pc.at("mine"), None).is_empty());
    assert_eq!(get(&env("rockstar"), "WINE_SIMULATE_WRITECOPY"), None);
}

#[test]
fn blizzards_name_for_the_language() {
    let all = [("de_AT.UTF-8", "deDE"), ("es_ES", "esES"), ("es_AR.UTF-8", "esMX"), ("pt_PT@euro", "ptPT")];
    let more = [("pt_BR", "ptBR"), ("zh_TW", "zhTW"), ("zh_CN.UTF-8", "zhCN"), ("nl_NL", "enUS"), ("C", "enUS")];
    for (lang, name) in all.into_iter().chain(more).chain([("", "enUS"), ("fr", "frFR")]) {
        assert_eq!(blizzards(lang), name, "{lang}");
    }
}
