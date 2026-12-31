//! The AppState side of the store apps (`stores.rs`): the list the windows show, opening one of
//! them, and noticing games: after each scan the Windows store apps are watched, and a game
//! installed or removed in one is picked up by a scan of the libraries on this computer. Never
//! while a game runs: then once it ends.

use crate::app::AppState;
use crate::client_launch::procs::ProcTable;
use crate::library::Library;
use crate::model::{Game, GameId, LaunchSpec, Source};
use crate::progress::Progress;
use crate::scan::winprefix::Runner;
use crate::store_app::{Plan, StoreAction};
use crate::stores::download::{Download, State};
use crate::stores::watch::{News, Watch};
use crate::stores::{self, Place, StoreApp};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

pub(crate) mod set_up;

/// While a window shows the store apps they are looked up again after this long: which are open.
pub(crate) const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// The line where the store apps are listed, beside the word Experimental. Finding and starting
/// these stores' games isn't new, so it names what is.
pub(crate) const EXPERIMENTAL_NOTE: &str = "Setting them up and opening them here, and new games appearing by themselves, \
     is new and not fully tested yet. Some store apps or games may not work cleanly.";

/// The download of a game, for its page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GameDownload {
    pub progress: Progress,
    /// None: not known yet.
    pub state: Option<State>,
}

/// What the tag beside it says.
pub(crate) const DOWNLOAD_NOTE: &str = "Lodestar reads this from the store app's own files. It is new and not fully \
     tested yet: when in doubt, the store app is right.";

/// A store app as the windows show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub app: StoreApp,
    /// What tells it from another one of its store ("Lutris").
    pub which: Option<String>,
    /// Where a Windows app is, and who made its folder.
    pub place: Option<String>,
    /// Runs right now (known of Windows apps only).
    pub open: bool,
    /// Its games in the library, installed (counted for Windows apps only).
    pub games: usize,
    /// Lodestar set it up: its folder has the note that says so.
    pub ours: bool,
}

impl Listed {
    /// "Battle.net", or "Battle.net (from Lutris)" when that store is here more than once.
    pub fn name(&self) -> String {
        self.with_which(self.app.name())
    }

    /// … in a sentence: "the EA app (from Lutris)".
    pub(crate) fn said(&self) -> String {
        self.with_which(self.app.said())
    }

    /// … at its start: "The EA app (from Lutris)".
    fn said_first(&self) -> String {
        self.with_which(self.app.said_first())
    }

    fn with_which(&self, name: &str) -> String {
        match &self.which {
            Some(w) => format!("{name} ({w})"),
            None => name.to_string(),
        }
    }

    pub fn is_windows(&self) -> bool {
        matches!(self.app.place, Place::Windows { .. })
    }

    /// Who made its folder, if that is known.
    pub fn maker(&self) -> Option<&str> {
        match &self.app.place {
            Place::Windows { prefix, .. } => stores::maker(&prefix.origin),
            Place::Linux { .. } => None,
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        match &self.app.place {
            Place::Windows { prefix, .. } => Some(&prefix.path),
            Place::Linux { .. } => None,
        }
    }

    /// Why it didn't come up, and what to do. `ended`: it had started.
    fn why_not(&self, ended: bool) -> String {
        let (name, first) = (self.said(), self.said_first());
        let Place::Windows { prefix, .. } = &self.app.place else { return format!("Couldn't open {name}") };
        // Lodestar's own are put right here, others where they were set up.
        let maker = stores::maker(&prefix.origin).filter(|_| !self.ours);
        let runs_with = match &prefix.runner {
            Runner::Proton { path } => Some(path),
            Runner::Wine { path } => Some(path),
            Runner::Unknown => None,
        };
        if let Some(gone) = runs_with.filter(|p| !p.exists()) {
            let gone = match &prefix.runner {
                Runner::Proton { path } => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                _ => crate::scan::winprefix::tilde(gone, Path::new("")),
            };
            let next = match maker {
                Some(m) => format!(" Choose another one in {m}."),
                None if self.ours => " Choose another one with \"Choose Proton…\".".to_string(),
                None => String::new(),
            };
            return format!("{first} can't start: {gone}, which it runs with, isn't on this PC any more.{next}");
        }
        if !ended {
            return format!("Couldn't open {name}. If it is open already, close it and try again.");
        }
        let next = match maker {
            Some(m) => format!("Open it from {m} to see why."),
            None if self.ours => {
                "Try again. If it happens every time, choose \"Set up again…\": Lodestar deletes nothing there."
                    .to_string()
            }
            None => "Try again. If it happens every time, its Proton or Wine may not work with it.".to_string(),
        };
        format!("{first} closed again before its window came up. {next}")
    }
}

/// Whose games a store has, for somebody who looks for a game and doesn't know the store.
pub fn known_for(s: Source) -> &'static str {
    match s {
        Source::BattleNet => "Blizzard's games, such as Diablo and Overwatch",
        Source::Ea => "EA's games, such as The Sims and Battlefield",
        Source::Ubisoft => "Ubisoft's games, such as Assassin's Creed and Far Cry",
        Source::Rockstar => "Rockstar's games, such as Grand Theft Auto and Red Dead Redemption",
        Source::Riot => "Riot's games, such as League of Legends",
        Source::HoYoPlay => "HoYoverse's games, such as Genshin Impact",
        _ => "",
    }
}

/// What a look found: every store app, its games not counted yet.
type Looked = Vec<Listed>;

#[derive(Default)]
pub struct StoresState {
    watch: Option<Watch>,
    /// A store app has other games than before.
    changed: Arc<AtomicBool>,
    /// The scan under way is for games a store app got: a new one is named.
    for_store: bool,
    /// The store apps on this computer. None before the first look.
    list: Option<Vec<Listed>>,
    /// A look under way.
    look: Option<Receiver<Looked>>,
    /// When the last look began. None: look once nothing else reads the disk.
    looked: Option<Instant>,
    /// The Windows store apps that didn't come up when they were last opened (store, folder), and
    /// why.
    trouble: Vec<(Source, PathBuf, String)>,
    /// Those being opened: their helper waits for them to come up.
    opening: Vec<(Source, PathBuf)>,
    /// A window shows the list.
    shown: AtomicBool,
    /// A message's Show was clicked: the window opens the page with the rows.
    pub(crate) show_page: bool,
    set_ups: set_up::SetUps,
    /// The watching knows that a game is played, and that the window is in front.
    playing: bool,
    focused: bool,
    /// The game whose download a page shows, and when it last did.
    shows: Cell<Option<(GameId, Instant)>>,
    /// A download made up for a picture or a test.
    pretended: Option<Download>,
}

impl StoresState {
    /// Is it time for a look?
    fn look_due(&self, scanning: bool) -> bool {
        let shown = self.shown.load(Ordering::Relaxed);
        self.look.is_none()
            && match self.looked {
                None => shown || !scanning,
                Some(t) => shown && t.elapsed() >= LOOK_AGAIN,
            }
    }
}

/// The list for the windows, from the store apps found and whether each runs. Reads files: not on
/// the UI thread.
fn listed(found: Vec<(StoreApp, bool)>, home: &Path) -> Looked {
    let (apps, open): (Vec<StoreApp>, Vec<bool>) = found.into_iter().unzip();
    let which = stores::told_apart(&apps, home);
    apps.into_iter()
        .zip(open.into_iter().zip(which))
        .map(|(app, (open, which))| {
            let ours = app.is_ours();
            Listed { place: app.where_from(home), app, which, open, games: 0, ours }
        })
        .collect()
}

/// How many games of `lib` each has.
fn count_games(list: &mut [Listed], lib: &Library) {
    for l in list {
        let Some(folder) = l.folder() else { continue };
        let there = |s: &LaunchSpec| match s {
            LaunchSpec::Command { args, .. } => crate::client_launch::spec_prefix(args).is_some_and(|p| p == folder),
            _ => false,
        };
        let is =
            |g: &&crate::model::Game| g.installed && g.source == l.app.store && g.launch.as_ref().is_some_and(there);
        l.games = lib.games.iter().filter(is).count();
    }
}

impl AppState {
    /// The store apps on this computer, for a window that shows them now: it has them looked up
    /// again every few seconds. None: not known yet.
    pub(crate) fn store_apps(&self) -> Option<&[Listed]> {
        if !self.stores.shown.swap(true, Ordering::Relaxed) {
            self.ctx().request_repaint_after(LOOK_AGAIN);
        }
        self.stores.list.as_deref()
    }

    /// There is a store app, as far as is known. (Unlike `store_apps` it looks nothing up.)
    pub(crate) fn any_store_app(&self) -> bool {
        self.stores.list.as_ref().is_some_and(|l| !l.is_empty())
    }

    /// The app of the store `s` in a sentence, if one is here. (Looks nothing up either.)
    pub(crate) fn store_app_name(&self, s: Source) -> Option<&'static str> {
        self.stores.list.iter().flatten().find(|l| l.app.store == s).map(|l| l.app.said())
    }

    /// Those of one store.
    pub(crate) fn apps_of(&self, store: Source) -> impl Iterator<Item = &Listed> {
        self.store_apps().unwrap_or_default().iter().filter(move |l| l.app.store == store)
    }

    /// The player opens a store app, or has the one that runs come up.
    pub(crate) fn open_store_app(&mut self, l: &Listed) {
        if self.store_opening(l) {
            self.notify(format!("{} is opening. A first start can take a few minutes.", l.said_first()));
            return;
        }
        let LaunchSpec::Command { program, args, cwd, env } = l.app.open_spec() else { return };
        // (One that is said to run may be quitting: then it is started again.)
        if let Some(folder) = l.folder().filter(|_| !self.no_launch) {
            self.stores.opening.push((l.app.store, folder.to_path_buf()));
        }
        self.stores.trouble.retain(|(s, p, _)| !(*s == l.app.store && Some(p.as_path()) == l.folder()));
        let message = if l.open { format!("Showing {}", l.said()) } else { format!("Opening {}…", l.said()) };
        self.run_store_plan(Plan { action: StoreAction::Run { program, args, env, cwd }, message });
    }

    /// Open `app` without a word, or bring up the one that runs.
    fn open_quietly(&self, app: &StoreApp) {
        if let LaunchSpec::Command { program, args, cwd, env } = app.open_spec()
            && !self.no_launch
        {
            crate::store_app::spawn_detached(self.ctx(), program, args, env, cwd);
        }
    }

    /// `l` was opened a moment ago and isn't up yet.
    pub(crate) fn store_opening(&self, l: &Listed) -> bool {
        !l.open && self.stores.opening.iter().any(|(s, p)| *s == l.app.store && Some(p.as_path()) == l.folder())
    }

    /// The store app that was opened with `args`, whose opening is over.
    fn was_opening(&mut self, args: &[String]) -> Option<Listed> {
        let (folder, client) = crate::client_launch::opens(args)?;
        let is = |s: Source| crate::client_launch::client_name(s).is_some_and(|c| c == client);
        self.stores.opening.retain(|(s, p)| !(is(*s) && *p == folder));
        self.stores.list.iter().flatten().find(|l| l.folder() == Some(&*folder) && is(l.app.store)).cloned()
    }

    /// It is up.
    pub(crate) fn store_app_opened(&mut self, args: &[String]) {
        if let Some(l) = self.was_opening(args) {
            self.stores.trouble.retain(|(s, p, _)| !(*s == l.app.store && Some(p.as_path()) == l.folder()));
        }
    }

    /// It didn't come up: told now, and its row says so until it is opened again or runs.
    pub(crate) fn store_app_not_opened(&mut self, args: &[String], ended: bool) {
        let Some(l) = self.was_opening(args) else {
            self.notify_error("Couldn't open the store app. If it is open already, close it and try again.");
            return;
        };
        let why = l.why_not(ended);
        if let Some(folder) = l.folder() {
            self.stores.trouble.retain(|(s, p, _)| !(*s == l.app.store && p == folder));
            self.stores.trouble.push((l.app.store, folder.to_path_buf(), why.clone()));
        }
        self.notify_error(why);
    }

    /// Why `l` didn't come up when it was last opened. None: it did, or it runs now.
    pub(crate) fn store_trouble(&self, l: &Listed) -> Option<&str> {
        let is = |(s, p, _): &&(Source, PathBuf, String)| *s == l.app.store && Some(p.as_path()) == l.folder();
        self.stores.trouble.iter().find(is).filter(|_| !l.open).map(|(_, _, why)| why.as_str())
    }

    /// A list made up for a test.
    #[cfg(test)]
    pub(crate) fn set_store_apps(&mut self, found: Vec<(StoreApp, bool)>) {
        let home = self.paths.home.clone();
        self.take_in(listed(found, &home));
    }

    fn take_in(&mut self, mut list: Looked) {
        count_games(&mut list, &self.library);
        // It ran since: what went wrong before is over.
        let runs = |s: Source, p: &Path| list.iter().any(|l| l.open && l.app.store == s && l.folder() == Some(p));
        self.stores.trouble.retain(|(s, p, _)| !runs(*s, p));
        self.stores.list = Some(list);
    }

    /// Take in what a look found, and look again when it is time.
    fn look_at_stores(&mut self) {
        match self.stores.look.as_ref().map(Receiver::try_recv) {
            Some(Ok(found)) => {
                self.stores.look = None;
                self.take_in(found);
            }
            Some(Err(TryRecvError::Disconnected)) => self.stores.look = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        // (A test makes up its own list: this computer's store apps are none of its business.)
        if !cfg!(test) && self.stores.look_due(self.scan.running) {
            self.stores.looked = Some(Instant::now());
            let mut sctx = crate::scan::ScanContext::from_config(&self.config);
            sctx.home = self.paths.home.clone();
            let ctx = self.ctx().clone();
            let (tx, rx) = channel();
            let started = std::thread::Builder::new().name("store-apps".into()).spawn(move || {
                let apps = stores::apps(&sctx);
                let procs = ProcTable::real().list();
                let open: Vec<bool> = apps.iter().map(|a| a.runs(&procs)).collect();
                let _ = tx.send(listed(apps.into_iter().zip(open).collect(), &sctx.home));
                ctx.request_repaint();
            });
            match started {
                Ok(_) => self.stores.look = Some(rx),
                Err(e) => log::warn!("couldn't look for store apps: {e}"),
            }
        }
        self.stores.shown.store(false, Ordering::Relaxed);
    }

    /// A scan finished: watch the store apps that are here now, and list them again.
    pub(crate) fn stores_after_scan(&mut self) {
        self.stores.looked = None;
        self.stores.for_store = false;
        self.watch_stores();
    }

    /// A scan begins or is done: watch the store apps that are here now. (From its beginning: a
    /// game installed while it runs shows with the next one.)
    pub(crate) fn watch_stores(&mut self) {
        if self.no_launch {
            return;
        }
        let mut sctx = crate::scan::ScanContext::from_config(&self.config);
        sctx.home = self.paths.home.clone();
        if self.stores.watch.as_ref().is_some_and(|w| w.look(sctx.clone())) {
            return;
        }
        let (changed, ctx) = (self.stores.changed.clone(), self.ctx().clone());
        let watch = Watch::start(sctx, move |news| {
            changed.fetch_or(news == News::Games, Ordering::Relaxed);
            ctx.request_repaint();
        });
        self.stores.watch = watch.inspect_err(|e| log::warn!("the store apps aren't watched: {e}")).ok();
    }

    /// Call once per frame: a store app's games changed; the list for the windows.
    pub(crate) fn poll_stores(&mut self) {
        if self.stores_changed() {
            log::info!("scanning: the games of a store app changed");
            self.stores.for_store = true;
            self.rescan_local_libraries();
        }
        if let Some(w) = &self.stores.watch {
            let playing = !self.launcher.active_games().is_empty();
            if std::mem::replace(&mut self.stores.playing, playing) != playing {
                w.set_playing(playing);
            }
            // The player may come back from the store app.
            let focused = self.ctx().input(|i| i.focused);
            if focused && !std::mem::replace(&mut self.stores.focused, focused) {
                w.look_again();
            }
            self.stores.focused = focused;
        }
        self.poll_set_ups();
        self.look_at_stores();
    }

    /// How far the store app is with loading `g`, for its page, which shows it now. None: it isn't such a game.
    pub(crate) fn download_of(&self, g: &Game) -> Option<GameDownload> {
        if !g.downloading {
            return None;
        }
        // The page was just opened: does a download that stopped go on?
        let before = self.stores.shows.replace(Some((g.id, Instant::now())));
        if before.is_none_or(|(id, at)| id != g.id || at.elapsed() > LOOK_AGAIN)
            && let Some(w) = &self.stores.watch
        {
            w.look_again();
        }
        let found = self.download_now(g);
        let state = found.as_ref().map(|d| d.state);
        if state.is_some_and(|s| s != State::Stopped) {
            self.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let progress = match found {
            Some(d) => d.progress(stores::said(g.source), stores::said_first(g.source)),
            None => Progress { says: "Not all of it is here yet".into(), ..Default::default() },
        };
        Some(GameDownload { progress, state })
    }

    fn download_now(&self, g: &Game) -> Option<Download> {
        let watched = || {
            let folder = crate::scan::wine_launchers::folder_of(g.launch.as_ref()?)?;
            let id = crate::scan::wine_launchers::plain_id(&g.source_id);
            self.stores.watch.as_ref()?.download(&folder, g.source, id)
        };
        self.stores.pretended.clone().or_else(watched)
    }

    /// Where the games stand that store apps load, for their covers.
    pub(crate) fn downloads_stand(&self) -> HashMap<GameId, &'static str> {
        let word = |g: &Game| match self.download_now(g).map(|d| d.state) {
            Some(State::Paused) => "Download paused",
            Some(State::Stopped) => "Download stopped",
            _ => "Downloading",
        };
        self.library.games.iter().filter(|g| g.downloading).map(|g| (g.id, word(g))).collect()
    }

    /// Made up for pictures and tests: `<store>-<going|far|quiet|paused|stopped|finishing>`, the game `id` being loaded
    /// so. (In this run only: nothing is written.)
    pub(crate) fn pretend_download(&mut self, id: GameId, what: &str) {
        let (store, what) = what.split_once('-').unwrap_or(("battlenet", what));
        let (source, exe) = match store {
            "ea" => (Source::Ea, "/x/pfx/EALauncher.exe"),
            "ubisoft" => (Source::Ubisoft, "/x/pfx/upc.exe"),
            _ => (Source::BattleNet, "/x/pfx/Battle.net.exe"),
        };
        self.library.update(id, |g| {
            let env = vec![("WINEPREFIX".to_string(), "/x/pfx".to_string())];
            g.launch = Some(LaunchSpec::Command { program: exe.into(), args: vec![], cwd: None, env });
            (g.source, g.installed, g.downloading) = (source, false, true);
        });
        let part = match what {
            "far" => None,
            "finishing" => Some(1.0),
            _ => Some(0.51),
        };
        let total: u64 = 27_000_949_542;
        let bytes = source != Source::BattleNet;
        let line = |at: i64, what: &str| format!("{} {what}", crate::art::limits::clock(1_767_006_000 + at * 60));
        let mut lines = vec![line(0, "Lodestar saw it loading"), line(4, "Paused"), line(9, "Going on")];
        let state = match what {
            "quiet" => State::Quiet,
            "paused" => State::Paused,
            "stopped" => State::Stopped,
            _ => State::Loading,
        };
        if state == State::Stopped {
            lines.push(line(12, "The store app was closed"));
        }
        self.stores.pretended = Some(Download {
            state,
            part,
            loaded: bytes.then_some(total / 100 * 51),
            total: part.filter(|_| bytes).map(|_| total),
            lines,
        });
    }

    /// A store app's games changed and now is the time to scan (true once per change).
    fn stores_changed(&mut self) -> bool {
        !self.scan.running && self.running_game().is_none() && self.stores.changed.swap(false, Ordering::Relaxed)
    }

    /// The notice after a scan that added the games `new`: one that came from a store app is
    /// named.
    pub(crate) fn new_games_notice(&self, new: &[&str]) -> String {
        match (self.stores.for_store, new) {
            (true, [name]) => format!("{name} is in your library now"),
            (_, [_]) => "1 new game found".into(),
            _ => format!("{} new games found", new.len()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
