//! Which games of this PC can be copied, found out before another PC asks for one: its library offers no game that
//! this one then doesn't give.
//!
//! Only for a PC that may have games. It is done on the side with the lowest priority, never while a game runs or a scan
//! does, and what was found is kept until the game, its folder or the library around it changes. What is asked for is
//! looked at in full all the same ([`super::pc`]): this only says what will most likely come of that.

use super::pc::{Here, Look};
use super::{files_of, why};
use crate::app::AppState;
use crate::db::fnv1a;
use crate::fsutil::write_atomic_private;
use crate::model::{EmuRef, GameId};
use crate::saves::received::No;
use crate::saves::worker::give_way;
use crate::saves::worker::pcs::never_a_games;
use crate::scan::emulation::roots::{Env, collect};
use crossbeam_channel::{Receiver, Sender, TryRecvError, unbounded};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// After the start, and after the library changed: it often does so again.
const REST: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 15_000 });
/// The folders are looked at for changes this often. (Nothing is read then but when they changed.)
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 10 * 60_000 });

/// Whether a game can be copied, and what that was found by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Found {
    /// The library and the settings, as far as they count.
    by: u64,
    /// Its files and folders, and when each changed last (0: it isn't there).
    seen: Vec<(PathBuf, i64)>,
    fits: Result<(), No>,
}

#[derive(Default)]
pub struct Ahead {
    /// None: what was kept wasn't read yet.
    found: Option<HashMap<GameId, Found>>,
    /// The library that all of it was found for, and when that was.
    done: Option<(Of, Instant)>,
    now: Option<Now>,
}

/// The library's generation, and whether PC games go too.
type Of = (u64, bool);

struct Now {
    of: Of,
    coming: Receiver<(GameId, Found)>,
    stop: Arc<AtomicBool>,
}

impl Drop for Now {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A game to look at.
#[derive(Clone, Debug)]
enum Game {
    Rom(Box<EmuRef>),
    Pc(Box<Look>),
}

impl Ahead {
    /// None: it wasn't looked at yet.
    pub(super) fn says(&self, game: GameId) -> Option<Result<(), No>> {
        self.found.as_ref()?.get(&game).map(|f| f.fits)
    }
}

/// (Paths of this PC: it is never sent.)
fn file(data: &Path) -> PathBuf {
    data.join("sharing").join("looked.json")
}

fn kept(data: &Path) -> HashMap<GameId, Found> {
    let text = std::fs::read(file(data)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

impl AppState {
    /// Look at those games that changed, when there is time for it.
    pub(in crate::sharing_app) fn poll_ahead(&mut self) {
        let gives = self.sharing.pcs.iter().any(|p| p.gives);
        if !gives {
            self.sharing.ahead = Ahead::default();
            return;
        }
        let data = self.paths.data_dir.clone();
        let of = (self.library.generation, self.sharing.pcs.iter().any(|p| p.gives && p.gives_pc));
        let ahead = &mut self.sharing.ahead;
        let found = ahead.found.get_or_insert_with(|| kept(&data));
        if let Some(now) = &ahead.now {
            let over = loop {
                match now.coming.try_recv() {
                    Ok((id, f)) => drop(found.insert(id, f)),
                    Err(e) => break e == TryRecvError::Disconnected,
                }
            };
            if over {
                let stopped = now.stop.load(Ordering::Relaxed);
                ahead.done = (!stopped).then(|| (now.of, Instant::now()));
                ahead.now = None;
            }
        }
        if !self.launcher.active_games().is_empty() || self.scan.running {
            if let Some(now) = &self.sharing.ahead.now {
                now.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.sharing.ahead.now.is_some() {
            return;
        }
        let since = self.sharing.ahead.done.get_or_insert_with(|| ((u64::MAX, false), Instant::now()));
        let after = if since.0 == of { AGAIN } else { REST };
        match after.checked_sub(since.1.elapsed()).filter(|d| !d.is_zero()) {
            Some(d) => self.ctx().request_repaint_after(d),
            None => self.look_ahead(of),
        }
    }

    fn look_ahead(&mut self, of: Of) {
        let mut games = vec![];
        for g in self.library.games.iter().filter(|g| g.installed && !g.hidden) {
            match &g.emu {
                Some(e) => games.push((g.id, Game::Rom(Box::new(e.clone())))),
                None if of.1 && super::pc::says(g, true) == Some(super::PcSays::Ask) => {
                    games.push((g.id, Game::Pc(Box::new(self.look_at(g)))));
                }
                None => {}
            }
        }
        let known = self.sharing.ahead.found.clone().unwrap_or_default();
        let (here, data) = (self.here_for_looks(), self.paths.data_dir.clone());
        let (tell, coming) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        self.sharing.ahead.now = Some(Now { of, coming, stop: stop.clone() });
        let ctx = self.ctx().clone();
        std::thread::spawn(move || {
            give_way();
            look_at_all(games, known, &here, &data, &stop, &tell);
            drop(tell);
            ctx.request_repaint();
        });
    }
}

/// How many had to be looked at.
fn look_at_all(
    games: Vec<(GameId, Game)>,
    mut known: HashMap<GameId, Found>,
    here: &Here,
    data: &Path,
    stop: &Arc<AtomicBool>,
    tell: &Sender<(GameId, Found)>,
) -> usize {
    let begun = Instant::now();
    let env = here.saves.env();
    let never = never_a_games(&env);
    let roots = collect(&here.scan, &Env::real(&here.scan));
    // (Another version may judge otherwise.)
    let version = env!("CARGO_PKG_VERSION");
    let by_roms = format!("{version} {roots:?}");
    let by_pc = format!("{version} {never:?} {:?}", here.others);
    let by = |around: u64, g: &Game| fnv1a(format!("{around} {g:?}").as_bytes());
    let (by_roms, by_pc) = (fnv1a(by_roms.as_bytes()), fnv1a(by_pc.as_bytes()));

    let before = known.clone();
    let there: std::collections::HashSet<GameId> = games.iter().map(|g| g.0).collect();
    known.retain(|id, _| there.contains(id));
    let mut looked = 0;
    for (id, g) in &games {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let by = by(if matches!(g, Game::Rom(_)) { by_roms } else { by_pc }, g);
        if known.get(id).is_some_and(|f| f.by == by && f.seen.iter().all(|(p, at)| changed(p) == *at)) {
            continue;
        }
        let (fits, mut paths) = match g {
            Game::Rom(e) => {
                let files = [&e.rom].into_iter().chain(&e.files).chain(&e.updates).chain(&e.dlc);
                (files_of(e, &roots).map(drop), files.cloned().collect::<Vec<_>>())
            }
            Game::Pc(look) => look.fits(here, &env.lutris, &never, stop),
        };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        looked += 1;
        paths.dedup();
        let seen = paths.into_iter().map(|p| (changed(&p), p)).map(|(at, p)| (p, at)).collect();
        let found = Found { by, seen, fits: fits.map_err(why) };
        known.insert(*id, found.clone());
        let _ = tell.send((*id, found));
    }
    if known != before {
        let kept = serde_json::to_vec(&known).map_err(Into::into);
        if let Err(e) = kept.and_then(|text| write_atomic_private(&file(data), &text)) {
            log::warn!("which games can be copied couldn't be kept: {e}");
        }
    }
    if looked > 0 {
        log::info!("sharing: looked at {looked} of {} games to be copied in {:?}", games.len(), begun.elapsed());
    }
    looked
}

/// When `p` changed last. (Of a folder: something in it came or went.)
fn changed(p: &Path) -> i64 {
    std::fs::metadata(p).map_or(0, |m| m.mtime() * 1_000_000_000 + m.mtime_nsec())
}

#[cfg(test)]
mod tests;
