//! Memory cards that many games save on ([`crate::saves::emu::card`]): items of their own in Save backups, found
//! on a thread of their own. A card is backed up once, whole, when a game that saves on such cards was played or
//! its own time is up, and restored whole: the question before says which games that takes back.

use super::*;
use crate::emulation::registry::{self, Registry};
use crate::saves::archive::{FileRec, Index};
use crate::saves::emu::card::{self, CardFile, Maker, On};
use crate::saves::emu::ps2card::{self, Compared, Save};
use crate::saves::emu::{Unplaced, foldercard};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Games' names by their numbers ([`crate::emulation::romdb::norm_serial`]).
type Titles = HashMap<String, String>;

/// A memory card found here.
#[derive(Clone, Debug)]
pub struct Card {
    /// The item that is backed up.
    pub game: Game,
    maker: &'static Maker,
    on: On,
    /// The games with saves on it, each once.
    pub games: Vec<String>,
    /// … their numbers.
    serials: HashSet<String>,
    /// When it was last written (Unix seconds).
    written: Option<i64>,
}

impl Card {
    /// There is something on it to back up. (One it was wiped on since isn't: its backups stay the newest.)
    fn to_back_up(&self) -> bool {
        matches!(&self.on, On::Saves(v) if self.maker.format.has_games(v))
    }
}

/// What a card and one of its backups differ in.
type Answer = Result<Changes, Blind>;

/// Whose list of saves can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blind {
    Backup,
    Card,
    /// The backup is of a card kept this way, the one here is kept the other way.
    Other(card::Kept),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Changes {
    /// The games on both that saved since.
    changed: Vec<String>,
    /// The games only on the card now.
    new: Vec<String>,
    /// The games only in the backup.
    back: Vec<String>,
    /// The card has the same saves as the backup.
    same: bool,
    /// No game's saves are on it now.
    empty: bool,
    /// Games would see the backup's card as one that isn't formatted.
    unformatted: bool,
    /// They see the card here as one now, and wouldn't then.
    mends: bool,
    /// The games whose saves in the backup look half written.
    broken: Vec<String>,
    /// Each game in the backup, to be put back alone.
    games: Vec<InBackup>,
}

/// A game with saves on a card's backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InBackup {
    pub name: String,
    /// Its folders on the card in the backup.
    folders: Vec<String>,
    pub now: Now,
    /// The card has a save of it that isn't in the backup: that one stays.
    more: bool,
    /// Its saves in the backup look half written.
    broken: bool,
}

/// How a game's saves on the card are to those in the backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    Same,
    Changed,
    Gone,
}

impl Now {
    pub fn label(self) -> &'static str {
        match self {
            Now::Same => "The same on the card now",
            Now::Changed => "Changed since",
            Now::Gone => "Not on the card now",
        }
    }
}

/// What of a card's backup is put back.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Whole,
    /// One game, by its name.
    Game(String),
}

impl Pick {
    pub fn game(&self) -> Option<&str> {
        if let Pick::Game(name) = self { Some(name) } else { None }
    }
}

/// The question before something of a card is restored, as both modes ask it.
pub struct Question<'a> {
    pub head: &'static str,
    pub text: String,
    /// The games to choose from, beside the whole card. Empty: there is no choice.
    pub of: &'a [InBackup],
    /// What Restore puts back. None: that is still to be chosen, or looked up, or it can't go back.
    pub pick: Option<Pick>,
}

/// The choice for all of it, and what is said of that.
pub const WHOLE_CARD: &str = "The whole card";
pub const WHOLE_CARD_HELP: &str = "Every game goes back";
/// Asked before anything of a card is put back.
pub const WHAT: &str = "What do you want to restore?";
/// Said while nothing is chosen.
pub const CHOOSE: &str = "Choose one game, or the whole card";
/// … and when there is nothing to choose, as the question says.
pub const CANNOT: &str = "This backup can't go onto this card";

#[derive(Default)]
pub struct Cards {
    all: Vec<Card>,
    /// What they were looked for with: the emulators found, and the library.
    of: Option<(usize, u64)>,
    /// They are to be looked at again.
    due: bool,
    looking: Option<crossbeam_channel::Receiver<Vec<Card>>>,
    /// A game that saves on them was played: they are backed up once they were looked at.
    played: bool,
    /// The open question's backup, and what a restore of it would change (None while that is looked up).
    asked: Option<(GameId, PathBuf, Option<Answer>)>,
    comparing: Option<crossbeam_channel::Receiver<(PathBuf, Answer)>>,
    #[cfg(test)]
    pub(super) emulators: Option<Arc<Registry>>,
}

/// How long after a game closed the cards are looked at: the emulator may still be writing them.
const AFTER_PLAY: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 0 } else { 5 });

/// Whether `id` is a card's, not a game's.
pub fn is_card_id(id: GameId) -> bool {
    id < 0
}

/// Said with the question before a restore of several games.
const NOT_MANY: &str = "Memory cards aren't restored here, as each holds many games' saves: pick one on the Save \
                        backups page to restore it.";
/// Said over the cards on the Save backups page.
pub const ABOUT: &str = "Each card holds many games' saves, so it is backed up whole. From a backup of a PCSX2 card you \
                         can restore one game, or the whole card.";
/// Said of a card with no game's saves on it.
pub const NOTHING: &str = "No game has saves on it now.";

/// Which games are on a card ([`AppState::card_games`]).
pub fn on_line(games: &str) -> String {
    if games.starts_with("Lodestar") { format!("{games}.") } else { format!("Has saves of: {games}.") }
}

/// "3 games and 1 memory card": what the Save backups page has backups of.
pub fn count_line(games: usize, cards: usize) -> String {
    let word = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (games, cards) {
        (_, 0) => word(games, "game"),
        (0, _) => word(cards, "memory card"),
        _ => format!("{} and {}", word(games, "game"), word(cards, "memory card")),
    }
}

/// The same for what the Save backups page lists. (A card may have no backup yet.)
pub fn count_listed(games: &[BackedUp], cards: &[BackedUp]) -> String {
    count_line(games.len(), cards.iter().filter(|c| !c.backups.is_empty()).count())
}

/// The same for these, games and cards together.
pub fn count_of(ids: impl Iterator<Item = GameId>) -> String {
    let (cards, games): (Vec<GameId>, Vec<GameId>) = ids.partition(|id| is_card_id(*id));
    count_line(games.len(), cards.len())
}

/// The question before a whole card is restored: its title, and what it says first.
pub const ASK: &str = "Restore the whole memory card?";

pub fn ask_line(name: &str, created: i64) -> String {
    format!("{name} goes back to the backup of {}.", crate::saves::store::when_in_text(created))
}

/// Said of the backups `e` whose card isn't here (any more). `can`: they can go onto another.
pub fn not_here(e: &BackedUp, can: bool) -> String {
    let here = "Lodestar finds no such card on this computer now.";
    let Some((f, m)) = card::file_name(&e.key).zip(card::maker_by_name(&e.name)).filter(|_| !can) else {
        return here.into();
    };
    // (PCSX2 makes either kind, and one never goes onto the other.)
    let kind = match e.latest() {
        _ if !m.one_game => "",
        Some(b) if b.files > 1 => " that is a folder",
        _ => " that is a file, not a folder",
    };
    let e = m.name;
    format!(
        "{here} To restore it, make a card called {f}{kind} in {e}, then open this page again. If a damaged {f} is \
         there, move it away first."
    )
}

/// In the question before a card is restored.
const WHOLE: &str = "This puts the whole card back, with every game on it, not only one.";
const MENDS: &str = "Games see the card here as one that isn't formatted. This puts that right.";
const UNDO: &str = "The card as it is now is backed up first, so you can undo this.";

/// Where a game that saves on memory cards has its saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnCard {
    /// On these cards.
    These(Vec<CardRef>),
    /// On one of these of the emulator so called, as far as Lodestar can tell (none: nothing was saved on one yet).
    Some(Vec<CardRef>, &'static str),
}

/// A card, as a game's page names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRef {
    pub id: GameId,
    /// As the Save backups page has it ([`BackedUp::key`]).
    pub key: String,
    pub name: String,
    /// How many games are on it.
    games: usize,
    /// Its newest backup.
    newest: Option<i64>,
}

impl OnCard {
    pub fn cards(&self) -> &[CardRef] {
        match self {
            OnCard::These(v) | OnCard::Some(v, _) => v,
        }
    }

    pub fn line(&self, now: i64) -> String {
        let backed = |c: &CardRef| match c.newest {
            Some(t) => format!("last backup {}", crate::saves::store::ago_label(t, now)),
            None => "not backed up yet".to_string(),
        };
        match self {
            OnCard::Some(v, e) if v.is_empty() => {
                format!("This game saves on {e}'s memory cards. Lodestar found no saves on one yet.")
            }
            OnCard::Some(_, e) => format!("This game saves on {e}'s memory cards, which have backups of their own."),
            OnCard::These(v) => match v.as_slice() {
                [c] => {
                    let with = match c.games.saturating_sub(1) {
                        0 => String::new(),
                        1 => ", shared with 1 other game".into(),
                        n => format!(", shared with {n} other games"),
                    };
                    format!("Its saves are on {}{with}. The card is backed up as a whole ({}).", c.name, backed(c))
                }
                more => {
                    let each: Vec<String> = more.iter().map(|c| format!("{} ({})", c.name, backed(c))).collect();
                    format!("It has saves on {}. Each card is backed up as a whole.", each.join(" and "))
                }
            },
        }
    }
}

/// Where a game with this number was sold, when the number says so.
fn sold_in(serial: &str) -> Option<&'static str> {
    match serial.as_bytes() {
        [b'S', _, b'U', _, b'-', ..] => Some("USA"),
        [b'S', _, b'E', _, b'-', ..] => Some("Europe"),
        [b'S', _, b'P', _, b'-', ..] => Some("Japan"),
        // (GameCube.)
        [_, _, _, b'E', _, _] => Some("USA"),
        [_, _, _, b'P', _, _] => Some("Europe"),
        [_, _, _, b'J', _, _] => Some("Japan"),
        _ => None,
    }
}

/// What the game of each of these saves is called, by the save's folder. (Not the console's own settings.) Two
/// numbers are two games, each with its own saves: when they have one name, it says which is which.
pub(super) fn names_of<'a>(
    folders: impl Iterator<Item = &'a str>,
    titles: &Titles,
    m: &Maker,
) -> HashMap<String, String> {
    let of = |folder: &'a str| {
        let serial = (m.format.serial)(folder);
        let known = serial.and_then(|s| titles.get(&crate::emulation::romdb::norm_serial(s)).cloned());
        // ("Quest (USA)": where it was sold says nothing yet.)
        let listed = || {
            let all = crate::emulation::romdb::by_serial(m.database, serial?);
            Some(all.first()?.name.split(" (").next()?.to_string())
        };
        (folder, serial, known.or_else(listed).unwrap_or_else(|| folder.to_string()))
    };
    let all: Vec<(&str, Option<&str>, String)> = folders.filter(|f| !(m.format.is_system)(f)).map(of).collect();
    let told = |(folder, serial, name): &(&str, Option<&str>, String)| {
        let of_name = all.iter().filter(|(.., n)| n == name);
        let numbers: HashSet<&str> = of_name.map(|(folder, serial, _)| serial.unwrap_or(folder)).collect();
        let Some(serial) = serial.filter(|_| numbers.len() > 1) else { return (folder.to_string(), name.clone()) };
        let with = |what: &str| format!("{name} ({what})");
        let only = |place: &&str| {
            numbers.iter().filter(|n| sold_in(n) == Some(*place)).count() == 1
                && !all.iter().any(|(.., n)| *n == with(place))
        };
        (folder.to_string(), with(sold_in(serial).filter(only).unwrap_or(serial)))
    };
    all.iter().map(told).collect()
}

/// Each once, in order.
fn in_order(names: impl Iterator<Item = String>) -> Vec<String> {
    let each: HashSet<String> = names.collect();
    let mut out: Vec<String> = each.into_iter().collect();
    out.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    out
}

/// The games with these saves, each with its folders. `names`: see [`names_of`].
fn games_of(saves: &[Save], names: &HashMap<String, String>) -> Vec<(String, Vec<String>)> {
    let its = |name: &String| saves.iter().map(|s| s.folder.clone()).filter(|f| names.get(f) == Some(name)).collect();
    let all = in_order(saves.iter().filter_map(|s| names.get(&s.folder).cloned()));
    all.into_iter().map(|name| (name.clone(), its(&name))).collect()
}

/// The games in a backup of the card, as they are to those on it now.
fn in_backup(then: &Saved, now: &[Save], names: &HashMap<String, String>) -> Vec<InBackup> {
    let on_card = games_of(now, names);
    let same = |f: &String| then.saves.iter().find(|s| s.folder == *f) == now.iter().find(|s| s.folder == *f);
    let of = |(name, folders): (String, Vec<String>)| {
        let here = on_card.iter().find(|(n, _)| *n == name).map(|(_, f)| f.as_slice()).unwrap_or_default();
        let state = match here {
            [] => Now::Gone,
            _ if folders.iter().all(same) => Now::Same,
            _ => Now::Changed,
        };
        let more = here.iter().any(|f| !folders.contains(f));
        let broken = folders.iter().any(|f| then.damage.saves.contains(f));
        InBackup { name, folders, now: state, more, broken }
    };
    games_of(&then.saves, names).into_iter().map(of).collect()
}

/// The cards here: reads their emulators' settings and each card's list of saves.
fn look(reg: &Registry, titles: &Titles) -> Vec<Card> {
    let found = |(c, maker): (CardFile, &'static Maker)| {
        let folders: Vec<&str> = match &c.on {
            On::Saves(v) => v.iter().flatten().map(|s| s.folder.as_str()).collect(),
            On::Nothing => vec![],
        };
        let serials = folders.iter().filter_map(|f| (maker.format.serial)(f)).map(crate::emulation::romdb::norm_serial);
        let written = card::written(&c.path);
        let written = written.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
        Card {
            written,
            serials: serials.collect(),
            games: in_order(names_of(folders.into_iter(), titles, maker).into_values()),
            game: card::item(&c, maker, &reg.home),
            maker,
            on: c.on,
        }
    };
    card::cards(reg).into_iter().map(found).collect()
}

/// The card in a backup.
struct Saved {
    kept: card::Kept,
    saves: Vec<Save>,
    /// What of it looks half written (known only of one that is a folder).
    damage: foldercard::Damage,
    /// It has the card's own first block.
    block: bool,
}

/// The card in the backup at `path`, to go to `card`. None: which saves are on it can't be told.
fn saved_in(path: &Path, card: &Path, m: &Maker) -> Option<Saved> {
    let mut zip = crate::saves::archive::Reader::open(path).ok()?;
    let index = zip.index().ok()?;
    if m.one_game && foldercard::in_backup(card, &index).is_some() {
        let rel = |f: &FileRec| Some(Path::new(&f.rel).strip_prefix(card.file_name()?).ok()?.to_path_buf());
        let files: Vec<(PathBuf, &FileRec)> = index.files.iter().filter_map(|f| Some((rel(f)?, f))).collect();
        let saves = foldercard::saves(files.iter().map(|(rel, f)| (rel.as_path(), f.size, f.sha256.as_str())));
        let read = |rel: &Path| {
            let (_, f) = files.iter().find(|(r, f)| r == rel && f.size <= foldercard::MAX_NOTE)?;
            let mut out = vec![];
            zip.extract(f, &mut out).ok().map(|_| out)
        };
        let places: Vec<PathBuf> = files.iter().map(|(rel, _)| rel.clone()).collect();
        let (damage, block) = (foldercard::damage(&places, read), foldercard::has_block(&places));
        return Some(Saved { kept: card::Kept::Folder, saves, damage, block });
    }
    let saves = saves_in(&mut zip, &index, m)?;
    Some(Saved { kept: card::Kept::File, saves, damage: Default::default(), block: true })
}

/// The saves on the card that is the one file of a backup.
fn saves_in(zip: &mut crate::saves::archive::Reader, index: &Index, m: &Maker) -> Option<Vec<Save>> {
    let [file] = index.files.as_slice() else { return None };
    if !(m.format.is_size)(file.size) {
        return None;
    }
    let mut bytes = Vec::with_capacity(file.size as usize);
    zip.extract(file, &mut bytes).ok()?;
    match (m.format.read)(&bytes) {
        Ok(ps2card::Card::Saves(v)) => v,
        Ok(ps2card::Card::Blank) => Some(vec![]),
        _ => None,
    }
}

/// What a restore of `backup` over the card at `file` changes.
fn changes(backup: &Path, file: &Path, titles: &Titles, m: &Maker) -> Answer {
    let then = saved_in(backup, file, m).ok_or(Blind::Backup)?;
    let here = card::Kept::here(file);
    if here.is_some_and(|here| here != then.kept) {
        return Err(Blind::Other(then.kept));
    }
    let folder = || {
        let formatted = !foldercard::damage_here(file)?.card;
        Ok::<_, std::io::Error>((foldercard::read(file)?, formatted))
    };
    let (now, formatted) = match (m.format.read_file)(file) {
        _ if here == Some(card::Kept::Folder) => folder().map_err(|_| Blind::Card)?,
        Ok(ps2card::Card::Saves(v)) => (v.ok_or(Blind::Card)?, true),
        // (Only a whole card can go there.)
        Ok(ps2card::Card::Blank) => (vec![], false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (vec![], false),
        _ => return Err(Blind::Card),
    };
    // (Of both together: a game is called the same in the backup and on the card.)
    let called = names_of(then.saves.iter().chain(&now).map(|s| s.folder.as_str()), titles, m);
    let games = if formatted && m.one_game { in_backup(&then, &now, &called) } else { vec![] };
    let Saved { saves: then, damage, block, .. } = then;
    // (Without a first block in the backup, the one here stays.)
    let unformatted = damage.card && (block || !formatted);
    let mends = here.is_some() && !formatted && !unformatted;
    let same = then == now && !mends;
    let empty = !now.iter().any(|s| !(m.format.is_system)(&s.folder));
    let Compared { changed, new } = ps2card::compare(&then, &now);
    let gone = ps2card::compare(&now, &then).new;
    let names = |v: &[Save]| in_order(v.iter().filter_map(|s| called.get(&s.folder).cloned()));
    let (in_backup, on_card) = (names(&then), names(&now));
    // (A game may have several saves: one more, or one less, is a change to the game.)
    let (more, new) = names(&new).into_iter().partition(|n| in_backup.contains(n));
    let (less, back) = names(&gone).into_iter().partition(|n| on_card.contains(n));
    let mut changed: Vec<String> = [names(&changed), more, less].concat();
    changed.sort_by_key(|n| n.to_lowercase());
    changed.dedup();
    let broken = then.iter().filter(|s| damage.saves.contains(&s.folder));
    let broken = in_order(broken.filter_map(|s| called.get(&s.folder).cloned()));
    Ok(Changes { changed, new, back, same, empty, games, unformatted, mends, broken })
}

/// How the card in the backup looks damaged. Empty: it doesn't.
fn damage_line(c: &Changes) -> String {
    let card = "This backup looks damaged: with the whole card put back, games would see an empty card that isn't \
                formatted. One game's saves from it can still go onto a good card.";
    let saves = |names: &str| format!("Saves in this backup look only half written: {names}.");
    match (c.unformatted, c.broken.as_slice()) {
        (true, _) => card.into(),
        (_, []) => String::new(),
        (_, broken) => saves(&broken.join(", ")),
    }
}

/// What the question before a card is restored says. `c`: None while it is looked up.
fn question(c: Option<&Answer>) -> String {
    let more = match c {
        None => return format!("{WHOLE} {UNDO}"),
        Some(Err(Blind::Card)) => {
            "Every game on it goes back to that day. Lodestar can't tell which ones changed since.".to_string()
        }
        Some(Err(Blind::Backup)) => "Every game on it goes back to that day. Lodestar can't read which games are in \
                                     this backup, so it can't tell what changes."
            .to_string(),
        Some(Ok(Changes { empty: true, .. })) => {
            let damage = c.and_then(|c| c.as_ref().ok()).map(damage_line).unwrap_or_default();
            let lines = [WHOLE, "There are no saves on the card here now.", &damage];
            return lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n\n");
        }
        // (`card_question` says it, and nothing can be restored.)
        Some(Err(Blind::Other(_))) => return String::new(),
        Some(Ok(Changes { same: true, .. })) => "Nothing on the card has changed since then.".into(),
        Some(Ok(Changes { changed, new, back, mends, .. })) => {
            // (Those to be gone are all named.)
            let lines = [
                (
                    changed,
                    ticked_names(changed),
                    "This game changed since then and goes back too",
                    "These games changed since then and go back too",
                ),
                (
                    new,
                    new.join(", "),
                    "The backup has no saves of this game, so its saves will be gone from the card",
                    "The backup has no saves of these games, so theirs will be gone from the card",
                ),
                (
                    back,
                    ticked_names(back),
                    "This game isn't on the card now, and its saves come back",
                    "These games aren't on the card now, and their saves come back",
                ),
            ];
            let said = lines.into_iter().filter(|(v, ..)| !v.is_empty());
            let said = said.map(|(v, names, one, many)| format!("{}: {names}.", if v.len() == 1 { one } else { many }));
            let mended = mends.then(|| MENDS.to_string());
            mended.into_iter().chain(said).collect::<Vec<_>>().join("\n\n")
        }
    };
    let damage = c.and_then(|c| c.as_ref().ok()).map(damage_line).unwrap_or_default();
    [WHOLE, &more, &damage, UNDO].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What the question before one game is put back says.
fn question_of_one(g: &InBackup, created: i64) -> String {
    let name = &g.name;
    let when = crate::saves::store::when_in_text(created);
    let first = format!("Only {name} goes back, to the backup of {when}. Every other game on the card stays as it is.");
    let state = match g.now {
        Now::Same => format!("{name}'s saves on the card haven't changed since then."),
        Now::Gone => format!("{name} has no saves on the card now. They come back."),
        Now::Changed => String::new(),
    };
    let more =
        if g.more { format!("A save of {name} on the card isn't in this backup. It stays.") } else { String::new() };
    let broken = if g.broken {
        format!("{name}'s saves in this backup look only half written. An older backup may have them whole.")
    } else {
        String::new()
    };
    [first, state, more, broken, UNDO.into()].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
impl AppState {
    /// As if these games were known to be in this backup of a card, changed since.
    pub(crate) fn pretend_backup_of_card(&mut self, id: GameId, backup: &Path, games: &[&str]) {
        let of = |g: &&str| InBackup {
            name: g.to_string(),
            folders: vec![g.to_string()],
            now: Now::Changed,
            more: false,
            broken: false,
        };
        let games = games.iter().map(of).collect();
        self.saves.cards.asked = Some((id, backup.to_path_buf(), Some(Ok(Changes { games, ..Default::default() }))));
        self.saves.cards.comparing = None;
    }

    /// As if this card had been found, with these games' saves on it.
    pub(crate) fn pretend_card(&mut self, file: &str, name: &str, games: &[&str]) -> GameId {
        let on = On::Saves(Some(games.iter().map(|g| ps2card::tests::save(g)).collect()));
        let c = CardFile { path: self.paths.home.join(file), name: name.into(), on: on.clone() };
        let games = games.iter().map(|g| g.to_string()).collect();
        let maker = card::maker_by_name(name).unwrap();
        let game = card::item(&c, maker, &self.paths.home);
        let id = game.id;
        self.saves.cards.all.push(Card { game, maker, on, games, serials: Default::default(), written: None });
        self.name_backups();
        id
    }
}

impl AppState {
    /// The emulators found.
    pub(super) fn emulators(&self) -> Option<Arc<Registry>> {
        #[cfg(test)]
        if self.saves.cards.emulators.is_some() {
            return self.saves.cards.emulators.clone();
        }
        registry::current()
    }

    /// A game of the library, or a memory card.
    pub fn saves_game(&self, id: GameId) -> Option<&Game> {
        if is_card_id(id) { self.card(id).map(|c| &c.game) } else { self.library.get(id) }
    }

    pub fn card(&self, id: GameId) -> Option<&Card> {
        self.saves.cards.all.iter().find(|c| c.game.id == id)
    }

    /// The memory cards here, with or without something on them.
    pub(super) fn card_items(&self) -> impl Iterator<Item = &Game> {
        self.saves.cards.all.iter().map(|c| &c.game)
    }

    /// Those with something to back up.
    pub(super) fn cards_to_back_up(&self) -> impl Iterator<Item = &Game> {
        self.saves.cards.all.iter().filter(|c| c.to_back_up()).map(|c| &c.game)
    }

    /// Which cards there are is known.
    pub(super) fn cards_known(&self) -> bool {
        self.saves.cards.of.is_some() && self.saves.cards.looking.is_none()
    }

    /// What the Save backups page lists: the games with backups, and the memory cards, also those with none yet.
    pub fn games_and_cards(&self) -> (Vec<BackedUp>, Vec<BackedUp>) {
        let (mut cards, games): (Vec<BackedUp>, Vec<BackedUp>) =
            self.backed_up_games().into_iter().partition(BackedUp::is_card);
        cards.extend(self.cards_without_backups());
        // (Those that aren't here last.)
        cards.sort_by_cached_key(|c| (c.id.is_none(), c.name.to_lowercase()));
        (games, cards)
    }

    /// The memory cards with something on them and no backup yet.
    fn cards_without_backups(&self) -> Vec<BackedUp> {
        let listed = self.saves.totals.as_ref().is_some_and(|t| t.away.is_none());
        let its = |g: &&Game| listed && self.backups_of(g.id).is_empty();
        let entry = |g: &Game| BackedUp {
            key: self.config.save_backups.key(g),
            id: Some(g.id),
            name: g.name.clone(),
            backups: vec![],
            newest: 0,
            bytes: 0,
        };
        self.cards_to_back_up().filter(its).map(entry).collect()
    }

    /// The games on a card, in a line. None: nothing is on it, or that isn't known.
    pub fn card_games(&self, id: GameId, all: bool) -> Option<String> {
        let c = self.card(id)?;
        if c.on == On::Saves(None) {
            return Some("Lodestar can't tell which games are on it".into());
        }
        let few: Vec<&str> = c.games.iter().map(String::as_str).collect();
        (!few.is_empty()).then(|| if all { few.join(", ") } else { names(&few) })
    }

    /// The titles of the library's games that may save on cards, by number. (No two consoles have the same ones.)
    fn card_titles(&self) -> Titles {
        let of = |g: &Game| {
            let e = g.emu.as_ref().filter(|e| card::is_platform(&e.platform))?;
            Some((crate::emulation::romdb::norm_serial(e.serial.as_deref()?), g.display_name().to_string()))
        };
        self.library.games.iter().filter_map(of).collect()
    }

    /// Per tick: look for the cards once the emulators are known, when the library changed or after a play;
    /// then back up those a game was played on.
    pub(super) fn poll_cards(&mut self) {
        if let Some(rx) = &self.saves.cards.comparing {
            let got = rx.try_recv();
            if got != Err(crossbeam_channel::TryRecvError::Empty) {
                self.saves.cards.comparing = None;
                if let Some((_, b, a)) = &mut self.saves.cards.asked {
                    // (The question isn't left waiting.)
                    *a = Some(got.ok().filter(|(of, _)| of == b).map_or(Err(Blind::Card), |(_, answer)| answer));
                }
            }
        }
        if let Some(rx) = &self.saves.cards.looking {
            let all = match rx.try_recv() {
                Err(crossbeam_channel::TryRecvError::Empty) => return,
                r => r.unwrap_or_default(),
            };
            self.saves.cards.looking = None;
            self.cards_found(all);
        }
        if !self.config.save_backups.enabled {
            return;
        }
        // (Not while a game runs: it may be the one that writes them.)
        let Some(reg) = self.emulators().filter(|_| self.launcher.active_games().is_empty()) else { return };
        let of = Some((Arc::as_ptr(&reg) as usize, self.library.generation));
        if self.saves.cards.of == of && !self.saves.cards.due {
            return;
        }
        (self.saves.cards.of, self.saves.cards.due) = (of, false);
        if !reg.emulators.iter().any(|e| card::maker(&e.def).is_some()) {
            self.cards_found(vec![]);
            return;
        }
        let titles = self.card_titles();
        let wait = if self.saves.cards.played { AFTER_PLAY } else { Default::default() };
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ui = self.ctx().clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            let _ = tx.send(look(&reg, &titles));
            ui.request_repaint();
        });
        self.saves.cards.looking = Some(rx);
    }

    fn cards_found(&mut self, all: Vec<Card>) {
        let ids = |v: &[Card]| v.iter().map(|c| c.game.id).collect::<Vec<_>>();
        let other = ids(&all) != ids(&self.saves.cards.all);
        self.saves.cards.all = all;
        if other {
            // (Whose backups are whose goes by them too.)
            self.name_backups();
        }
        // (Not when one was played after this look began: the next is for that.)
        if !self.saves.cards.due && std::mem::take(&mut self.saves.cards.played) {
            // (Each by itself: it says so when a card was backed up, as after any play.)
            self.cards_written().into_iter().for_each(|id| self.saves_after_play(id));
        }
    }

    /// The cards written since their newest backup, as far as their files say: some people have one for each game.
    pub(super) fn cards_written(&self) -> Vec<GameId> {
        let totals = self.saves.totals.as_ref();
        let newest = |c: &Card| totals?.per_game.get(&self.config.save_backups.key(&c.game)).map(|n| n.1);
        let since = |c: &&Card| c.written.zip(newest(c)).is_none_or(|(written, newest)| written >= newest);
        self.saves.cards.all.iter().filter(|c| c.to_back_up()).filter(since).map(|c| c.game.id).collect()
    }

    /// How many games, and how many memory cards, the backup folder has backups of.
    pub fn backed_up_count(&self) -> String {
        let Some(t) = &self.saves.totals else { return count_line(0, 0) };
        let cards = t.per_game.iter().filter(|(k, (n, _))| *n > 0 && card::is_key(k)).count();
        count_line(t.games.saturating_sub(cards), cards)
    }

    /// The cards may have changed: look again.
    pub(super) fn cards_changed(&mut self) {
        self.saves.cards.due = true;
    }

    /// `g` was played: when it saves on memory cards, they are looked at, and backed up when that is due.
    pub(super) fn cards_after_play(&mut self, id: GameId) {
        if self.library.get(id).is_some_and(|g| self.with_cards(g).next().is_some()) {
            (self.saves.cards.played, self.saves.cards.due) = (true, true);
        }
    }

    /// The emulators with cards that Play (first), or an action of the game's, starts it in.
    fn with_cards(&self, g: &Game) -> impl Iterator<Item = &'static Maker> {
        let e = g.emu.as_ref().filter(|e| card::is_platform(&e.platform));
        let mut ids: Vec<String> = vec![];
        if let Some((e, reg)) = e.zip(self.emulators()) {
            ids.extend(registry::choose_for(&reg, Some(g), e).map(|(emu, _)| emu.def.clone()));
            let actions = g.edits.actions.iter().filter(|a| a.kind == crate::model::ActionKind::Emulator);
            ids.extend(actions.filter_map(|a| Some(registry::action_choice(&reg, g, a).ok()?.0.def.clone())));
        }
        let console = g.emu.as_ref().map(|e| e.platform.clone()).unwrap_or_default();
        ids.into_iter().filter_map(|id| card::maker(&id)).filter(move |m| m.platform == console)
    }

    /// Where a game that saves on cards has its saves. None: the cards weren't looked at yet.
    pub(super) fn on_card(&self, g: &Game) -> Option<OnCard> {
        if !self.cards_known() && self.saves.cards.all.is_empty() {
            return None;
        }
        let serial = g.emu.as_ref().and_then(|e| e.serial.as_deref()).map(crate::emulation::romdb::norm_serial);
        let has = |c: &&Card| serial.as_ref().is_some_and(|s| c.serials.contains(s));
        let c = &self.config.save_backups;
        let newest = |key: &str| self.saves.totals.as_ref()?.per_game.get(key).filter(|(n, _)| *n > 0).map(|n| n.1);
        let of = |card: &Card| CardRef {
            id: card.game.id,
            key: c.key(&card.game),
            name: card.game.name.clone(),
            games: card.games.len(),
            newest: newest(&c.key(&card.game)),
        };
        let maker = self.with_cards(g).next()?;
        let all = || self.saves.cards.all.iter().filter(|c| c.maker.saver.id == maker.saver.id);
        let these: Vec<CardRef> = all().filter(|c| c.to_back_up()).filter(has).map(of).collect();
        if !these.is_empty() {
            return Some(OnCard::These(these));
        }
        let some: Vec<CardRef> = all().filter(|c| c.to_back_up()).map(of).collect();
        Some(OnCard::Some(some, maker.name))
    }

    /// The question before `backup` is put on a card is open: find out what that changes, once.
    pub(super) fn compare_card(&mut self, id: GameId, backup: &Path) {
        let Some(c) = self.card(id) else { return };
        let Some(file) = card::file(&c.game).map(Path::to_path_buf) else { return };
        let maker = c.maker;
        let titles = self.card_titles();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (ui, from) = (self.ctx().clone(), backup.to_path_buf());
        std::thread::spawn(move || {
            let answer = changes(&from, &file, &titles, maker);
            let _ = tx.send((from, answer));
            ui.request_repaint();
        });
        self.saves.cards.asked = Some((id, backup.to_path_buf(), None));
        self.saves.cards.comparing = Some(rx);
    }

    /// … and that isn't known yet.
    pub(super) fn card_compares(&self) -> bool {
        self.saves.newer.as_ref().is_some_and(|(id, ..)| is_card_id(*id))
            && self.saves.cards.asked.as_ref().is_some_and(|(_, _, a)| a.is_none())
    }

    /// The games in the backup the question is about, each of which can go back alone. None: that isn't known yet.
    /// Empty: they can't, so it is the whole card or nothing.
    fn card_choices(&self, id: GameId, backup: &Path) -> Option<&[InBackup]> {
        let (_, _, answer) = self.saves.cards.asked.as_ref().filter(|(i, b, _)| *i == id && b == backup)?;
        Some(answer.as_ref()?.as_ref().map(|c| c.games.as_slice()).unwrap_or_default())
    }

    fn card_choice(&self, id: GameId, backup: &Path, name: &str) -> Option<&InBackup> {
        self.card_choices(id, backup)?.iter().find(|g| g.name == name)
    }

    /// The question before `pick` of a card's backup is put back. (`count_newer` finds out what it needs.)
    pub fn card_question(&self, id: GameId, backup: &Path, created: i64, pick: Option<&Pick>) -> Question<'_> {
        let when = crate::saves::store::when_in_text(created);
        let Some(of) = self.card_choices(id, backup) else {
            let text = format!("Looking at which games are in the backup of {when}…");
            return Question { head: WHAT, text, of: &[], pick: None };
        };
        if let Some(Err(Blind::Other(kept))) = self.saves.cards.asked.as_ref().and_then(|(_, _, a)| a.as_ref()) {
            let of = self.card(id).and_then(|c| Some((card::file(&c.game)?.file_name()?.to_string_lossy(), c.maker)));
            let text = of.map(|(file, maker)| kept.not_over(&file, maker)).unwrap_or_default();
            return Question { head: ASK, text, of: &[], pick: None };
        }
        let one = pick.and_then(Pick::game).and_then(|name| self.card_choice(id, backup, name));
        let name = self.card(id).map(|c| c.game.name.as_str()).unwrap_or_default();
        if let Some(g) = one {
            let pick = Some(Pick::Game(g.name.clone()));
            return Question { head: WHAT, text: question_of_one(g, created), of, pick };
        }
        if of.is_empty() || pick == Some(&Pick::Whole) {
            let note = self.card_note(id, backup).unwrap_or_default();
            let text = format!("{}\n\n{note}", ask_line(name, created));
            return Question { head: if of.is_empty() { ASK } else { WHAT }, text, of, pick: Some(Pick::Whole) };
        }
        let text = format!("The backup of {when} has these games. {CHOOSE}.");
        Question { head: WHAT, text, of, pick: None }
    }

    /// Put `name`'s saves alone back on a card, out of a backup of it: as the question about it said.
    pub(super) fn restore_card_game(&mut self, id: GameId, backup: PathBuf, name: &str) {
        let Some(folders) = self.card_choice(id, &backup, name).map(|g| g.folders.clone()) else { return };
        self.saves.newer = None;
        let Some(card) = self.may_restore(id) else { return };
        self.saves.restoring = Some(id);
        self.saves.restoring_from = Some(backup.clone());
        self.saves.restored = None;
        let ask = crate::saves::worker::one_game::Ask { card, backup, name: name.to_string(), folders };
        self.saves_send(Job::OneGame(Box::new(ask)));
    }

    /// What is said once one game (`name`) went back on a card. None: it was the whole card.
    pub(super) fn one_game_line(&self, id: GameId, name: &str, r: &crate::saves::restore::Restored) -> Option<String> {
        let card = &self.card(id).filter(|c| c.game.name != name)?.game.name;
        if r.same {
            return Some(format!("Nothing to restore: {name}'s saves on {card} are the same as in this backup."));
        }
        let undo = "The card as it was is kept as a \"Before a restore\" backup.";
        let undo = if r.undo.is_some() { undo } else { "" };
        let said = format!("Saves restored for {name}. Every other game on {card} is as it was.");
        let kept = kept_note(r).unwrap_or_default();
        Some([&said, undo, &kept].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "))
    }

    /// What the question says of the card.
    pub(super) fn card_note(&self, id: GameId, backup: &Path) -> Option<String> {
        let asked = self.saves.cards.asked.as_ref().filter(|(i, b, _)| *i == id && b == backup);
        is_card_id(id).then(|| question(asked.and_then(|(_, _, a)| a.as_ref())))
    }

    /// What the question before several games are restored says of cards, when there are backups of any.
    pub(super) fn cards_left_note(&self) -> Option<String> {
        let all = self.saves.totals.iter().flat_map(|t| &t.all);
        let any = all.filter_map(|bs| bs.first()).any(|b| card::is_key(&b.game.key()));
        any.then(|| NOT_MANY.to_string())
    }
}

/// A game that saves on memory cards has no saves of its own to find.
pub(super) fn is_on_card(why: &crate::saves::report::Why) -> bool {
    matches!(why, crate::saves::report::Why::Unplaced(Unplaced::Card(_)))
}
