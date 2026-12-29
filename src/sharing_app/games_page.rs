//! "Games on <PC>": what can be done with each game of a paired PC, in the words both modes show.

use super::copies::{Found, Row, Shelf};
use crate::app::AppState;
use crate::db::sharing::PairedPc;
use crate::emulation::{console_label, detect, platforms, registry};
use crate::model::{GameId, Source};
use crate::saves::received::No;
use crate::saves::size_label;
use crate::sharing::copy::run::End;
use crate::sharing::copy::take::{MARGIN, Stop};
use crate::sharing::games::{Match, Shown};
use crate::sharing::service::Not;
use std::collections::HashMap;

/// What copying is, under the page's heading.
pub const COPY_NOTE: &str = "Copying games is new and needs testing. Nothing that is on this PC already is replaced.";
/// What the switch for it is called, on the PC that has the games.
pub const GIVES: &str = "Let it copy games";
/// What "Forget it" does with a copy whose folder can't be reached.
pub const FORGET: &str = "Lodestar stops asking for it. What was copied stays on that drive.";
/// What always stays behind.
pub const STAYS: &str = "BIOS files, keys and store logins never leave a PC.";
/// About the saves of a game that is copied.
pub const SAVES: &str = "Saves aren't part of the copy. Once a game is here you can get them too, but not for every \
                         emulator yet. If a game keeps its save inside its own file, that comes along.";

/// How much the picked games are together. None: that PC doesn't know a game's size.
pub fn picked_line(sizes: impl Iterator<Item = Option<u64>>) -> String {
    let sizes: Vec<_> = sizes.collect();
    let size = sizes.iter().flatten().fold(0u64, |n, s| n.saturating_add(*s));
    let unknown = sizes.contains(&None);
    match (sizes.len(), size) {
        (0, _) => "Tick the games you want. You see their files before anything is copied.".into(),
        (_, 0) => "Picked: size not known yet".into(),
        _ => format!("Picked: {} {}", if unknown { "more than" } else { "about" }, crate::saves::size_label(size)),
    }
}

/// Copies whose notes can't be read. None: there are none.
pub fn unread_line(n: usize) -> Option<String> {
    let games = if n == 1 { "a game".to_string() } else { format!("{n} games") };
    (n > 0).then(|| {
        format!(
            "Lodestar can't read its notes on {games} it was copying: they are damaged, or from a newer Lodestar. What \
             was copied is in hidden folders called .lodestar-copy-… in your ROM folders."
        )
    })
}

pub fn gives_note(pc: &str) -> String {
    format!("{pc} may copy emulated games from here, never BIOS files, keys or logins. Needs testing.")
}

/// How Steam's own way works. (Lodestar can't see whether Steam did it that way.)
pub fn steam_note(pc: &str) -> String {
    format!(
        "Steam can take a game's files from {pc} by itself instead of downloading them. For that Steam has to run on \
         both PCs with the same account, and {pc}'s firewall has to let Steam in (port 27040)."
    )
}

/// What can be done with a game of the other PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Can {
    /// It is here already.
    Here,
    /// It is being copied: which copy.
    Coming(String),
    Copy,
    /// Steam installs it: the game here.
    Steam(GameId),
    /// … or by its number there, as the library here doesn't know it: Steam says whether the account has it.
    SteamPage(u32),
    /// Only said, what helps.
    Not(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnPage {
    pub game: Shown,
    pub can: Can,
    /// The console or the store, how large it is, and what else there is to say.
    pub line: String,
}

/// The list as it was worked out for a library and the copies there were (how many, the last one, and those done).
pub struct Listing {
    of: (u64, usize, Option<String>, usize),
    rows: std::sync::Arc<Vec<OnPage>>,
}

impl AppState {
    /// The PCs this one may look for games on: those with sharing running.
    pub(crate) fn pcs_with_games(&self) -> Vec<PairedPc> {
        if self.sharing.status().is_some() { self.sharing.pcs.clone() } else { vec![] }
    }

    /// The games of the PC `pc`, by name. None: they didn't come yet.
    pub(crate) fn games_on(&mut self, pc: i64) -> Option<std::sync::Arc<Vec<OnPage>>> {
        let c = &self.sharing.copies;
        let Shelf::Here(there) = c.shelves.get(&pc)? else { return None };
        let of = (self.library.generation, c.rows.len(), c.rows.last().map(|r| r.id.clone()), c.done.len());
        if let Some(l) = c.listings.get(&pc).filter(|l| l.of == of) {
            return Some(l.rows.clone());
        }
        let here = self.games_here_of(there);
        let steam = |g: &crate::model::Game| Some((g.steam_appid()?, (g.id, g.installed)));
        let steam = self.library.games.iter().filter(|g| g.source == Source::Steam).filter_map(steam).collect();
        let row = |g: &Shown| self.on_page(pc, g, here.get(&g.told.id), &steam);
        let mut rows: Vec<OnPage> = there.iter().map(row).collect();
        rows.sort_by_cached_key(|r| r.game.told.name.to_lowercase());
        let rows = std::sync::Arc::new(rows);
        self.sharing.copies.listings.insert(pc, Listing { of, rows: rows.clone() });
        Some(rows)
    }

    fn on_page(&self, pc: i64, g: &Shown, here: Option<&Match>, steam: &SteamHere) -> OnPage {
        let t = &g.told;
        let source = Source::ALL.iter().copied().find(|s| s.key() == t.source);
        let console = t.rom.as_ref().map(|r| match platforms::by_id(&r.console) {
            Some(p) => console_label(p),
            None => r.console.as_str(),
        });
        let of = console.or(source.map(Source::display)).unwrap_or("Another launcher");
        let mut line = of.to_string();
        if let Some(size) = g.size {
            line += &format!(" · {}", size_label(size));
        }
        let coming = self.sharing.copies.rows.iter().find(|r| (r.about.pc, r.about.game) == (pc, t.id));
        let can = match (coming, here) {
            (Some(r), _) => Can::Coming(r.id.clone()),
            (None, Some(Match::Same(_) | Match::OtherVersion(_))) => Can::Here,
            // (The library doesn't have it yet.)
            _ if self.sharing.copies.done.iter().any(|d| (d.pc, d.game) == (pc, t.id)) => Can::Here,
            _ if t.rom.is_some() => Can::Copy,
            _ => other_way(g, source, steam),
        };
        if let (Can::Copy, Some(Match::Ask(maybe))) = (&can, here)
            && let Some(m) = maybe.first().and_then(|id| self.library.get(*id))
        {
            line += &format!(" · Maybe the same as {} here", m.display_name());
        }
        OnPage { game: g.clone(), can, line }
    }

    /// Why the PC's games aren't shown.
    pub(crate) fn no_games_line(&self, pc: &PairedPc) -> Option<String> {
        let Some(Shelf::Not(not, _)) = self.sharing.copies.shelves.get(&pc.id) else { return None };
        let name = &pc.name;
        Some(match not {
            Not::Connected => format!("{name} isn't connected. Is it on, with Lodestar running?"),
            Not::Older => format!("{name} has an older Lodestar. Update it there first."),
            Not::No(No::Off) => {
                format!(
                    "{name} doesn't let this PC copy its games. Turn on \"{GIVES}\" there: Settings, Share between PCs."
                )
            }
            _ => format!("{name} didn't say which games it has. Try again."),
        })
    }
}

/// The Steam games in this library, by their number at Steam, and whether each is installed.
type SteamHere = HashMap<u32, (GameId, bool)>;

/// A game that isn't copied: how else it gets here.
fn other_way(g: &Shown, source: Option<Source>, steam: &SteamHere) -> Can {
    let Some(source) = source else { return Can::Not("Update Lodestar on this PC to see more.".into()) };
    if source == Source::Steam
        && let Some(app) = g.told.store_id.as_ref().and_then(|a| a.parse().ok())
    {
        return match steam.get(&app) {
            // (Which version it is may not be known on one of the PCs.)
            Some((_, true)) => Can::Here,
            Some((id, false)) => Can::Steam(*id),
            None => Can::SteamPage(app),
        };
    }
    Can::Not(match source {
        Source::Epic | Source::Gog | Source::Amazon | Source::Heroic => {
            "Install it from its store here. Copying it comes later.".into()
        }
        Source::Desktop | Source::Manual | Source::Steam | Source::Lutris | Source::Bottles | Source::Faugus => {
            "Copying these comes later.".into()
        }
        other => format!("Install it here with {}.", other.display()),
    })
}

/// What is missing here to play a game of this console. (Looks into folders: not on the app's thread.)
pub(super) fn needs(console: &platforms::Platform) -> Option<String> {
    let reg = registry::current()?;
    let name = console_label(console);
    let plays = |e| detect::profiles(e, &reg.config).iter().any(|p| p.supports(console.id));
    if !reg.emulators.iter().any(plays) {
        return Some(format!("Needs an emulator for {name}"));
    }
    let bios = crate::emulation::bios::needs_bios(console.id)
        && !crate::emulation::bios::check(&reg, console.id).targets.iter().any(|t| t.ready);
    bios.then(|| format!("Needs a BIOS file for {name}"))
}

/// The files that stay on the other PC, and what that means. None: all of it comes.
pub fn left_line(found: &Found, pc: &str) -> Option<String> {
    let (licensed, others): (Vec<String>, Vec<String>) =
        found.listed.left.iter().cloned().partition(|n| crate::sharing::copy::edat::is_one(n));
    let part = |names: Vec<String>, why: &str| {
        (!names.is_empty()).then(|| format!("Stays on {pc}, as {why}: {}.", super::saves::some_names(&names)))
    };
    let parts =
        [part(others, "it belongs to that PC"), part(licensed, "it needs a licence, which Lodestar never copies")];
    let said: Vec<String> = parts.into_iter().flatten().collect();
    (!said.is_empty()).then(|| format!("{} The game may not start without it.", said.join(" ")))
}

/// What there is of a game: "3 files, 650 MB, into ~/ROMs/psx".
pub fn found_line(found: &Found, home: &std::path::Path) -> String {
    let n = found.files().count();
    let files = if n == 1 { "1 file".into() } else { format!("{n} files") };
    let into = match found.into.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => found.into.display().to_string(),
    };
    format!("{files}, {}, into {into}", size_label(found.size()))
}

/// The first files of a game by name, and how many more there are.
pub fn names_line(found: &Found) -> String {
    const FIRST: usize = 6;
    let first: Vec<String> = found.files().take(FIRST).map(|(p, _)| super::copies::fit_to_show(p)).collect();
    match found.files().count().saturating_sub(FIRST) {
        0 => first.join(", "),
        more => format!("{} and {more} more", first.join(", ")),
    }
}

/// How much all of `found` needs, and whether it fits: (line, it doesn't).
pub fn room_line<'a>(found: impl Iterator<Item = &'a Found>) -> (String, bool) {
    let (mut need, mut free) = (0u64, None::<u64>);
    for f in found {
        // (What the folders and each file take besides is about this much.)
        need = need.saturating_add(f.size()).saturating_add(f.listed.entries.len() as u64 * 4096);
        // (Folders on several drives: the smallest room counts, rather than promising too much.)
        free = f.free.map(|n| free.map_or(n, |m| m.min(n))).or(free);
    }
    match free {
        Some(free) => {
            let full = need.saturating_add(MARGIN) > free;
            let stays = if full { format!(" ({} have to stay free)", size_label(MARGIN)) } else { String::new() };
            (format!("{} to copy, {} free{stays}", size_label(need), size_label(free)), full)
        }
        None => (format!("{} to copy", size_label(need)), false),
    }
}

/// What the player can do about a copy that doesn't go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    Again,
    /// Without the files that are gone there.
    Fewer,
    /// Know nothing more of it: its folder can't be reached.
    Forget,
}

/// Whether another folder would help.
pub fn wants_folder(end: &End) -> bool {
    use Stop::{Alike, LargeFile, LongName, Room, Special};
    matches!(end, End::Here(Room(..) | Alike(..) | Special(_) | LongName(_) | LargeFile(_)))
}

pub fn help(r: &Row) -> Option<Help> {
    use super::copies::Stands;
    match &r.stands {
        Stands::Stuck(End::Fewer(_)) => Some(Help::Fewer),
        Stands::Stuck(End::Here(Stop::NoFolder(_))) => Some(Help::Forget),
        Stands::Stuck(_) => Some(Help::Again),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
