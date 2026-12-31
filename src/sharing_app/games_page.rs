//! "Games on <PC>": what can be done with each game of a paired PC, in the words both modes show.

use super::copies::{Done, Found, Look, Row, Shelf, Start, end_line};
use crate::addgame::is_windows_name;
use crate::app::AppState;
use crate::db::sharing::PairedPc;
use crate::emulation::{console_label, detect, platforms, registry};
use crate::model::{GameId, Source};
use crate::saves::received::No;
use crate::saves::size_label;
use crate::sharing::copy::give::Why;
use crate::sharing::copy::list::{Entry, What};
use crate::sharing::copy::run::End;
use crate::sharing::copy::take::{MARGIN, Stop};
use crate::sharing::games::{Match, PcSays, Shown};
use crate::sharing::service::Not;
use std::collections::HashMap;
use std::path::Path;

/// What copying is, under the page's heading.
pub const COPY_NOTE: &str = "Copying games is new and needs testing. Nothing that is on this PC already is replaced.";
/// What the switch for it is called on the PC that has the games, as the other one says it.
pub const GIVES: &str = "Let … copy games from this PC";
/// … for PC games, under it: a permission of its own.
pub const GIVES_PC: &str = "Also PC games";
/// What "Forget it" does with a copy whose folder can't be reached.
pub const FORGET: &str = "Lodestar stops asking for it. What was copied stays on that drive.";
/// What always stays behind.
pub const STAYS: &str = "BIOS files, keys and store logins never leave a PC.";
/// … when PC games are among them: of their logins it can't be said so surely.
const STAYS_PC: &str = "BIOS files and console keys never leave a PC.";
/// About the saves of a game that is copied, when they aren't wanted (yet).
const SAVES: &str = "Saves aren't part of the copy. Once a game is here you can get them too, but not for every \
                         emulator yet. If a game keeps its save inside its own file, that comes along.";

/// … of a PC game.
const PC_SAVES: &str = "Saves aren't part of the copy. Once the game is here you can get them too.";
/// … when a Windows game is among them: they are mostly in the Windows folder that its first start makes.
const WINDOWS_SAVES: &str = "To get the saves of a Windows game, start it once on this PC and close it first.";
/// … and when they are.
const SAVES_COME: &str = "The saves come once a game is here, but not for every emulator yet. If a game keeps its save \
                          inside its own file, that comes along anyway.";
const PC_SAVES_COME: &str = "The saves come once the game is here.";
const WINDOWS_SAVES_COME: &str = "A Windows game gets its Windows folder first, so that its saves have a place. Proton may \
                                  download its runtime for that.";
/// What it does when the player adds a copied game by hand.
pub const ADD_MYSELF: &str = "It stays where it was copied to. Add it with Add Game.";
/// Of each Windows game.
pub const WINDOWS: &str = "It may not start here: what its installer set up outside the game's folder, like the Windows registry, \
                       doesn't come along. If it doesn't start, install it here.";
/// … in the one question before a game of the library is copied.
pub const WINDOWS_SHORT: &str =
    "It may not start here, as what its installer set up outside its folder doesn't come along.";
/// No Proton is here, and a Windows game is.
const NO_PROTON: &str =
    "It needs Proton, and none was found here. Install one in Steam, or GE-Proton with ProtonUp-Qt, then look again.";
/// How far Lodestar can tell that there is no login among the files of a PC game.
const LOGINS: &str =
    "Logins that Lodestar finds by name or in settings files stay there. It can't see one that is hidden elsewhere.";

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
             was copied is in hidden folders called .lodestar-copy-… where your games are."
        )
    })
}

pub fn gives_note(pc: &PairedPc) -> &'static str {
    match pc.gives {
        true => "Emulated games, never BIOS files, keys or logins.",
        false => "Emulated games, no BIOS files, keys or logins. You can then add PC games.",
    }
}

/// [`GIVES`], for the PC `pc`.
pub fn gives_label(pc: &str) -> String {
    GIVES.replace('…', pc)
}

/// … and what that lets another PC do. (Short: a row has one line for it.)
pub const GIVES_PC_NOTE: &str = "PC games in a folder of their own. Not tried between two real PCs yet.";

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
        let (here, paired) = (self.games_here_of(there), self.paired_here(pc));
        let steam = |g: &crate::model::Game| Some((g.steam_appid()?, (g.id, g.installed)));
        let steam = self.library.games.iter().filter(|g| g.source == Source::Steam).filter_map(steam).collect();
        let name = self.pc_named(pc);
        let known = |g: &Shown| paired.contains_key(&g.told.id) || self.sharing.copies.is_adding(pc, g.told.id);
        let row = |g: &Shown| self.on_page((pc, &name), g, here.get(&g.told.id), known(g), &steam);
        let mut rows: Vec<OnPage> = there.iter().map(row).collect();
        rows.sort_by_cached_key(|r| r.game.told.name.to_lowercase());
        let rows = std::sync::Arc::new(rows);
        self.sharing.copies.listings.insert(pc, Listing { of, rows: rows.clone() });
        Some(rows)
    }

    /// `known`: it is here, though the two may have another name or launcher.
    fn on_page(
        &self,
        (pc, pc_name): (i64, &str),
        g: &Shown,
        here: Option<&Match>,
        known: bool,
        steam: &SteamHere,
    ) -> OnPage {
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
            _ if known => Can::Here,
            // (The library doesn't have it yet.)
            _ if self.sharing.copies.done.iter().any(|d| (d.pc, d.game) == (pc, t.id)) => Can::Here,
            _ if t.rom.is_some() => Can::Copy,
            _ => pc_game(g, pc_name).unwrap_or_else(|| other_way(g, source, steam)),
        };
        if let (Can::Copy, Some(Match::Ask(maybe))) = (&can, here)
            && let Some(m) = maybe.first().and_then(|id| self.library.get(*id))
        {
            line += &format!(" · Maybe the same as {} here", m.display_name());
        }
        OnPage { game: g.clone(), can, line }
    }

    /// Above the list, when the other PC gives no PC games though it has some.
    pub(crate) fn pc_games_off_line(&self, pc: &PairedPc) -> Option<String> {
        let Some(Shelf::Here(there)) = self.sharing.copies.shelves.get(&pc.id) else { return None };
        let off = |g: &Shown| g.pc == Some(PcSays::Not(No::Off));
        there.iter().any(off).then(|| {
            let name = &pc.name;
            format!(
                "To copy PC games too, turn on \"{GIVES_PC}\" on {name}: Settings, Share between PCs, under this PC's name."
            )
        })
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
                    "{name} doesn't let this PC copy its games. Turn on \"{GIVES}\" there: Settings, Share between PCs, under this PC's name."
                )
            }
            _ => format!("{name} didn't say which games it has. Try again."),
        })
    }
}

/// The Steam games in this library, by their number at Steam, and whether each is installed.
type SteamHere = HashMap<u32, (GameId, bool)>;

/// A PC game: whether it is copied, by what the PC `pc` says. None: it is none of those, or that Lodestar is older.
fn pc_game(g: &Shown, pc: &str) -> Option<Can> {
    Some(match g.pc? {
        PcSays::Ask => Can::Copy,
        PcSays::Not(No::Off) => Can::Not(format!("{pc} doesn't let this PC copy PC games.")),
        PcSays::Not(no) => Can::Not(end_line(&End::There(Not::No(no)), pc)),
    })
}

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
        // (These say whether they can be copied, but not in an older Lodestar.)
        Source::Lutris | Source::Bottles | Source::Faugus => "Update Lodestar there to copy it.".into(),
        Source::Desktop | Source::Manual | Source::Steam => {
            "It can't be copied. Install it here the same way as there.".into()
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

/// The files of an emulated game that stay on the other PC, and what that means. None: all of it comes.
fn left_line(found: &Found, pc: &str) -> Option<String> {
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

/// Whether what is said before a game is copied is a warning.
pub type Said = (String, bool);

/// What doesn't come along with a game, and what else the player should know of it. Nothing: all of it comes.
pub fn stays_lines(found: &Found, pc: &str) -> Vec<Said> {
    if !found.pc {
        return left_line(found, pc).map(|l| (l, true)).into_iter().collect();
    }
    let l = &found.listed;
    let within = |p: &str| super::copies::fit_to_show(p.split_once('/').map_or(p, |(_, rest)| rest));
    let of = |why: Why| l.kept.iter().filter(|k| k.why == why).map(|k| within(&k.path)).collect::<Vec<_>>();
    let mut said = vec![];
    for (why, text) in [
        (Why::Login, "it may hold a login"),
        (Why::Private, "it is a console's key, licence or BIOS file"),
        (Why::Mod, "it belongs to a mod that Lodestar added there"),
        (Why::Elsewhere, "it leads out of the game's folder"),
        (Why::Unread, "it can't be read there"),
        (Why::Other, "its name or kind can't be copied"),
    ] {
        let names = of(why);
        if !names.is_empty() {
            said.push((format!("Stays on {pc}, as {text}: {}.", super::saves::some_names(&names)), true));
        }
    }
    if let Some(last) = said.last_mut() {
        last.0 += " The game may not start without it.";
    }
    let saves = of(Why::Save);
    if !saves.is_empty() {
        said.push((format!("Its saves stay on {pc}: {}.", super::saves::some_names(&saves)), false));
    }
    if !l.maybe_saves.is_empty() {
        let names: Vec<String> = l.maybe_saves.iter().map(|p| within(p)).collect();
        said.push((format!("Comes along, but may be a save: {}.", super::saves::some_names(&names)), false));
    }
    if l.unnamed > 0 {
        let more = if l.unnamed == 1 { "1 more file".into() } else { format!("{} more files", l.unnamed) };
        said.push((format!("{more} may stay there or be saves: too many to name here."), true));
    }
    if found.windows {
        said.push((WINDOWS.into(), true));
    }
    if l.options {
        let how = "They don't come along, as a password may be among them. If it needs them, set them here too.";
        said.push((format!("It is started with options on {pc}. {how}"), false));
    }
    said
}

/// The programs that come with a PC game. None: it is an emulated one.
pub fn programs_line(found: &Found, pc: &str) -> Option<String> {
    let main = &found.listed.main;
    // (In a Windows game none is marked: they go by their names.)
    let is_one = |e: &&Entry| match e.what {
        What::File { program, .. } => program || (found.windows && is_windows_name(Path::new(&e.path))),
        _ => false,
    };
    let all = found.listed.entries.iter().filter(is_one);
    let mut all: Vec<&str> = all.map(|e| e.path.as_str()).collect();
    // (The one that starts the game goes first.)
    all.sort_by_key(|p| p != main);
    let names: Vec<String> =
        all.iter().map(|p| super::copies::fit_to_show(p.rsplit('/').next().unwrap_or(p))).collect();
    let names = super::saves::some_names(&names);
    match all.len() {
        _ if !found.pc => None,
        0 => None,
        1 => Some(format!(
            "Has a program from {pc}: {names}. It can do anything you can. It doesn't start until you press Play."
        )),
        n => Some(format!(
            "Has {n} programs from {pc}: {names}. They can do anything you can. Nothing starts until you press Play."
        )),
    }
}

/// What is missing here to play it, and what that means.
pub fn needs_line(found: &Found) -> Option<String> {
    let then = match found {
        Found { windows: true, .. } => "and gets into your library once you have one",
        Found { pc: true, .. } => "but it probably won't start here",
        _ => "but not played yet",
    };
    found.needs.as_ref().map(|n| format!("{n}. It can be copied, {then}."))
}

/// What there is to say of all that is looked at together, each with a word for what it is about. `saves`: theirs are
/// wanted too.
pub fn notes(look: &Look, saves: bool) -> Vec<(&'static str, &'static str)> {
    let any = |pc: bool| look.plans.iter().any(|p| p.found.as_ref().is_ok_and(|f| f.pc == pc));
    let of_saves = match (any(false), saves) {
        (true, false) => SAVES,
        (true, true) => SAVES_COME,
        (false, false) => PC_SAVES,
        (false, true) => PC_SAVES_COME,
    };
    let mut all = vec![("Saves", of_saves), ("Never copied", if any(true) { STAYS_PC } else { STAYS })];
    all.extend(any(true).then_some(("Logins", LOGINS)));
    let windows = look.plans.iter().any(|p| p.found.as_ref().is_ok_and(|f| f.windows));
    all.extend(windows.then_some(("Its saves", if saves { WINDOWS_SAVES_COME } else { WINDOWS_SAVES })));
    all
}

/// Which kinds among the games that are looked at could go into another folder: emulated ones, and PC games.
pub fn may_go_elsewhere(look: &Look) -> (bool, bool) {
    let of = |pc: bool| {
        let its = look.plans.iter().filter(|p| p.game.told.rom.is_none() == pc);
        its.into_iter().any(|p| p.found.as_ref().err().is_none_or(wants_folder))
    };
    (of(false), of(true))
}

/// Of a game that was copied: what comes next. (Its programs, when the player has to say which one starts it.)
pub fn done_line(d: &Done) -> String {
    match &d.start {
        Start::Rom => "It appears in your library.".into(),
        Start::Here(_) => "It is in your library.".into(),
        Start::Which(v) if v.is_empty() => {
            format!("Lodestar can't tell what starts it. Add it with Add Game: it is in {}.", d.dir().display())
        }
        Start::Which(_) => "Which of its programs starts the game?".into(),
        Start::NoProton => NO_PROTON.into(),
    }
}

/// What there is of a game: "3 files, 650 MB, into ~/ROMs/psx".
pub fn found_line(found: &Found, home: &std::path::Path) -> String {
    let n = found.files().count();
    let files = if n == 1 { "1 file".into() } else { format!("{n} files") };
    let its = if found.pc { super::copies::own_folder(&found.into, &found.listed.main) } else { found.into.clone() };
    let into = match its.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => its.display().to_string(),
    };
    let into = super::copies::fit_to_show(&into);
    format!("{files}, {}, into {into}", size_label(found.size()))
}

/// … in one line, with the room there is: "650 MB into ~/ROMs/psx, 401 GB free". True: it doesn't fit.
pub fn short_line(found: &Found, home: &std::path::Path) -> Said {
    let line = found_line(found, home);
    let into = line.split_once(", into ").map_or(line.as_str(), |(_, into)| into);
    let (room, full) = room_line(std::iter::once(found));
    if full {
        return (format!("{room}: it doesn't fit into {into}"), true);
    }
    let free = found.free.map(|n| format!(", {} free", size_label(n))).unwrap_or_default();
    (format!("{} into {into}{free}", size_label(found.size())), false)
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
    use Stop::{Alike, LargeFile, LongName, NoLinks, NoPrograms, Prefixes, Room, Special, Taken};
    matches!(
        end,
        End::Here(
            Room(..) | Alike(..) | Special(_) | LongName(_) | LargeFile(_) | NoLinks | NoPrograms | Prefixes | Taken(_)
        )
    )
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
