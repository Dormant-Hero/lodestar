//! Lodestar's own updates in the app: the daily check, the download, going back to the version
//! an update replaced and the restart, as the UIs see them (`st.update`) and ask for them (the
//! `AppState` methods below). update.rs does the work, on background threads; nothing here
//! blocks the UI thread.
//!
//! Screenshot runs never check (they stay offline). `LODESTAR_FAKE_UPDATE` makes one up for
//! them instead: `<version>[:other|:readonly|:noasset][:downloading|:ready|:failed][:kept=<version>]`
//! (`kept`: an earlier version to go back to, older than this one; going back changes no file).

use crate::app::{AppState, Mode, ToastAction};
use crate::art::net::{self, Net};
use crate::update::{self, CheckErr, CheckRecord, Install, Release};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The first automatic check waits this long after start-up (the library and its artwork come
/// first), and so does removing downloads an earlier run didn't finish.
const STARTUP_DELAY: Duration = Duration::from_secs(8);
/// After a check that couldn't reach GitHub, the next one comes this much sooner than a day.
const OFFLINE_RETRY_SECS: i64 = 3600;

/// Where an update is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Downloading {
        got: u64,
        total: u64,
    },
    /// The new AppImage is in place; this session still runs the old one.
    Ready,
    /// The last download failed (why, for the user).
    Failed(String),
}

/// Who asked for a check: answers differ (only the user's own checks say "up to date" or why it
/// failed, and only they show a version the user chose to skip).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Check {
    Auto,
    /// Settings → General → Check now: the answer is a line under it.
    Settings,
    /// Menu → Check for updates…: the answer is a toast, or "What's new" for a newer version.
    Menu,
}

/// Whether a check by `by` that found `found` tells the user about it.
fn announce(found: &Release, skipped: Option<&str>, by: Check) -> bool {
    by != Check::Auto || skipped != Some(found.version.as_str())
}

enum Msg {
    Checked { by: Check, at: i64, result: Result<Release, CheckErr> },
    Progress(u64, u64),
    Installed,
    InstallFailed(String),
}

pub struct UpdateState {
    pub install: Install,
    /// The newest release when it is newer than this Lodestar.
    pub latest: Option<Release>,
    pub checked_at: Option<i64>,
    pub checking: bool,
    /// What Settings → Check now found ("Lodestar is up to date (…)." / why not).
    pub note: Option<String>,
    pub phase: Phase,
    /// The earlier version kept beside the AppImage, to go back to ([`update::kept`]). Looked up
    /// at start-up, after an update and after going back, never while drawing.
    pub kept: Option<update::Version>,
    /// Going back put this version in place; this session still runs the newer one.
    pub went_back: Option<String>,
    /// A UI asked to show "What's new in …" (the desktop opens its dialog and clears it).
    pub show_notes: bool,
    /// Bumped on every change (the controller's menu refreshes on it).
    pub generation: u64,
    /// Automatic checks may run (a real GUI run that may go online).
    auto: bool,
    /// Made up for a screenshot run (`LODESTAR_FAKE_UPDATE`): nothing is downloaded or run.
    fake: bool,
    /// What a check finds in such a run.
    fake_release: Option<Release>,
    started: Option<Instant>,
    cleaned: bool,
    toasted: bool,
    record: PathBuf,
    net: Arc<dyn Net>,
    cancel: Arc<AtomicBool>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for UpdateState {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        UpdateState {
            install: Install::Other,
            latest: None,
            checked_at: None,
            checking: false,
            note: None,
            phase: Phase::Idle,
            kept: None,
            went_back: None,
            show_notes: false,
            generation: 0,
            auto: false,
            fake: false,
            fake_release: None,
            started: None,
            cleaned: false,
            toasted: false,
            record: PathBuf::new(),
            net: Arc::new(net::UreqNet::new()),
            cancel: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
        }
    }
}

impl UpdateState {
    /// Lodestar can download and install `latest` itself.
    pub fn can_install(&self) -> bool {
        self.install.can_update() && self.latest.as_ref().is_some_and(|r| r.asset.is_some())
    }

    pub fn downloading(&self) -> Option<(u64, u64)> {
        match self.phase {
            Phase::Downloading { got, total } => Some((got, total)),
            _ => None,
        }
    }

    pub fn ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// The version Lodestar can go back to now: one is kept, and no update or earlier go-back
    /// is waiting for a restart.
    pub fn go_back_to(&self) -> Option<&update::Version> {
        let busy = matches!(self.phase, Phase::Downloading { .. } | Phase::Ready) || self.went_back.is_some();
        self.kept.as_ref().filter(|_| self.install.can_update() && !busy)
    }

    /// Looks for the kept version again (after an update or a go-back changed the folder).
    fn find_kept(&mut self) {
        self.kept = self.install.appimage().and_then(update::kept).map(|(_, v)| v);
    }

    /// The release page to open (the newest release's, else the latest one).
    pub fn page(&self) -> String {
        self.latest.as_ref().map_or_else(|| update::RELEASES_PAGE.to_string(), |r| r.page.clone())
    }

    /// The label of the one button that moves an update along (toast, About): "Update" /
    /// "Restart now" / "Details".
    pub fn button_label(&self) -> &'static str {
        if self.ready() {
            "Restart now"
        } else if self.can_install() {
            "Update"
        } else {
            "Details"
        }
    }

    /// "42 %" of a download.
    pub fn percent(&self) -> Option<u32> {
        self.downloading().map(|(g, t)| g.saturating_mul(100).checked_div(t).unwrap_or(0).min(100) as u32)
    }

    /// Why Lodestar doesn't install `latest` itself (None when it does).
    pub fn why_not_installable(&self) -> Option<String> {
        if self.can_install() {
            return None;
        }
        Some(match &self.install {
            Install::AppImage { path, writable: false } => format!(
                "Lodestar can't replace its own file in {} (no permission to write there). Download the new \
                 AppImage from the release page.",
                path.parent().map_or_else(|| path.display().to_string(), |p| p.display().to_string())
            ),
            Install::AppImage { .. } => {
                "This release has no AppImage for this computer yet. It may still be uploading: try again later, \
                 or have a look at the release page."
                    .into()
            }
            Install::Other => "Download the new version from the release page, or update Lodestar the same way you \
                               installed it."
                .into(),
        })
    }

    fn bump(&mut self) {
        self.generation += 1;
    }
}

/// `LODESTAR_FAKE_UPDATE` (screenshot runs): the state it describes, and the version kept.
fn fake_state(spec: &str) -> Option<(Release, Install, Phase, Option<update::Version>)> {
    let mut parts = spec.split(':');
    let version = parts.next().filter(|v| update::Version::parse(v).is_some())?.to_string();
    let mut install =
        Install::AppImage { path: PathBuf::from("/home/you/Applications/Lodestar.AppImage"), writable: true };
    let mut phase = Phase::Idle;
    let mut asset = true;
    let mut kept = None;
    for p in parts {
        if let Some(v) = p.strip_prefix("kept=") {
            kept = update::Version::parse(v).filter(|v| *v < update::current());
            continue;
        }
        match p {
            "other" => install = Install::Other,
            "readonly" => {
                install = Install::AppImage { path: PathBuf::from("/opt/lodestar/Lodestar.AppImage"), writable: false }
            }
            "noasset" => asset = false,
            "downloading" => phase = Phase::Downloading { got: 9_400_000, total: 21_700_000 },
            "ready" => phase = Phase::Ready,
            "failed" => phase = Phase::Failed("The download stopped. Check the connection and try again.".into()),
            _ => {}
        }
    }
    let name = update::asset_name(&version);
    let release = Release {
        tag: format!("v{version}"),
        page: format!("https://github.com/{}/{}/releases/tag/v{version}", update::OWNER, update::REPO),
        notes: "### Library\n- **Faster start-up** with big libraries: the first screen is up in half the time.\n\
                - Fixed covers that sometimes showed the wrong game after a rescan.\n\n### Controller mode\n\
                - The on-screen keyboard remembers where you left it.\n- Smoother scrolling through long lists."
            .into(),
        asset: asset.then(|| update::Asset {
            url: format!("https://github.com/{}/{}/releases/download/v{version}/{name}", update::OWNER, update::REPO),
            name,
            size: 21_700_000,
            sha256: None,
        }),
        version,
    };
    Some((release, install, phase, kept))
}

impl AppState {
    /// At start-up. `real`: the GUI as the user runs it (not a screenshot run).
    pub(crate) fn init_updates(&mut self, real: bool) {
        let record = self.paths.cache_dir.join("update-check.json");
        let skipped = self.config.skipped_update.clone();
        let current = update::current();
        let shown = |r: &Release| r.is_newer_than(&current) && announce(r, skipped.as_deref(), Check::Auto);
        let u = &mut self.update;
        u.record = record;
        if !real {
            let spec = std::env::var("LODESTAR_FAKE_UPDATE").ok();
            if let Some((release, install, phase, kept)) = spec.as_deref().and_then(fake_state) {
                u.latest = Some(release.clone()).filter(shown);
                u.fake_release = Some(release);
                u.install = install;
                u.phase = phase;
                u.kept = kept;
                u.fake = true;
                u.checked_at = Some(crate::model::now_unix());
                self.update_found_toast();
            }
            return;
        }
        u.install = Install::from_env();
        u.auto = !net::local_only();
        let rec = CheckRecord::load(&u.record);
        u.checked_at = rec.checked_at;
        u.latest = rec.latest.filter(shown);
        u.started = Some(Instant::now());
        u.find_kept();
        log::info!("update: running as {:?}, kept version {:?}", u.install, u.kept);
        self.ctx().request_repaint_after(STARTUP_DELAY);
    }

    /// Per frame: answers from the update threads, the automatic check when it is due.
    pub(crate) fn poll_updates(&mut self) {
        while let Ok(msg) = self.update.rx.try_recv() {
            match msg {
                Msg::Checked { by, at, result } => self.update_checked(by, at, result),
                Msg::Progress(got, total) => {
                    if matches!(self.update.phase, Phase::Downloading { .. }) {
                        self.update.phase = Phase::Downloading { got, total };
                        self.update.bump();
                    }
                }
                Msg::Installed => {
                    self.update.phase = Phase::Ready;
                    self.update.find_kept();
                    self.update.bump();
                    let v = self.update.latest.as_ref().map(|r| r.version.clone()).unwrap_or_default();
                    self.push_action_toast(format!("Lodestar {v} is installed. Restart Lodestar to use it."));
                }
                Msg::InstallFailed(e) => {
                    self.update.bump();
                    if e == "Cancelled." {
                        self.update.phase = Phase::Idle;
                    } else {
                        self.update.phase = Phase::Failed(e.clone());
                        self.notify_error(format!("The update didn't install: {e}"));
                    }
                }
            }
        }
        let Some(started) = self.update.started else { return };
        if started.elapsed() < STARTUP_DELAY {
            return;
        }
        if !self.update.cleaned {
            self.update.cleaned = true;
            if let Some(path) = self.update.install.appimage().map(PathBuf::from) {
                // Downloads an earlier run didn't finish can go; the version an update replaced
                // stays, to go back to.
                let _ = std::thread::Builder::new().name("update-clean".into()).spawn(move || {
                    let n = update::clean_downloads(&path);
                    if n > 0 {
                        log::info!("update: removed {n} file(s) an earlier run left");
                    }
                });
            }
        }
        let u = &self.update;
        if !u.auto || u.checking || u.phase != Phase::Idle || !self.config.check_updates {
            return;
        }
        let now = crate::model::now_unix();
        if update::auto_check_wanted(self.config.check_updates, net::local_only(), u.checked_at, now) {
            self.start_update_check(Check::Auto);
        } else if let Some(t) = u.checked_at {
            // Running for days: the next check when it is due.
            let wait = (t + update::CHECK_EVERY_SECS - now).clamp(60, update::CHECK_EVERY_SECS) as u64;
            self.ctx().request_repaint_after(Duration::from_secs(wait));
        }
    }

    /// Settings → General → Check now (also when automatic checks are off).
    pub fn check_updates_now(&mut self) {
        self.start_update_check(Check::Settings);
    }

    /// Menu → Check for updates… (also when automatic checks are off).
    pub fn check_updates_from_menu(&mut self) {
        self.start_update_check(Check::Menu);
    }

    fn start_update_check(&mut self, by: Check) {
        if self.update.checking {
            return;
        }
        if by != Check::Auto {
            self.update.note = None;
        }
        if self.waiting_for_restart(by) {
            return;
        }
        if self.update.fake {
            let result = self.update.fake_release.clone().ok_or(CheckErr::NoRelease);
            self.update_checked(by, crate::model::now_unix(), result);
            return;
        }
        self.update.checking = true;
        self.update.bump();
        let (tx, net, ctx) = (self.update.tx.clone(), self.update.net.clone(), self.ctx().clone());
        let spawned = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            let result = update::fetch_latest(&*net);
            let _ = tx.send(Msg::Checked { by, at: crate::model::now_unix(), result });
            ctx.request_repaint();
        });
        if spawned.is_err() {
            self.update.checking = false;
        }
    }

    /// After going back, a check goes nowhere: nothing installs over the version put back
    /// before the restart (start_update), so a newer version found now couldn't be installed.
    /// A check the user asked for says so; the automatic one waits quietly.
    fn waiting_for_restart(&mut self, by: Check) -> bool {
        let Some(v) = self.update.went_back.as_deref() else { return false };
        let text = format!("Lodestar {v} is back in place. Updates are offered again once you restart Lodestar.");
        match by {
            Check::Settings => self.update.note = Some(text),
            Check::Menu => self.notify(text),
            Check::Auto => {}
        }
        true
    }

    fn update_checked(&mut self, by: Check, at: i64, result: Result<Release, CheckErr>) {
        self.update.checking = false;
        self.update.bump();
        // An answer to a check that was on its way when the user went back.
        if self.waiting_for_restart(by) {
            return;
        }
        let skipped = self.config.skipped_update.clone();
        let u = &mut self.update;
        let current = update::current();
        let mut told = None;
        match result {
            Ok(r) if r.is_newer_than(&current) => {
                log::info!("update: Lodestar {} is available (this is {current})", r.version);
                u.checked_at = Some(at);
                if announce(&r, skipped.as_deref(), by) {
                    u.latest = Some(r);
                    u.show_notes |= by == Check::Menu;
                } else {
                    log::info!("update: {} was skipped", r.version);
                    u.latest = None;
                }
            }
            Ok(r) => {
                log::info!("update: up to date ({current}, newest release {})", r.version);
                u.checked_at = Some(at);
                u.latest = None;
                told = Some((format!("Lodestar is up to date ({current})."), false));
            }
            Err(e) => {
                log::info!("update: no answer ({e:?})");
                // Offline: try again in an hour rather than tomorrow.
                u.checked_at = Some(if matches!(e, CheckErr::Offline(_)) {
                    at - update::CHECK_EVERY_SECS + OFFLINE_RETRY_SECS
                } else {
                    at
                });
                told = Some((e.to_string(), true));
            }
        }
        if !u.fake {
            CheckRecord { checked_at: u.checked_at, latest: u.latest.clone() }.save(&u.record);
        }
        match (by, told) {
            (Check::Settings, Some((text, _))) => self.update.note = Some(text),
            (Check::Menu, Some((text, false))) => self.notify(text),
            (Check::Menu, Some((text, true))) => self.notify_error(text),
            (Check::Auto, _) if self.update.latest.is_some() => self.update_found_toast(),
            _ => {}
        }
    }

    /// The update on show is the version the user chose to skip (found by a check they asked
    /// for).
    pub fn update_skipped(&self) -> bool {
        let skipped = self.config.skipped_update.as_deref();
        self.update.latest.as_ref().is_some_and(|r| skipped == Some(r.version.as_str()))
    }

    /// "Skip this version": automatic checks stay quiet about it from now on.
    pub fn skip_update(&mut self) {
        let Some(r) = self.update.latest.take() else { return };
        log::info!("update: skipping {}", r.version);
        self.config.skipped_update = Some(r.version);
        self.save_config();
        self.update.note = None;
        self.update.bump();
    }

    /// "Lodestar 0.17.1 is available", once a session.
    fn update_found_toast(&mut self) {
        if std::mem::replace(&mut self.update.toasted, true) {
            return;
        }
        let Some(v) = self.update.latest.as_ref().map(|r| r.version.clone()) else { return };
        let text = if self.mode == Mode::Controller {
            format!("Lodestar {v} is available: open the menu → Update Lodestar")
        } else {
            format!("Lodestar {v} is available")
        };
        self.push_action_toast(text);
    }

    fn push_action_toast(&mut self, text: String) {
        self.push_toast_with(text, Some(ToastAction::Update), Duration::from_secs(12));
    }

    /// Download and install `latest` (the AppImage only).
    pub fn start_update(&mut self) {
        let busy = matches!(self.update.phase, Phase::Downloading { .. } | Phase::Ready);
        if !self.update.can_install() || busy || self.update.went_back.is_some() {
            return;
        }
        let (Some(asset), Some(target)) = (
            self.update.latest.as_ref().and_then(|r| r.asset.clone()),
            self.update.install.appimage().map(PathBuf::from),
        ) else {
            return;
        };
        self.update.phase = Phase::Downloading { got: 0, total: asset.size };
        self.update.bump();
        if self.update.fake {
            self.update.phase = Phase::Downloading { got: asset.size * 2 / 5, total: asset.size };
            return;
        }
        self.update.cancel = Arc::new(AtomicBool::new(false));
        let (tx, net, ctx, cancel) =
            (self.update.tx.clone(), self.update.net.clone(), self.ctx().clone(), self.update.cancel.clone());
        let spawned = std::thread::Builder::new().name("update-download".into()).spawn(move || {
            let mut last = Instant::now();
            let r = update::download_and_replace(&*net, &asset, &target, &cancel, &mut |got, total| {
                // A few updates a second are plenty for a progress bar.
                if got == total || last.elapsed() >= Duration::from_millis(150) {
                    last = Instant::now();
                    let _ = tx.send(Msg::Progress(got, total));
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(match r {
                Ok(()) => Msg::Installed,
                Err(e) => Msg::InstallFailed(e),
            });
            ctx.request_repaint();
        });
        if spawned.is_err() {
            self.update.phase = Phase::Failed("Couldn't start the download.".into());
        }
    }

    pub fn cancel_update(&mut self) {
        self.update.cancel.store(true, Ordering::Relaxed);
        if self.update.fake {
            self.update.phase = Phase::Idle;
            self.update.bump();
        }
    }

    /// "Go back to <version>": the version the last update replaced goes back in place of the
    /// AppImage, for the next start ("Restart now").
    pub fn go_back(&mut self) {
        if self.update.go_back_to().is_none() {
            return;
        }
        let Some(target) = self.update.install.appimage().map(PathBuf::from) else { return };
        let result = if self.update.fake {
            // A screenshot run: the made-up kept version, and no file changes.
            self.update.kept.take().ok_or_else(|| "Nothing kept (screenshot run).".to_string())
        } else {
            let r = update::revert(&target);
            self.update.find_kept();
            r
        };
        self.update.bump();
        match result {
            Ok(v) => {
                self.update.went_back = Some(v.to_string());
                self.update.latest = None;
                // "Lodestar … is available" would offer what can't be installed before the restart.
                self.toasts.retain(|t| t.action != Some(ToastAction::Update));
                // The daily check stays quiet about the version just left; a check the user asks
                // for still offers it.
                self.config.skipped_update = Some(update::current().to_string());
                self.save_config();
            }
            Err(e) => self.notify_error(e),
        }
    }

    /// "Restart now": quit, then start the AppImage again in the mode the window is in now
    /// (main.rs), after an update or a go-back put another version in place.
    pub fn restart_after_update(&mut self) {
        if !self.update.ready() && self.update.went_back.is_none() {
            return;
        }
        let Some(path) = self.update.install.appimage().map(PathBuf::from) else { return };
        if self.no_launch {
            self.notify("Restart skipped (screenshot run)");
            return;
        }
        update::request_restart(update::Restart { appimage: path, mode: self.mode, windowed: self.force_windowed });
        self.quit();
    }

    /// A toast's button was clicked.
    pub(crate) fn toast_action(&mut self, a: ToastAction) {
        match a {
            ToastAction::Update => {
                if self.update.ready() {
                    self.restart_after_update();
                } else {
                    self.update.show_notes = true;
                }
            }
            ToastAction::SaveBackups => self.saves.show_page = true,
            ToastAction::StoreApps => self.stores.show_page = true,
        }
        self.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test state that may "go online" through `net`.
    fn state(root: &std::path::Path, net: Arc<dyn Net>) -> AppState {
        let mut st = AppState::for_test(root);
        st.update.record = root.join("update-check.json");
        st.update.net = net;
        st.update.auto = true;
        st.update.started = Some(Instant::now() - STARTUP_DELAY);
        st
    }

    /// Answers every check with `.0` and counts the checks in `.1`.
    struct Answer(Vec<u8>, Arc<parking_lot::Mutex<u32>>);
    impl Net for Answer {
        fn get(&self, _: &str, _: Option<&str>, _: u64) -> Result<net::HttpResponse, String> {
            Err("no".into())
        }
        fn head(&self, _: &str) -> Result<u16, String> {
            Err("no".into())
        }
        fn get_with(&self, _: &str, _: &[(&str, String)], _: u64) -> Result<net::HttpResponse, String> {
            *self.1.lock() += 1;
            Ok(net::HttpResponse { status: 200, body: self.0.clone(), headers: vec![] })
        }
    }

    /// No connection.
    struct Offline;
    impl Net for Offline {
        fn get(&self, _: &str, _: Option<&str>, _: u64) -> Result<net::HttpResponse, String> {
            Err("offline".into())
        }
        fn head(&self, _: &str) -> Result<u16, String> {
            Err("offline".into())
        }
        fn get_with(&self, _: &str, _: &[(&str, String)], _: u64) -> Result<net::HttpResponse, String> {
            Err("offline".into())
        }
    }

    fn newer_release() -> Vec<u8> {
        serde_json::json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/Dormant-Hero/lodestar/releases/tag/v99.0.0",
            "body": "- New",
            "assets": []
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn a_due_check_finds_a_newer_version_toasts_once_and_remembers_it() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Arc::new(parking_lot::Mutex::new(0));
        let mut st = state(dir.path(), Arc::new(Answer(newer_release(), asked.clone())));
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.latest.is_some()));
        assert_eq!(*asked.lock(), 1);
        assert_eq!(st.update.latest.as_ref().unwrap().version, "99.0.0");
        let toasts: Vec<_> = st.toasts.iter().filter(|t| t.action.is_some()).map(|t| t.text.clone()).collect();
        assert_eq!(toasts, ["Lodestar 99.0.0 is available"]);
        assert_eq!(st.update.button_label(), "Details", "not an AppImage: notes and the release page");
        // Checked just now: polling again asks nobody.
        st.poll_until(Duration::from_millis(300), |_| false);
        assert_eq!(*asked.lock(), 1);
        let rec = CheckRecord::load(&dir.path().join("update-check.json"));
        assert_eq!(rec.latest.map(|r| r.version).as_deref(), Some("99.0.0"));
    }

    #[test]
    fn with_check_for_updates_off_nothing_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Arc::new(parking_lot::Mutex::new(0));
        let mut st = state(dir.path(), Arc::new(Answer(newer_release(), asked.clone())));
        st.config.check_updates = false;
        st.poll_until(Duration::from_millis(400), |_| false);
        assert_eq!(*asked.lock(), 0);
        assert!(st.update.latest.is_none());
        // Check now still asks.
        st.check_updates_now();
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.latest.is_some()));
        assert_eq!(*asked.lock(), 1);
    }

    #[test]
    fn without_automatic_checks_nothing_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Arc::new(parking_lot::Mutex::new(0));
        let mut st = state(dir.path(), Arc::new(Answer(newer_release(), asked.clone())));
        st.update.auto = false; // what init_updates leaves for screenshot (local-only) runs
        st.poll_until(Duration::from_millis(400), |_| false);
        assert_eq!(*asked.lock(), 0);
        // A plain test state never even starts the clock.
        let mut st = AppState::for_test(&dir.path().join("b"));
        st.poll_until(Duration::from_millis(200), |_| false);
        assert!(!st.update.checking && st.update.latest.is_none());
    }

    #[test]
    fn an_older_or_equal_release_is_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let body = format!("{{\"tag_name\": \"v{}\"}}", env!("CARGO_PKG_VERSION")).into_bytes();
        let mut st = state(dir.path(), Arc::new(Answer(body, Default::default())));
        st.check_updates_now();
        assert!(st.poll_until(Duration::from_secs(5), |s| !s.update.checking && s.update.note.is_some()));
        assert!(st.update.latest.is_none());
        assert!(st.update.note.as_deref().unwrap().starts_with("Lodestar is up to date"));
        assert!(st.toasts.iter().all(|t| t.action.is_none()));
    }

    fn texts(st: &AppState) -> Vec<String> {
        st.toasts.iter().map(|t| t.text.clone()).collect()
    }

    #[test]
    fn the_menu_check_answers_with_a_toast_or_the_release_notes() {
        let dir = tempfile::tempdir().unwrap();
        let current = env!("CARGO_PKG_VERSION");
        let body = format!("{{\"tag_name\": \"v{current}\"}}").into_bytes();
        let mut st = state(dir.path(), Arc::new(Answer(body, Default::default())));
        st.config.check_updates = false;
        st.check_updates_from_menu();
        assert!(st.poll_until(Duration::from_secs(5), |s| !s.update.checking));
        assert_eq!(texts(&st), [format!("Lodestar is up to date ({current}).")]);
        assert!(st.update.note.is_none(), "the menu's answer is the toast, not Settings' line");

        let mut st = state(&dir.path().join("offline"), Arc::new(Offline));
        st.config.check_updates = false;
        st.check_updates_from_menu();
        assert!(st.poll_until(Duration::from_secs(5), |s| !s.update.checking));
        assert_eq!(texts(&st), ["Couldn't reach GitHub. Try again later."]);
        assert!(st.toasts[0].error);

        let mut st = state(&dir.path().join("newer"), Arc::new(Answer(newer_release(), Default::default())));
        st.config.check_updates = false;
        st.check_updates_from_menu();
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.latest.is_some()));
        assert!(st.update.show_notes, "a newer version opens What's new");
    }

    #[test]
    fn a_skipped_version_is_announced_only_when_the_user_asks() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = state(dir.path(), Arc::new(Answer(newer_release(), Default::default())));
        st.config.skipped_update = Some("99.0.0".into());
        // The automatic check finds it but stays quiet.
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.checked_at.is_some() && !s.update.checking));
        assert!(st.update.latest.is_none());
        assert!(st.toasts.is_empty());
        // A check the user asks for shows it, marked as skipped.
        st.check_updates_now();
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.latest.is_some()));
        assert!(st.update_skipped());
        // A newer one than the skipped version is announced again.
        let r = st.update.latest.clone().unwrap();
        let newer = Release { version: "99.1.0".into(), ..r.clone() };
        assert!(announce(&newer, Some("99.0.0"), Check::Auto));
        assert!(!announce(&r, Some("99.0.0"), Check::Auto));
        assert!(announce(&r, Some("99.0.0"), Check::Menu) && announce(&r, None, Check::Auto));
    }

    #[test]
    fn skip_this_version_is_remembered_in_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = state(dir.path(), Arc::new(Answer(newer_release(), Default::default())));
        assert!(st.poll_until(Duration::from_secs(5), |s| s.update.latest.is_some()));
        assert!(!st.update_skipped());
        let found = st.update.latest.clone().unwrap();
        st.skip_update();
        assert!(st.update.latest.is_none());
        assert_eq!(st.config.skipped_update.as_deref(), Some("99.0.0"));
        // The next start doesn't bring it back from the last check's record either (a newer
        // release in it would come back).
        let record = CheckRecord { checked_at: Some(1), latest: Some(found) };
        for (skipped, shown) in [(Some("99.0.0"), false), (None, true)] {
            let mut again = AppState::for_test(&dir.path().join(format!("again-{shown}")));
            std::fs::create_dir_all(&again.paths.cache_dir).unwrap();
            record.save(&again.paths.cache_dir.join("update-check.json"));
            again.config.skipped_update = skipped.map(str::to_string);
            again.init_updates(true);
            assert_eq!(again.update.latest.is_some(), shown);
        }
        // Old config files (no such key) load with nothing skipped.
        let old: crate::config::Config = toml::from_str("check_updates = true\n").unwrap();
        assert_eq!(old.skipped_update, None);
    }

    /// A test state running from an AppImage in `root`, with `version` kept beside it (and no
    /// connection, should anything try to download).
    fn with_kept(root: &std::path::Path, version: &str) -> (AppState, PathBuf) {
        let mut st = AppState::for_test(root);
        let target = root.join("Lodestar.AppImage");
        let appimage = |fill: u8| {
            let mut b = vec![fill; 4000];
            b[..4].copy_from_slice(b"\x7fELF");
            b[8..11].copy_from_slice(b"AI\x02");
            b
        };
        std::fs::write(&target, appimage(1)).unwrap();
        std::fs::write(update::kept_path(&target, &update::Version::parse(version).unwrap()), appimage(2)).unwrap();
        st.update.install = Install::AppImage { path: target.clone(), writable: true };
        st.update.net = Arc::new(Offline);
        st.update.find_kept();
        (st, target)
    }

    #[test]
    fn going_back_puts_the_kept_version_in_place_and_offers_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, target) = with_kept(dir.path(), "0.1.0");
        assert_eq!(st.update.go_back_to().map(|v| v.to_string()).as_deref(), Some("0.1.0"));
        st.go_back();
        assert_eq!(std::fs::read(&target).unwrap()[11], 2, "the kept version is in place");
        assert_eq!(st.update.went_back.as_deref(), Some("0.1.0"));
        assert_eq!(st.update.kept, None);
        assert_eq!(st.update.go_back_to(), None, "once is enough");
        assert!(st.toasts.iter().all(|t| !t.error));
        // Once, even when an older version is still kept beside it: one step back per restart.
        let older = update::kept_path(&target, &update::Version::parse("0.0.5").unwrap());
        std::fs::write(&older, std::fs::read(&target).unwrap()).unwrap();
        st.update.find_kept();
        assert!(st.update.kept.is_some());
        assert_eq!(st.update.go_back_to(), None);
        st.go_back();
        assert_eq!(st.update.went_back.as_deref(), Some("0.1.0"));
        assert!(older.exists());
        // Restart now starts the AppImage, which is now the version gone back to, in the mode
        // the window is in now.
        st.mode = Mode::Controller;
        st.force_windowed = false;
        st.restart_after_update();
        let restart = update::Restart { appimage: target, mode: Mode::Controller, windowed: false };
        assert_eq!(update::take_restart(), Some(restart));
        assert!(st.quitting());
    }

    #[test]
    fn going_back_takes_the_update_toast_away() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, _) = with_kept(dir.path(), "0.1.0");
        st.update.latest = Some(fake_state("99.0.0").unwrap().0);
        st.update_found_toast();
        st.notify("Something else");
        assert_eq!(texts(&st), ["Lodestar 99.0.0 is available", "Something else"]);
        st.go_back();
        assert_eq!(texts(&st), ["Something else"]);
    }

    #[test]
    fn after_going_back_only_a_check_the_user_asks_for_offers_the_version_left() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, _) = with_kept(dir.path(), "0.1.0");
        st.go_back();
        let left = update::current().to_string();
        assert_eq!(st.config.skipped_update.as_deref(), Some(left.as_str()));
        let saved = crate::config::Config::load(&st.paths);
        assert_eq!(saved.skipped_update.as_deref(), Some(left.as_str()), "kept for the next start");
        // What the version gone back to does when it checks and finds the one left.
        let found = Release { version: left, ..fake_state("99.0.0").unwrap().0 };
        assert!(!announce(&found, saved.skipped_update.as_deref(), Check::Auto));
        assert!(announce(&found, saved.skipped_update.as_deref(), Check::Settings));
        assert!(announce(&found, saved.skipped_update.as_deref(), Check::Menu));
    }

    #[test]
    fn after_going_back_a_check_says_updates_come_after_the_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, _) = with_kept(dir.path(), "0.1.0");
        let asked = Arc::new(parking_lot::Mutex::new(0));
        st.update.net = Arc::new(Answer(newer_release(), asked.clone()));
        st.update.record = dir.path().join("update-check.json");
        st.update.auto = true;
        st.update.started = Some(Instant::now() - STARTUP_DELAY);
        st.go_back();
        let said = "Lodestar 0.1.0 is back in place. Updates are offered again once you restart Lodestar.";
        // Menu → Check for updates… and the controller's row.
        st.check_updates_from_menu();
        assert_eq!(texts(&st), [said]);
        // Settings → Check now.
        st.check_updates_now();
        assert_eq!(st.update.note.as_deref(), Some(said));
        // The automatic check, due by now.
        st.poll_until(Duration::from_millis(300), |_| false);
        assert_eq!(*asked.lock(), 0, "nobody was asked");
        assert!(st.update.latest.is_none() && !st.update.checking);
        assert_eq!(texts(&st), [said]);
    }

    #[test]
    fn a_check_on_its_way_when_going_back_offers_nothing() {
        let said = "Lodestar 0.1.0 is back in place. Updates are offered again once you restart Lodestar.";
        for by in [Check::Auto, Check::Menu, Check::Settings] {
            let dir = tempfile::tempdir().unwrap();
            let (mut st, _) = with_kept(dir.path(), "0.1.0");
            st.update.record = dir.path().join("update-check.json");
            // The check was asked before going back; its answer comes in after it.
            st.update.checking = true;
            st.go_back();
            let found = fake_state("99.0.0").unwrap().0;
            st.update.tx.send(Msg::Checked { by, at: 1, result: Ok(found) }).unwrap();
            st.poll_updates();
            assert!(!st.update.checking);
            assert!(st.update.latest.is_none() && !st.update.show_notes, "{by:?}: an update offered");
            assert!(!dir.path().join("update-check.json").exists(), "{by:?}: the answer was recorded");
            let toasts = texts(&st);
            match by {
                Check::Auto => assert!(toasts.is_empty() && st.update.note.is_none(), "{toasts:?}"),
                Check::Menu => assert_eq!(toasts, [said]),
                Check::Settings => assert_eq!(st.update.note.as_deref(), Some(said)),
            }
        }
    }

    #[test]
    fn no_going_back_while_an_update_is_on_its_way_or_for_other_installs() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, target) = with_kept(dir.path(), "0.1.0");
        for phase in [Phase::Downloading { got: 1, total: 2 }, Phase::Ready] {
            st.update.phase = phase;
            assert_eq!(st.update.go_back_to(), None);
            st.go_back();
            assert_eq!(std::fs::read(&target).unwrap()[11], 1, "the AppImage is untouched");
        }
        st.update.phase = Phase::Idle;
        st.update.install = Install::AppImage { path: target.clone(), writable: false };
        assert_eq!(st.update.go_back_to(), None, "a folder Lodestar may not write to");
        st.update.install = Install::Other;
        assert_eq!(st.update.go_back_to(), None);
        st.go_back();
        assert_eq!(std::fs::read(&target).unwrap()[11], 1);
    }

    #[test]
    fn after_going_back_nothing_updates_over_the_version_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, target) = with_kept(dir.path(), "0.1.0");
        st.go_back();
        st.update.latest = Some(fake_state("99.0.0").unwrap().0);
        st.start_update();
        assert_eq!(st.update.phase, Phase::Idle, "no download over the version put back");
        assert_eq!(std::fs::read(&target).unwrap()[11], 2);
    }

    #[test]
    fn an_update_looks_for_the_kept_version_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, target) = with_kept(dir.path(), "0.1.0");
        assert!(st.update.kept.is_some());
        // The update replaced the kept version with this one (which is not older than itself).
        std::fs::remove_file(update::kept_path(&target, &update::Version::parse("0.1.0").unwrap())).unwrap();
        std::fs::write(update::kept_path(&target, &update::current()), b"").unwrap();
        st.update.phase = Phase::Downloading { got: 0, total: 1 };
        st.update.tx.send(Msg::Installed).unwrap();
        st.poll_updates();
        assert!(st.update.ready());
        assert_eq!(st.update.kept, None);
    }

    #[test]
    fn the_fake_update_describes_each_state() {
        let (r, i, p, kept) = fake_state("0.18.0:downloading").unwrap();
        assert_eq!(r.version, "0.18.0");
        assert!(i.can_update() && r.asset.is_some());
        assert!(matches!(p, Phase::Downloading { .. }));
        assert_eq!(kept, None);
        let (_, i, p, _) = fake_state("0.18.0:other:ready").unwrap();
        assert_eq!((i, p), (Install::Other, Phase::Ready));
        assert!(fake_state("soon").is_none());
        // A version to go back to: only one older than this Lodestar, like a real kept file.
        let kept = |spec: &str| fake_state(spec).unwrap().3.map(|v| v.to_string());
        assert_eq!(kept("0.18.0:kept=0.1.0").as_deref(), Some("0.1.0"));
        assert_eq!(kept("0.18.0:kept=99.0.0"), None);
        assert_eq!(kept(&format!("0.18.0:kept={}", update::current())), None);
        assert_eq!(kept("0.18.0:kept=soon"), None);
    }

    #[test]
    fn going_back_in_a_screenshot_run_changes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let (mut st, target) = with_kept(dir.path(), "0.1.0");
        let (_, _, _, kept) = fake_state("0.18.0:kept=0.1.0").unwrap();
        st.update.fake = true;
        st.update.kept = kept;
        let before = std::fs::read(&target).unwrap();
        st.go_back();
        assert_eq!(st.update.went_back.as_deref(), Some("0.1.0"));
        assert_eq!(st.update.go_back_to(), None);
        assert_eq!(std::fs::read(&target).unwrap(), before, "the AppImage is untouched");
        assert!(update::kept(&target).is_some(), "and so is the kept file");
    }
}
