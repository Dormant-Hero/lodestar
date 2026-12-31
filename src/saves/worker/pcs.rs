//! A game's saves on their way to another of the player's PCs, or from one (`received`): the jobs for it. Each
//! answers on a channel of its own, as one side of an exchange waits for it.
//!
//! Only the PC that gets saves changes its own. It compares first ([`What::Compare`]), and right before anything is
//! replaced both PCs' saves are still those that were compared ([`What::Take`]).

use super::*;
use crate::saves::aim::{self, Aim};
use crate::saves::archive::{Index, RootIn};
use crate::saves::received::note::{self, Here, Mine, Note, Stand, State, Theirs};
use crate::saves::received::{self, Gathered, No};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug)]
pub struct Ask {
    pub game: GameInfo,
    pub what: What,
}

type Reply<T, E> = Sender<Result<T, E>>;
/// The other PC's saves are still the ones it sent, and it isn't changing them; or why not.
pub type Ready = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
pub enum What {
    /// Its saves as they are now, in a zip in `dir`, for another PC. None: they are `known`, which that PC has.
    Make { dir: PathBuf, known: Option<String>, reply: Reply<Option<Made>, No> },
    /// Whether they are still `digest`, with nothing that may write them.
    Still { digest: String, reply: Reply<(), No> },
    /// Which they are now, and how they look, for telling another PC. None: they look as when `seen`. (What was
    /// read of a file that didn't change since counts: whoever goes by it looks at the files themselves.)
    State { seen: Option<Seen>, reply: Reply<Option<(State, Seen)>, No> },
    /// Whether those of another PC could be put here at all. How many files there are now.
    Look { reply: Reply<usize, No> },
    /// How those of another PC stand to them. Changes nothing.
    Compare { came: Came, reply: Reply<Compared, Cant> },
    /// Put those of another PC in their place, when the saves here are still `shown`. `asked`: the player chose
    /// them; else only when nothing speaks against it.
    Take { came: Came, shown: String, asked: bool, ready: Ready, reply: Reply<Taken, Cant> },
}

impl std::fmt::Debug for What {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            What::Make { .. } => "Make",
            What::Still { .. } => "Still",
            What::State { .. } => "State",
            What::Look { .. } => "Look",
            What::Compare { .. } => "Compare",
            What::Take { .. } => "Take",
        })
    }
}

/// A game's saves, zipped for another PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub zip: PathBuf,
    pub size: u64,
    pub sha: String,
    pub state: State,
    /// The files beside them that aren't sent (settings): (folder in the zip, name).
    pub held: Vec<(usize, String)>,
    /// For the note, once that PC has them.
    pub mine: BTreeMap<String, Mine>,
}

/// Another PC's saves of a game, as they came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Came {
    pub zip: PathBuf,
    /// As that PC told it (what is in the zip counts more).
    pub state: State,
    pub held: Vec<(usize, String)>,
    /// What both had when they were last in step.
    pub note: Option<Note>,
}

/// A game's saves on one PC, for the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub files: usize,
    pub bytes: u64,
    /// When the newest was written (that PC's clock).
    pub newest: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compared {
    pub stand: Stand,
    pub here: Side,
    pub there: Side,
    /// The state of the saves here, for [`What::Take`].
    pub shown: String,
    /// The files here that would be put away if the player chose the other PC's.
    pub go: Vec<String>,
    /// The saves here, for a note that both are settled as they are.
    pub mine: BTreeMap<String, Mine>,
    pub theirs: State,
}

#[derive(Clone, Debug)]
pub struct Taken {
    pub restored: Restored,
    /// The saves here now, for the note.
    pub mine: BTreeMap<String, Mine>,
    pub theirs: State,
    /// The same in short, for the other PC's note.
    pub state: State,
    pub tidy: Tidy,
}

/// Why another PC's saves weren't compared, or put in place. Nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cant {
    /// Something about the saves here.
    Here(No),
    /// A program is among what came, or it can't be read.
    Bad(String),
    /// The game has to be started once here first.
    StartFirst,
    /// Where they go here can't be told.
    Where,
    /// The saves here changed since they were compared, or something came up since: to be asked anew.
    Changed,
    /// What the restore says.
    Failed(String),
}

/// What [`Restoring`] does besides for another PC's saves.
pub(super) struct Taking<'a> {
    pub whole: Vec<RootIn>,
    pub away: Vec<PathBuf>,
    pub asked: bool,
    pub still: &'a dyn Fn(Option<&Index>) -> Result<(), String>,
}

impl Taking<'_> {
    pub fn still(&self, made: Option<&Index>) -> Result<(), String> {
        (self.still)(made)
    }
}

/// The job couldn't take the lock.
pub(super) fn busy(ask: Ask) {
    refuse(ask.what, No::Busy);
}

fn refuse(what: What, no: No) {
    match what {
        What::Make { reply, .. } => {
            let _ = reply.send(Err(no));
        }
        What::Still { reply, .. } => {
            let _ = reply.send(Err(no));
        }
        What::State { reply, .. } => {
            let _ = reply.send(Err(no));
        }
        What::Look { reply } => {
            let _ = reply.send(Err(no));
        }
        What::Compare { reply, .. } => {
            let _ = reply.send(Err(Cant::Here(no)));
        }
        What::Take { reply, .. } => {
            let _ = reply.send(Err(Cant::Here(no)));
        }
    }
}

/// Do `ask`. (A reply nobody waits for any more is nothing to say.)
pub(super) fn answer(ctx: &Ctx, ask: Ask, list: &mut Option<(PathBuf, Manifest)>, running: &Mutex<HashSet<GameId>>) {
    let Ask { game, what } = ask;
    // (An earlier restore isn't finished yet: the saves here may be half of one.)
    if restore::unfinished(&ctx.journal_dir(), &HashSet::new()) {
        return refuse(what, No::Busy);
    }
    if let What::State { seen: Some(seen), reply } = &what
        && !seen.differs()
    {
        let _ = reply.send(Ok(None));
        return;
    }
    let mut env = ctx.env();
    env.read_steam_cloud(game.steam_appid);
    let pc = OnePc { ctx, game: &game, env: &env, m: the_list(ctx, list), running };
    match what {
        What::Make { dir, known, reply } => {
            let _ = reply.send(pc.make(&dir, known.as_deref()));
        }
        What::Still { digest, reply } => {
            let _ = reply.send(pc.still(&digest));
        }
        What::State { reply, .. } => {
            let _ = reply.send(pc.state().map(Some));
        }
        What::Look { reply } => {
            let _ = reply.send(pc.gathered().map(|g| g.plan.roots.iter().map(|r| r.files.len()).sum()));
        }
        What::Compare { came, reply } => {
            let _ = reply.send(pc.stand(&came).map(|s| s.compared));
        }
        What::Take { came, shown, asked, ready, reply } => {
            let _ = reply.send(pc.take(&came, &shown, asked, &ready));
        }
    }
}

struct OnePc<'a> {
    ctx: &'a Ctx,
    game: &'a GameInfo,
    env: &'a Env,
    m: Option<&'a Manifest>,
    running: &'a Mutex<HashSet<GameId>>,
}

/// A file as it was when it was read: size, times and number, and what it had in it.
type Read = ((u64, i64, i64, i64, i64, u64), String);

/// So many files are remembered.
const READ_MOST: usize = 20_000;

/// The checksum of `path`, from the last time when it looks the same. Before a game starts there is a second to say
/// which saves are here.
fn sha_as_read(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    thread_local!(static READ: std::cell::RefCell<HashMap<PathBuf, Read>> = Default::default());
    let look = || std::fs::symlink_metadata(path).ok();
    let as_now = |m: std::fs::Metadata| (m.size(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec(), m.ino());
    let before = look().map(as_now)?;
    let known = READ.with_borrow(|r| r.get(path).filter(|r| r.0 == before).map(|r| r.1.clone()));
    if known.is_some() {
        return known;
    }
    let sha = archive::sha_file(path)?;
    if look().map(as_now) == Some(before) {
        READ.with_borrow_mut(|r| {
            if r.len() >= READ_MOST {
                r.clear();
            }
            r.insert(path.to_path_buf(), (before, sha.clone()));
        });
    }
    Some(sha)
}

/// Which files are a game's saves, where links lead: those that are for sure, and those that may be.
#[derive(Clone, Debug, Default)]
pub struct ItsSaves {
    pub sure: HashSet<PathBuf>,
    pub maybe: HashSet<PathBuf>,
    /// Folders no game's own folder holds or is in: Lodestar's, its backups, Steam's.
    pub never: Vec<PathBuf>,
}

/// … on this PC.
pub fn never_a_games(env: &Env) -> Vec<PathBuf> {
    let mut never: Vec<PathBuf> = env.never.iter().chain(&env.steam_roots).cloned().collect();
    // (A library may be a whole drive, with other games beside it.)
    never.extend(env.steam_libraries.iter().map(|l| l.join("steamapps")));
    never.extend(env.heroic.iter().chain(&env.epic).cloned());
    never
}

/// … of the PC game `g`. (Reads the list and looks through folders: not on the app's own thread.)
pub fn its_saves(ctx: &Ctx, env: &Env, g: &GameInfo) -> ItsSaves {
    let m = manifest::load(&ctx.paths.cache_dir);
    let l = find::locate(g, env, m.as_ref());
    let mut out = ItsSaves { never: never_a_games(env), ..Default::default() };
    // (Only what the game came with is no save.)
    if l.shipped {
        return out;
    }
    let judged = judge(g, env, m.as_ref(), &ctx.folder);
    let sure =
        matches!(judged, None | Some(Judged::Right)) && !l.guessed && !l.found.too_many && l.found.unread.is_empty();
    for (root, files) in &l.found.roots {
        let name = |f: &Path| f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // (Then it is the game itself that was taken for its saves.)
        let with_programs = files.iter().any(|f| received::is_program(&name(f)));
        let its = files.iter().map(|f| root.join(f));
        let its = its.filter(|f| !l.settings.contains(f) && !crate::saves::names::surely_no_save(&name(f)));
        let to = if sure && !with_programs { &mut out.sure } else { &mut out.maybe };
        to.extend(its.filter_map(|f| f.canonicalize().ok()));
    }
    out
}

/// Another PC's saves beside those here.
struct Beside {
    compared: Compared,
    index: Index,
    aim: Aim,
    gathered: Gathered,
    here: Vec<Here>,
    theirs: Vec<Theirs>,
    /// The files here that go: without a question, and with one.
    away: Vec<PathBuf>,
    away_asked: Vec<PathBuf>,
}

impl OnePc<'_> {
    /// The saves here; also none.
    fn gathered(&self) -> Result<Gathered, No> {
        let judged = judge(self.game, self.env, self.m, &self.ctx.folder);
        if matches!(judged, Some(Judged::Wrong(_))) {
            return Err(No::NotSure);
        }
        received::gather(self.game, self.env, self.m, &self.ctx.cloud_backed, now())
    }

    /// Nothing that may write the saves runs, nor was one written just now.
    fn quiet(&self, g: &Gathered) -> Result<(), No> {
        if self.running.lock().contains(&self.game.id) {
            return Err(No::Running);
        }
        let at = &g.at;
        let mut dirs: Vec<PathBuf> = at.prefix.iter().cloned().collect();
        dirs.extend(find::game_folders(at, self.env));
        dirs.extend(at.emu.iter().flat_map(|e| e.programs.iter().cloned()));
        // (In a folder others share, only the game's files.)
        let shared = |r: &&RootIn| self.game.emu.is_some() || find::shared_folder(self.env, &r.path);
        let (some, whole): (Vec<&RootIn>, Vec<&RootIn>) = g.plan.roots.iter().partition(shared);
        let mut roots: Vec<PathBuf> = whole.iter().map(|r| r.path.clone()).collect();
        roots.extend(some.iter().flat_map(|r| r.files.iter().map(|f| r.path.join(f))));
        let mut watch = Watch::of(&roots, dirs, self.game.steam_appid, &self.env.home);
        watch.named = at.emu.as_ref().and_then(|e| Watch::named(e, &self.env.home));
        if process_in(Path::new("/proc"), &watch).is_some() {
            return Err(No::Running);
        }
        if g.just_changed(now()) { Err(No::JustChanged) } else { Ok(()) }
    }

    /// The saves here, to be sent: known to be the game's, and nothing writes them.
    fn to_send(&self) -> Result<(Gathered, Vec<Here>), No> {
        let g = self.sendable()?;
        let here = g.here().ok_or(No::Unread)?;
        Ok((g, here))
    }

    /// The same, none of them read yet.
    fn sendable(&self) -> Result<Gathered, No> {
        let judged = judge(self.game, self.env, self.m, &self.ctx.folder);
        let g = self.gathered()?;
        if g.plan.roots.is_empty() {
            return Err(No::Empty);
        }
        if judged.is_some_and(|j| j != Judged::Right) {
            return Err(No::NotSure);
        }
        self.quiet(&g)?;
        Ok(g)
    }

    fn state(&self) -> Result<(State, Seen), No> {
        let g = self.sendable()?;
        let seen = see(self.game, self.env, &g.at);
        let here = g.here_by(&mut sha_as_read).ok_or(No::Unread)?;
        if received::any_program(&here) {
            return Err(No::Program);
        }
        Ok((self.in_full(received::state_of(&here), &g), seen))
    }

    /// When the player last put a backup of the game back by hand.
    fn by_hand(&self) -> Option<i64> {
        self.ctx.put_back_at(&self.game.game)
    }

    /// `state` with what isn't seen from the files.
    fn in_full(&self, state: State, g: &Gathered) -> State {
        State { by_hand: self.by_hand(), place: received::place(g.at.prefix.as_deref()), ..state }
    }

    fn make(&self, dir: &Path, known: Option<&str>) -> Result<Option<Made>, No> {
        let (g, here) = self.to_send()?;
        if received::any_program(&here) {
            return Err(No::Program);
        }
        let mut state = received::state_of(&here);
        if known == Some(state.digest.as_str()) {
            return Ok(None);
        }
        std::fs::create_dir_all(dir).map_err(|_| No::Failed)?;
        let zip = (1..10_000).map(|n| dir.join(format!("{n}.zip"))).find(|p| !p.exists()).ok_or(No::Failed)?;
        let about = archive::About { for_other_pc: true, ..g.about.clone() };
        let index = archive::write_about(&zip, &g.plan, &about).map_err(|e| {
            // (Not why: it may name a folder.)
            log::warn!("saves for another PC couldn't be packed");
            if matches!(e, archive::Error::Changing(_)) { No::JustChanged } else { No::Failed }
        })?;
        // (A file with a name no backup can store isn't in it, and one may have changed since it was read.)
        let sent = received::state_in(&index);
        let size = std::fs::symlink_metadata(&zip).map(|m| m.len());
        let (Ok(size), Some(sha), true) = (size, archive::sha_file(&zip), sent.digest == state.digest) else {
            let _ = std::fs::remove_file(&zip);
            return Err(No::JustChanged);
        };
        state = self.in_full(state, &g);
        Ok(Some(Made { zip, size, sha, state, held: g.held, mine: received::sent(&index) }))
    }

    fn still(&self, digest: &str) -> Result<(), No> {
        let (_, here) = self.to_send()?;
        if received::state_of(&here).digest == digest { Ok(()) } else { Err(No::JustChanged) }
    }

    /// What came beside what is here. It is read whole and checked.
    fn stand(&self, came: &Came) -> Result<Beside, Cant> {
        let bad = |e: String| Cant::Bad(e);
        let index = archive::verify_received(&came.zip).map_err(|e| bad(e.to_string()))?;
        if index.format > archive::FORMAT {
            return Err(bad(restore::Error::Newer.to_string()));
        }
        if index.files.is_empty() {
            return Err(bad("there are no saves in it".into()));
        }
        // (None is sent. One that came all the same would go back file by file here.)
        if !index.whole.is_empty() {
            return Err(bad("they are whole save folders, which can't be shared between PCs yet".into()));
        }
        if let Some(f) = index.files.iter().find(|f| !received::plain_name(&f.rel)) {
            return Err(bad(format!("{:?} isn't a plain file name", f.rel)));
        }
        if let Some(p) = received::program_in(&came.zip, &index).map_err(|e| bad(e.to_string()))? {
            return Err(bad(format!("{p} is a program, not a save")));
        }
        let console = self.game.emu.as_ref().map_or("", |e| e.console());
        if index.console != console {
            return Err(bad("they are for another console".into()));
        }
        let gathered = self.gathered().map_err(Cant::Here)?;
        self.quiet(&gathered).map_err(Cant::Here)?;
        let here = gathered.here().ok_or(Cant::Here(No::Unread))?;

        let neutral = received::neutral(&index, &self.env.home).ok_or(Cant::Where)?;
        let mut aim = aim::aim(self.game, self.env, self.m, &neutral);
        if !aim.offers.is_empty() || !aim.two.is_empty() || !aim.left.is_empty() {
            return Err(Cant::Where);
        }
        let roots = match &aim.roots {
            Ok(r) => r.clone(),
            Err(restore::Error::StartFirst(_)) => return Err(Cant::StartFirst),
            // (Of an emulated game: another core, or the file is the whole game.)
            Err(e) if self.game.emu.is_some() => return Err(Cant::Failed(e.to_string())),
            Err(_) => return Err(Cant::Where),
        };
        received::narrow(&mut aim.places, self.game, self.env, &gathered.at);
        self.allowed(&index, &roots, &aim.places)?;

        let ci = self.game.ignores_case(gathered.at.prefix.is_some());
        let real = |p: PathBuf| restore::resolve_ci(&p, ci).map_err(|e| Cant::Failed(e.to_string()));
        let saves: HashSet<&PathBuf> = here.iter().map(|h| &h.path).collect();
        let mut theirs = vec![];
        for f in &index.files {
            let path = real(Path::new(&roots[f.root].path).join(&f.rel))?;
            let over = !saves.contains(&path)
                && std::fs::symlink_metadata(&path).is_ok()
                && archive::sha_file(&path).as_deref() != Some(&f.sha256);
            theirs.push(Theirs { path, sha: f.sha256.clone(), over });
        }
        let mut state = received::state_in(&index);
        (state.by_hand, state.place) = (came.state.by_hand, came.state.place.clone());

        // What that PC says it has beside them (settings) isn't missing there.
        let mut held = BTreeSet::new();
        for (root, name) in &came.held {
            if let Some(r) = roots.get(*root)
                && received::plain_name(name)
            {
                held.insert(real(Path::new(&r.path).join(name))?);
            }
        }
        let own: Vec<PathBuf> = roots
            .iter()
            .map(|r| PathBuf::from(&r.path))
            .filter(|r| !aim.places.shared_root(r))
            .map(real)
            .collect::<Result<_, _>>()?;
        let may_go = |h: &Here| own.iter().any(|r| h.path.starts_with(r)) && !held.contains(&h.path);
        let note = came.note.as_ref();
        let away = note::put_away(note, &here, &theirs, false, may_go);
        let away_asked = note::put_away(note, &here, &theirs, true, may_go);
        let stand = note::stand(note, &here, &theirs, &state, &away, self.by_hand());

        let same: BTreeMap<&PathBuf, &str> = theirs.iter().map(|t| (&t.path, t.sha.as_str())).collect();
        let mine =
            |h: &Here| (h.name.clone(), Mine { sha: h.sha.clone(), both: same.get(&h.path) == Some(&h.sha.as_str()) });
        let newest = here.iter().filter_map(|h| {
            use std::os::unix::fs::MetadataExt;
            std::fs::symlink_metadata(&h.path).ok().map(|m| m.mtime())
        });
        let shown = received::state_of(&here);
        let compared = Compared {
            stand,
            here: Side { files: shown.files, bytes: shown.bytes, newest: newest.max() },
            there: Side { files: state.files, bytes: state.bytes, newest: index.files.iter().map(|f| f.mtime).max() },
            shown: shown.digest,
            go: away_asked.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect(),
            mine: here.iter().map(mine).collect(),
            theirs: state,
        };
        Ok(Beside { compared, index, aim, gathered, here, theirs, away, away_asked })
    }

    /// Every file goes where the game is known to save.
    fn allowed(&self, index: &Index, roots: &[archive::RootRec], places: &find::Places) -> Result<(), Cant> {
        for (n, r) in roots.iter().enumerate() {
            let root = Path::new(&r.path);
            let its = |f: &archive::FileRec| places.holds_file(&root.join(&f.rel));
            let ok = if places.shared_root(root) {
                index.files.iter().filter(|f| f.root == n).all(its)
            } else {
                places.hold(root)
            };
            if !ok {
                return Err(Cant::Where);
            }
        }
        Ok(())
    }

    fn take(&self, came: &Came, shown: &str, asked: bool, ready: &Ready) -> Result<Taken, Cant> {
        if self.ctx.away().is_some() {
            return Err(Cant::Failed(crate::saves::away::line(&self.ctx.folder, &self.ctx.paths.home)));
        }
        let b = self.stand(came)?;
        let may = match &b.compared.stand {
            Stand::Newer => true,
            Stand::Equal => {
                let state = self.in_full(received::state_of(&b.here), &b.gathered);
                let (mine, theirs) = (b.compared.mine, b.compared.theirs);
                let restored = Restored { same: true, ..Default::default() };
                return Ok(Taken { restored, mine, theirs, state, tidy: Tidy::default() });
            }
            _ => asked,
        };
        if !may || b.compared.shown != shown {
            return Err(Cant::Changed);
        }
        let still = |made: Option<&Index>| {
            let changed = || "The saves here changed just now.".to_string();
            // All that is here is in the copy that was just made, and it is what was compared.
            let copied: HashSet<(PathBuf, &str)> =
                made.iter().flat_map(|i| &i.files).filter_map(|f| Some((made?.dest(f)?, f.sha256.as_str()))).collect();
            let now = self.gathered().ok().and_then(|g| g.here()).ok_or_else(changed)?;
            if received::state_of(&now).digest != shown
                || now.iter().any(|h| !copied.contains(&(h.path.clone(), h.sha.as_str())))
            {
                return Err(changed());
            }
            ready()
        };
        let away = if asked { b.away_asked } else { b.away };
        let pc = Taking { whole: b.gathered.whole.clone(), away: away.clone(), asked, still: &still };
        let (ctx, game, env) = (self.ctx, self.game, self.env);
        let of = Restoring { ctx, game, env, backup: &came.zip, index: &b.index, pc: Some(pc) };
        let restored = of.now(self.m, self.running, b.aim).0.map_err(Cant::Failed)?;
        let stay: Vec<PathBuf> = restored.undo.iter().cloned().collect();
        // (This game's are in their place, and what was there is in its copy.)
        ctx.limits.lock().busy.remove(&self.game.game.key());
        let tidy = ctx.tidy(self.m, &stay);
        if restored.undo.is_some() {
            ctx.note_folder();
        }

        // The note is of what was put there, not of what is there by now: that may have gone on already.
        let gone: HashSet<&PathBuf> = away.iter().collect();
        let mut set: BTreeMap<PathBuf, Mine> = Default::default();
        for h in b.here.iter().filter(|h| !gone.contains(&h.path)) {
            set.insert(h.path.clone(), Mine { sha: h.sha.clone(), both: false });
        }
        for t in &b.theirs {
            set.insert(t.path.clone(), Mine { sha: t.sha.clone(), both: true });
        }
        let after = self.gathered().map(|g| g.names()).unwrap_or_else(|_| {
            // (Can't be looked at now: under the names from before, and those there.)
            let mut names: BTreeMap<PathBuf, String> =
                b.theirs.iter().map(|t| t.path.clone()).zip(received::names_in(&b.index)).collect();
            names.extend(b.gathered.names());
            names
        });
        let named: BTreeMap<String, (Mine, u64)> = set
            .into_iter()
            .filter_map(|(p, m)| {
                let size = std::fs::symlink_metadata(&p).map_or(0, |m| m.len());
                Some((after.get(&p)?.clone(), (m, size)))
            })
            .collect();
        let state = State::of(named.iter().map(|(n, (m, size))| (n.as_str(), m.sha.as_str(), *size)));
        let state = self.in_full(state, &b.gathered);
        let mine = named.into_iter().map(|(n, (m, _))| (n, m)).collect();
        Ok(Taken { restored, mine, theirs: b.compared.theirs, state, tidy })
    }
}

#[cfg(test)]
mod tests;
