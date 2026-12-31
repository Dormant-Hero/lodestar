//! Setting up a store's own app from the windows (`stores::set_up` does the work): the question
//! before it, how far it is, and what went wrong. Nothing here starts by itself.

use super::Listed;
use crate::addgame::{ProtonVersion, proton_versions};
use crate::app::{AppState, Mode, ToastAction};
use crate::model::Source;
use crate::progress::Progress;
use crate::scan::winprefix::{self, Prefix, Runner, tilde};
use crate::store_app::{Plan, StoreAction};
use crate::stores::installer::{self, Installer, Trouble};
use crate::stores::set_up::{self, Ended, Record, SetUp, Step, Stop};
use crate::stores::{Place, StoreApp};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// Valve's Proton in Steam (Proton Experimental).
const PROTON: &str = "steam://install/1493710";

/// Less room than this is said before the click: the app, its Windows folder and a small game.
const SMALL: u64 = 10_000_000_000;

/// What the question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    New,
    /// Its installer once more, in this folder.
    Again(PathBuf),
    /// Another Proton for the app in this folder.
    Proton(PathBuf),
}

/// The question that is open.
struct Ask {
    installer: &'static Installer,
    what: What,
    /// The app gets a folder of its own in here.
    base: PathBuf,
    looking: Option<Receiver<Found>>,
    found: Found,
    /// The Proton picked: its folder.
    proton: Option<PathBuf>,
}

/// What the disk says about it.
#[derive(Default)]
struct Found {
    folder: PathBuf,
    free: Option<u64>,
    /// `Games/Lodestar` on the other drives.
    drives: Vec<PathBuf>,
    protons: Vec<ProtonVersion>,
}

/// One under way.
struct Job {
    store: Source,
    folder: PathBuf,
    again: bool,
    /// Its place was written down before, for something an earlier one left.
    knew: bool,
    cancel: Arc<AtomicBool>,
    at: Arc<Mutex<Step>>,
    end: Receiver<Result<PathBuf, Ended>>,
}

/// One that came to nothing; told in the store's row until it is tried again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
    pub store: Source,
    /// The whole reason, for the player.
    pub why: String,
    /// The store's own page may help: it couldn't be loaded, or isn't theirs.
    pub page: bool,
    /// This is still there.
    pub left: Option<PathBuf>,
    /// … and all in it is from the set-up: it can be removed.
    pub removable: bool,
    what: What,
}

#[derive(Default)]
pub(crate) struct SetUps {
    ask: Option<Ask>,
    jobs: Vec<Job>,
    failed: Vec<Failed>,
    /// Set up in this run of Lodestar: their row says to sign in while they have no games.
    new: Vec<(Source, PathBuf)>,
    /// What was left behind is being removed: the store, and what is left then.
    removing: Vec<(Source, Receiver<Option<PathBuf>>)>,
}

/// The question as the windows show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub title: String,
    pub lines: Vec<String>,
    /// Where it goes, and the room there; the player can change it.
    pub place: Option<(String, String)>,
    pub too_small: Option<String>,
    /// The Proton it runs with, and all there are.
    pub proton: Option<(String, Vec<ProtonVersion>)>,
    /// Said small, at the end.
    pub note: Option<String>,
    pub yes: &'static str,
    /// It can be answered with yes.
    pub can: bool,
    /// The disk is still being looked at.
    pub looking: bool,
    /// No Proton is on this PC.
    pub no_proton: bool,
}

/// Whose store it is, as in "Blizzard's own installer".
pub(crate) fn firm(s: Source) -> &'static str {
    match s {
        Source::BattleNet => "Blizzard",
        Source::Rockstar => "Rockstar",
        Source::Ea => "EA",
        Source::Ubisoft => "Ubisoft",
        s => s.display(),
    }
}

/// The store's page where it offers its app.
pub(crate) fn page_of(s: Source) -> &'static str {
    match s {
        Source::BattleNet => "https://www.blizzard.com/apps/battle.net/desktop",
        Source::Ea => "https://www.ea.com/ea-app",
        Source::Ubisoft => "https://www.ubisoft.com/ubisoft-connect/download",
        _ => "https://socialclub.rockstargames.com/rockstar-games-launcher",
    }
}

/// Whole megabytes, as the stores count them.
fn mb(bytes: u64) -> u64 {
    ((bytes + 500_000) / 1_000_000).max(1)
}

fn gb_free(bytes: u64) -> String {
    format!("{} GB free", bytes / 1_000_000_000)
}

/// Where a store app can go on the drives beside the one with the home folder.
fn other_drives() -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let net = crate::emulation::roots::network_mounts();
    let mut v = vec![];
    for base in crate::emulation::roots::drive_bases() {
        let Ok(dev) = base.metadata().map(|m| m.dev()) else { continue };
        for d in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            let d = d.path();
            // (Not a mere folder in there, and not another PC's.)
            if net.contains(&d) || !d.metadata().is_ok_and(|m| m.is_dir() && m.dev() != dev) {
                continue;
            }
            let to = d.join("Games/Lodestar");
            if to.ancestors().find(|p| p.is_dir()).is_some_and(crate::fsutil::dir_writable) {
                v.push(to);
            }
        }
    }
    v.sort();
    v
}

/// What Proton is, where it can be chosen.
pub(crate) const PROTON_IS: &str = "Proton lets Windows programs run on Linux";
/// "Set up again…"
pub(crate) const AGAIN: &str = "Run its installer once more, in the same folder. Lodestar deletes nothing there.";

/// The app's name, as its row has it.
pub(crate) fn name(store: Source) -> &'static str {
    app(store).name()
}

/// … in a sentence, and at the start of one.
pub(crate) fn said(store: Source) -> (&'static str, &'static str) {
    (app(store).said(), app(store).said_first())
}

fn app(store: Source) -> StoreApp {
    StoreApp { store, place: Place::Linux { program: String::new(), args: vec![] } }
}

/// How far a set-up is.
fn progress(i: &Installer, at: Step, cancelled: bool) -> Progress {
    let (whose, (_, first)) = (firm(i.store), said(i.store));
    let got = || format!("Got the installer ({} MB)", mb(i.about));
    let (says, part, lines) = match at {
        _ if cancelled => ("Cancelling…".to_string(), None, vec![]),
        Step::Installer(n) => {
            let says = format!("Getting the installer: {} of about {} MB", (n + 500_000) / 1_000_000, mb(i.about));
            (says, Some((n as f32 / i.about as f32).min(1.0)), vec![])
        }
        Step::Folder => {
            ("Making its Windows folder. The first time can take some minutes.".to_string(), None, vec![got()])
        }
        Step::Checking => (format!("Checking that the installer is {whose}'s"), None, vec![got()]),
        Step::Window => {
            let checked = format!("Checked that it is {whose}'s");
            (format!("{first}'s installer is open. Follow it there."), None, vec![got(), checked])
        }
    };
    Progress { says, part, lines }
}

/// Why it stopped, for the player.
fn reason(stop: Stop, store: Source, folder: &str, again: bool) -> String {
    let (_, first) = said(store);
    match stop {
        Stop::Installer(t) => t.text(firm(store)),
        Stop::Taken => format!("{folder} is used by something else. Choose another place."),
        Stop::InUse if again => format!("{first} is open. Close it, then try again."),
        Stop::InUse => format!("An installer is still open in {folder}. Close it, then try again."),
        Stop::Disk => format!("{folder} couldn't be written. Is the disk full?"),
        Stop::Proton => "Proton couldn't make the Windows folder. Try again with another Proton.".into(),
        Stop::Closed => "The installer was closed before it was done.".into(),
    }
}

/// The one to start with: a Proton-GE knows what the stores' apps need, whatever Valve's does.
fn best(protons: &[ProtonVersion]) -> Option<&ProtonVersion> {
    protons.iter().find(|p| p.flavor() == "GE").or(protons.first())
}

impl AppState {
    /// Where store apps are set up unless the player chooses another place.
    fn stores_base(&self) -> PathBuf {
        self.paths.home.join("Games/Lodestar")
    }

    fn set_up_running(&self, store: Source) -> bool {
        let s = &self.stores.set_ups;
        s.jobs.iter().any(|j| j.store == store) || s.removing.iter().any(|(r, _)| *r == store)
    }

    /// Lodestar can set up this store's app, and hasn't yet.
    pub(crate) fn can_set_up(&self, store: Source) -> bool {
        installer::of(store).is_some()
            && self.stores.list.as_ref().is_some_and(|l| !l.iter().any(|l| l.app.store == store && l.ours))
            && !self.set_up_running(store)
    }

    /// The player wants the app of `store`: ask first.
    pub(crate) fn ask_set_up(&mut self, store: Source) {
        self.ask(store, What::New);
    }

    /// … its installer to run once more, where Lodestar set it up.
    pub(crate) fn ask_set_up_again(&mut self, l: &Listed) {
        self.ask_about(l, What::Again);
    }

    /// … to run it with another Proton.
    pub(crate) fn ask_store_proton(&mut self, l: &Listed) {
        self.ask_about(l, What::Proton);
    }

    fn ask_about(&mut self, l: &Listed, what: fn(PathBuf) -> What) {
        if let Some(folder) = l.folder().filter(|_| l.ours) {
            self.ask(l.app.store, what(winprefix::compat_root(folder)));
        }
    }

    fn ask(&mut self, store: Source, what: What) {
        let Some(installer) = installer::of(store).filter(|_| !self.set_up_running(store)) else { return };
        let ask =
            Ask { installer, what, base: self.stores_base(), looking: None, found: Found::default(), proton: None };
        self.stores.set_ups.ask = Some(ask);
        self.look_for_set_up();
    }

    /// Look at the disk for the question: the free folder, the room, the Protons.
    pub(crate) fn look_for_set_up(&mut self) {
        let mut sctx = crate::scan::ScanContext::from_config(&self.config);
        sctx.home = self.paths.home.clone();
        let ctx = self.ctx().clone();
        let Some(ask) = &mut self.stores.set_ups.ask else { return };
        let (base, app, what) = (ask.base.clone(), name(ask.installer.store), ask.what.clone());
        let (tx, rx) = channel();
        let look = move || {
            let folder = match &what {
                What::New => set_up::folder_for(&base, app),
                What::Again(f) | What::Proton(f) => f.clone(),
            };
            let free = crate::saves::restore::free_space(&folder);
            let mut protons = proton_versions(&sctx);
            // Its own comes first, so that it is the one picked.
            let own = Record::of(&folder).filter(|_| what != What::New).map(|r| r.proton);
            if let Some(i) = own.and_then(|own| protons.iter().position(|p| p.path == own)) {
                protons[..=i].rotate_right(1);
            } else if let Some(i) = best(&protons).and_then(|b| protons.iter().position(|p| p == b)) {
                protons[..=i].rotate_right(1);
            }
            let _ = tx.send(Found { folder, free, drives: other_drives(), protons });
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("store-set-up-look".into()).spawn(look) {
            Ok(_) => ask.looking = Some(rx),
            Err(e) => log::warn!("couldn't look for a store's set-up: {e}"),
        }
    }

    /// The question that is open, if one is.
    pub(crate) fn set_up_question(&self) -> Option<Question> {
        let ask = self.stores.set_ups.ask.as_ref()?;
        let (store, home) = (ask.installer.store, &self.paths.home);
        let (whose, (app, first)) = (firm(store), said(store));
        let looking = ask.looking.is_some();
        let protons = &ask.found.protons;
        let no_proton = !looking && protons.is_empty();
        let picked = protons.iter().find(|p| Some(&p.path) == ask.proton.as_ref()).or(protons.first());
        let about = mb(ask.installer.about);
        let mut lines = vec![];
        let new = ask.what == What::New;
        if no_proton {
            lines.push(format!(
                "{first} is a Windows app. To run it, this PC needs Proton, which is free in Steam and isn't here yet."
            ));
        } else {
            match &ask.what {
                What::New => {
                    // (A big one brings most of it along.)
                    let rest = if about < 50 { format!(" {first} then loads the rest itself.") } else { String::new() };
                    lines.push(format!(
                        "Lodestar gets {whose}'s own installer (about {about} MB), checks that it is {whose}'s, and \
                         runs it.{rest}"
                    ));
                    lines.push(format!("You sign in in {app}'s own window. Lodestar never sees your password."));
                    let others: Vec<&Listed> =
                        self.stores.list.iter().flatten().filter(|l| l.app.store == store).collect();
                    let by = match others[..] {
                        [one] => one.maker().map(|m| format!("The one from {m} stays as it is, with its games.")),
                        _ => None,
                    };
                    if !others.is_empty() {
                        let stay = by
                            .unwrap_or_else(|| format!("The {} you have stays as it is, with its games.", name(store)));
                        lines.push(format!("{stay} They aren't in the new one."));
                    }
                }
                What::Again(_) => {
                    lines.push(format!(
                        "Lodestar gets {whose}'s own installer (about {about} MB), checks that it is {whose}'s, and \
                         runs it once more in the same folder. Lodestar deletes nothing there."
                    ));
                    if !ask.installer.proven {
                        lines.push("Whether your games and your sign-in stay is up to the installer.".into());
                    }
                }
                What::Proton(_) => lines.push(format!("{first} runs with it from the next time it is opened.")),
            }
        }
        let folder = tilde(&ask.found.folder, home);
        let room = ask.found.free.map(gb_free).unwrap_or_default();
        let ready = !looking && !no_proton;
        Some(Question {
            title: match &ask.what {
                What::New => format!("Set up {app}?"),
                What::Again(_) => format!("Set up {app} again?"),
                What::Proton(_) => format!("Which Proton should run {app}?"),
            },
            lines,
            place: (ready && new).then_some((folder, room)),
            too_small: (ready && new && ask.found.free.is_some_and(|f| f < SMALL))
                .then(|| format!("That is too little for {app} and a small game.")),
            proton: picked.map(|p| (p.name.clone(), protons.clone())),
            note: (ready && !matches!(ask.what, What::Proton(_)) && !ask.installer.proven)
                .then(|| format!("Nobody has set up {app} with Lodestar yet, so it may not work.")),
            yes: if matches!(ask.what, What::Proton(_)) { "Use it" } else { "Set up" },
            can: ready,
            looking,
            no_proton,
        })
    }

    /// The folder in which the app's own one is made; the player picked another.
    pub(crate) fn set_up_into(&mut self, base: PathBuf) {
        if let Some(ask) = &mut self.stores.set_ups.ask {
            ask.base = base;
            self.look_for_set_up();
        }
    }

    /// … and the one it is now, to begin picking at.
    pub(crate) fn set_up_base(&self) -> Option<PathBuf> {
        self.stores.set_ups.ask.as_ref().map(|a| a.base.clone())
    }

    pub(crate) fn set_up_with(&mut self, proton: PathBuf) {
        if let Some(ask) = &mut self.stores.set_ups.ask {
            ask.proton = Some(proton);
        }
    }

    /// The places to choose from where no folder can be picked (controller mode): the usual one and
    /// the other drives, with the room there.
    pub(crate) fn set_up_places(&self) -> Vec<(PathBuf, String)> {
        let chosen = self.set_up_base();
        let mut v = vec![self.stores_base()];
        v.extend(self.stores.set_ups.ask.iter().flat_map(|a| a.found.drives.clone()));
        v.extend(chosen.filter(|c| !v.contains(c)));
        let room = |p: &Path| crate::saves::restore::free_space(p).map(gb_free).unwrap_or_default();
        v.into_iter().map(|p| (p.clone(), room(&p))).collect()
    }

    /// Steam installs Valve's Proton; then the player has Lodestar look again.
    pub(crate) fn get_proton(&mut self) {
        let message = "Opening Steam to install Proton. Then choose Look again.".to_string();
        self.run_store_plan(Plan { action: StoreAction::Steam(PROTON.into()), message });
    }

    /// Yes or no. False: it can't be answered yet.
    pub(crate) fn answer_set_up(&mut self, yes: bool) -> bool {
        if !yes {
            self.stores.set_ups.ask = None;
            return true;
        }
        if !self.set_up_question().is_some_and(|q| q.can) {
            return false;
        }
        let Some(ask) = self.stores.set_ups.ask.take() else { return false };
        let Some(proton) = ask.proton.or_else(|| ask.found.protons.first().map(|p| p.path.clone())) else {
            return false;
        };
        let (app, _) = said(ask.installer.store);
        if self.no_launch {
            self.notify(format!("Skipped (screenshot run): set up {app}"));
            return true;
        }
        if let What::Proton(folder) = &ask.what {
            match set_up::change_proton(folder, &proton) {
                Ok(()) => self.stores.looked = None,
                Err(e) => self.notify_error(format!("Couldn't change the Proton of {app}: {e}")),
            }
            return true;
        }
        self.begin_set_up(ask.installer, ask.what, ask.found.folder, proton);
        true
    }

    fn begin_set_up(&mut self, installer: &'static Installer, what: What, folder: PathBuf, proton: PathBuf) {
        let (store, again) = (installer.store, what != What::New);
        self.stores.set_ups.failed.retain(|f| f.store != store);
        let knew = self.config.scan.extra_prefix_dirs.contains(&folder);
        if !again {
            self.know_folder(&folder, true);
        }
        let (tx, end) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let at = Arc::new(Mutex::new(Step::Installer(0)));
        let (stop, now_at, ctx) = (cancel.clone(), at.clone(), self.ctx().clone());
        let lang =
            ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
        let set_up = SetUp { installer, folder: folder.clone(), proton, lang: lang.unwrap_or_default(), again };
        let work = move || {
            let net: Arc<dyn crate::art::net::Net> = Arc::new(crate::art::net::UreqNet::new());
            let mut step = |s| {
                *now_at.lock() = s;
                ctx.request_repaint_after(Duration::from_millis(100));
            };
            let _ = tx.send(set_up.run(&net, crate::model::now_unix(), &stop, &mut step));
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("store-set-up".into()).spawn(work) {
            Ok(_) => self.stores.set_ups.jobs.push(Job { store, folder, again, knew, cancel, at, end }),
            Err(e) => self.notify_error(format!("Couldn't set up {}: {e}", said(store).0)),
        }
    }

    /// Lodestar looks for store apps in the usual places: a folder somewhere else is written down
    /// (Settings → Libraries lists it), or crossed out again.
    fn know_folder(&mut self, folder: &Path, known: bool) {
        if folder.starts_with(self.stores_base()) {
            return;
        }
        let dirs = &mut self.config.scan.extra_prefix_dirs;
        let before = dirs.len();
        dirs.retain(|d| d != folder);
        if known {
            dirs.push(folder.to_path_buf());
        }
        if dirs.len() != before {
            self.save_config();
        }
    }

    /// How far the set-up of `store` is. None: none is under way.
    pub(crate) fn set_up_progress(&self, store: Source) -> Option<Progress> {
        let s = &self.stores.set_ups;
        if s.removing.iter().any(|(r, _)| *r == store) {
            return Some(Progress { says: "Removing what was left…".into(), ..Default::default() });
        }
        let j = s.jobs.iter().find(|j| j.store == store)?;
        Some(progress(installer::of(store)?, *j.at.lock(), j.cancel.load(Ordering::Relaxed)))
    }

    /// The player stops it. (It takes a moment: what was made goes first.)
    pub(crate) fn cancel_set_up(&mut self, store: Source) {
        for j in self.stores.set_ups.jobs.iter().filter(|j| j.store == store) {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The last set-up of `store` came to nothing.
    pub(crate) fn set_up_failed(&self, store: Source) -> Option<&Failed> {
        self.stores.set_ups.failed.iter().find(|f| f.store == store).filter(|_| !self.set_up_running(store))
    }

    /// The rows of the stores are on the screen: they say why a set-up came to nothing, so its
    /// message isn't needed.
    pub(crate) fn set_up_rows_shown(&mut self) {
        self.toasts.retain(|t| t.action != Some(ToastAction::StoreApps));
    }

    /// Ask again, as before.
    pub(crate) fn try_set_up_again(&mut self, store: Source) {
        if let Some(f) = self.set_up_failed(store) {
            let what = f.what.clone();
            self.ask(store, what);
        }
    }

    /// Remove what a set-up of `store` that came to nothing left behind, if [`Failed::removable`].
    pub(crate) fn remove_left(&mut self, store: Source) {
        let left = self.set_up_failed(store).filter(|f| f.removable).and_then(|f| f.left.clone());
        let (Some(folder), Some(installer)) = (left, installer::of(store)) else { return };
        if self.no_launch {
            return self.notify("Skipped (screenshot run): remove what is left".to_string());
        }
        let (tx, rx) = channel();
        let ctx = self.ctx().clone();
        let set_up = SetUp { installer, folder, proton: PathBuf::new(), lang: String::new(), again: false };
        let work = move || {
            let _ = tx.send(set_up.take_left());
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("store-set-up-left".into()).spawn(work) {
            Ok(_) => self.stores.set_ups.removing.push((store, rx)),
            Err(e) => self.notify_error(format!("Couldn't remove it: {e}")),
        }
    }

    /// `l` was set up a moment ago, and nobody has installed a game in it yet: what comes next.
    pub(crate) fn next_after_set_up(&self, l: &Listed) -> Option<String> {
        let folder = l.folder()?;
        let new = self.stores.set_ups.new.iter().any(|(s, p)| *s == l.app.store && p == folder);
        (new && l.games == 0).then(|| {
            // (It has to fit beside a row's buttons.)
            let next = if l.open {
                "Sign in in its window to install games."
            } else {
                "Open it to sign in and install games."
            };
            next.to_string()
        })
    }

    /// Per frame: what ended meanwhile.
    pub(super) fn poll_set_ups(&mut self) {
        if let Some(ask) = &mut self.stores.set_ups.ask
            && let Some(rx) = &ask.looking
        {
            match rx.try_recv() {
                Ok(found) => (ask.found, ask.looking) = (found, None),
                Err(TryRecvError::Disconnected) => ask.looking = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let lost = Ended { why: Stop::Disk, left: None };
        let mut ended = vec![];
        self.stores.set_ups.jobs.retain(|j| match j.end.try_recv() {
            Err(TryRecvError::Empty) => true,
            r => {
                let r = r.unwrap_or(Err(Ended { left: Some(j.folder.clone()), ..lost.clone() }));
                ended.push((j.store, j.folder.clone(), j.again, j.knew, r));
                false
            }
        });
        for (store, folder, again, knew, r) in ended {
            match r {
                Ok(exe) => self.set_up_done(store, &folder, &exe),
                Err(e) => self.set_up_stopped(store, folder, again, knew, e),
            }
        }
        let mut removed = vec![];
        self.stores.set_ups.removing.retain(|(s, rx)| match rx.try_recv() {
            Err(TryRecvError::Empty) => true,
            r => {
                removed.push((*s, r.ok()));
                false
            }
        });
        for (store, left) in removed {
            self.removed_left(store, left);
        }
    }

    fn removed_left(&mut self, store: Source, left: Option<Option<PathBuf>>) {
        let Some(i) = self.stores.set_ups.failed.iter().position(|f| f.store == store) else { return };
        if left == Some(None) {
            let f = self.stores.set_ups.failed.remove(i);
            if let Some(folder) = f.left {
                self.know_folder(&folder, false);
            }
            self.notify("Removed. Nothing is left of it.");
        } else {
            let at = self.stores.set_ups.failed[i].left.clone().unwrap_or_default();
            let at = tilde(&at, &self.paths.home);
            self.notify_error(format!(
                "{at} couldn't be removed. Is something in it still open, or its drive not connected?"
            ));
        }
    }

    fn set_up_done(&mut self, store: Source, folder: &Path, exe: &Path) {
        let (app, first) = said(store);
        log::info!("{app} is set up in {}", folder.display());
        let path = winprefix::prefix_in(folder).unwrap_or_else(|| folder.to_path_buf());
        self.stores.set_ups.new.push((store, path.clone()));
        self.stores.looked = None;
        self.watch_stores();
        self.notify(format!("{first}'s installer has ended. Sign in in {app}'s own window."));
        // Its window to the front, or the app started, if the installer left that to the player.
        let runner = Record::of(folder).map_or(Runner::Unknown, |r| Runner::Proton { path: r.proton });
        let prefix = Prefix { path, origin: String::new(), runner };
        self.open_quietly(&StoreApp { store, place: Place::Windows { prefix, exe: exe.to_path_buf() } });
    }

    fn set_up_stopped(&mut self, store: Source, folder: PathBuf, again: bool, knew: bool, e: Ended) {
        // (These may have stopped it before it looked at what an earlier one left, or because the
        // drive with it is gone.)
        let unseen = knew && matches!(e.why, Stop::Disk | Stop::InUse | Stop::Taken);
        if !again && e.left.is_none() && !unseen {
            self.know_folder(&folder, false);
        }
        // (An app that was there before may have been put right, or not.)
        self.stores.looked = None;
        if e.why == Stop::CANCELLED && e.left.is_none() {
            let left = if again { "" } else { " Nothing was left behind." };
            return self.notify(format!("Cancelled.{left}"));
        }
        let at = tilde(&folder, &self.paths.home);
        let mut why = reason(e.why, store, &at, again);
        if let Some(l) = &e.left {
            why += &format!(" Something is left in {}.", tilde(l, &self.paths.home));
        } else if !again && e.why == Stop::Closed {
            why += " Nothing was left behind.";
        }
        let page = matches!(e.why, Stop::Installer(Trouble::Download | Trouble::Elsewhere | Trouble::NotTheirs));
        // (Dropped again while the row is there to say it: `set_up_rows_shown`.)
        let more = match self.mode {
            Mode::Controller => " Menu → Store apps shows what you can do.",
            _ => "",
        };
        self.notify_error_with(format!("{}: {why}{more}", name(store)), ToastAction::StoreApps);
        let removable = e.left.as_ref().zip(installer::of(store)).is_some_and(|(left, installer)| {
            SetUp { installer, folder: left.clone(), proton: PathBuf::new(), lang: String::new(), again }.removable()
        });
        let what = if again { What::Again(folder) } else { What::New };
        self.stores.set_ups.failed.push(Failed { store, why, page, left: e.left, removable, what });
    }

    /// Made-up states for pictures: "battlenet=loading,ea=left", or "ask=ubisoft" for the question.
    pub(crate) fn pretend_set_ups(&mut self, all: &str) {
        for (k, v) in all.split(',').filter_map(|p| p.split_once('=')) {
            let store = |key: &str| installer::INSTALLERS.iter().map(|i| i.store).find(|s| s.key() == key);
            match (k, store(v), store(k)) {
                ("ask", Some(s), _) => self.ask_set_up(s),
                (_, _, Some(s)) => self.pretend_set_up(s, v),
                _ => {}
            }
        }
    }

    /// Made-up states for pictures and tests: "loading", "installer", "failed", "left", "done".
    pub(crate) fn pretend_set_up(&mut self, store: Source, what: &str) {
        let Some(installer) = installer::of(store) else { return };
        let folder = self.stores_base().join(name(store));
        let s = &mut self.stores.set_ups;
        let at = match what {
            "loading" => Step::Installer(installer.about * 3 / 5),
            "folder" => Step::Folder,
            "installer" => Step::Window,
            "done" => return s.new.push((store, folder)),
            _ => {
                let left = (what == "left").then(|| folder.clone());
                let why = if left.is_some() { Stop::Closed } else { Stop::Installer(Trouble::Download) };
                self.set_up_stopped(store, folder, false, false, Ended { why, left });
                // (There is no such folder to look into.)
                self.stores.set_ups.failed.iter_mut().for_each(|f| f.removable = f.left.is_some());
                return;
            }
        };
        let (tx, end) = channel();
        // (Never answered: it stays as it is.)
        std::mem::forget(tx);
        let cancel = Default::default();
        s.jobs.push(Job { store, folder, again: false, knew: false, cancel, at: Arc::new(Mutex::new(at)), end });
    }
}

#[cfg(test)]
mod tests;
