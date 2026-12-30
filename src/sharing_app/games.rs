//! Games that are copied between two paired PCs ([`crate::sharing::copy`]): what this PC gives.
//!
//! A PC gives its games only to those the player allowed it to ([`PairedPc::gives`], off at first). Without that no
//! file is looked for, and the service itself says no.

use crate::app::AppState;
use crate::db::sharing::PairedPc;
use crate::emulation::platforms;
use crate::model::{EmuRef, Game, GameId};
use crate::saves::received::No;
use crate::saves::worker::give_way;
use crate::scan::ScanContext;
use crate::scan::emulation::roots::{Env, Layout, Root, collect};
use crate::sharing::copy::folder::Unfit;
use crate::sharing::copy::give::{Cant, Given};
use crate::sharing::copy::list::What;
use crate::sharing::games::{PcSays, Shown, tell};
use crate::sharing::service::Installed;
use crossbeam_channel::Sender;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// A game a PC asked for the files of: the player sees here what goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastGiven {
    pub name: String,
    pub files: Vec<(String, u64)>,
}

/// … by the PC.
pub type GivenTo = Arc<Mutex<HashMap<i64, Arc<LastGiven>>>>;

impl AppState {
    /// The player let a paired PC copy games from here, or not any more.
    pub(crate) fn give_games_to(&mut self, pc: i64, on: bool) {
        if let Err(e) = self.db.give_games_to(pc, on) {
            self.notify_error(format!("Couldn't keep that: {e:#}"));
        }
        self.reload_sharing();
    }

    /// … PC games too, or not any more.
    pub(crate) fn give_pc_games_to(&mut self, pc: i64, on: bool) {
        if let Err(e) = self.db.give_pc_games_to(pc, on) {
            self.notify_error(format!("Couldn't keep that: {e:#}"));
        }
        self.reload_sharing();
    }

    /// (The service looks at it for each piece of a game.)
    pub(super) fn say_who_may_have_games(&self) {
        if let Some(s) = &self.sharing.service {
            s.set_gives(self.sharing.pcs.iter().filter(|p| p.gives).map(|p| p.key).collect());
            s.set_gives_pc(self.sharing.pcs.iter().filter(|p| p.gives && p.gives_pc).map(|p| p.key).collect());
        }
    }

    /// While a game runs here, copying waits: the drive and the network are the game's.
    pub(super) fn poll_giving(&self) {
        if let Some(s) = &self.sharing.service {
            s.set_playing(!self.launcher.active_games().is_empty());
        }
    }

    /// `pc` wants to know which games it can have.
    pub(super) fn games_to_show(&self, pc: &PairedPc) -> Result<Installed, No> {
        if !pc.gives {
            return Err(No::Off);
        }
        let games = self.library.games.iter().filter(|g| g.installed && !g.hidden);
        let mut looking = false;
        let shown = |g: &Game| {
            let says = pc::says(g, pc.gives_pc);
            let looked = match says {
                // (Not one that is copied, by the library alone.)
                Some(PcSays::Not(_)) => None,
                None if g.emu.is_none() => None,
                _ => {
                    let looked = self.sharing.ahead.says(g.id);
                    looking |= looked.is_none();
                    looked
                }
            };
            let says = says.map(|s| looked.and_then(Result::err).map_or(s, PcSays::Not));
            Some(Shown { told: tell(g)?, size: g.size_bytes, pc: says, ready: looked == Some(Ok(())) })
        };
        let games = games.filter_map(shown).collect();
        // (Nothing is looked at while a game runs: it needn't ask again soon.)
        Ok(Installed { games, looking: looking && self.launcher.active_games().is_empty() })
    }

    /// `pc` wants to copy `game`: which files that are.
    pub(super) fn give_files(&self, pc: &PairedPc, game: GameId, reply: Sender<Result<Arc<Given>, No>>) {
        let game = self.library.get(game).filter(|g| !g.hidden && g.installed);
        if let Some(g) = game.filter(|g| g.emu.is_none() && pc.gives && pc::says(g, true).is_some()) {
            return match pc::says(g, pc.gives_pc) {
                Some(PcSays::Ask) => self.give_pc_files(pc, g, reply),
                Some(PcSays::Not(no)) => drop(reply.send(Err(no))),
                None => drop(reply.send(Err(No::NotThere))),
            };
        }
        let emu = game.and_then(|g| Some((g.display_name().to_string(), g.emu.clone()?)));
        let emu = match emu {
            _ if !pc.gives => Err(No::Off),
            None => Err(No::NotThere),
            Some(e) => Ok(e),
        };
        let (name, emu) = match emu {
            Ok(e) => e,
            Err(no) => {
                let _ = reply.send(Err(no));
                return;
            }
        };
        let mut ctx = ScanContext::from_config(&self.config);
        ctx.home = self.paths.home.clone();
        let (id, shown) = (pc.id, self.sharing.given.clone());
        // (It looks for the ROM folders, and into files that may be a BIOS.)
        std::thread::spawn(move || {
            give_way();
            say(files_of(&emu, &collect(&ctx, &Env::real(&ctx))), id, name, &shown, &reply);
        });
    }
}

/// … to the PC `id`, and to this one's player.
fn say(said: Result<Given, Cant>, id: i64, name: String, shown: &GivenTo, reply: &Sender<Result<Arc<Given>, No>>) {
    if let Ok(given) = &said {
        let files = given.entries.iter().filter(|e| e.what != What::Folder);
        let files = files.map(|e| (e.path.clone(), e.size())).collect();
        shown.lock().insert(id, Arc::new(LastGiven { name, files }));
    }
    let _ = reply.send(said.map(Arc::new).map_err(why));
}

fn why(cant: Cant) -> No {
    match cant {
        Cant::Gone => No::NotThere,
        Cant::Private => No::Private,
        Cant::Installed => No::Installed,
        Cant::Java => No::Java,
        Cant::Another => No::Another,
        Cant::TooMany | Cant::Name | Cant::Failed => No::Failed,
        Cant::Unfit(unfit) => match unfit {
            Unfit::Gone => No::NotThere,
            Unfit::Unclear => No::FolderUnclear,
            Unfit::Wide => No::FolderWide,
            Unfit::Prefix => No::FolderPrefix,
            Unfit::BesideStore => No::FolderBesideStore,
            Unfit::Shared => No::FolderShared,
            Unfit::Store => No::FolderStore,
        },
    }
}

fn files_of(e: &EmuRef, roots: &[Root]) -> Result<Given, Cant> {
    let all: Vec<(PathBuf, String)> = roots.iter().map(|r| (r.path.clone(), r.layout.map_id().to_string())).collect();
    Given::rom(e, &console_folder(e, roots), &all)
}

/// The folder the games of `e`'s console are in, of those it is in.
fn console_folder(e: &EmuRef, roots: &[Root]) -> PathBuf {
    let beside = || e.rom.parent().unwrap_or(&e.rom).to_path_buf();
    let within = roots.iter().filter(|r| e.rom.starts_with(&r.path) && e.rom != r.path);
    let Some(root) = within.max_by_key(|r| r.path.components().count()) else { return beside() };
    if let Layout::Platform(_) = root.layout {
        return root.path.clone();
    }
    let named = |dir: &std::path::Path| {
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        platforms::by_folder_name(&name).is_some_and(|p| p.id == e.platform)
    };
    // (The outermost one: a game's own folder may be named like its console too.)
    let way = e.rom.ancestors().skip(1).take_while(|a| a.starts_with(&root.path));
    way.filter(|a| named(a)).last().map_or_else(beside, |a| a.to_path_buf())
}

pub(super) mod ahead;
pub(super) mod pc;
#[cfg(test)]
pub(crate) mod tests;
