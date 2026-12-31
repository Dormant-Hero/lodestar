//! The games of the paired PCs in this library, for each PC that lets this one copy its games. There is a switch for it
//! per PC ([`PairedPc::shows`]), on at first: what counts is that the other PC allows it. Without a paired PC, or with
//! the switch off, nothing here asks, writes or says anything.
//!
//! What a PC said it has is kept ([`lists`]), so its games are there while it is off. They come and go without a word.

use super::copies::{aside, came};
use crate::app::AppState;
use crate::db::Db;
use crate::db::sharing::PairedPc;
use crate::saves::received::No;
use crate::sharing::games::Shown;
use crate::sharing::identity::PublicKey;
use crate::sharing::lists;
use crate::sharing::service::{List, Not};
pub(crate) use ask::pretend;
pub use ask::{ELSEWHERE, FromPc, MAKES_FOLDER, Offers, Question, SAVES_TOO};
use crossbeam_channel::Receiver;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The switch for it, per PC.
pub fn shows_label(pc: &str) -> String {
    format!("Show {pc}'s games in my library")
}
/// Where they come back after "Hide these games".
pub const BACK: &str = "Settings → Share between PCs shows them again.";
/// (Short: a row has one line for it, beside the switch.)
pub const SHOWS_NOTE: &str = "Those you can copy are listed with the games that aren't installed.";

/// A connected PC is asked again after this. (That is one short message, unless its list changed.)
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5 * 60_000 });
/// … when it doesn't let this one copy games: the player may be about to allow it there.
const ALLOWED: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 60_000 });
/// … while it still looks which of its games can be copied, or couldn't answer.
const SOON: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 20_000 });

type Came = (i64, PublicKey, Option<Vec<Shown>>);

#[derive(Default)]
pub struct InLibrary {
    /// The PCs whose games are shown, and their names, as the library was told last. None: it is as it was left.
    shown: Option<Vec<(i64, PublicKey, String)>>,
    /// The switch for all sharing, the same way.
    on: Option<bool>,
    asks: HashMap<i64, Ask>,
    /// Lists that came: None, that PC has none for this one any more.
    lists: Vec<Came>,
    /// They are written down, and the library goes by them. (Whether that changed it.)
    working: Option<Receiver<bool>>,
    /// Which of them can be copied, and the question about one.
    pub(super) offers: Offers,
    /// Those that were copied.
    arrived: arrived::Arrived,
}

/// What a PC is asked.
#[derive(Default)]
struct Ask {
    /// None: at once, when it is connected.
    next: Option<Instant>,
    /// The list it gave last.
    tag: Option<String>,
    coming: Option<Receiver<Result<List, Not>>>,
}

/// The library has the games of those lists now, and no others (after each scan, and when a list changed). Whether that
/// changed anything.
pub fn merge(db: &mut Db, data: &Path) -> anyhow::Result<bool> {
    // (A scan and a list that came may get here together: the lists have to be read after the other one is through, or
    // an older one would get in last.)
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let pcs: Vec<PairedPc> = db.paired_pcs()?.into_iter().filter(|p| p.shows).collect();
    let all: Vec<Vec<Shown>> = pcs.iter().map(|p| lists::of(data, p.id, &p.key).unwrap_or_default()).collect();
    // (What can't be copied isn't offered.)
    let ready: Vec<Vec<&Shown>> = all.iter().map(|games| games.iter().filter(|g| g.ready).collect()).collect();
    let aside = db.paired_aside()?;
    let changed = db.merge_paired(&pcs.iter().zip(ready).collect::<Vec<_>>())?;
    let now = db.paired_aside()?;
    if now != aside {
        crate::art::aside::keep(&data.join("art"), &now);
    }
    Ok(changed)
}

/// These lists came. Whether the library changed with them.
fn take_in(db: &mut Db, data: &Path, lists: Vec<Came>) -> anyhow::Result<bool> {
    let pcs = db.paired_pcs()?;
    // (Not of one that was switched off since it was asked.)
    let wanted = |l: &Came| pcs.iter().any(|p| p.shows && (p.id, p.key) == (l.0, l.1));
    for (pc, key, games) in lists.into_iter().filter(wanted) {
        match games {
            Some(games) => lists::keep(data, pc, &key, games)?,
            None => lists::forget(data, pc),
        }
    }
    merge(db, data)
}

impl AppState {
    /// The player wants the games of the PC `pc` in the library, or not any more.
    pub(crate) fn show_games_of(&mut self, pc: i64, on: bool) {
        if let Err(e) = self.db.show_games_of(pc, on) {
            self.notify_error(format!("Couldn't keep that: {e:#}"));
        }
        self.reload_sharing();
    }

    /// The games of every other PC go out of the library, as with the switch of each.
    pub(crate) fn hide_paired_games(&mut self) {
        let shown: Vec<_> = self.sharing.pcs.iter().filter(|p| p.shows).map(|p| (p.id, p.name.clone())).collect();
        for (pc, _) in &shown {
            self.show_games_of(*pc, false);
        }
        // (It couldn't be written down: that was said.)
        if self.sharing.pcs.iter().any(|p| p.shows) {
            return;
        }
        let whose = if let [(_, name)] = &shown[..] { format!("The games of {name}") } else { "Their games".into() };
        self.notify(format!("{whose} are hidden. {BACK}"));
    }

    /// The switch for all sharing was turned: their games go, or come back.
    pub(super) fn show_games_while_sharing(&mut self) {
        let on = self.config.sharing.enabled;
        if self.sharing.in_library.on.replace(on) == Some(on) {
            return;
        }
        // (Who never had one shown has nothing to write.)
        if !self.db.paired_pcs().is_ok_and(|all| all.iter().any(|p| p.shows)) {
            return;
        }
        match self.db.list_paired(on) {
            Ok(false) => {}
            Ok(true) => self.merge_lists(),
            Err(e) => log::warn!("the other PCs' games: {e:#}"),
        }
    }

    /// The paired PCs were read anew: one may be gone, switched on or off, or have another name.
    pub(super) fn show_games_of_those_paired(&mut self) {
        let shown = self.sharing.pcs.iter().filter(|p| p.shows);
        let shown: Vec<_> = shown.map(|p| (p.id, p.key, p.name.clone())).collect();
        let before = self.sharing.in_library.shown.replace(shown.clone());
        if before.is_none_or(|b| b == shown) {
            return;
        }
        let ids: Vec<i64> = shown.iter().map(|s| s.0).collect();
        self.sharing.in_library.asks.retain(|pc, _| ids.contains(pc));
        self.sharing.in_library.lists.retain(|l| ids.contains(&l.0));
        lists::keep_only(&self.paths.data_dir, &ids);
        self.merge_lists();
    }

    /// At once: the player just switched something.
    fn merge_lists(&mut self) {
        match merge(&mut self.db, &self.paths.data_dir) {
            Ok(true) => self.reload_library(),
            Ok(false) => {}
            Err(e) => log::warn!("the other PCs' games: {e:#}"),
        }
    }

    /// Ask the connected PCs for their lists now and then, and take in those that came. Never while a game runs.
    pub(super) fn poll_lists(&mut self) {
        let shown = self.sharing.in_library.shown.as_ref().is_some_and(|s| !s.is_empty());
        if !shown && self.sharing.in_library.working.is_none() {
            return;
        }
        if let Some(changed) = self.sharing.in_library.working.as_ref().and_then(came) {
            self.sharing.in_library.working = None;
            if changed == Some(true) {
                self.reload_library();
                self.queue_metadata();
            }
        }
        if !self.launcher.active_games().is_empty() {
            return;
        }
        let now = Instant::now();
        for (pc, key, _) in self.sharing.in_library.shown.clone().unwrap_or_default() {
            let mut ask = self.sharing.in_library.asks.remove(&pc).unwrap_or_default();
            self.ask_for_list(pc, key, &mut ask, now);
            self.sharing.in_library.asks.insert(pc, ask);
        }
        let l = &mut self.sharing.in_library;
        if l.working.is_none() && !l.lists.is_empty() {
            let lists = std::mem::take(&mut l.lists);
            let (data, db) = (self.paths.data_dir.clone(), self.paths.db_file());
            self.sharing.in_library.working = Some(aside(self.ctx(), move || {
                let changed = Db::open(&db).and_then(|mut db| take_in(&mut db, &data, lists));
                changed.map_err(|e| log::warn!("the other PCs' games: {e:#}")).unwrap_or(false)
            }));
        }
    }

    fn ask_for_list(&mut self, pc: i64, key: PublicKey, ask: &mut Ask, now: Instant) {
        if let Some(said) = ask.coming.as_ref().and_then(came) {
            ask.coming = None;
            let after = match said.unwrap_or(Err(Not::Connected)) {
                Ok(list) => {
                    if let Some(games) = list.games {
                        ask.tag = list.tag;
                        self.sharing.in_library.lists.push((pc, key, Some(games)));
                    }
                    if list.looking { SOON } else { EVERY }
                }
                // (It doesn't let this one copy its games any more.)
                Err(Not::No(No::Off)) => {
                    ask.tag = None;
                    if lists::of(&self.paths.data_dir, pc, &key).is_some() {
                        self.sharing.in_library.lists.push((pc, key, None));
                    }
                    ALLOWED
                }
                Err(Not::Older) => EVERY,
                Err(_) => SOON,
            };
            ask.next = Some(now + after);
        }
        if !self.connected_to(pc) {
            // (Back again, it is asked at once.)
            ask.next = None;
            return;
        }
        match ask.next.and_then(|at| at.checked_duration_since(now)).filter(|d| !d.is_zero()) {
            Some(after) => self.ctx().request_repaint_after(after),
            None if ask.coming.is_none() => {
                ask.coming = self.asker(pc).map(|a| a.installed_since(ask.tag.clone()));
            }
            None => {}
        }
    }
}

mod arrived;
mod ask;
#[cfg(test)]
mod tests;
