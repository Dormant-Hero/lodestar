//! PC games this PC gives: what is told of them, and finding their files.

use super::say;
use crate::addgame::{ProgKey, ProgramKind, is_a_script, is_windows_name, program_at, program_key};
use crate::app::AppState;
use crate::db::sharing::PairedPc;
use crate::game_files;
use crate::model::{Game, GameId, LaunchSpec, Source};
use crate::saves::find::GameInfo;
use crate::saves::received::No;
use crate::saves::worker::pcs::its_saves;
use crate::saves::worker::{Ctx, give_way};
use crate::saves::{lutris, received};
use crate::scan::winprefix::win_to_unix;
use crate::scan::{ScanContext, bottles, faugus};
use crate::sharing::copy::folder::{Around, Known, Other, Unfit};
use crate::sharing::copy::give::{Cant, Given};
use crate::sharing::copy::pc::PcGame;
use crate::sharing::games::PcSays;
use crossbeam_channel::Sender;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Whether a store's own launcher keeps the games of this source.
fn is_a_store(s: Source) -> bool {
    use Source::*;
    matches!(s, Steam | Heroic | Epic | Gog | Amazon | Itch | BattleNet | Ea | Ubisoft | Rockstar | Riot | HoYoPlay)
}

/// The program a game that was added by hand starts.
pub(in crate::sharing_app) fn program_of(g: &Game) -> Option<PathBuf> {
    let launch = g.launch.as_ref()?;
    match program_key(launch)? {
        // (`/bin/bash /games/Quest/start.sh`: a script that isn't marked as a program is added so.)
        ProgKey::Exe(p) if ["/bin", "/usr"].iter().any(|d| p.starts_with(d)) => {
            let LaunchSpec::Command { args, .. } = launch else { return Some(p) };
            let its = args.iter().map(PathBuf::from).find(|a| a.is_absolute());
            Some(its.unwrap_or(p))
        }
        ProgKey::Exe(p) => {
            let LaunchSpec::Command { cwd, .. } = launch else { return Some(p) };
            Some(as_wine_sees(p, cwd.as_deref()))
        }
        _ => None,
    }
}

/// The folder the player set for `g`. What Add Game notes is only where the program is, not the player's word.
fn set_folder(g: &Game) -> Option<PathBuf> {
    let by_hand = g.edits.folder_chosen || (g.source != Source::Manual && g.edits.install_dir.is_some());
    g.install_dir.clone().filter(|d| by_hand && d.is_absolute())
}

/// The variables and first arguments of [`crate::addgame::windows_launch`].
const PROTON_ENV: &[&str] = &["WINEPREFIX", "PROTONPATH", "STEAM_COMPAT_DATA_PATH", "STEAM_COMPAT_CLIENT_INSTALL_PATH"];
const PROTON_ARGS: &[&str] = &["run", "msiexec", "/i"];

/// The file that Wine or Proton is given as `program`: `Z:\` is this PC's own root, and another path begins where it is
/// started.
fn as_wine_sees(program: PathBuf, cwd: Option<&Path>) -> PathBuf {
    if program.is_absolute() || !is_windows_name(&program) {
        return program;
    }
    let plain = program.to_string_lossy().replace('\\', "/");
    match (plain.strip_prefix("Z:/").or(plain.strip_prefix("z:/")), cwd.filter(|c| c.is_absolute())) {
        (Some(its), _) => Path::new("/").join(its),
        (None, Some(cwd)) if !on_a_windows_drive(&program) => cwd.join(plain),
        _ => program,
    }
}

/// `C:\…`: a place in a prefix.
fn on_a_windows_drive(p: &Path) -> bool {
    matches!(p.as_os_str().as_encoded_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// The prefix that Wine starts `g` in: the one it is told, or its usual one.
fn prefix_of(g: &Game, home: &Path) -> Option<PathBuf> {
    let Some(LaunchSpec::Command { program, env, .. }) = &g.launch else { return None };
    // (Options may name another, which isn't looked into.)
    if g.launch_override.as_ref().is_some_and(|o| o.command.is_some() || o.options.contains("WINEPREFIX")) {
        return None;
    }
    let told = env.iter().rev().find(|(k, v)| k == "WINEPREFIX" && !v.is_empty()).map(|(_, v)| PathBuf::from(v));
    let by_wine = Path::new(program).file_name().is_some_and(|n| n == "wine" || n == "wine64");
    told.or_else(|| by_wine.then(|| home.join(".wine"))).filter(|p| p.is_absolute())
}

/// The file of `C:\…` in `prefix`. Another letter leads out of the prefix, where nothing tells whose a game is.
fn on_drive_c(prefix: &Path, program: &Path) -> Option<PathBuf> {
    let program = program.to_string_lossy();
    let on_c = program.get(..2).is_some_and(|d| d.eq_ignore_ascii_case("c:"));
    win_to_unix(prefix, &program).filter(|p| on_c && p.is_file())
}

/// Whether `g` is started with more than its program, as far as the library knows. (What a shell is given is the program.)
fn has_options(g: &Game) -> bool {
    let more = match &g.launch {
        Some(LaunchSpec::Command { program, args, env, cwd }) if g.source == Source::Manual => {
            let its = program_of(g).unwrap_or_else(|| program.into());
            // (What Add Game sets to start a Windows game with Proton is made anew on the other PC.)
            let windows = is_windows_name(&its);
            let of_proton = |(k, v): &(String, String)| {
                windows && (PROTON_ENV.contains(&k.as_str()) || (k == "GAMEID" && v == "umu-default"))
            };
            let is_it = |a: &String| as_wine_sees(a.into(), cwd.as_deref()) == its;
            let at = args.iter().position(is_it).unwrap_or(0);
            let before = |(n, a): (usize, &String)| windows && n < at && PROTON_ARGS.contains(&a.as_str());
            !env.iter().all(of_proton) || args.iter().enumerate().any(|a| !is_it(a.1) && !before(a))
        }
        _ => false,
    };
    more || g.launch_override.as_ref().is_some_and(|o| !o.is_empty())
        || g.source_launch_options.as_ref().is_some_and(|o| !o.trim().is_empty())
}

/// Whether this is Java itself, or a game's file for it.
fn is_java(program: &Path) -> bool {
    let name = program.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    ["java", "javaw", "java.exe", "javaw.exe"].contains(&name.as_str()) || name.ends_with(".jar")
}

/// `java -jar quest.jar`, also with Java in the game's own folder or a wrapper before it.
fn by_java(g: &Game) -> bool {
    match &g.launch {
        Some(LaunchSpec::Command { program, args, .. }) => {
            is_java(Path::new(program)) || args.iter().any(|a| a == "-jar")
        }
        _ => false,
    }
}

/// What another PC is told of `g`: whether it can ask for its files. `allowed`: it may have PC games. (By the library
/// alone: its folder is looked at when it asks.) None: it isn't one that is copied.
pub(super) fn says(g: &Game, allowed: bool) -> Option<PcSays> {
    let java = g.source == Source::Manual && by_java(g);
    let program = match g.source {
        Source::Manual if java => None,
        Source::Lutris | Source::Faugus | Source::Bottles => None,
        Source::Manual => Some(program_of(g)?),
        _ => return None,
    };
    let within = |name: &str| {
        let mut dirs = g.install_dir.iter().chain(&program);
        dirs.any(|d| d.iter().any(|n| n.eq_ignore_ascii_case(name)))
    };
    Some(match () {
        _ if g.emu.is_some() => return None,
        _ if !allowed => PcSays::Not(No::Off),
        _ if java => PcSays::Not(No::Java),
        // (What a program that the player added to Steam installed.)
        _ if within("steamapps") && within("compatdata") => PcSays::Not(No::FolderPrefix),
        _ if within("steamapps") => PcSays::Not(No::FolderStore),
        _ => PcSays::Ask,
    })
}

/// The library's games and where they are, for all that are looked at.
#[derive(Debug, Default)]
pub(super) struct Others {
    /// None: also beside the game itself.
    all: Vec<(Option<GameId>, Other)>,
    /// Those whose program is only known as a path on a Windows drive: name, prefix, program.
    in_prefixes: Vec<(GameId, String, PathBuf, PathBuf)>,
}

/// What finding a game's files needs of the app.
#[derive(Clone, Debug)]
pub(super) struct Look {
    id: GameId,
    source: Source,
    source_id: String,
    name: String,
    /// Of a game added by hand.
    program: Option<PathBuf>,
    /// The Windows folder that one is started in.
    prefix: Option<PathBuf>,
    /// It is started with options.
    options: bool,
    /// The folder the player set.
    set: Option<PathBuf>,
    install_dir: Option<PathBuf>,
    lutris_flatpak: bool,
}

/// … for all games.
pub(super) struct Here {
    pub others: Others,
    pub saves: Ctx,
    pub scan: ScanContext,
}

impl AppState {
    /// `pc` may have PC games, and wants the files of `g`.
    pub(super) fn give_pc_files(&self, pc: &PairedPc, g: &Game, reply: Sender<Result<Arc<Given>, No>>) {
        let mut info = [self.game_info(g)];
        self.with_others(&mut info);
        let [info] = info;
        let (look, here) = (self.look_at(g), self.here_for_looks());
        let (id, shown) = (pc.id, self.sharing.given.clone());
        std::thread::spawn(move || {
            give_way();
            say(look.files(&here, &info), id, look.name.clone(), &shown, &reply);
        });
    }

    pub(super) fn here_for_looks(&self) -> Here {
        let mut scan = ScanContext::from_config(&self.config);
        scan.home = self.paths.home.clone();
        Here { others: others(&self.library.games, &self.paths.home), saves: self.saves_ctx(), scan }
    }

    pub(super) fn look_at(&self, g: &Game) -> Look {
        Look {
            id: g.id,
            source: g.source,
            source_id: g.source_id.clone(),
            name: g.display_name().to_string(),
            program: program_of(g).filter(|_| g.source == Source::Manual),
            prefix: prefix_of(g, &self.paths.home),
            options: has_options(g),
            set: set_folder(g),
            install_dir: g.install_dir.clone(),
            lutris_flatpak: self.game_info(g).lutris_flatpak,
        }
    }
}

/// The library's games, and where they are. What a store has of a game itself is another one too. (Where `C:\…` is,
/// is looked up later: it reads folders.)
fn others(games: &[Game], home: &Path) -> Others {
    let mut found = Others::default();
    for o in games.iter().filter(|o| o.installed) {
        // (By another launcher: Heroic, Epic's own, itch.)
        let by_a_store: Vec<PathBuf> = o.installs.iter().filter_map(|i| i.install_dir.clone()).collect();
        if !by_a_store.is_empty() {
            found.all.push((None, Other { name: o.display_name().to_string(), at: by_a_store, store: true }));
        }
        let program = program_of(o);
        let mut at: Vec<PathBuf> = o.install_dir.iter().chain(&program).cloned().collect();
        at.extend(o.emu.iter().flat_map(|e| [&e.rom].into_iter().chain(&e.files).cloned()));
        // (A game of the player's own that they added to Steam isn't Steam's.)
        let store = is_a_store(o.source) && (o.source != Source::Steam || o.steam_appid().is_some());
        found.all.push((Some(o.id), Other { name: o.display_name().to_string(), at, store }));
        if let (Some(prefix), Some(program)) = (prefix_of(o, home), program.filter(|p| on_a_windows_drive(p))) {
            found.in_prefixes.push((o.id, o.display_name().to_string(), prefix, program));
        }
    }
    found
}

impl Others {
    /// … but for the game `id`.
    fn but(&self, id: GameId) -> Vec<Other> {
        let all = self.all.iter().filter(|(whose, _)| *whose != Some(id)).map(|(_, o)| o.clone());
        let in_prefixes = self.in_prefixes.iter().filter(|o| o.0 != id).filter_map(|(_, name, prefix, program)| {
            Some(Other { name: name.clone(), at: vec![on_drive_c(prefix, program)?], store: false })
        });
        all.chain(in_prefixes).collect()
    }
}

impl Look {
    fn files(&self, here: &Here, info: &GameInfo) -> Result<Given, Cant> {
        let env = here.saves.env();
        let saves = its_saves(&here.saves, &env, info);
        let (mut game, args) = self.game(here, &env.lutris, saves.never)?;
        // (Whatever the saves are taken for, what starts the game is none.)
        let its = |mut files: std::collections::HashSet<PathBuf>| {
            files.retain(|f| *f != game.program && !received::is_program(&f.to_string_lossy()));
            files
        };
        (game.saves, game.maybe_saves) = (its(saves.sure), its(saves.maybe));
        let mut given = game.files()?;
        given.options = args || self.options;
        Ok(given)
    }

    /// Whether it could be copied, and what that goes by. `never`: [`crate::saves::worker::pcs::never_a_games`].
    pub(super) fn fits(
        &self,
        here: &Here,
        lutris: &[lutris::Install],
        never: &[PathBuf],
        stop: &Arc<AtomicBool>,
    ) -> (Result<(), Cant>, Vec<PathBuf>) {
        let mut by: Vec<PathBuf> =
            [&self.set, &self.install_dir, &self.program].into_iter().flatten().cloned().collect();
        let fits = self.game(here, lutris, never.to_vec()).and_then(|(game, _)| {
            by.extend(game.dir.iter().chain([&game.program]).cloned());
            game.fits(stop.clone())
        });
        (fits, by)
    }

    /// Its folder and what starts it, with nothing known of its saves; and whether its launcher starts it with arguments.
    fn game(&self, here: &Here, lutris: &[lutris::Install], never: Vec<PathBuf>) -> Result<(PcGame, bool), Cant> {
        let (mut program, known, args) = self.start(lutris, &here.scan).map_err(Cant::Unfit)?;
        if on_a_windows_drive(&program) {
            let its = self.prefix.as_ref().and_then(|p| on_drive_c(p, &program));
            program = its.ok_or(Cant::Unfit(Unfit::Prefix))?;
        }
        if is_java(&program) {
            return Err(Cant::Java);
        }
        let around = Around { home: here.scan.home.clone(), never, others: here.others.but(self.id) };
        let kind = program_at(&program).map(|(kind, _)| kind);
        let kind = kind.or_else(|| is_a_script(&program).then_some(ProgramKind::Script));
        // (`python3 /games/Quest/main.py`: no folder that is set makes a program of it.)
        if kind.is_none() && program.is_file() {
            return Err(Cant::Another);
        }
        let alone = || around.file_of(&program).map(|program| (None, program));
        let folder = || around.folder_of(&self.name, &program, &known).map(|its| (Some(its.dir), its.program));
        let found = match (kind, &known) {
            // An AppImage has all it needs in it, and lies in a folder with others.
            (Some(ProgramKind::AppImage), Known::Nothing) => alone(),
            (Some(ProgramKind::AppImage), Known::Launcher(_)) => folder().or_else(|_| alone()),
            _ => folder(),
        };
        let (dir, program) = found.map_err(Cant::Unfit)?;
        let ours = match &dir {
            Some(dir) => game_files::ours_in(&here.saves.paths.data_dir, dir).map_err(|e| {
                log::warn!("a game isn't given, as what Lodestar changed in its folder can't be told: {e}");
                Cant::Failed
            })?,
            None => Default::default(),
        };
        Ok((PcGame { dir, program, ours, ..Default::default() }, args))
    }

    /// What starts the game, what is known of its folder, and whether its launcher's own notes have arguments.
    fn start(&self, installs: &[lutris::Install], scan: &ScanContext) -> Result<(PathBuf, Known, bool), Unfit> {
        let (mut known, mut args) = (Known::Nothing, false);
        let program = match self.source {
            Source::Manual => self.program.clone(),
            Source::Faugus => faugus::program_of(scan, &self.source_id),
            Source::Bottles => {
                known = Known::Launcher(self.install_dir.iter().cloned().collect());
                bottles::program_of(scan, &self.source_id)
            }
            Source::Lutris => {
                let home: &Path = &scan.home;
                let game = lutris::game(installs, home, &self.source_id, self.lutris_flatpak);
                let game = game.ok_or(Unfit::Unclear)?;
                // (A shop Lutris only opens the launcher of, or that has a launcher of its own here.)
                if game.service.as_ref().is_some_and(|(s, _)| !["gog", "humblebundle"].contains(&s.as_str())) {
                    return Err(Unfit::Store);
                }
                // (An emulator's game, a browser's …)
                if !["", "wine", "linux"].contains(&game.runner.as_str()) {
                    return Err(Unfit::Unclear);
                }
                (known, args) = (Known::Launcher(game.folders), game.args);
                game.exe
            }
            _ => None,
        };
        if let Some(set) = &self.set {
            known = Known::Set(set.clone());
        }
        Ok((program.ok_or(Unfit::Unclear)?, known, args))
    }
}

#[cfg(test)]
pub(super) mod tests;
