//! Which game of the other PC is which game here.
//!
//! Each PC says what its games are: the store and its number, the launcher, the console, whether it
//! is the Linux or the Windows version. Never a path, nor how the launcher is installed: a Flatpak
//! here and an AppImage there are the same launcher, and each PC finds its own. Numbers that only mean
//! something on one PC (a Lutris game's, a ROM's, a non-Steam game's) aren't told as a store's.
//!
//! A game is only taken for another by itself when nothing speaks against it; else the player is asked.

use crate::emulation::platforms;
use crate::model::{Game, GameId, Source};
use crate::saves::received::No;
use crate::saves_app::name_key;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// What a PC says about one of its games.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// Its number in that PC's library, to speak of it later.
    pub id: GameId,
    pub name: String,
    /// The store or launcher ([`Source::key`]).
    pub source: String,
    /// The store's number for it.
    #[serde(default)]
    pub store_id: Option<String>,
    pub installed: bool,
    /// "windows", "linux" …: the version installed.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub rom: Option<Rom>,
}

/// … an emulated one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rom {
    pub console: String,
    #[serde(default)]
    pub crc: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
}

/// A game that PC has installed, for the page that copies games.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub told: Told,
    /// Bytes, when it is known there.
    #[serde(default)]
    pub size: Option<u64>,
    /// Of a PC game: whether its files can be asked for. None: an emulated one, or that Lodestar can't copy PC games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pc: Option<PcSays>,
    /// It was looked at there, and can be copied. (Not so of a PC with an older Lodestar.)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PcSays {
    /// (Its folder is looked at only then.)
    Ask,
    Not(No),
}

/// What a game here is on the other PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    Same(GameId),
    /// The Linux version on one PC, the Windows version on the other: they keep their saves apart.
    OtherVersion(GameId),
    /// One of these, or none: only the player knows.
    Ask(Vec<GameId>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    No,
    Maybe,
    OtherVersion,
    Same,
}

/// The store's own number for `g`, the same on every PC.
fn store_id(g: &Game) -> Option<String> {
    let id = g.source_id.as_str();
    match g.source {
        Source::Steam => g.steam_appid().map(|a| a.to_string()),
        Source::Epic | Source::Gog | Source::Amazon => Some(id.to_string()),
        Source::BattleNet | Source::Ea | Source::Ubisoft | Source::Rockstar | Source::Riot | Source::HoYoPlay => {
            // (`@…`: a second copy, in another prefix of this PC.)
            Some(id.rsplit_once('@').map_or(id, |(id, _)| id).to_string())
        }
        _ => None,
    }
}

/// What to say of `g`. None: it is nothing to share (it runs on another computer, or is on one).
pub fn tell(g: &Game) -> Option<Told> {
    if matches!(g.source, Source::Moonlight | Source::Romm | Source::Paired) {
        return None;
    }
    Some(Told {
        id: g.id,
        name: g.name.clone(),
        source: g.source.key().to_string(),
        store_id: store_id(g),
        installed: g.installed,
        version: g.platform.clone().filter(|_| g.installed && g.emu.is_none()),
        rom: g.emu.as_ref().map(|e| Rom {
            console: e.platform.clone(),
            crc: e.crc.clone(),
            serial: e.serial.clone(),
            region: e.region.clone(),
        }),
    })
}

/// … of any game of the library, to know what is here already: one on a ROM server is the ROM.
pub fn tell_of_library(g: &Game) -> Option<Told> {
    let console = g.platform.as_deref().filter(|_| g.source == Source::Romm).and_then(platforms::by_name);
    let Some(console) = console else { return tell(g) };
    let rom = Rom { console: console.id.into(), crc: None, serial: None, region: None };
    let (name, source) = (g.name.clone(), g.source.key().to_string());
    Some(Told { id: g.id, name, source, store_id: None, installed: false, version: None, rom: Some(rom) })
}

/// Both are known, and … the same / not the same.
fn known<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> Option<bool> {
    Some(a.as_ref()? == b.as_ref()?)
}

fn fit(a: &Told, b: &Told) -> Fit {
    let name = name_key(&a.name);
    let named = !name.is_empty() && name == name_key(&b.name);
    let maybe = if named { Fit::Maybe } else { Fit::No };
    match (&a.rom, &b.rom) {
        (Some(a), Some(b)) => return fit_roms(a, b, named),
        (None, None) => {}
        _ => return Fit::No,
    }
    let same_source = a.source == b.source;
    let same = match known(&a.store_id, &b.store_id) {
        Some(same) if same_source => same,
        // (Another store's: another copy, with saves of its own.)
        Some(_) => return Fit::No,
        // (From a store here, by hand or in Lutris there.)
        None if !same_source || a.store_id.is_some() || b.store_id.is_some() => return maybe,
        // (Instances are often named by the game's version only.)
        None if a.source == Source::Minecraft.key() => return maybe,
        None => named,
    };
    if !same {
        // (EA has two numbers for a game, and the launcher doesn't always say which.)
        return if same_source && a.source == Source::Ea.key() { maybe } else { Fit::No };
    }
    match (&a.version, &b.version) {
        _ if !a.installed || !b.installed => Fit::Same,
        (Some(a), Some(b)) if a != b => Fit::OtherVersion,
        (Some(_), None) | (None, Some(_)) => Fit::Maybe,
        _ => Fit::Same,
    }
}

fn fit_roms(a: &Rom, b: &Rom, named: bool) -> Fit {
    if a.console != b.console {
        return Fit::No;
    }
    let serial = known(&a.serial, &b.serial);
    match known(&a.crc, &b.crc) {
        Some(true) => return Fit::Same,
        // (Another revision, or the same disc packed in another way.)
        Some(false) if named || serial == Some(true) => return Fit::Maybe,
        Some(false) => return Fit::No,
        None => {}
    }
    if serial == Some(false) || known(&a.region, &b.region) == Some(false) || !named {
        return if serial == Some(true) { Fit::Maybe } else { Fit::No };
    }
    Fit::Same
}

/// What two games that may be the same have in common, one of these at least.
fn keys(t: &Told) -> Vec<String> {
    let mut keys = vec![format!("name {}", name_key(&t.name))];
    keys.extend(t.store_id.as_ref().map(|id| format!("store {} {id}", t.source)));
    if let Some(r) = &t.rom {
        keys.extend(r.crc.as_ref().map(|c| format!("crc {c}")));
        keys.extend(r.serial.as_ref().map(|s| format!("serial {s}")));
    }
    keys
}

/// What the games `here` are among those `there`; one that isn't there is left out. No game is the same
/// as two others: then it is asked about.
pub fn matches(here: &[Told], there: &[Told]) -> HashMap<GameId, Match> {
    let mut seen = HashSet::new();
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, t) in there.iter().enumerate().filter(|(_, t)| seen.insert(t.id)) {
        for k in keys(t) {
            by_key.entry(k).or_default().push(i);
        }
    }
    // The best there is for each, and how often each one there is the best.
    let mut best: Vec<(GameId, Fit, Vec<GameId>)> = vec![];
    let mut taken: HashMap<GameId, usize> = HashMap::new();
    for t in here {
        let mut near: Vec<usize> = keys(t).iter().filter_map(|k| by_key.get(k)).flatten().copied().collect();
        near.sort_unstable();
        near.dedup();
        let fits: Vec<(Fit, GameId)> = near.into_iter().map(|i| (fit(t, &there[i]), there[i].id)).collect();
        let Some(top) = fits.iter().map(|f| f.0).max().filter(|f| *f != Fit::No) else { continue };
        let ids: Vec<GameId> = fits.into_iter().filter(|f| f.0 == top).map(|f| f.1).collect();
        if top == Fit::Same {
            ids.iter().for_each(|id| *taken.entry(*id).or_default() += 1);
        }
        best.push((t.id, top, ids));
    }
    let settled: HashSet<GameId> = best
        .iter()
        .filter_map(|(_, f, ids)| match ids[..] {
            [id] if *f == Fit::Same && taken[&id] == 1 => Some(id),
            _ => None,
        })
        .collect();
    let what = |(id, fit, mut ids): (GameId, Fit, Vec<GameId>)| {
        let one = match ids[..] {
            [one] => Some(one),
            _ => None,
        };
        let m = match (fit, one) {
            (Fit::Same, Some(one)) if settled.contains(&one) => Match::Same(one),
            (Fit::OtherVersion, Some(one)) if !settled.contains(&one) => Match::OtherVersion(one),
            _ => {
                ids.retain(|i| !settled.contains(i));
                Match::Ask(ids)
            }
        };
        (m != Match::Ask(vec![])).then_some((id, m))
    };
    best.into_iter().filter_map(what).collect()
}

#[cfg(test)]
mod tests;
