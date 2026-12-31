//! Games this PC copies from a paired one ([`crate::sharing::copy`]): which it can have, which the player wants, and
//! getting those one after another in the background.
//!
//! What was got lies on the drive with notes of its own, and [`crate::db::sharing`] knows the order and what is
//! paused: so neither a lost connection nor Quit loses it. While a game runs on either PC, copying waits.
//! Nothing is given up by itself: what stands in the way is said, and the player decides.

use super::games_page::{Listing, needs};
use super::saves::Which;
use crate::addgame::ProtonVersion;
use crate::app::AppState;
use crate::config::RomFolder;
use crate::db::sharing::{Copying, PairedPc, SavesWith};
use crate::emulation::platforms;
use crate::model::{GameId, now_unix};
use crate::romm::download::{Target, console_folder_name, covered, pick_target};
use crate::saves::received::No;
use crate::saves::restore::free_space;
use crate::saves::size_label;
use crate::saves::worker::give_way;
use crate::scan::ScanContext;
use crate::scan::emulation::roots::{Env, collect, configured};
use crate::sharing::copy::journal::{About, Journal};
use crate::sharing::copy::list::What;
use crate::sharing::copy::run::{Control, End, There, run};
use crate::sharing::copy::take::{self, Copy, Stop};
use crate::sharing::games::{Match, Shown, matches, tell};
use crate::sharing::pair::clean_text;
use crate::sharing::service::{Asker, Listed, Not};
use crossbeam_channel::{Receiver, TryRecvError, bounded};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Until it is tried again: the connection ended (it is mostly back at once), or a game runs on the other PC.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
const PLAYED: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 30_000 });
/// A PC that wasn't there for so long (seconds): the page asks whether its half copies are still wanted.
const LONG_AWAY: i64 = 30 * 24 * 3_600;
/// How long the other PC may take to say what a game consists of.
const LOOK: Duration = Duration::from_millis(100);

/// While more games are copied, those that are done are looked for this often.
const SCAN_AGAIN: Duration = Duration::from_secs(60);

/// The copied games whose saves the player still wants (kv).
const SAVES_OF: &str = "sharing_copies_saves";
/// The Proton the player picked last for Windows games that are copied (kv).
const PROTON: &str = "sharing_copies_proton";

/// A PC that wasn't there is asked again for its games no sooner than this.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// The games a PC has.
pub enum Shelf {
    Asked(Receiver<Result<Vec<Shown>, Not>>),
    Here(Vec<Shown>),
    /// Why it didn't say, and since when that is known.
    Not(Not, Instant),
}

/// What a game consists of there, and where it would go.
#[derive(Clone, Debug)]
pub struct Plan {
    pub game: Shown,
    pub found: Result<Found, End>,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub listed: Listed,
    /// A PC game, in a folder of its own.
    pub pc: bool,
    /// … that Proton starts.
    pub windows: bool,
    pub into: PathBuf,
    /// Room there, when that can be told.
    pub free: Option<u64>,
    /// What is missing here to play it.
    pub needs: Option<String>,
}

impl Found {
    pub fn files(&self) -> impl Iterator<Item = (&str, u64)> {
        let files = self.listed.entries.iter().filter(|e| e.what != What::Folder);
        files.map(|e| (e.path.as_str(), e.size()))
    }

    pub fn size(&self) -> u64 {
        // (What that PC says: nothing of it was checked yet.)
        self.files().fold(0, |n, f| n.saturating_add(f.1))
    }
}

/// The player picked these: before anything is copied, the page says what would come.
pub struct Look {
    pub pc: i64,
    games: Vec<Shown>,
    /// The folders the player chose instead: for ROMs, and for PC games.
    roots: (Option<PathBuf>, Option<PathBuf>),
    coming: Option<Receiver<(Vec<Plan>, Vec<ProtonVersion>)>>,
    stop: Arc<AtomicBool>,
    pub plans: Vec<Plan>,
    /// What can start a Windows game here, the newest first. (Only looked for when one is among them.)
    pub protons: Vec<ProtonVersion>,
    /// … and the one the player picked.
    proton: Option<PathBuf>,
}

impl Look {
    pub fn looking(&self) -> bool {
        self.coming.is_some()
    }

    /// What starts the Windows games among them. None: there are none, or no Proton is here.
    pub fn starts_with(&self) -> Option<&ProtonVersion> {
        let picked = self.protons.iter().find(|p| Some(&p.path) == self.proton.as_ref());
        picked.or_else(|| self.protons.first())
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Why a copy doesn't run now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It is its turn as soon as the ones before it are done.
    Next,
    /// Until then: the PC isn't connected, or a game runs there.
    Until(Instant, Not),
    /// The player has to do something about it.
    Stuck(End),
    /// It is being removed.
    Goes,
}

/// A game that is being copied, or waits for that.
pub struct Row {
    pub id: String,
    pub about: About,
    pub size: u64,
    pub paused: bool,
    pub stands: Stands,
    /// What is here of it, once that was looked at.
    pub got: Option<u64>,
    /// The player wants it also without the files that are gone there.
    fewer: bool,
    /// The player doesn't want it any more, also when removing it didn't work at once.
    gives_up: bool,
}

impl Row {
    /// Without the player, as soon as it can.
    fn goes_on(&self) -> bool {
        !self.paused && matches!(self.stands, Stands::Next | Stands::Until(..))
    }

    fn new(id: String, about: About, size: u64, paused: bool) -> Row {
        Row { id, about, size, paused, stands: Stands::Next, got: None, fewer: false, gives_up: false }
    }
}

/// It is here.
pub struct Done {
    pub pc: i64,
    /// Its number there.
    pub game: GameId,
    pub name: String,
    pub main: PathBuf,
    /// The folder it was copied into.
    into: PathBuf,
    copy: String,
    /// The Proton the player picked.
    proton: Option<PathBuf>,
    /// What stands for it in the library, until the game itself is there.
    pub(super) entry: Option<GameId>,
    /// The player asked for its saves.
    pub saves: bool,
    pub start: Start,
}

impl Done {
    /// The folder of a PC game.
    pub fn dir(&self) -> PathBuf {
        let main = self.main.strip_prefix(&self.into).unwrap_or(&self.main);
        self.into.join(main.iter().next().unwrap_or_default())
    }

    /// One of its programs, as it is called in there.
    pub fn within(&self, program: &Path) -> String {
        let dir = self.dir();
        fit_to_show(&program.strip_prefix(&dir).unwrap_or(program).to_string_lossy())
    }
}

/// How a game that was copied is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// By its emulator: the next scan finds it.
    Rom,
    /// A PC game that is in the library.
    Here(GameId),
    /// One of these programs, as far as Lodestar can tell. (None: the player adds it with Add Game.)
    Which(Vec<PathBuf>),
    /// It is a Windows game, and no Proton is here.
    NoProton,
}

impl Start {
    /// The library doesn't have it yet: the player has to do something first.
    pub fn is_open(&self) -> bool {
        matches!(self, Start::Which(_) | Start::NoProton)
    }
}

/// A half copy of a PC that isn't paired any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOver {
    pub id: String,
    pub name: String,
    /// Why it couldn't be removed.
    pub why: Option<Stop>,
}

impl LeftOver {
    fn new(id: &str, about: &About) -> LeftOver {
        LeftOver { id: id.into(), name: about.name.clone(), why: None }
    }

    /// How it stands, for the page.
    pub fn line(&self) -> String {
        let half = "Half copied from a PC that isn't paired any more.";
        self.why.as_ref().map_or(half.into(), |w| format!("{half} It couldn't be removed: {}", stop_line(w)))
    }

    /// Its folder can't be reached, perhaps never again: the player may forget it.
    pub fn may_be_forgotten(&self) -> bool {
        matches!(self.why, Some(Stop::NoFolder(_)))
    }
}

/// A game that couldn't be begun.
pub struct Failed {
    pub pc: i64,
    pub name: String,
    pub end: End,
}

/// What the thread that copies gives back.
struct Ended {
    copy: Option<Copy>,
    end: Result<PathBuf, End>,
    /// This folder has to be added to the ROM folders, or no scan finds the game.
    add: Option<PathBuf>,
}

struct Running {
    id: String,
    control: Control,
    ended: Receiver<Ended>,
}

/// The copies there are notes of, and how many notes can't be read.
type Read = (Vec<(String, About, u64)>, usize);
/// What came of giving a copy up: files that stay.
type Dropped = Receiver<Result<Vec<String>, Stop>>;
type Begun = Vec<(String, Result<(String, About, u64), Stop>)>;

#[derive(Default)]
pub struct Copies {
    /// The notes on the drive are read once, on the side.
    reading: Option<Receiver<Read>>,
    read: bool,
    pub rows: Vec<Row>,
    pub left_over: Vec<LeftOver>,
    /// Copies whose notes can't be read: damaged, or a newer Lodestar's.
    pub unread: usize,
    now: Option<Running>,
    /// The last one that was stopped, while it goes on by itself: then not everything is read again. (It keeps its folder
    /// open. A drive that waits for the player has to be free to be taken out.)
    open: Option<Copy>,
    beginning: Option<(i64, Receiver<Begun>)>,
    dropping: Vec<(String, Dropped)>,
    /// To be removed as soon as its thread let go of it.
    unwanted: Option<String>,

    pub shelves: HashMap<i64, Shelf>,
    /// … as the page shows them.
    pub(super) listings: HashMap<i64, Listing>,
    pub look: Option<Look>,
    pub done: Vec<Done>,
    pub failed: Vec<Failed>,
    /// PC games that are here, and get into the library.
    adding: Vec<pc::Adding>,
    maker: pc::Maker,
    /// Copied games whose saves the player wants, and the PCs they were asked for: [`AppState::saves_line`].
    saves_of: Vec<(i64, GameId)>,
    saves_asked: HashSet<i64>,
    /// … of which the player wasn't told yet what came of it.
    saves_untold: HashSet<i64>,
    /// Games are here that the library doesn't have yet, and when they were looked for last.
    unseen: bool,
    scanned: Option<Instant>,
}

impl Copies {
    /// The connections end (with the PC `pc`, or all): what runs stops, and stays as it is.
    pub(super) fn stop(&mut self, pc: Option<i64>) {
        let of = |id: &str| self.rows.iter().any(|r| r.id == id && pc.is_none_or(|p| p == r.about.pc));
        if let Some(n) = self.now.as_ref().filter(|n| of(&n.id)) {
            n.control.stop();
        }
        self.open.take_if(|o| pc.is_none_or(|p| p == o.about().pc));
        self.shelves.retain(|p, _| pc.is_some_and(|pc| pc != *p));
        if self.look.as_ref().is_some_and(|l| pc.is_none_or(|p| p == l.pc)) {
            self.look = None;
        }
    }

    pub fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    fn row_mut(&mut self, id: &str) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    /// (bytes, of), while it is copied.
    pub fn progress(&self, id: &str) -> Option<(u64, u64)> {
        self.now.as_ref().filter(|n| n.id == id).map(|n| n.control.now())
    }

    /// The list of that PC's games came.
    #[cfg(test)]
    pub fn has_games(&self, pc: i64) -> bool {
        matches!(self.shelves.get(&pc), Some(Shelf::Here(_)))
    }

    /// It is here, and gets into the library.
    pub(super) fn is_adding(&self, pc: i64, game: GameId) -> bool {
        self.adding.iter().any(|a| (a.about.pc, a.about.game) == (pc, game))
    }

    /// … and gets its Windows folder first.
    pub(super) fn is_made_ready(&self, pc: i64, game: GameId) -> bool {
        self.adding.iter().any(|a| (a.about.pc, a.about.game) == (pc, game) && a.about.prefix.is_some())
    }

    /// It is here, with or without an open question.
    pub(super) fn is_done(&self, pc: i64, game: GameId) -> bool {
        self.done.iter().any(|d| (d.pc, d.game) == (pc, game))
    }

    /// Copied games are on their way into the library.
    pub(super) fn are_added(&self) -> bool {
        self.unseen || !self.adding.is_empty()
    }

    /// Another copy is under way, or begins as soon as it can (`on`: sharing runs).
    pub(super) fn more_come(&self, on: bool) -> bool {
        self.now.is_some() || (on && self.rows.iter().any(Row::goes_on))
    }

    /// Games are here that no scan has found yet.
    pub(super) fn is_looked_for(&self) -> bool {
        self.unseen
    }

    pub fn beginning(&self) -> bool {
        self.beginning.is_some()
    }
}

/// Screenshot runs (`LODESTAR_DESKTOP_OPEN=settings-games-on:copies`): made-up copies from the PC `pc`, one of each kind.
/// None of them is on the drive. (Once that PC's games are known, a copy belongs to the game of that name.)
pub(crate) fn pretend(st: &mut AppState, pc: i64) {
    let here = st.library.games.first().map_or(0, |g| g.id);
    let c = &mut st.sharing.copies;
    let there = match c.shelves.get(&pc) {
        Some(Shelf::Here(games)) => games.clone(),
        _ => vec![],
    };
    let row = |n: usize, name: &str, size: u64, stands: Stands| {
        let game = there.iter().find(|g| g.told.name == name).map_or(-1 - n as GameId, |g| g.told.id);
        let about = About {
            pc,
            game,
            name: name.into(),
            into: "/".into(),
            main: "x".into(),
            rom: true,
            proton: None,
            saves: false,
            prefix: None,
        };
        let id = format!("made-up-{n}");
        Row { stands, ..Row::new(id, about, size << 20, false) }
    };
    let taken = Stands::Stuck(End::Here(Stop::Taken("Star Garden (USA).sfc".into())));
    c.rows = vec![
        row(1, "Long Road", 650, Stands::Next),
        row(2, "Made-up Quest", 8, Stands::Next),
        row(3, "Cloud Racer", 32, Stands::Next),
        row(4, "Star Garden", 2, taken),
    ];
    (c.rows[2].paused, c.rows[2].got) = (true, Some(12 << 20));
    let (keep, ended) = bounded(1);
    // (Its thread never ends.)
    std::mem::forget(keep);
    let control = Control::default();
    control.at((280 << 20, 650 << 20));
    c.now = Some(Running { id: c.rows[0].id.clone(), control, ended });
    let done = |n: GameId, name: &str, into: &str, main: &str, start: Start| Done {
        pc,
        game: -n,
        name: name.into(),
        main: Path::new(into).join(main),
        into: into.into(),
        copy: format!("made-up-{n}"),
        proton: None,
        entry: None,
        saves: false,
        start,
    };
    let dir = "/home/you/Games/Paper Maze";
    c.done = vec![
        done(9, "Little Island", "/home/you/ROMs/gba", "Little Island (Europe).gba", Start::Rom),
        done(10, "Lantern Hill", "/home/you/Games", "Lantern Hill/bin/lantern-hill", Start::Here(here)),
        done(
            11,
            "Paper Maze",
            "/home/you/Games",
            "Paper Maze/maze.desktop",
            Start::Which(["maze", "tools/editor"].map(|p| Path::new(dir).join(p)).to_vec()),
        ),
        done(12, "Winter Keep", "/home/you/Games", "Winter Keep/WinterKeep.exe", Start::NoProton),
    ];
}

/// … only that `game` is under way, 43 % of it.
pub(crate) fn pretend_one(st: &mut AppState, pc: i64, game: GameId, name: &str, size: u64) {
    let c = &mut st.sharing.copies;
    let (into, main) = ("/".into(), "x".into());
    let about = About { pc, game, name: name.into(), into, main, rom: true, proton: None, saves: false, prefix: None };
    c.rows = vec![Row::new("made-up-one".into(), about, size, false)];
    let (keep, ended) = bounded(1);
    // (Its thread never ends.)
    std::mem::forget(keep);
    let control = Control::default();
    control.at((size / 100 * 43 + size / 200, size));
    c.now = Some(Running { id: c.rows[0].id.clone(), control, ended });
}

/// Something that takes a while, on a thread of its own; `wake` when it is done.
pub(super) fn aside<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = bounded(1);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        give_way();
        let _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

/// What came on a channel, or None: not yet. (Outer None: the thread ended without a word.)
pub(super) fn came<T>(rx: &Receiver<T>) -> Option<Option<T>> {
    match rx.try_recv() {
        Ok(t) => Some(Some(t)),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(None),
    }
}

impl AppState {
    pub(super) fn scan_ctx_here(&self) -> ScanContext {
        let mut ctx = ScanContext::from_config(&self.config);
        ctx.home = self.paths.home.clone();
        ctx
    }

    // ----- which games there are, and which the player wants -----

    /// Ask the PC `pc` for its games (anew).
    pub(crate) fn look_at_games(&mut self, pc: i64) {
        if let Some(a) = self.asker(pc) {
            self.sharing.copies.shelves.insert(pc, Shelf::Asked(a.installed()));
            self.sharing.copies.listings.remove(&pc);
        }
    }

    /// Which of `there` are here too.
    pub(crate) fn games_here_of(&self, there: &[Shown]) -> HashMap<GameId, Match> {
        let here: Vec<_> = self.library.games.iter().filter(|g| g.installed).filter_map(tell).collect();
        let theirs: Vec<_> = there.iter().map(|s| s.told.clone()).collect();
        // (Seen from there: each of its games, and which it is here.)
        matches(&theirs, &here)
    }

    /// Which games of the PC `pc` are known to be which here: the player said so, or copied them from there.
    pub(super) fn paired_here(&self, pc: i64) -> HashMap<GameId, GameId> {
        let known = self.db.shared_games(pc).unwrap_or_default();
        if known.is_empty() {
            return HashMap::new();
        }
        let installed = self.library.games.iter().filter(|g| g.installed);
        let here: HashMap<_, _> = installed
            .filter_map(|g| Some((self.save_ref(g.id)?, g.id)))
            .map(|(r, id)| ((r.key(), r.name), id))
            .collect();
        known.into_iter().filter_map(|s| Some((s.theirs?, *here.get(&(s.game, s.name))?))).collect()
    }

    /// The player picked `games` of the PC `pc`: find out what each consists of and where it goes.
    pub(crate) fn look_into(&mut self, pc: i64, games: Vec<Shown>) {
        self.stop_asking_to_copy();
        self.saves_as_the_last_time();
        let proton = self.db.kv_get(PROTON).map(PathBuf::from);
        self.look_anew(pc, games, (None, None), proton);
    }

    fn look_anew(
        &mut self,
        pc: i64,
        games: Vec<Shown>,
        roots: (Option<PathBuf>, Option<PathBuf>),
        proton: Option<PathBuf>,
    ) {
        let stop = Arc::new(AtomicBool::new(false));
        let Some(asker) = self.asker(pc) else {
            let not = |game: &Shown| Plan { game: game.clone(), found: Err(End::There(Not::Connected)) };
            let plans = games.iter().map(not).collect();
            self.sharing.copies.look =
                Some(Look { pc, games, roots, coming: None, stop, plans, protons: vec![], proton });
            return;
        };
        let (ctx, wanted, chosen, stopped) = (self.scan_ctx_here(), games.clone(), roots.0.clone(), stop.clone());
        let for_pc_games = roots.1.clone().unwrap_or_else(|| self.pc_games_folder());
        let coming = aside(self.ctx(), move || {
            let roots = collect(&ctx, &Env::real(&ctx));
            let plan = |game: Shown| {
                let found = find(&asker, &game, &stopped).and_then(|(listed, console)| {
                    let Some(console) = console else { return pc::found(listed, &for_pc_games) };
                    // (What the player chose goes first, as a folder for ROMs like any other.)
                    let mine = chosen.iter().map(|p| RomFolder { path: p.clone(), ..Default::default() });
                    let mine: Vec<_> = mine.map(|f| configured("", &f)).collect();
                    let among = if mine.is_empty() { &roots } else { &mine };
                    let into = match pick_target(among, console, chosen.as_deref(), &ctx.home) {
                        Target::Dir { dir, .. } => dir,
                        Target::Ask { suggest } => suggest.join(console_folder_name(console)),
                    };
                    let free = free_space(&into);
                    Ok(Found { listed, pc: false, windows: false, into, free, needs: needs(console) })
                });
                Plan { game, found }
            };
            let mut plans: Vec<_> = wanted.into_iter().map(plan).collect();
            let protons = pc::protons_for(&ctx, &mut plans);
            (plans, protons)
        });
        let (coming, plans, protons) = (Some(coming), vec![], vec![]);
        self.sharing.copies.look = Some(Look { pc, games, roots, coming, stop, plans, protons, proton });
    }

    /// Another folder for ROMs, for the games that are looked at.
    pub(crate) fn copy_into(&mut self, root: &Path) {
        if let Some(l) = self.sharing.copies.look.take() {
            let root = crate::romm::download::download_root(root);
            self.look_anew(l.pc, l.games.clone(), (Some(root), l.roots.1.clone()), l.proton.clone());
        }
    }

    /// … for PC games.
    pub(crate) fn copy_pc_games_into(&mut self, dir: &Path) {
        if let Some(l) = self.sharing.copies.look.take() {
            self.look_anew(l.pc, l.games.clone(), (l.roots.0.clone(), Some(dir.to_path_buf())), l.proton.clone());
        }
    }

    /// The Windows games among them are to start with this Proton.
    pub(crate) fn copy_with_proton(&mut self, proton: PathBuf) {
        if let Some(l) = &mut self.sharing.copies.look {
            l.proton = Some(proton);
        }
    }

    /// Yes: these are copied. Those that can't be are told of. False: not yet, the ones before are still being begun, or
    /// the notes on earlier copies are still being read.
    #[cfg(test)]
    pub(crate) fn copy_games(&mut self) -> bool {
        self.copy_games_and(false)
    }

    /// … and get their saves too, when they are here.
    pub(super) fn copy_games_and(&mut self, saves: bool) -> bool {
        if self.sharing.copies.beginning() || !(self.sharing.copies.read || self.no_launch) {
            return false;
        }
        if self.no_launch {
            // (The library it shows may be a copy of the player's, with their real folders.)
            self.notify("Skipped (screenshot run): copy these games".to_string());
            return false;
        }
        let Some(mut look) = self.sharing.copies.look.take_if(|l| !l.looking()) else { return false };
        let (data, pc) = (self.paths.data_dir.clone(), look.pc);
        let (mut plans, proton) = (std::mem::take(&mut look.plans), look.proton.take());
        if let Some(dir) = look.roots.1.as_ref().filter(|_| plans.iter().any(|p| p.found.as_ref().is_ok_and(|f| f.pc)))
        {
            self.keep_pc_games_folder(dir);
        }
        if let Some(p) = proton.as_ref().and_then(|p| p.to_str())
            && let Err(e) = self.db.kv_set(PROTON, p)
        {
            log::warn!("sharing: which Proton couldn't be kept: {e:#}");
        }
        let c = &mut self.sharing.copies;
        // (Picked twice before the page knew.)
        plans.retain(|p| !c.rows.iter().any(|r| (r.about.pc, r.about.game) == (pc, p.game.told.id)));
        c.failed.retain(|f| f.pc != pc);
        let begun = aside(self.ctx(), move || {
            let begin = |p: Plan| {
                let (name, found) = (p.game.told.name, p.found.ok()?);
                let game = p.game.told.id;
                let Found { listed, into, pc: is_pc, windows, .. } = found;
                let proton = proton.clone().filter(|_| windows);
                let about = About {
                    pc,
                    game,
                    name: name.clone(),
                    into,
                    main: listed.main,
                    rom: !is_pc,
                    proton,
                    saves,
                    prefix: None,
                };
                let begun = Copy::start(&data, about, listed.entries);
                Some((name, begun.map(|c| (c.id().to_string(), c.about().clone(), c.progress().1))))
            };
            plans.into_iter().filter_map(begin).collect()
        });
        self.sharing.copies.beginning = Some((pc, begun));
        true
    }

    // ----- the copies -----

    /// Pause or go on.
    pub(crate) fn pause_copy(&mut self, id: &str, paused: bool) {
        if let Err(e) = self.db.pause_copy(id, paused) {
            self.notify_error(format!("Couldn't keep that: {e:#}"));
        }
        let c = &mut self.sharing.copies;
        if let Some(r) = c.row_mut(id) {
            r.paused = paused;
        }
        if paused {
            c.open.take_if(|o| o.id() == id);
            if let Some(n) = c.now.as_ref().filter(|n| n.id == id) {
                n.control.stop();
            }
        }
    }

    /// Whatever was in the way: try it again now. `fewer`: also without the files that are gone there.
    pub(crate) fn copy_again(&mut self, id: &str, fewer: bool) {
        let Some(r) = self.sharing.copies.row_mut(id).filter(|r| r.stands != Stands::Goes) else { return };
        if r.gives_up {
            r.stands = Stands::Goes;
            return self.remove_what_came(id);
        }
        (r.stands, r.fewer) = (Stands::Next, fewer);
        // (Paused in the moment it got stuck.)
        if r.paused {
            self.pause_copy(id, false);
        }
    }

    /// The player doesn't want it any more: what was got of it goes.
    pub(crate) fn drop_copy(&mut self, id: &str) {
        let c = &mut self.sharing.copies;
        if let Some(r) = c.row_mut(id) {
            (r.stands, r.gives_up) = (Stands::Goes, true);
        } else if !c.left_over.iter().any(|l| l.id == id) {
            // (It got done while the player was asked.)
            return;
        }
        match c.now.as_ref().filter(|n| n.id == id) {
            // (Once its thread let go of it.)
            Some(n) => {
                n.control.stop();
                c.unwanted = Some(id.to_string());
            }
            None => self.remove_what_came(id),
        }
    }

    fn remove_what_came(&mut self, id: &str) {
        if self.sharing.copies.dropping.iter().any(|d| d.0 == id) {
            return;
        }
        let open = self.sharing.copies.open.take_if(|c| c.id() == id);
        let (data, its) = (self.paths.data_dir.clone(), id.to_string());
        let gone = aside(self.ctx(), move || match open {
            Some(c) => c.cancel(),
            None => take::Copy::cancel_it(&data, &its),
        });
        self.sharing.copies.dropping.push((id.to_string(), gone));
    }

    /// Its folder can't be reached (a drive that is gone): know nothing more of it.
    pub(crate) fn forget_copy(&mut self, id: &str) {
        self.sharing.copies.open.take_if(|c| c.id() == id);
        match take::forget(&self.paths.data_dir, id) {
            Ok(()) => self.copy_is_gone(id),
            Err(e) => self.notify_error(stop_line(&e)),
        }
    }

    /// The game `game` of the PC `pc` was copied: get its saves too, as soon as that can be.
    pub(crate) fn saves_of_copied(&mut self, pc: i64, game: GameId) {
        let c = &mut self.sharing.copies;
        c.done.iter_mut().filter(|d| (d.pc, d.game) == (pc, game)).for_each(|d| d.saves = true);
        if !c.saves_of.contains(&(pc, game)) {
            c.saves_of.push((pc, game));
        }
        self.keep_wanted_saves();
        self.ctx().request_repaint();
    }

    /// The saves of `game` of this library didn't come from `pc`: they can be asked for again.
    pub(super) fn saves_didnt_come(&mut self, pc: i64, game: GameId) {
        let its = |d: &&mut Done| d.pc == pc && matches!(d.start, Start::Here(id) if id == game);
        self.sharing.copies.done.iter_mut().filter(its).for_each(|d| d.saves = false);
    }

    /// Why the saves the player wants of games from `pc` can't be asked for yet; true: the player has to do something.
    fn saves_wait(&self, pc: &PairedPc) -> Option<(String, bool)> {
        if pc.saves == SavesWith::Off {
            let how = format!("To get the saves, choose \"When I ask\" for {}: Settings, Share between PCs.", pc.name);
            return Some((how, true));
        }
        let why = match () {
            // (Before the library has the game, nothing here is like the one there.)
            _ if self.scan.running || self.sharing.copies.unseen => {
                "The saves come as soon as the game is in your library.".into()
            }
            _ if !self.connected_to(pc.id) => format!("The saves come once {} is connected.", pc.name),
            _ if self.sharing.exchanges.busy(pc.id) => "The saves come after those that are on their way.".into(),
            _ => return None,
        };
        Some((why, false))
    }

    fn get_wanted_saves(&mut self) {
        let wanted = |s: &Self, pc: i64| s.sharing.copies.saves_of.iter().any(|w| w.0 == pc);
        let ready = |p: &&PairedPc| wanted(self, p.id) && self.saves_wait(p).is_none();
        let Some(pc) = self.sharing.pcs.iter().find(ready).map(|p| p.id) else { return };
        // (All in one go: what comes of it is told together.)
        let c = &mut self.sharing.copies;
        let games = c.saves_of.extract_if(.., |w| w.0 == pc).map(|w| w.1).collect();
        c.saves_asked.insert(pc);
        c.saves_untold.insert(pc);
        self.keep_wanted_saves();
        self.get_saves(pc, Which::Offered(games));
    }

    /// (The other PC may be off for a while, and Lodestar closed before it is back.)
    fn keep_wanted_saves(&self) {
        let all = &self.sharing.copies.saves_of;
        let kept = match serde_json::to_string(all) {
            Ok(all_of_them) if !all.is_empty() => self.db.kv_set(SAVES_OF, &all_of_them),
            _ => self.db.kv_delete(SAVES_OF),
        };
        kept.unwrap_or_else(|e| log::warn!("sharing: which saves are wanted couldn't be kept: {e:#}"));
    }

    /// Saves that came are nothing to talk of; those that need the player are, once, wherever the player is.
    fn tell_of_saves(&mut self) {
        let over = |pc: &i64| self.saves_are_over(*pc);
        let Some(pc) = self.sharing.copies.saves_untold.iter().copied().find(over) else { return };
        if !self.launcher.active_games().is_empty() {
            return;
        }
        self.sharing.copies.saves_untold.remove(&pc);
        if let Some(line) = self.saves_need_the_player(pc) {
            self.notify_long(line);
        }
    }

    /// How it is with the saves of games that were copied from `pc`; true: something is in the way.
    pub(crate) fn saves_line(&self, pc: &PairedPc) -> Option<(String, bool)> {
        let c = &self.sharing.copies;
        if c.saves_of.iter().any(|w| w.0 == pc.id) {
            return self.saves_wait(pc);
        }
        let (mut line, warns) = super::saves::exchange_line(self, pc).filter(|_| c.saves_asked.contains(&pc.id))?;
        for (name, why) in super::saves::exchange_misses(self, pc.id) {
            line += &format!(" {name}: {why}");
        }
        if self.sharing.exchanges.asks(pc.id) {
            line += " The question is on the page Share between PCs.";
        }
        Some((line, warns))
    }

    /// Nothing more comes of it, so the player may put the line away.
    pub(crate) fn saves_are_over(&self, pc: i64) -> bool {
        let c = &self.sharing.copies;
        c.saves_asked.contains(&pc) && !c.saves_of.iter().any(|w| w.0 == pc) && !self.sharing.exchanges.busy(pc)
    }

    pub(crate) fn saves_seen(&mut self, pc: i64) {
        self.sharing.copies.saves_asked.remove(&pc);
    }

    fn copy_is_gone(&mut self, id: &str) {
        if let Err(e) = self.db.forget_copy(id) {
            log::warn!("sharing: {e:#}");
        }
        self.sharing.copies.rows.retain(|r| r.id != id);
        self.sharing.copies.left_over.retain(|l| l.id != id);
    }

    /// What was begun from PCs that aren't paired any more only waits to be removed.
    pub(super) fn copies_of_gone_pcs(&mut self) {
        let here: HashSet<i64> = self.sharing.pcs.iter().map(|p| p.id).collect();
        let c = &mut self.sharing.copies;
        let gone = |r: &Row| !here.contains(&r.about.pc);
        if let Some(n) = c.now.as_ref().filter(|n| c.rows.iter().any(|r| r.id == n.id && gone(r))) {
            n.control.stop();
        }
        c.left_over.extend(c.rows.iter().filter(|r| gone(r)).map(|r| LeftOver::new(&r.id, &r.about)));
        c.rows.retain(|r| !gone(r));
        c.open.take_if(|o| !here.contains(&o.about().pc));
        c.saves_of.retain(|w| here.contains(&w.0));
        c.failed.retain(|f| here.contains(&f.pc));
        c.look.take_if(|l| !here.contains(&l.pc));
        for d in c.done.extract_if(.., |d| !here.contains(&d.pc)).collect::<Vec<_>>() {
            self.give_up_asking(&d);
        }
    }

    /// The PC wasn't there for a long time: are its half copies still wanted?
    pub(crate) fn long_away(&self, pc: i64) -> bool {
        let pc = self.sharing.pcs.iter().find(|p| p.id == pc);
        pc.is_some_and(|p| p.seen.is_some_and(|at| at < now_unix() - LONG_AWAY))
    }

    fn read_copies(&mut self) {
        let c = &mut self.sharing.copies;
        if c.read {
            return;
        }
        let Some(rx) = &c.reading else {
            let data = self.paths.data_dir.clone();
            self.sharing.copies.reading = Some(aside(self.ctx(), move || {
                let all = Journal::all(&data).into_iter();
                let known = all.map(|h| (h.id, h.about, h.entries.iter().map(|e| e.size()).sum())).collect();
                (known, Journal::unread(&data))
            }));
            return;
        };
        let Some(found) = came(rx) else { return };
        (c.reading, c.read) = (None, true);
        let (found, unread) = found.unwrap_or_default();
        c.unread = unread;
        let (known, pcs) = match (self.db.copies(), self.db.paired_pcs()) {
            (Ok(known), Ok(pcs)) => (known, pcs),
            // (Nothing is known of them then, and nothing is changed: they are there again at the next start.)
            (Err(e), _) | (_, Err(e)) => return log::warn!("sharing: the copies can't be read: {e:#}"),
        };
        let wanted = self.db.kv_get(SAVES_OF).and_then(|s| serde_json::from_str::<Vec<(i64, GameId)>>(&s).ok());
        c.saves_of = wanted.unwrap_or_default().into_iter().filter(|w| pcs.iter().any(|p| p.id == w.0)).collect();
        let mut found: HashMap<String, (About, u64)> = found.into_iter().map(|(id, a, size)| (id, (a, size))).collect();
        let paired = |pc: i64| pcs.iter().any(|p| p.id == pc);
        let mut are_here = vec![];
        for Copying { copy: id, pc, paused, about } in known {
            match found.remove(&id) {
                Some((about, size)) if paired(pc) => c.rows.push(Row::new(id, about, size, paused)),
                Some((about, _)) => c.left_over.push(LeftOver::new(&id, &about)),
                // (Notes that can't be read now may be later.)
                None if !Journal::is_gone(&self.paths.data_dir, &id) => {}
                // (Lodestar ended between its last file and the library. What starts the game may have another name
                // by now: then the player is asked.)
                None => match about {
                    Some(a) if own_folder(&a.into, &a.main).is_dir() => are_here.push((id, a)),
                    // (Its drive isn't there now: it is looked for at the next start.)
                    Some(a) if !a.into.is_dir() => {}
                    _ => drop(self.db.forget_copy(&id)),
                },
            }
        }
        // Not in the table: Lodestar ended before it was noted there. (A PC's number is never given out again.)
        for (id, (about, size)) in found {
            if !paired(about.pc) {
                c.left_over.push(LeftOver::new(&id, &about));
                continue;
            }
            if let Err(e) = self.db.add_copy(&id, &about) {
                log::warn!("sharing: {e:#}");
            }
            c.rows.push(Row::new(id, about, size, false));
        }
        for (id, about) in are_here {
            // (… or just after it got in there.)
            if self.paired_here(about.pc).contains_key(&about.game) {
                let _ = self.db.forget_copy(&id);
            } else {
                self.add_copied(id, about, false);
            }
        }
    }

    /// What goes on while sharing is off too: what ended is taken in.
    pub(super) fn finish_copying(&mut self) {
        let c = &mut self.sharing.copies;
        if let Some((pc, begun)) = c.beginning.as_ref().and_then(|(pc, rx)| Some((*pc, came(rx)?))) {
            c.beginning = None;
            let paired = self.sharing.pcs.iter().any(|p| p.id == pc);
            let mut not = vec![];
            for (name, begun) in begun.unwrap_or_default() {
                match begun {
                    // (The PC was removed meanwhile.)
                    Ok((id, about, _)) if !paired => c.left_over.push(LeftOver::new(&id, &about)),
                    Ok((id, about, size)) => {
                        if let Err(e) = self.db.add_copy(&id, &about) {
                            log::warn!("sharing: {e:#}");
                        }
                        c.rows.push(Row::new(id, about, size, false));
                    }
                    Err(stop) => {
                        not.push((name.clone(), stop_line(&stop)));
                        c.failed.push(Failed { pc, name, end: End::Here(stop) });
                    }
                }
            }
            self.copy_couldnt_begin(pc, &not);
        }
        let c = &mut self.sharing.copies;
        let over: Vec<_> = c.dropping.iter().filter_map(|(id, rx)| Some((id.clone(), came(rx)?))).collect();
        for (id, gone) in over {
            self.sharing.copies.dropping.retain(|d| d.0 != id);
            self.copy_went(&id, gone.unwrap_or_else(|| Err(Stop::Failed("it was cut off".into()))));
        }
        let ended = self.sharing.copies.now.as_ref().and_then(|n| came(&n.ended));
        if let Some(ended) = ended {
            let id = self.sharing.copies.now.take().map(|n| n.id).unwrap_or_default();
            let cut = || Ended { copy: None, end: Err(End::Here(Stop::Failed("it was cut off".into()))), add: None };
            self.copy_ended(&id, ended.unwrap_or_else(cut));
        }
        self.poll_added();
        self.look_for_copied();
        self.tell_what_is_here();
    }

    /// Games that were copied get into the library: at once, but not anew for each of many small ones.
    fn look_for_copied(&mut self) {
        let c = &mut self.sharing.copies;
        let soon = || c.scanned.is_none_or(|t| t.elapsed() >= SCAN_AGAIN);
        if !c.unseen {
            return;
        }
        if c.more_come(self.sharing.service.is_some()) && !soon() {
            return self.ctx().request_repaint_after(SCAN_AGAIN);
        }
        (c.unseen, c.scanned) = (false, Some(Instant::now()));
        // (Tests never scan the machine.)
        if !cfg!(test) {
            self.rescan_local_libraries();
        }
    }

    fn copy_went(&mut self, id: &str, gone: Result<Vec<String>, Stop>) {
        match gone {
            Ok(stay) => {
                if !stay.is_empty() {
                    let stay = crate::sharing_app::saves::some_names(&stay);
                    self.notify_long(format!("These files stay, as they were changed since: {stay}"));
                }
                self.copy_is_gone(id);
            }
            Err(stop) => {
                let c = &mut self.sharing.copies;
                if let Some(l) = c.left_over.iter_mut().find(|l| l.id == id) {
                    l.why = Some(stop);
                } else if let Some(r) = c.row_mut(id) {
                    r.stands = Stands::Stuck(End::Here(stop));
                }
            }
        }
    }

    fn copy_ended(&mut self, id: &str, ended: Ended) {
        let c = &mut self.sharing.copies;
        let unwanted = c.unwanted.take_if(|u| u == id).is_some();
        let Ended { copy, end, add } = ended;
        let end = match (end, copy.as_ref().map(Copy::about).filter(|a| !a.rom)) {
            (Ok(_), Some(about)) => {
                // (What the library notes of the copy stays until it has the game.)
                c.rows.retain(|r| r.id != id);
                c.left_over.retain(|l| l.id != id);
                // (The game may have changed there since the copy began, and with it what starts it.)
                if let Err(e) = self.db.add_copy(id, about) {
                    log::warn!("sharing: {e:#}");
                }
                return self.add_copied(id.into(), about.clone(), true);
            }
            (Ok(main), None) => return self.copy_is_here(id, main, add),
            (Err(end), _) => end,
        };
        if unwanted {
            c.open = copy;
            return self.remove_what_came(id);
        }
        // (None: its PC was removed meanwhile.)
        let Some(r) = c.row_mut(id) else { return };
        r.got = copy.as_ref().map(|o| o.progress().0).or(r.got);
        r.stands = match end {
            End::Here(Stop::Stopped) => Stands::Next,
            End::There(not @ Not::Connected) => Stands::Until(Instant::now() + AGAIN, not),
            End::There(not @ Not::No(No::Running)) => Stands::Until(Instant::now() + PLAYED, not),
            // (It was given up before, and that was cut.)
            End::Here(Stop::GivenUp) => {
                (r.stands, r.gives_up) = (Stands::Goes, true);
                return self.remove_what_came(id);
            }
            end => Stands::Stuck(end),
        };
        let stuck = match &r.stands {
            Stands::Stuck(end) => Some((r.about.name.clone(), r.about.pc, end.clone())),
            _ => None,
        };
        let goes_on = r.goes_on() && self.sharing.service.is_some();
        c.open = copy.filter(|_| goes_on);
        // (It needs the player, who may be anywhere by now.)
        if let Some((name, pc, end)) = stuck {
            self.notify_long(format!("{name} isn't copied yet: {}", end_line(&end, &self.pc_named(pc))));
        }
    }

    /// All of an emulated game is in its place, also when its PC was removed or the player gave it up at the last moment.
    fn copy_is_here(&mut self, id: &str, main: PathBuf, add: Option<PathBuf>) {
        let c = &mut self.sharing.copies;
        c.unseen = true;
        let left = c.left_over.iter().find(|l| l.id == id).map(|l| l.name.clone());
        let mut name = left.unwrap_or_else(|| "The game".into());
        if let Some(about) = c.row(id).map(|r| r.about.clone()) {
            name = about.name.clone();
            let About { pc, game, name, into, saves, .. } = about;
            let copy = id.into();
            let entry = self.entry_of(pc, game);
            let start = Start::Rom;
            let done = Done { pc, game, name, main, into, copy, proton: None, entry, saves, start };
            self.sharing.copies.done.push(done);
            if saves {
                self.saves_of_copied(pc, game);
            }
        }
        self.copy_is_gone(id);
        if let Some(dir) = add {
            self.romm_add_rom_folder(dir);
        }
        self.tell_it_is_here(name, None);
    }

    /// Per frame while sharing runs: one copy at a time, and none while a game runs here.
    pub(super) fn poll_copies(&mut self) {
        self.read_copies();
        self.finish_copying();
        self.poll_page();
        self.get_wanted_saves();
        self.tell_of_saves();
        let plays = !self.launcher.active_games().is_empty();
        if let Some(n) = &self.sharing.copies.now {
            if plays {
                n.control.stop();
            }
            // (The tray says how far it is, also while no window is drawn.)
            self.ctx().request_repaint_after(Duration::from_secs(2));
            return;
        }
        if plays || self.no_launch {
            return;
        }
        let now = Instant::now();
        let ready = |r: &&Row| r.goes_on() && !matches!(r.stands, Stands::Until(at, _) if at > now);
        let next = self.sharing.copies.rows.iter().filter(ready).find(|r| self.connected_to(r.about.pc));
        let Some((id, about, size, fewer)) = next.map(|r| (r.id.clone(), r.about.clone(), r.size, r.fewer)) else {
            let at = self.sharing.copies.rows.iter().filter_map(|r| match r.stands {
                Stands::Until(at, _) if !r.paused => at.checked_duration_since(now),
                _ => None,
            });
            if let Some(after) = at.min() {
                self.ctx().request_repaint_after(after);
            }
            return;
        };
        let Some(asker) = self.asker(about.pc) else { return };
        let control = Control::default();
        if fewer {
            control.take_fewer();
        }
        let open = self.sharing.copies.open.take().filter(|c| c.id() == id);
        let (ctx, data) = (self.scan_ctx_here(), self.paths.data_dir.clone());
        let (its, there) = (id.clone(), There { asker, game: about.game, control: control.clone() });
        let ended = aside(self.ctx(), move || {
            // (Reading what is here already takes a while too.)
            let on = &mut |read| {
                there.control.at((read, size));
                !there.control.stopped()
            };
            let mut copy = match open.map_or_else(|| Copy::go_on(&data, &its, on), Ok) {
                Ok(c) => c,
                Err(stop) => return Ended { copy: None, end: Err(End::Here(stop)), add: None },
            };
            let end = run(&mut copy, &there, &there.control).map_err(|e| match e {
                End::Here(Stop::Failed(_)) if !about.into.is_dir() => End::Here(Stop::NoFolder(about.into.clone())),
                e => e,
            });
            let add = end.as_ref().ok().filter(|_| about.rom).and_then(|_| folder_to_add(&ctx, &about.into));
            Ended { copy: Some(copy), end, add }
        });
        if let Some(r) = self.sharing.copies.row_mut(&id) {
            (r.stands, r.fewer) = (Stands::Next, false);
        }
        self.sharing.copies.now = Some(Running { id, control, ended });
    }

    pub(crate) fn connected_to(&self, pc: i64) -> bool {
        let key = self.sharing.pcs.iter().find(|p| p.id == pc).map(|p| p.key);
        let status = self.sharing.status();
        key.zip(status).is_some_and(|(key, s)| s.pcs.get(&key).is_some_and(|p| p.connected))
    }

    /// The page was opened a moment too soon: the PC is asked again once it is there. (Not at once each time, should it
    /// say so again.)
    fn ask_those_that_came(&mut self) {
        let gone = |(pc, s): (&i64, &Shelf)| match s {
            Shelf::Not(Not::Connected, at) => Some((*pc, at.elapsed())),
            _ => None,
        };
        let gone: Vec<_> = self.sharing.copies.shelves.iter().filter_map(gone).collect();
        for (pc, since) in gone {
            match self.connected_to(pc) {
                false => {}
                true if since >= ASK_AGAIN => self.look_at_games(pc),
                true => self.ctx().request_repaint_after(ASK_AGAIN),
            }
        }
    }

    fn poll_page(&mut self) {
        self.ask_those_that_came();
        let c = &mut self.sharing.copies;
        for shelf in c.shelves.values_mut() {
            if let Shelf::Asked(rx) = shelf
                && let Some(said) = came(rx)
            {
                *shelf = match said.unwrap_or(Err(Not::Connected)) {
                    Ok(games) => Shelf::Here(games),
                    Err(not) => Shelf::Not(not, Instant::now()),
                };
            }
        }
        if let Some(l) = &mut c.look
            && let Some(plans) = l.coming.as_ref().and_then(came)
        {
            l.coming = None;
            (l.plans, l.protons) = plans.unwrap_or_default();
        }
    }

    /// The game that comes right now, how much of it is here in percent, and the PC it comes from.
    pub(crate) fn copying_now(&self) -> Option<(&str, u64, i64)> {
        let c = &self.sharing.copies;
        let n = c.now.as_ref()?;
        let about = &c.row(&n.id)?.about;
        let (bytes, of) = n.control.now();
        Some((&about.name, percent(bytes, of), about.pc))
    }

    /// How the copies stand, in a few words (the tray). None: there are none.
    pub(crate) fn copying_line(&self) -> Option<String> {
        let c = &self.sharing.copies;
        if c.now.is_some() {
            return self.copying_now().map(|(name, part, _)| format!("copying {name}, {part} %"));
        }
        // (While sharing is off nothing is waited for.)
        let waits = self.sharing.service.is_some() && c.rows.iter().any(Row::goes_on);
        waits.then(|| "games to copy are waiting".to_string())
    }

    /// How a copy stands, in a word or two: [`AppState::copy_line`] has it in full.
    pub(crate) fn copy_state(&self, r: &Row) -> String {
        if let Some((bytes, of)) = self.sharing.copies.progress(&r.id) {
            return format!("{} %", percent(bytes, of));
        }
        match self.copy_line(r) {
            (_, true) => "Needs you",
            _ if r.paused => "Paused",
            _ => "Waits",
        }
        .into()
    }

    /// How a copy stands, for the page; true: the player has to do something.
    pub(crate) fn copy_line(&self, r: &Row) -> (String, bool) {
        let pc = self.sharing.pcs.iter().find(|p| p.id == r.about.pc).map_or("the other PC", |p| p.name.as_str());
        if let Some((bytes, of)) = self.sharing.copies.progress(&r.id) {
            let of = if of == 0 { r.size } else { of };
            return (format!("Copying, {} % of {}", percent(bytes, of), size_label(of)), false);
        }
        let line = match &r.stands {
            Stands::Goes => "Being removed…".into(),
            Stands::Stuck(end) if r.gives_up => {
                return (format!("It couldn't be removed: {}", end_line(end, pc)), true);
            }
            Stands::Stuck(end) => return (end_line(end, pc), true),
            _ if r.paused => "Paused".into(),
            _ if self.long_away(r.about.pc) => {
                let ask = "Remove it if you don't want this game any more.";
                return (format!("{pc} wasn't there for more than 30 days. {ask}"), true);
            }
            _ if !self.launcher.active_games().is_empty() => "Waits while you play".into(),
            Stands::Until(_, Not::No(No::Running)) => format!("Waits while a game runs on {pc}"),
            _ if !self.connected_to(r.about.pc) => format!("Waits for {pc}"),
            _ => "Waits for its turn".into(),
        };
        let so_far =
            r.got.filter(|g| *g > 0).map(|g| format!(" ({} of {} are here)", size_label(g), size_label(r.size)));
        (line + &so_far.unwrap_or_default(), false)
    }
}

fn percent(bytes: u64, of: u64) -> u64 {
    (u128::from(bytes) * 100 / u128::from(of.max(1))).min(100) as u64
}

/// What `game` consists of there, and its console. (None: it is a PC game.)
fn find(asker: &Asker, game: &Shown, stop: &AtomicBool) -> Result<(Listed, Option<&'static platforms::Platform>), End> {
    let console = match &game.told.rom {
        Some(r) => Some(platforms::by_id(&r.console).ok_or(End::There(Not::Older))?),
        None => None,
    };
    let said = asker.game_files(game.told.id);
    loop {
        match said.recv_timeout(LOOK) {
            Ok(said) => {
                let listed = said.map_err(End::There)?;
                // (Before its names are shown.)
                take::could_be(&listed.entries, &listed.main, console.is_some()).map_err(End::Here)?;
                return Ok((listed, console));
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => {
                return Err(End::Here(Stop::Stopped));
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err(End::There(Not::Connected)),
        }
    }
}

/// The folder to add to the ROM folders, so that a game in the console's folder `into` is found. None: it is already.
fn folder_to_add(ctx: &ScanContext, into: &Path) -> Option<PathBuf> {
    if covered(&collect(ctx, &Env::real(ctx)), into) {
        return None;
    }
    into.parent().map(Path::to_path_buf)
}

/// What is in the way, in the player's words.
pub fn end_line(end: &End, pc: &str) -> String {
    // (Names of files on the other PC are in it.)
    fit_to_show(&the_end_line(end, pc))
}

/// Text with names from the other PC in it, without what turns a line around or breaks it.
pub fn fit_to_show(text: &str) -> String {
    clean_text(text, 4_000).unwrap_or_default()
}

fn the_end_line(end: &End, pc: &str) -> String {
    match end {
        End::Here(stop) => stop_line(stop),
        End::Fewer(gone) => format!(
            "The game's files on {pc} changed. These aren't there under that name any more: {}. Copy it as it is there now?",
            crate::sharing_app::saves::some_names(gone)
        ),
        End::There(not) => match not {
            Not::Connected => format!("{pc} isn't connected."),
            Not::Older => format!("{pc} has another version of Lodestar. Update Lodestar on both PCs."),
            Not::No(No::Off) => {
                format!(
                    "{pc} doesn't give this PC such games. Turn that on there: Settings, Share between PCs, under this PC's name."
                )
            }
            Not::No(No::NotThere) => format!("The game isn't on {pc} any more."),
            Not::No(No::Installed) => {
                format!(
                    "It is installed inside the emulator on {pc}, and can't be copied. Install it here the same way."
                )
            }
            Not::No(No::Private) => "It belongs to that PC only (a key, a licence or a BIOS file).".into(),
            Not::No(No::Running) => format!("A game runs on {pc}."),
            Not::No(No::FolderUnclear) => {
                format!(
                    "It isn't clear which folder the game is in. On {pc}, choose this game's folder first (Edit, Installation)."
                )
            }
            Not::No(No::FolderWide) => {
                format!("Its folder on {pc} holds many other things too. Move the game into a folder of its own there.")
            }
            Not::No(No::FolderPrefix) => {
                format!(
                    "On {pc} the game's files can't be told from the rest of a Windows folder of Wine or Proton. Install \
                     the game here instead."
                )
            }
            Not::No(No::FolderBesideStore) => {
                format!(
                    "On {pc} a store's launcher is in the same Windows folder, so this may be that store's game. Install \
                     it here instead."
                )
            }
            Not::No(No::FolderShared) => {
                format!(
                    "Another game is in the same folder on {pc}. If this only sets that game up, copy the game itself. \
                     Otherwise install it here."
                )
            }
            Not::No(No::FolderStore) => "It belongs to a store's launcher. Install it from there.".into(),
            Not::No(No::Java) => "Java games can't be copied yet.".into(),
            Not::No(No::Another) => {
                format!("Another program on {pc} runs it, and that one can't be copied. Install the game here instead.")
            }
            Not::No(_) => format!("Its files on {pc} can't be copied."),
            Not::Room(need, free) => stop_line(&Stop::Room(*need, *free)),
            Not::Failed(e) => format!("It didn't work: {e}."),
        },
    }
}

fn stop_line(stop: &Stop) -> String {
    match stop {
        Stop::Room(need, free) => {
            format!("There isn't enough room: {} are needed, {} are free.", size_label(*need), size_label(*free))
        }
        Stop::Taken(what) => {
            format!("{what} is there already. Nothing of yours is replaced or renamed, so the game isn't copied.")
        }
        Stop::Prefixes => {
            "In that folder, Lodestar keeps the Windows folders of games under the same name. Choose another folder."
                .into()
        }
        Stop::Alike(a, b) => {
            format!("The drive takes {a} and {b} for the same file. Choose a folder on another drive.")
        }
        Stop::Special(what) => format!("The drive can't hold a file called {what}. Choose a folder on another drive."),
        Stop::LongName(what) => format!("The name {what} is too long for the drive. Choose a folder on another drive."),
        Stop::LargeFile(what) => format!("{what} is too large for the drive. Choose a folder on another drive."),
        Stop::NoLinks => "The drive can't hold the links the game needs. Choose a folder on another drive.".into(),
        Stop::NoPrograms => "Nothing on that drive can be started. Choose a folder on another drive.".into(),
        Stop::NoStart => "Lodestar can't tell what starts it.".into(),
        Stop::OldLinux => "Copying games needs a newer Linux than this PC has.".into(),
        Stop::NoFolder(at) => format!("{} can't be reached. Is its drive plugged in?", at.display()),
        Stop::Odd(_) => "The other PC names files that aren't a game's. Nothing is copied.".into(),
        Stop::Again | Stop::Stopped => "It was stopped.".into(),
        Stop::GivenUp => "It isn't removed completely yet.".into(),
        Stop::Failed(e) => format!("It didn't work: {e}."),
    }
}

mod pc;
pub use pc::own_folder;
#[cfg(test)]
pub(in crate::sharing_app) mod tests;
