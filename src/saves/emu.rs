//! Emulated games' saves. They lie among other games' files, beside ROMs, BIOS files, keys and
//! settings that hold logins, so only known kinds of save file are ever picked up, and every one
//! passes a last check ([`guard`]) before it goes into a backup or comes out of one.

use super::walk::{self, Found, Kind, Pattern};
use crate::emulation::detect::{Emulator, InstallKind, Profile};
use crate::emulation::registry::{self, BuildOpts, Registry};
use crate::emulation::{platforms, roms};
use crate::model::{ActionKind, EmuRef, Game, GameAction};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod card;
pub mod cores;
pub mod foldercard;
pub mod guard;
pub mod pcsx2;
pub mod ps2card;
pub mod retroarch;

/// An emulated game, as the backup thread needs it (taken on the UI thread, nothing read).
#[derive(Clone, Debug)]
pub struct EmuGame {
    /// With its ROMs and the player's choice of emulator.
    pub game: Arc<Game>,
    /// The emulators found and their settings; None before the first look for them.
    pub reg: Option<Arc<Registry>>,
    /// Every game file of the library. None: not given, and then nothing passes the last check.
    pub roms: Option<Arc<guard::Roms>>,
    /// The library's other games with a game file of the same name ([`Alike`]): they may use the same
    /// save file.
    pub alike: Vec<Arc<Game>>,
}

/// The library's emulated games by the names of their game files, without the endings (lower case).
pub struct Alike<'a>(HashMap<String, Vec<&'a Game>>);

/// The names a game's files are saved under, as far as its own files tell.
fn stems(g: &Game) -> HashSet<String> {
    let stem = |r: roms::Rom| Some(r.path.file_stem()?.to_string_lossy().to_lowercase());
    roms::list(g).into_iter().filter_map(stem).collect()
}

impl<'a> Alike<'a> {
    pub fn of(games: &'a [Game]) -> Alike<'a> {
        let mut by_name: HashMap<String, Vec<&Game>> = HashMap::new();
        for g in games.iter().filter(|g| g.emu.is_some()) {
            for s in stems(g) {
                by_name.entry(s).or_default().push(g);
            }
        }
        Alike(by_name)
    }

    /// The others named like `g`, each once.
    pub fn others(&self, g: &Game) -> Vec<Arc<Game>> {
        let mut seen = HashSet::from([g.id]);
        let all = stems(g).into_iter().filter_map(|s| self.0.get(&s)).flatten();
        all.filter(|o| seen.insert(o.id)).map(|o| Arc::new((*o).clone())).collect()
    }
}

/// Why Lodestar can't tell where a game's emulator keeps its saves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Unplaced {
    /// The emulators weren't looked for yet (just after the start).
    NotLooked,
    /// No emulator starts it here.
    NoEmulator,
    /// Not RetroArch: its name.
    Emulator(String),
    /// A RetroArch core whose save files aren't known: its name.
    Core(String),
    /// The emulator keeps this console's saves in files all its games share.
    Shared(String),
    /// On memory cards, which are backed up as items of their own ([`card`]): the emulator.
    Card(String),
    /// The player's own arguments or launch options may put its saves elsewhere.
    Arguments,
    /// The save folder of RetroArch's settings isn't there. RetroArch would use its usual one, and
    /// a save left there from before would pass for the newest.
    Away,
}

impl Unplaced {
    /// In plain words.
    pub fn line(&self) -> String {
        match self {
            Unplaced::NotLooked => "Lodestar is still looking for your emulators.".into(),
            Unplaced::NoEmulator => {
                "No emulator for this game was found, so Lodestar can't tell where it saves.".into()
            }
            Unplaced::Emulator(e) => format!("Lodestar can't find saves made in {e} yet."),
            Unplaced::Core(c) => format!("Lodestar doesn't know where RetroArch's {c} core saves yet."),
            Unplaced::Shared(e) => {
                format!(
                    "{e} keeps this console's saves in files all its games share. Lodestar can't back those up yet."
                )
            }
            Unplaced::Card(e) => format!("Games in {e} save on its memory cards, which have backups of their own."),
            Unplaced::Arguments => {
                "This game starts with arguments or launch options of its own that may change where \
                                    it saves, so Lodestar can't tell where."
                    .into()
            }
            Unplaced::Away => "The save folder in RetroArch's settings isn't there now. Connect its drive, or choose \
                               the folder again in RetroArch."
                .into(),
        }
    }
}

/// A file a game's save may be in, there or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFile {
    /// The folder a backup names.
    pub dir: PathBuf,
    /// Its place in it.
    pub file: PathBuf,
    /// The core that writes it (`cores::Core::library`).
    pub core: &'static str,
}

/// What is known of where an emulated game saves.
#[derive(Clone, Debug, Default)]
pub struct Saves {
    pub files: Vec<SaveFile>,
    /// Why Play's own way isn't among them.
    pub unplaced: Option<Unplaced>,
    /// The names its files are started under, without their endings.
    names: Vec<String>,
    /// The player's own folders and files for it, links followed.
    own: Vec<PathBuf>,
    /// Its console.
    console: String,
    /// Folders (lower case) named like the game, its ROM's folder or its core: what is in them may
    /// be its own, whatever else they are named like.
    home: HashSet<String>,
    /// Folders (lower case) where the library has another game of its name.
    others: HashSet<String>,
    /// RetroArch is set to load a save state when it starts.
    pub loads_state: bool,
    /// It is a memory card ([`card`]), this file. (Not one of `files`: those say that RetroArch writes them.)
    card: Option<SaveFile>,
    /// The programs of its emulator, every install of it: a Flatpak by its folder in `~/.var/app`.
    pub programs: Vec<PathBuf>,
}

/// Arguments that change which settings RetroArch reads, or where it saves.
const MOVES_SAVES: &[&str] = &["-c", "--config", "--appendconfig", "-s", "--save"];

fn moves_saves(word: &str) -> bool {
    let short = |f: &str| word.starts_with(f) && !word.starts_with("--");
    MOVES_SAVES.contains(&word.split('=').next().unwrap_or(word)) || short("-c") || short("-s")
}

const FAMICOM_DISK: &str = "nintendo_famicom_disk";

/// One side of a Famicom disk, in bytes.
const DISK_SIDE: u64 = 65_500;

/// The game started from `file` on `console` is a Famicom disk (NES folders have them too).
fn is_famicom_disk(console: &str, file: &Path) -> bool {
    console == FAMICOM_DISK
        || file.extension().is_some_and(|x| x.eq_ignore_ascii_case("fds") || x.eq_ignore_ascii_case("qd"))
}

/// Whether people keep games of the consoles `a` and `b` in one folder: a console's disks with its
/// cartridges, a handheld's colour games with its others.
fn same_shelf(a: &str, b: &str) -> bool {
    const SHELVES: &[[&str; 2]] = &[["nintendo_gameboy", "nintendo_gameboycolor"], ["nintendo_nes", FAMICOM_DISK]];
    a == b || SHELVES.iter().any(|s| s.contains(&a) && s.contains(&b))
}

/// The core `words` start RetroArch with. None: none, or more than one.
fn only_core(words: &[String]) -> Option<&str> {
    let given = words.iter().enumerate().filter_map(|(i, w)| match w.as_str() {
        "-L" | "--libretro" => Some(words.get(i + 1).map_or("", String::as_str)),
        w => w.strip_prefix("--libretro=").or_else(|| w.strip_prefix("-L")),
    });
    let mut given = given.collect::<Vec<_>>();
    given.pop().filter(|_| given.is_empty())
}

/// The game's own launch options may send its saves elsewhere: a command of its own, another home
/// or config folder, or one of [`MOVES_SAVES`].
fn launch_moves_saves(g: &Game) -> bool {
    let Some(o) = &g.launch_override else { return false };
    let own_command = o.command.as_deref().is_some_and(|c| !c.trim().is_empty());
    let Ok(words) = crate::launch::split_command(&o.options) else { return true };
    let after = words.iter().skip_while(|w| *w != "%command%").count();
    // (Words before `%command%` are other programs' and variables; without it, all are the game's.)
    let args = if after == 0 { &words[..] } else { &words[words.len() - after..] };
    own_command
        || words.iter().any(|w| w.starts_with("HOME=") || w.starts_with("XDG_CONFIG_HOME="))
        || args.iter().any(|w| moves_saves(w) || w.starts_with("-L") || w.starts_with("--libretro"))
}

impl EmuGame {
    /// None: not an emulated game.
    pub fn of(g: &Game) -> Option<EmuGame> {
        g.emu.as_ref()?;
        Some(EmuGame {
            game: Arc::new(g.clone()),
            reg: crate::emulation::registry::current(),
            roms: None,
            alike: vec![],
        })
    }

    /// The game's console (Playnite's id for it).
    pub fn console(&self) -> &str {
        self.game.emu.as_ref().map_or("", |e| &e.platform)
    }

    /// What the player should know when one of `files`, where they are or will be put, is another
    /// game's save file too: RetroArch names them after the game's file alone.
    pub fn shared_note(&self, files: &[PathBuf]) -> Option<String> {
        let uses = |g: &&Arc<Game>| {
            let other = EmuGame { game: (*g).clone(), reg: self.reg.clone(), roms: None, alike: vec![] };
            other.ways(&[]).files.iter().any(|f| files.contains(&f.dir.join(&f.file)))
        };
        let name = |g: &Arc<Game>| {
            let console = g.emu.as_ref().and_then(|e| platforms::by_id(&e.platform)).map_or("", |p| p.name);
            if console.is_empty() { g.display_name().into() } else { format!("{} ({console})", g.display_name()) }
        };
        let mut others: Vec<String> = self.alike.iter().filter(uses).map(name).collect();
        others.sort();
        let others: Vec<&str> = others.iter().map(String::as_str).collect();
        (!others.is_empty()).then(|| {
            format!(
                "This game shares its save file with {}, because their game files have the same name. Saving in one, or \
                 restoring it, replaces the progress of the other.",
                crate::saves_app::names(&others)
            )
        })
    }

    /// One of `files` is a save that holds the whole game: a Famicom disk's `.srm` is every side of it
    /// ([`DISK_SIDE`] each), and a 64DD disk is far larger than any other Nintendo 64 save.
    pub fn whole_game_note(&self, files: &[PathBuf]) -> Option<String> {
        let least = match self.console() {
            "nintendo_64" => guard::LARGEST + 1,
            _ if self.game.emu.as_ref().is_some_and(|e| is_famicom_disk(&e.platform, &e.rom)) => DISK_SIDE,
            _ => return None,
        };
        let whole = |f: &PathBuf| {
            f.extension().is_some_and(|e| e.eq_ignore_ascii_case("srm"))
                && std::fs::symlink_metadata(f).is_ok_and(|m| m.len() >= least)
        };
        let said = "This game's save is a copy of the whole game disk, so its backups hold the game too.";
        files.iter().any(whole).then(|| said.to_string())
    }

    /// Take out of `files` (in the folder `root`) what may not be in a backup: how many.
    pub fn keep_allowed(&self, root: &Path, files: &mut Vec<PathBuf>) -> usize {
        let guard = guard::Guard::of(self);
        let before = files.len();
        files.retain(|f| guard.refuses(&root.join(f)).is_none());
        before - files.len()
    }

    /// Where the game saves, by the emulator, the core and the settings it starts with now: Play's
    /// own way first, then its other ROMs and the player's actions. `own`: the player's folders and
    /// files for it.
    pub fn saves(&self, own: &[PathBuf]) -> Saves {
        let mut out = self.ways(own);
        // Only needed to tell files apart in the player's own folders.
        if !out.own.is_empty() {
            let folders = self.game.emu.iter().flat_map(|e| std::iter::once(&e.rom).chain(&e.files));
            let folders = folders.filter_map(|p| p.parent()?.file_name()).map(|n| n.to_string_lossy());
            let cores = out.files.iter().map(|f| f.core);
            out.home = folders
                .chain(cores.map(Into::into))
                .chain(out.names.iter().map(Into::into))
                .map(|n| n.to_lowercase())
                .collect();
            let mine = guard::Roms::of([&*self.game]);
            out.others = self.roms.as_ref().map(|r| r.namesakes(&out.names, &mine)).unwrap_or_default();
        }
        out
    }

    /// A memory card's own file, however many games save on it.
    fn card(&self, file: &Path) -> Saves {
        let mut out = Saves { console: self.console().to_string(), ..Default::default() };
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else { return out };
        out.card = Some(SaveFile { dir: dir.to_path_buf(), file: name.into(), core: card::CORE });
        match &self.reg {
            Some(reg) => out.programs = programs(reg, pcsx2::ID),
            None => out.unplaced = Some(Unplaced::NotLooked),
        }
        out
    }

    fn ways(&self, own: &[PathBuf]) -> Saves {
        if let Some(file) = card::file(&self.game) {
            return self.card(file);
        }
        let own = own.iter().filter(|p| p.is_absolute() && p.parent().is_some()).map(|p| real(p.as_path())).collect();
        let mut out = Saves { own, console: self.console().to_string(), ..Default::default() };
        // Without an emulator to say more, the player's own folders still have files named like the ROM.
        let named = |e: &EmuRef| {
            let n = if e.rom.is_dir() { e.rom.file_name() } else { e.rom.file_stem() };
            n.and_then(|n| n.to_str()).map(str::to_string)
        };
        out.names.extend(self.game.emu.as_ref().and_then(named));
        let (Some(base), Some(reg)) = (&self.game.emu, &self.reg) else {
            out.unplaced = Some(Unplaced::NotLooked);
            return out;
        };
        let g = &*self.game;
        let rom = |key: Option<&str>| roms::rom_ref(g, base, key).ok().map(|e| roms::with_start_file(g, e));
        let mut ways: Vec<(EmuRef, Option<&GameAction>)> = rom(None).into_iter().map(|e| (e, None)).collect();
        ways.extend(roms::list(g).iter().skip(1).filter_map(|r| Some((rom(Some(&r.key))?, None))));
        let actions = || g.edits.actions.iter().filter(|a| a.kind == ActionKind::Emulator);
        ways.extend(actions().filter_map(|a| Some((rom(a.rom.as_deref())?, Some(a)))));
        // An action marked Play is what Play runs, whatever emulator is the default.
        let play = g.play_action().filter(|a| a.kind == ActionKind::Emulator);
        let own = play.and_then(|p| ways.iter().position(|(_, a)| a.is_some_and(|a| std::ptr::eq(a, p)))).unwrap_or(0);
        for (i, (e, action)) in ways.iter().enumerate() {
            out.names.extend(named(e));
            let chosen = match action {
                Some(a) => registry::action_choice(reg, g, a).ok(),
                None => registry::choose_for(reg, Some(g), e),
            };
            let placed = match chosen {
                Some((emu, profile)) => {
                    out.programs.extend(programs(reg, &emu.def));
                    self.place(reg, &emu, &profile, e, *action, &mut out)
                }
                None => Err(Unplaced::NoEmulator),
            };
            if i == own {
                out.unplaced = placed.err();
            }
        }
        out.names.sort();
        out.names.dedup();
        out.programs.sort();
        out.programs.dedup();
        out
    }

    fn place(
        &self,
        reg: &Registry,
        emu: &Emulator,
        profile: &Profile,
        e: &EmuRef,
        action: Option<&GameAction>,
        out: &mut Saves,
    ) -> Result<(), Unplaced> {
        let started = registry::started_files(reg, emu, profile, e);
        out.names.extend(started.iter().filter_map(|f| Some(f.file_stem()?.to_str()?.to_string())));
        if emu.def == pcsx2::ID {
            return Err(Unplaced::Card(emu.name.clone()));
        }
        if emu.def != "retroarch" {
            return Err(Unplaced::Emulator(emu.name.clone()));
        }
        let core = profile.core.as_deref().filter(|_| profile.program.is_none()).and_then(cores::of);
        let Some(core) = core else { return Err(Unplaced::Core(profile.name.clone())) };
        let typed = registry::typed_words(
            reg,
            emu,
            profile,
            &e.platform,
            &BuildOpts { fullscreen: None, game: Some(&*self.game), action },
        );
        let own =
            |words: &[String]| only_core(words).is_some_and(|c| c == "{core}" || Some(c) == profile.core.as_deref());
        if typed.is_none_or(|words| words.iter().any(|w| moves_saves(w)) || !own(&words))
            || launch_moves_saves(&self.game)
        {
            return Err(Unplaced::Arguments);
        }
        // Where all games share files, a `.srm` isn't this console's: only what the core writes when
        // it is set to keep one per game.
        let shared = core.shared.contains(&e.platform.as_str());
        if core.files.is_empty() && !shared {
            return Err(Unplaced::Core(profile.name.clone()));
        }
        let mut known = !shared;
        for f in &started {
            let Some(name) = f.file_stem().and_then(|n| n.to_str()) else { continue };
            let filing = retroarch::Filing::of(emu, &reg.home, core.library, f);
            if filing.away {
                return Err(Unplaced::Away);
            }
            out.loads_state |= filing.loads_state;
            let Some(dir) = filing.dir(core.library, f) else { continue };
            // (A disk's `.ips` or `.ups` is where its core keeps what the player changed, there too.)
            let disk = is_famicom_disk(&e.platform, f);
            let patch_place = !disk && f.parent().is_some_and(|d| real(d) == dir);
            for (sub, end) in core.files {
                if (shared && *end == ".srm") || (patch_place && cores::PATCHES.contains(end)) {
                    continue;
                }
                let file = Path::new(sub).join(format!("{name}{end}"));
                known |= walk::kind_of(&dir.join(&file)) == Kind::File;
                out.files.push(SaveFile { dir: dir.clone(), file, core: core.library });
            }
        }
        if known { Ok(()) } else { Err(Unplaced::Shared(profile.name.clone())) }
    }

    /// Its save files now: those `saves` names, and in the player's own folders the files named
    /// like the game. Never one the last check refuses, nor one the player left out (`off`; in a
    /// folder of their own, it counts).
    pub fn find(&self, saves: &Saves, off: &[PathBuf], out: &mut Found) {
        let guard = guard::Guard::of(self);
        if let Some(card) = &saves.card
            && walk::kind_of(&card.dir.join(&card.file)) == Kind::Dir
        {
            return find_card(card, &guard, out);
        }
        let one = |root: &Path, file: &Path, out: &mut Found| {
            let p = root.join(file);
            match walk::kind_of(&p) {
                Kind::File if saves.card.is_some() && card::has_games(&p) != Some(true) => {
                    // (An empty card: its backups stay the newest.)
                    if card::has_games(&p).is_none() {
                        out.unread.push(p);
                    }
                }
                Kind::File if guard.refuses(&p).is_some() => out.refused += 1,
                Kind::File => {
                    out.roots.entry(root.to_path_buf()).or_default().insert(file.to_path_buf());
                }
                Kind::Missing => {}
                Kind::Dir | Kind::Other => out.skipped.push(p),
            }
        };
        for SaveFile { dir, file, .. } in saves.all_files() {
            if !off.iter().any(|o| dir.join(file).starts_with(o)) {
                one(dir, file, out);
            }
        }
        for p in &saves.own {
            let mut there =
                Found { skip: out.skip.iter().filter(|s| !off.contains(s)).cloned().collect(), ..Default::default() };
            walk::walk(&Pattern { base: p.clone(), rest: vec![], ci: false }, &[], &mut there);
            let whole = walk::kind_of(p) == Kind::Dir;
            out.too_many |= there.too_many;
            out.unread.append(&mut there.unread);
            for (root, files) in &there.roots {
                for f in files.iter().filter(|f| !whole || saves.owns(p, &root.join(f))) {
                    one(root, f, out);
                }
            }
        }
    }
}

/// The files of a memory card kept as a folder: all of them, or none when one can't be read or may not be in a
/// backup. (An empty card: its backups stay the newest.)
fn find_card(card: &SaveFile, guard: &guard::Guard, out: &mut Found) {
    let dir = card.dir.join(&card.file);
    match foldercard::list(&dir) {
        Ok(l) if l.files.iter().any(|f| guard.refuses(&dir.join(f)).is_some()) => out.unread.push(dir),
        Ok(_) if card::has_games(&dir) != Some(true) => {}
        Ok(l) => {
            let files = l.files.into_iter().map(|f| card.file.join(f));
            out.roots.entry(card.dir.clone()).or_default().extend(files);
        }
        Err(_) => out.unread.push(dir),
    }
}

/// Two cores that are one emulator, with the same save files.
const SAME_SAVES: &[(&str, &str)] = &[("Beetle PSX", "Beetle PSX HW")];

/// Said before a restore, and after one of several games'.
const LOADS_STATE: &str = "RetroArch is set to load a save state when this game starts, which can bring back other \
                           progress than the restored saves. To start from them, turn that off first (in RetroArch: \
                           Settings → Saving → Load State Automatically).";

/// What the installs of the emulator `def` run as.
fn programs(reg: &Registry, def: &str) -> Vec<PathBuf> {
    let paths = reg.emulators.iter().filter(|e| e.def == def).flat_map(|e| match &e.kind {
        InstallKind::Flatpak { app_id } => vec![reg.home.join(".var/app").join(app_id)],
        InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. } => {
            std::iter::once(path.clone()).chain(std::fs::canonicalize(path).ok()).collect()
        }
    });
    paths.collect()
}

/// [`Saves::place`] for a memory card's backup: only onto the card with the same file name, and never one kept
/// as a file over one kept as a folder, or the other way round.
fn place_card(card: &SaveFile, files: &[PathBuf], then: &[String]) -> Result<PathBuf, String> {
    let kind = card::Kept::of(&card.file, files).filter(|_| matches!(then, [c] if c == card.core));
    let kind = kind.ok_or("This memory card's file has another name than the one in the backup.")?;
    match card::Kept::here(&card.dir.join(&card.file)) {
        Some(here) if here != kind => Err(kind.not_over(&card.file.to_string_lossy())),
        _ => Ok(card.dir.clone()),
    }
}

impl Saves {
    /// They are a memory card.
    pub fn is_card(&self) -> bool {
        self.card.is_some()
    }

    /// The card's file or folder.
    pub fn card_path(&self) -> Option<PathBuf> {
        self.card.as_ref().map(|c| c.dir.join(&c.file))
    }

    /// `file` is on the card, a folder.
    fn on_card(&self, file: &Path) -> bool {
        self.card_path().is_some_and(|c| file.strip_prefix(c).is_ok_and(foldercard::belongs))
    }

    fn all_files(&self) -> impl Iterator<Item = &SaveFile> {
        self.files.iter().chain(&self.card)
    }

    /// `file` (there or not) is one of the game's save files.
    pub fn holds(&self, file: &Path) -> bool {
        self.all_files().any(|f| f.dir.join(&f.file) == file)
            || self.on_card(file)
            || self.own.iter().any(|o| o == file || self.owns(o, file))
    }

    /// What the player should know when a backup is restored.
    pub fn restore_notes(&self) -> Vec<String> {
        self.loads_state.then(|| LOADS_STATE.to_string()).into_iter().collect()
    }

    /// The cores its files are of.
    pub fn cores(&self) -> Vec<String> {
        let mut v: Vec<String> = self.all_files().map(|f| f.core.to_string()).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Where a backup's folder with `files`, of the cores `then`, goes now: `here` (where it was,
    /// on this computer) while that is still the game's, else the one folder a core that reads them
    /// keeps them in now. Err: why it can't be told.
    pub fn place(&self, here: &Path, files: &[PathBuf], then: &[String]) -> Result<PathBuf, String> {
        if let Some(card) = &self.card {
            return place_card(card, files, then);
        }
        let here = real(here);
        if !files.is_empty() && files.iter().all(|f| self.holds(&here.join(f))) {
            return Ok(here);
        }
        // (In a folder named like one of several cores, they are that core's.)
        let named = then.iter().find(|t| here.file_name().is_some_and(|n| n == t.as_str()));
        let then = named.map_or(then, std::slice::from_ref);
        let reads = |now: &str| {
            let pair = |t: &str| SAME_SAVES.iter().any(|(a, b)| (*a, *b) == (t, now) || (*b, *a) == (t, now));
            then.iter().any(|t| t == now || pair(t))
        };
        let mut dirs: Vec<(&PathBuf, &str)> = self.files.iter().map(|f| (&f.dir, f.core)).collect();
        dirs.sort();
        dirs.dedup();
        let has = |dir: &PathBuf, file: &PathBuf| self.files.iter().any(|f| f.dir == *dir && f.file == *file);
        dirs.retain(|(d, _)| !files.is_empty() && files.iter().all(|f| has(d, f)));
        let other = dirs.iter().find(|(_, c)| !reads(c)).map(|(_, c)| *c);
        let mut dirs: Vec<&PathBuf> = dirs.into_iter().filter(|(_, c)| reads(c)).map(|(d, _)| d).collect();
        dirs.dedup();
        match (dirs.as_slice(), other, &self.unplaced) {
            ([one], ..) => Ok(one.to_path_buf()),
            ([], Some(now), _) if !then.is_empty() => Err(format!(
                "They were made with RetroArch's {} core. The game starts with {now} now, which may not read them: \
                 choose the other core for it again (Edit → Installation), then restore.",
                then.join(" or ")
            )),
            (_, _, Some(why)) => Err(why.line()),
            _ => Err("The game's saves have other names now: its game file isn't the one it was then.".into()),
        }
    }

    /// The folders its saves may be in.
    pub fn dirs(&self) -> impl Iterator<Item = &PathBuf> {
        self.all_files().map(|f| &f.dir).chain(&self.own)
    }

    /// `file` is the game's in `folder`, one the player added for it: named like it, and in no folder
    /// there that says it is another console's or another game's (`saves/FCEUmm`, `saves/nes`). The
    /// folder they chose itself isn't asked.
    fn owns(&self, folder: &Path, file: &Path) -> bool {
        let Some(dirs) = file.strip_prefix(folder).ok().and_then(Path::parent) else { return false };
        let anothers = |d: &std::ffi::OsStr| {
            let d = d.to_string_lossy().to_lowercase();
            !self.home.contains(&d)
                && (self.others.contains(&d)
                    || cores::plays(&d, &self.console) == Some(false)
                    || platforms::by_folder_name(&d).is_some_and(|p| !same_shelf(p.id, &self.console)))
        };
        self.named(file) && !dirs.iter().any(anothers)
    }

    /// `file` has the game's name and the ending of a save: nothing else tells `Quest v1`'s files
    /// from `Quest v1.1`'s, or a save from a ROM.
    fn named(&self, file: &Path) -> bool {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return false };
        self.names.iter().any(|n| {
            name.strip_prefix(n.as_str()).is_some_and(|rest| cores::endings().any(|e| rest.eq_ignore_ascii_case(e)))
        })
    }
}

/// `p` with every link in it followed, as far as it is there.
pub(super) fn real(p: &Path) -> PathBuf {
    let followed = p.ancestors().find_map(|a| {
        let there = std::fs::canonicalize(a).ok()?;
        let rest = p.strip_prefix(a).ok()?;
        Some(if rest.as_os_str().is_empty() { there } else { there.join(rest) })
    });
    followed.unwrap_or_else(|| p.to_path_buf())
}

#[cfg(test)]
pub(crate) mod tests;
