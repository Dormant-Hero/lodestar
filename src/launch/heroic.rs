//! Starting a game through Heroic without Heroic's window ("Hide store launchers while playing").
//!
//! Heroic 2.22 and later start a game with their window closed when the link says `gui=false`;
//! an older one ignores the word. Lodestar adds it only when Heroic doesn't run yet: one that is
//! open would be hidden and not come back after the game.
//!
//! Heroic draws most of what it has to say (an expired sign-in, "Launch aborted" …) inside that
//! window, and keeps it there while the window is closed. So the window is opened once when the
//! game hasn't appeared [`OPEN_AFTER`] the link, or sooner when Heroic itself ended, and at any
//! moment the player asks. It is opened by `heroic://ping`, sent the way the link went: the same
//! Heroic gets it (a system package and a Flatpak can both be installed), and shows its window.
//!
//! Heroic hides its window once more when it gets to the link, a few seconds after it started. A
//! window opened before that would go again, so opening waits until Heroic is ready ([`Watch`]).
//! (With Heroic's own "minimise on launch" it can go once more after cloud saves were fetched; the
//! player can ask again.)

use super::hygiene::{Proc, helper_words, is_heroic_main, is_heroic_process};
use super::spawn::is_heroic_link;
use super::{Resolved, hygiene};
use crate::model::GameId;
use crate::procfs;
use crossbeam_channel::Sender;
use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// The game hasn't appeared this long after the link: Heroic may want the player (as for Epic's
/// own launcher).
pub(super) const OPEN_AFTER: Duration = super::epic::SHOW_AFTER;
/// How often Heroic's processes are looked at until the game runs or the window is open.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Heroic's page has been there this long: it has got to the link.
const PAGE_READY: Duration = Duration::from_secs(5);
/// The same from the start of Heroic, for when its page can't be told apart.
const MAIN_READY: Duration = Duration::from_secs(15);
/// No Heroic this long after it was seen: it ended (it may restart itself to update).
const GONE_GRACE: Duration = Duration::from_secs(5);
/// When the opened window is brought to the front (Heroic takes a moment to open it).
pub(super) const FRONT_AT: [Duration; 2] = [Duration::from_millis(1500), Duration::from_secs(4)];

const PING: &str = "heroic://ping";

/// `link` with Heroic's word for "without your window". None: not a link that takes it. The older
/// form (`heroic://launch/gog/123`) stays as it is: Heroic up to 2.15 takes everything after the
/// last `/` for the game's id.
fn quiet_link(link: &str) -> Option<String> {
    let link = link.trim();
    const START: &str = "heroic://launch?";
    let query = link.get(START.len()..).filter(|_| link[..START.len()].eq_ignore_ascii_case(START))?;
    let says_already = query.split('&').any(|p| p.split('=').next().is_some_and(|k| k.eq_ignore_ascii_case("gui")));
    (!query.is_empty() && !query.contains('#') && !says_already).then(|| format!("{link}&gui=false"))
}

/// A launch through Heroic that starts it without its window: the command with the word added,
/// and the one that opens the window later.
fn quiet(r: &Resolved) -> Option<(Resolved, Resolved)> {
    if !is_heroic_link(r) {
        return None;
    }
    let (i, link) = r.args.iter().enumerate().find_map(|(i, a)| Some((i, quiet_link(a)?)))?;
    let with = |arg: &str| {
        let mut x = r.clone();
        x.display = r.display.replace(r.args[i].trim(), arg);
        x.args[i] = arg.to_string();
        x
    };
    Some((with(&link), with(PING)))
}

/// Heroic's window while it starts a game that hasn't appeared yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Window {
    /// Lodestar had Heroic start without it.
    Closed = 1,
    /// Opened: the player asked.
    Asked = 2,
    /// The player asked; it opens as soon as Heroic is ready.
    Opening = 4,
    /// Opened: the game didn't appear, so Heroic may want the player.
    NeedsYou = 3,
}

impl Window {
    /// The Starting line for game `name`.
    pub fn line(self, name: &str) -> String {
        match self {
            Window::Closed => format!("Starting {name} via Heroic…"),
            Window::Asked => format!("Starting {name} via Heroic… sign in there if asked"),
            Window::Opening => format!("Starting {name} via Heroic. Opening Heroic's window…"),
            Window::NeedsYou => {
                format!(
                    "{name} hasn't started yet. Heroic may need you: check its window (sign in, an error or a question)."
                )
            }
        }
    }
}

/// The [`Window`] of one launch, set by the threads that start it and watch Heroic, read by the UI.
#[derive(Clone, Debug, Default)]
pub struct Shared(Arc<AtomicU8>);

impl Shared {
    pub(super) fn set(&self, w: Window) {
        self.0.store(w as u8, Ordering::Release);
    }

    /// None: Heroic's window is as always (not hidden by Lodestar), or the link isn't out yet.
    pub fn get(&self) -> Option<Window> {
        [Window::Closed, Window::Asked, Window::NeedsYou, Window::Opening]
            .into_iter()
            .find(|w| *w as u8 == self.0.load(Ordering::Acquire))
    }
}

/// How a launch leaves Heroic's window.
pub(super) struct Opens {
    /// Opens it.
    open: Resolved,
    /// The link leaves it closed (else Heroic runs already).
    quiet: bool,
}

/// What the spawn of a Heroic launch needs to start it without its window. Made only with
/// "Hide store launchers while playing" on and a launch followed by the game's folder.
pub(super) struct Handover {
    pub(super) tx: Sender<hygiene::Msg>,
    pub(super) window: Shared,
    /// Heroic runs, as just seen; None: look again (scripts ran before the game).
    pub(super) running: Option<bool>,
    pub(super) runs: fn() -> bool,
}

impl Handover {
    /// Right before the link goes out: `r` with Heroic's window left closed, when Heroic doesn't
    /// run, and how to open it.
    pub(super) fn quieten(&self, r: Resolved) -> (Resolved, Option<Opens>) {
        match quiet(&r) {
            Some((_, open)) if self.running.unwrap_or_else(|| (self.runs)()) => (r, Some(Opens { open, quiet: false })),
            Some((link, open)) => (link, Some(Opens { open, quiet: true })),
            None => (r, None),
        }
    }

    /// The link is out.
    pub(super) fn sent(self, id: GameId, opens: Option<Opens>) {
        let quiet = opens.as_ref().is_some_and(|o| o.quiet);
        let watch = opens.map(|o| Watch::new(o.open, self.window.clone(), Instant::now()));
        let _ = self.tx.send(hygiene::Msg::HeroicSent { id, watch: watch.map(Box::new), quiet });
        // Only now: the player's click on the button this brings must come after the message.
        if quiet {
            self.window.set(Window::Closed);
        }
    }
}

/// Why Heroic's window is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    Player,
    /// Heroic ended before the game appeared.
    Ended,
    /// The game hasn't appeared [`OPEN_AFTER`] the link.
    NoGame,
}

impl Why {
    pub(super) fn text(self) -> &'static str {
        match self {
            Why::Player => "the player asked",
            Why::Ended => "Heroic ended before the game appeared",
            Why::NoGame => "the game hasn't appeared",
        }
    }
}

/// Follows a Heroic started without its window until the game runs or the window is open.
#[derive(Debug)]
pub struct Watch {
    pub(super) open: Resolved,
    window: Shared,
    sent: Instant,
    /// Since when Heroic, and its page, have been seen without a break.
    main: Option<Instant>,
    page: Option<Instant>,
    /// Since when it is gone, once it was seen.
    gone: Option<Instant>,
    seen: bool,
    /// The player asked, and it hasn't been opened for that yet.
    asked: bool,
    /// Opened: from now on only when the player asks again.
    done: bool,
}

impl Watch {
    pub(super) fn new(open: Resolved, window: Shared, now: Instant) -> Watch {
        let (main, page, gone) = (None, None, None);
        Watch { open, window, sent: now, main, page, gone, seen: false, asked: false, done: false }
    }

    pub(super) fn ask(&mut self) {
        self.asked = true;
    }

    /// Heroic is setting the game up ([`is_setup_step`]): the wait for the game starts after that.
    pub(super) fn at_work(&mut self, now: Instant) {
        self.sent = now;
    }

    /// Something else shows Heroic's window: not to be opened by itself any more.
    pub(super) fn leave(&mut self) {
        self.done = true;
    }

    /// Nothing more to look for (until the player asks).
    pub(super) fn idle(&self) -> bool {
        self.done && !self.asked
    }

    /// Its window was never opened.
    pub(super) fn still_closed(&self) -> bool {
        !self.done
    }

    /// How long until Heroic is ready for its window to be opened, as far as is known now.
    pub(super) fn ready_in(&self, now: Instant) -> Duration {
        if self.gone.is_some() {
            return Duration::ZERO;
        }
        let left = |t: Instant, d: Duration| d.saturating_sub(now.saturating_duration_since(t));
        let main = self.main.map_or(MAIN_READY, |t| left(t, MAIN_READY));
        self.page.map_or(main, |t| left(t, PAGE_READY).min(main))
    }

    /// Heroic was left closed by an earlier launch and got this one's link: it may show its window
    /// for that by itself (3.0 doesn't), so nothing is said about it.
    pub(super) fn may_be_open(&self) {
        self.window.set(Window::Asked);
    }

    /// One look at the processes: whether the window is to be opened now. `game`: the game runs
    /// (its `Started` is on its way), so only the player's wish counts.
    pub(super) fn look(&mut self, procs: &[Proc], game: bool, now: Instant) -> Option<Why> {
        let any = |f: fn(&[String]) -> bool| procs.iter().any(|p| !p.zombie && f(&p.cmdline));
        let since = |there: bool, before: Option<Instant>| there.then(|| before.unwrap_or(now));
        let running = any(is_heroic_main);
        self.main = since(running, self.main);
        self.page = since(any(is_heroic_page), self.page);
        self.seen |= running;
        self.gone = since(self.seen && !running, self.gone);
        let past = |t: Option<Instant>, d: Duration| t.is_some_and(|t| now.saturating_duration_since(t) >= d);
        let ready = past(self.page, PAGE_READY) || past(self.main, MAIN_READY);
        // With no Heroic there, opening it starts it, with its window (unless Heroic's own setting
        // starts it in the tray); one that never came had as long as one that needs its page.
        let never = !self.seen && past(Some(self.sent), MAIN_READY);
        let can_open = ready || never || self.gone.is_some();
        if self.asked && can_open {
            return Some(Why::Player);
        }
        if self.done || game {
            return None;
        }
        if past(self.gone, GONE_GRACE) {
            return Some(Why::Ended);
        }
        (past(Some(self.sent), OPEN_AFTER) && (can_open || !self.seen)).then_some(Why::NoGame)
    }

    /// The window is being opened.
    pub(super) fn opened(&mut self, why: Why) {
        self.asked = false;
        self.done = true;
        self.window.set(if why == Why::Player { Window::Asked } else { Window::NeedsYou });
    }
}

/// Whether a process in the game's folder is Heroic preparing the game, not the game. Before a
/// game's first start Heroic runs the store's set-up (GOG's script interpreter, redistributables)
/// through Wine from that folder, which can take a while and says nothing about the start itself.
///
/// It gives those steps Proton's verb `run`, and names the game (`HEROIC_APP_NAME`) only when it
/// starts it. In doubt it is the game.
pub(super) fn is_setup_step(env: Option<&[u8]>, cmdline: &[String]) -> bool {
    let var = |name: &str| procfs::env_entries(env.unwrap_or_default()).find(|(k, _)| *k == name.as_bytes());
    if var("HEROIC_APP_NAME").is_some() {
        return false;
    }
    var("PROTON_VERB").is_some_and(|(_, v)| matches!(v, b"run" | b"runinprefix"))
        || cmdline.iter().any(|a| a == "/VERYSILENT")
        // Heroic's own child, about to become one or the other.
        || is_heroic_process(cmdline)
}

/// The Heroics Lodestar has asked to quit (main process, start).
static CLOSING: Mutex<Vec<(i32, u64)>> = Mutex::new(Vec::new());
/// How long a launch waits for such a Heroic to be gone.
const CLOSING_LIMIT: Duration = Duration::from_secs(15);

/// `main` is being asked to quit: until it is gone, a link would go to it and be lost.
pub(super) fn closes(main: (i32, u64)) {
    CLOSING.lock().push(main);
}

/// Such a Heroic isn't gone yet.
pub(super) fn is_closing() -> bool {
    let mut c = CLOSING.lock();
    c.retain(|&(pid, start)| procfs::is_same_live(Path::new("/proc"), pid, start));
    !c.is_empty()
}

/// Wait while it `closes`, not for long; `go_on` false: the launch was cancelled.
pub(super) fn wait_closed(closes: fn() -> bool, go_on: &dyn Fn() -> bool) {
    let t0 = Instant::now();
    if closes() {
        log::info!("waiting for Heroic to finish closing");
    }
    while closes() && go_on() && t0.elapsed() < CLOSING_LIMIT {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The process that draws Heroic's page.
fn is_heroic_page(cmdline: &[String]) -> bool {
    is_heroic_process(cmdline) && helper_words(cmdline).iter().any(|a| a == "--type=renderer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_up_steps_are_told_from_the_game() {
        let words = |s: &str| s.split('|').map(str::to_string).collect::<Vec<_>>();
        let step = |env: &str, c: &str| is_setup_step(Some(env.replace('|', "\0").as_bytes()), &words(c));
        let isi = "S:\\tools\\redist\\gog\\__redist\\ISI\\scriptinterpreter.exe|/VERYSILENT|/ProductId=1";
        assert!(step("WINEPREFIX=/p|PROTON_VERB=run", "python3|/umu/umu-run"));
        assert!(step("PROTON_VERB=runinprefix", "wine|cmd|/c"));
        assert!(step("PROTON_VERB=run", isi));
        assert!(is_setup_step(None, &words(isi)), "its environment can't be read");
        assert!(step("HOME=/h", "/app/bin/heroic/heroic heroic://launch?appName=a"));
        // The game, whatever the player set for it.
        assert!(!step("HEROIC_APP_NAME=1|PROTON_VERB=waitforexitandrun", "S:\\Games\\Rayman2.exe"));
        assert!(!step("HEROIC_APP_NAME=1|PROTON_VERB=run", "S:\\Games\\Rayman2.exe"));
        assert!(!step("PROTON_VERB=waitforexitandrun", "Z:\\g\\a.exe"), "a game added by hand");
        assert!(!step("HOME=/h", "/g/a/start.sh"));
        assert!(!is_setup_step(None, &words("/g/a/game")));
    }

    #[test]
    fn only_a_start_link_with_its_parts_named_gets_the_word() {
        let on = |l: &str| quiet_link(l);
        assert_eq!(
            on(" heroic://launch?appName=Quail&runner=legendary ").as_deref(),
            Some("heroic://launch?appName=Quail&runner=legendary&gui=false")
        );
        assert_eq!(on("Heroic://Launch?appName=a").as_deref(), Some("Heroic://Launch?appName=a&gui=false"));
        for same in [
            // An old Heroic would look for a game called `123?gui=false`.
            "heroic://launch/gog/123",
            "heroic://launch/123",
            "heroic://launch?",
            "heroic://launch",
            "heroic://ping",
            "heroic://ping?appName=a",
            // The player's own choice stays.
            "heroic://launch?appName=a&gui=true",
            "heroic://launch?gui=0&appName=a",
            "heroic://launch?appName=a#b",
            "itch://caves/7/launch",
            "héroic://launch?appName=a",
            "",
        ] {
            assert_eq!(on(same), None, "{same}");
        }
        // The link Lodestar's scan writes takes it.
        assert!(on(&crate::scan::heroic::launch_url("abc", "gog")).is_some());
    }
}
