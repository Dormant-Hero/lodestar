//! PC games that are copied here: where they go, and how they get into the library.
//!
//! The other PC only names the file that starts the game. How it is started is worked out here, from that file, as Add
//! Game does it: never a command, an option or a variable from there. Nothing is started before the player presses Play.

use super::{Done, Found, Plan, Start, aside, came};
use crate::addgame::{
    ProgramInfo, ProgramKind, ProtonVersion, default_prefix_in, detect_program_in, find_umu, is_excluded_program,
    is_windows_name, program_at, proton_versions, windows_launch_with,
};
use crate::app::AppState;
use crate::edit_app::NewGame;
use crate::model::{Art, Game, GameId, LaunchSpec, Source, UserEdits};
use crate::saves::restore::free_space;
use crate::scan::ScanContext;
use crate::sharing::copy::journal::About;
use crate::sharing::copy::list::{Entry, What, is_where_prefixes_go};
use crate::sharing::copy::run::End;
use crate::sharing::copy::take::Stop;
use crate::sharing::service::Listed;
use crate::sharing_app::games::pc::program_of;
use crossbeam_channel::Receiver;
use std::path::{Path, PathBuf};

/// Where the player wants PC games (kv). Not there: `~/Games`.
const FOLDER: &str = "sharing_pc_games_folder";
/// So many programs are offered when it isn't clear which one starts the game.
const MOST: usize = 12;
/// How far they are looked for: folders deep, and files.
const DEEPEST: usize = 6;
const MOST_FILES: usize = 50_000;

/// What was found of a game that is here.
pub(super) enum Starts {
    With(Box<ProgramInfo>),
    /// A Windows game: this Proton starts it, with this umu-run if there is one.
    Proton(Box<ProgramInfo>, ProtonVersion, Option<String>),
    /// … and none is here.
    NoProton,
    /// The file the other PC named is no program: these are.
    Which(Vec<PathBuf>),
}

/// A game that is here, and gets into the library.
pub(super) struct Adding {
    /// The copy, as the notes in the library call it.
    pub copy: String,
    pub about: About,
    /// It was copied just now, and isn't one that was left open.
    new: bool,
    /// What starts it, and whether its saves have a place now. None: not begun yet.
    found: Option<Receiver<(Starts, bool)>>,
}

/// Makes the Windows folder that this runs in.
type Make = fn(&LaunchSpec) -> Result<(), String>;

/// (Tests never start a Proton of this PC.)
pub(super) struct Maker(pub(super) Make);

impl Default for Maker {
    fn default() -> Maker {
        Maker(if cfg!(test) { |_| Err("not in tests".into()) } else { crate::launch::itch::make_prefix })
    }
}

/// The Windows folder of a game that isn't started yet, so that its saves have somewhere to go.
fn has_place_for_saves(found: &Starts, about: &About, home: &Path, make: Make) -> bool {
    let (Starts::Proton(info, proton, umu), Some(prefix)) = (found, &about.prefix) else { return true };
    if crate::launch::itch::complete(prefix) {
        return true;
    }
    let made = make(&windows_launch_with(&info.exe, proton, prefix, umu.clone(), home));
    if let Err(e) = &made {
        log::warn!("sharing: no Windows folder for a copied game: {e}");
    }
    made.is_ok()
}

/// The folder of the game itself, of the one it was copied into.
pub fn own_folder(into: &Path, main: &str) -> PathBuf {
    into.join(main.split('/').next().unwrap_or_default())
}

/// Whether a program for this processor ([`crate::addgame::made_for`]) runs here.
fn runs_here(made_for: &str) -> bool {
    let here = std::env::consts::ARCH;
    made_for == here || matches!((here, made_for), ("x86_64", "x86") | ("aarch64", "arm"))
}

/// What the other PC says of a PC game, and that it goes into a folder of its own in `into`.
pub(super) fn found(listed: Listed, into: &Path) -> Result<Found, End> {
    // (Of a Windows game nothing is marked as a program: Proton asks for no mark.)
    let windows = is_windows_name(Path::new(&listed.main));
    let starts =
        |e: &Entry| e.path == listed.main && matches!(e.what, What::File { program, .. } if program || windows);
    if !listed.entries.iter().any(starts) {
        return Err(End::Here(Stop::NoStart));
    }
    // (Said now: when the copy begins it is looked at again.)
    if is_where_prefixes_go(into, &listed.main) {
        return Err(End::Here(Stop::Prefixes));
    }
    if own_folder(into, &listed.main).symlink_metadata().is_ok() {
        let name = listed.main.split('/').next().unwrap_or_default();
        return Err(End::Here(Stop::Taken(name.into())));
    }
    let other = listed.made_for.as_deref().filter(|m| !windows && !runs_here(m));
    let needs = other.map(|m| format!("It is made for another kind of processor ({m})"));
    Ok(Found { pc: true, windows, into: into.to_path_buf(), free: free_space(into), needs, listed })
}

/// What can start the Windows games among `plans`. Those are told when there is nothing.
pub(super) fn protons_for(ctx: &ScanContext, plans: &mut [Plan]) -> Vec<ProtonVersion> {
    let of = |p: &mut Plan| p.found.as_mut().ok().filter(|f| f.windows).is_some();
    if !plans.iter_mut().any(of) {
        return vec![];
    }
    let protons = proton_versions(ctx);
    if protons.is_empty() {
        for f in plans.iter_mut().filter_map(|p| p.found.as_mut().ok()).filter(|f| f.windows) {
            let how = "install one in Steam, or GE-Proton with ProtonUp-Qt";
            f.needs = Some(format!("Needs Proton, and none was found here ({how})"));
        }
    }
    protons
}

/// A name for a prefix may take so many bytes, with room for a number behind it: a folder's name has 255 at most.
const LONGEST_PREFIX: usize = 200;

/// A Windows folder for the game `name`: a new one, never one that is there or that another game is to get.
fn new_prefix(home: &Path, name: &str, games: &[Game], promised: &[&Path]) -> PathBuf {
    // (Also one that only its launch options name: any text with it in counts.)
    let names = |g: &Game, p: &Path| {
        let its = p.to_string_lossy();
        let of = |l: &LaunchSpec| match l {
            LaunchSpec::Command { env, args, .. } => env.iter().map(|(_, v)| v).chain(args).any(|v| v.contains(&*its)),
            _ => false,
        };
        let typed = g.launch_override.iter().flat_map(|o| [Some(&o.options), o.command.as_ref()]).flatten();
        g.launch.iter().chain(g.installs.iter().map(|i| &i.launch)).any(of)
            || typed.chain(&g.source_launch_options).any(|t| t.contains(&*its))
            || g.edits.itch.prefix.as_deref() == Some(p)
    };
    let first = default_prefix_in(home, &name[..name.floor_char_boundary(LONGEST_PREFIX)]);
    let (mut its, mut n) = (first.clone(), 1);
    while its.symlink_metadata().is_ok() || promised.contains(&&*its) || games.iter().any(|g| names(g, &its)) {
        n += 1;
        its = first.with_file_name(format!("{} {n}", first.file_name().unwrap_or_default().to_string_lossy()));
    }
    its
}

/// How the game in `dir` is started, by what `main` is here.
fn starts(ctx: &ScanContext, dir: &Path, main: &Path, proton: Option<&Path>) -> Starts {
    // (A menu entry would bring a command of the other PC's along.)
    match detect_program_in(ctx, main) {
        // (By its name it is a Windows game, and that is what the player was told.)
        Ok(info) if info.kind.is_linux() && !is_windows_name(main) => Starts::With(Box::new(info)),
        Ok(info) if info.kind == ProgramKind::Windows && is_windows_name(main) => {
            let mut all = proton_versions(ctx);
            // (The one that was picked may be gone by now.)
            let at = all.iter().position(|p| Some(&*p.path) == proton).unwrap_or(0);
            match all.is_empty() {
                true => Starts::NoProton,
                false => Starts::Proton(Box::new(info), all.swap_remove(at), find_umu(&ctx.home)),
            }
        }
        _ => Starts::Which(programs(dir)),
    }
}

/// The programs in `dir`: those of Linux, then those of Windows but what comes with many games (installers, crash
/// reporters), each with the highest up first. Links aren't followed.
fn programs(dir: &Path) -> Vec<PathBuf> {
    let (mut level, mut found, mut of_windows, mut files) = (vec![dir.to_path_buf()], vec![], vec![], 0);
    'all: for _ in 0..DEEPEST {
        let mut below = vec![];
        for d in &level {
            let mut names: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
            names.sort_by_key(std::fs::DirEntry::file_name);
            for e in names {
                files += 1;
                match e.file_type() {
                    _ if found.len() >= MOST || files > MOST_FILES => break 'all,
                    Ok(t) if t.is_dir() => below.push(e.path()),
                    Ok(t) if t.is_file() => match program_at(&e.path()) {
                        Some((k, true)) if k.is_linux() && !is_windows_name(&e.path()) => found.push(e.path()),
                        Some((ProgramKind::Windows, _))
                            if !is_excluded_program(&e.path().file_stem().unwrap_or_default().to_string_lossy()) =>
                        {
                            of_windows.push(e.path());
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        level = below;
    }
    found.extend(of_windows);
    found.truncate(MOST);
    found
}

impl AppState {
    /// Where PC games go.
    pub(super) fn pc_games_folder(&self) -> PathBuf {
        let kept = self.db.kv_get(FOLDER).map(PathBuf::from).filter(|p| p.is_absolute());
        kept.unwrap_or_else(|| self.paths.home.join("Games"))
    }

    /// The player had a game copied into this one: the next goes there too.
    pub(super) fn keep_pc_games_folder(&self, dir: &Path) {
        if let Some(dir) = dir.to_str()
            && let Err(e) = self.db.kv_set(FOLDER, dir)
        {
            log::warn!("sharing: the folder for games couldn't be kept: {e:#}");
        }
    }

    /// A PC game is in its place: into the library with it. (Its program is looked at on the side.)
    pub(super) fn add_copied(&mut self, copy: String, about: About, new: bool) {
        self.sharing.copies.adding.push(Adding { copy, about, new, found: None });
        self.begin_adding();
    }

    /// (Making a Windows folder may take a while, and umu may have to get its runtime first: not while a game runs.)
    fn begin_adding(&mut self) {
        // (One Windows folder at a time.)
        let made = |a: &Adding| a.about.prefix.is_some() && a.found.is_some();
        let mut waits =
            self.no_launch || !self.launcher.active_games().is_empty() || self.sharing.copies.adding.iter().any(made);
        let mut now = vec![];
        for (n, a) in self.sharing.copies.adding.iter().enumerate().filter(|(_, a)| a.found.is_none()) {
            let makes = a.about.prefix.is_some();
            if !(makes && waits) {
                now.push(n);
            }
            waits |= makes;
        }
        if now.is_empty() {
            return;
        }
        let (ctx, make) = (self.scan_ctx_here(), self.sharing.copies.maker.0);
        let wake = self.ctx().clone();
        for n in now {
            let a = &mut self.sharing.copies.adding[n];
            let (ctx, about) = (ctx.clone(), a.about.clone());
            a.found = Some(aside(&wake, move || {
                let About { into, main, proton, .. } = &about;
                let found = starts(&ctx, &own_folder(into, main), &into.join(main), proton.as_deref());
                let place = has_place_for_saves(&found, &about, &ctx.home, make);
                (found, place)
            }));
        }
    }

    /// The player says which program starts the game that was copied. (The same one again: there may be a Proton now.)
    pub(crate) fn copied_starts_with(&mut self, pc: i64, game: GameId, program: &Path) {
        let c = &mut self.sharing.copies;
        let asks = |d: &Done| (d.pc, d.game) == (pc, game) && d.start.is_open();
        let Some(at) = c.done.iter().position(asks) else { return };
        let Ok(main) = program.strip_prefix(&c.done[at].into) else { return };
        let Some(main) = main.to_str().map(str::to_string) else { return };
        let d = c.done.remove(at);
        let about = About {
            pc,
            game,
            name: d.name,
            into: d.into,
            main,
            rom: false,
            proton: d.proton,
            saves: d.saves,
            prefix: None,
        };
        self.add_copied(d.copy, about, false);
    }

    pub(super) fn poll_added(&mut self) {
        let c = &mut self.sharing.copies;
        let mut came_in = vec![];
        c.adding.retain(|a| match a.found.as_ref().and_then(came) {
            None => true,
            Some(found) => {
                let found = found.unwrap_or((Starts::Which(vec![]), false));
                came_in.push((a.copy.clone(), a.about.clone(), a.new, found));
                false
            }
        });
        for (copy, about, new, found) in came_in {
            self.copied_was_added(copy, about, new, found);
        }
        self.begin_adding();
    }

    fn copied_was_added(&mut self, copy: String, mut about: About, new: bool, (found, place): (Starts, bool)) {
        let entry = self.entry_of(about.pc, about.game);
        if matches!(found, Starts::Proton(..)) && about.prefix.is_none() {
            let had = entry.and_then(|e| self.prefix_of_entry(e));
            // (That of another copy isn't made yet, and its game isn't in the library.)
            let promised: Vec<&Path> =
                self.sharing.copies.adding.iter().filter_map(|a| a.about.prefix.as_deref()).collect();
            let its = had.unwrap_or_else(|| new_prefix(&self.paths.home, &about.name, &self.library.games, &promised));
            about.prefix = Some(its);
            if about.saves {
                // (Noted, so that it is the same one after a restart.)
                if let Err(e) = self.db.add_copy(&copy, &about) {
                    log::warn!("sharing: {e:#}");
                }
                return self.add_copied(copy, about, new);
            }
        }
        let About { pc, game, name, into, main, proton, saves, prefix, .. } = about;
        // (Without a Windows folder there is nowhere to put them yet.)
        let start_first = saves && !place;
        let saves = saves && place;
        let its_pc = self.sharing.pcs.iter().find(|p| p.id == pc).map(|p| p.name.clone());
        let paired = its_pc.is_some();
        let start = match found {
            Starts::Which(programs) => Start::Which(programs),
            Starts::NoProton => Start::NoProton,
            Starts::With(_) | Starts::Proton(..) => {
                let (info, launch, platform) = match found {
                    Starts::Proton(info, proton, umu) => {
                        let home = &self.paths.home;
                        let prefix = prefix.unwrap_or_default();
                        let launch = windows_launch_with(&info.exe, &proton, &prefix, umu, home);
                        (info, Some(launch), "windows")
                    }
                    Starts::With(mut info) => {
                        let launch = info.launch.take();
                        (info, launch, "linux")
                    }
                    Starts::Which(_) | Starts::NoProton => return,
                };
                let new = NewGame {
                    name: name.clone(),
                    launch,
                    art: Art { icon: info.icon, ..Default::default() },
                    // (All of it, not only the program's folder: that is known here.)
                    install_dir: Some(own_folder(&into, &main)),
                    platform: Some(platform.into()),
                    edits: UserEdits { folder_chosen: true, ..Default::default() },
                };
                // (Lodestar ended right after it got in there, before that was noted.)
                let program = Some(into.join(&main));
                let is_it = |g: &&Game| g.source == Source::Manual && program_of(g) == program;
                let had = self.library.games.iter().find(is_it).map(|g| g.id);
                // (Why not is said there; it is tried again at the next start.)
                let Some(id) = had.or_else(|| self.add_game(new)) else { return };
                if let Some(entry) = entry {
                    self.takes_the_place_of(entry, id);
                }
                self.is_here_again(id);
                if paired {
                    // (So nobody has to say which game its saves are of.)
                    self.pick_game(pc, id, Some((game, &name)));
                }
                self.copied_is_noted(&copy);
                self.tell_it_is_here(name.clone(), its_pc.clone().filter(|_| start_first));
                Start::Here(id)
            }
        };
        let c = &mut self.sharing.copies;
        c.listings.remove(&pc);
        let d = Done { pc, game, name, main: into.join(main), into, copy, proton, entry: None, saves, start };
        let line = match (&its_pc, &d.start) {
            // (Without its PC there is no page to ask on.)
            (None, _) => return self.give_up_asking(&d),
            (Some(pc), Start::Which(_)) => format!("{} is copied. Say what starts it: page Games on {pc}.", d.name),
            (Some(pc), Start::NoProton) => format!("{} is copied, but needs Proton: page Games on {pc}.", d.name),
            _ => String::new(),
        };
        let its_saves = saves && paired && !d.start.is_open();
        c.done.push(d);
        if its_saves {
            self.saves_of_copied(pc, game);
        }
        if new && !line.is_empty() {
            self.notify_long(line);
        }
    }

    /// The files of a PC that was removed just now are here, and their game isn't in the library yet: that stays noted, as
    /// Lodestar may end before it is.
    pub(crate) fn note_those_being_added(&self, pc: i64) {
        for a in self.sharing.copies.adding.iter().filter(|a| a.about.pc == pc) {
            if let Err(e) = self.db.add_copy(&a.copy, &a.about) {
                log::warn!("sharing: {e:#}");
            }
        }
    }

    /// Nobody will be asked any more what starts it: the player can still add it.
    pub(super) fn give_up_asking(&mut self, d: &Done) {
        if d.start.is_open() {
            let dir = d.dir();
            self.notify_long(format!("{} is copied. Add it with Add Game: it is in {}.", d.name, dir.display()));
        }
        self.copied_is_noted(&d.copy);
    }

    fn copied_is_noted(&self, copy: &str) {
        if let Err(e) = self.db.forget_copy(copy) {
            log::warn!("sharing: {e:#}");
        }
    }

    /// The player saw what is done: `game`, or all that came from `pc` but those with an open question.
    pub(crate) fn copied_seen(&mut self, pc: i64, game: Option<GameId>) {
        let seen = |d: &mut Done| d.pc == pc && game.map_or(!d.start.is_open(), |g| g == d.game);
        for d in self.sharing.copies.done.extract_if(.., seen).collect::<Vec<_>>() {
            self.give_up_asking(&d);
        }
    }
}

#[cfg(test)]
mod tests;
