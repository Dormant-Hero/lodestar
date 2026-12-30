//! What is remembered of a copy, so that it goes on after a cut: in Lodestar's own data folder, never beside the
//! game, as that folder is filled by the other PC.
//!
//! Two files for each. `<id>.json` says what is copied and where to; it is written whole, and anew when the list
//! changes. `<id>.<round>.log` only grows: a line for each block that is there, and for each thing that is being
//! put in its place. A line that was cut off is left out, as if it had never been written.

use super::list::Entry;
use crate::model::GameId;
use crate::saves::archive::{hex, sync_dir};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The version of the two files.
const VERSION: u32 = 1;

pub type Hash = [u8; 32];
/// (file, block): what is in it.
pub type Blocks = HashMap<(usize, u64), Hash>;

/// What is copied, and where to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// The paired PC (its number here), and the game's number there.
    pub pc: i64,
    pub game: GameId,
    pub name: String,
    /// The folder it goes into: a console's, for an emulated game.
    pub into: PathBuf,
    /// What starts it (a path of the list). It comes last, so that no scan finds half a game.
    pub main: String,
    /// It is an emulated one: nothing but what those consist of is taken.
    pub rom: bool,
    /// The Proton here that the player picked for a Windows game. None: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proton: Option<PathBuf>,
    /// The player wants its saves too, once it is here.
    #[serde(default)]
    pub saves: bool,
    /// The Windows folder that is made for it before they come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Head {
    version: u32,
    pub id: String,
    /// Counts up with each new list.
    round: u32,
    pub about: About,
    pub entries: Vec<Entry>,
    /// Folders that were made for it on the way to `about.into`.
    pub made: Vec<PathBuf>,
    /// What was in an earlier list and isn't, or not as it was, in this one: it goes from the hidden folder.
    #[serde(default)]
    pub gone: Vec<String>,
}

/// How far a copy is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// The hidden folder may not be there yet, and nothing is in it.
    #[default]
    New,
    Getting,
    /// All of it was there, and it is being put in its place.
    Placing,
    /// All of it is in its place. Only the hidden folder is still to go.
    Done,
    /// The player doesn't want it any more: what is in the hidden folder goes.
    GivingUp,
}

/// What the log says.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Log {
    pub phase: Phase,
    pub blocks: Blocks,
    /// What was put in its place, or was about to be.
    pub placed: Vec<String>,
    /// An empty file may have been put there first, to take the name, or the file is there under its second name.
    pub claimed: Vec<String>,
    /// Files whose time isn't the one of the list, as the drive can't hold that.
    pub times: HashMap<usize, i64>,
    /// What was in its place and is the player's since: it stayed when the rest went back.
    pub stay: Vec<String>,
    /// Nothing is in the hidden folder any more.
    pub cleared: bool,
}

impl Log {
    fn read(text: &str) -> Log {
        let mut log = Log::default();
        // (What is after the last line end was cut off.)
        for line in text.split_inclusive('\n').filter_map(|l| l.strip_suffix('\n')) {
            let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
            match what {
                "block" => {
                    let mut p = rest.split(' ');
                    let mut next = || p.next();
                    if let (Some(Ok(f)), Some(Ok(b)), Some(Some(h)), None) =
                        (next().map(str::parse), next().map(str::parse), next().map(from_hex), next())
                    {
                        log.blocks.insert((f, b), h);
                    }
                }
                "made" => log.phase = Phase::Getting,
                "time" => {
                    if let Some((n, at)) = rest.split_once(' ')
                        && let (Ok(n), Ok(at)) = (n.parse(), at.parse())
                    {
                        log.times.insert(n, at);
                    }
                }
                "placing" => log.phase = Phase::Placing,
                "place" => log.placed.push(rest.to_string()),
                "claim" => log.claimed.push(rest.to_string()),
                "unclaim" => log.claimed.retain(|p| p != rest),
                "stay" => log.stay.push(rest.to_string()),
                "out" => (log.placed, log.claimed) = Default::default(),
                "cleared" => log.cleared = true,
                // It couldn't be put in its place, and nothing of it is there any more.
                "back" => {
                    log.phase = Phase::Getting;
                    (log.placed, log.claimed, log.times, log.cleared) = Default::default();
                }
                "done" => log.phase = Phase::Done,
                "giveup" => log.phase = Phase::GivingUp,
                _ => {}
            }
        }
        log
    }
}

fn from_hex(text: &str) -> Option<Hash> {
    crate::sharing::identity::from_hex(text)?.try_into().ok()
}

pub struct Journal {
    dir: PathBuf,
    pub head: Head,
    log: File,
    /// The log up to its last whole line, and whether there may be a part of one after that.
    len: u64,
    torn: bool,
}

fn folder(data: &Path) -> PathBuf {
    data.join("sharing").join("copies")
}

/// An id as it is made here, and no path.
fn is_id(id: &str) -> bool {
    id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Journal {
    fn head_file(dir: &Path, id: &str) -> PathBuf {
        dir.join(format!("{id}.json"))
    }

    fn log_file(dir: &Path, head: &Head) -> PathBuf {
        dir.join(format!("{}.{}.log", head.id, head.round))
    }

    /// The head is on the drive in full, or the one before it still is.
    fn write_head(dir: &Path, head: &Head) -> io::Result<()> {
        let to = Self::head_file(dir, &head.id);
        let part = to.with_extension("json.part");
        let mut f = File::create(&part)?;
        f.write_all(&serde_json::to_vec(head)?)?;
        f.sync_all()?;
        std::fs::rename(&part, &to)?;
        sync_dir(Some(dir));
        Ok(())
    }

    fn new_log(dir: &Path, head: &Head, text: &str) -> io::Result<File> {
        let path = Self::log_file(dir, head);
        let mut log = File::create(&path)?;
        log.write_all(text.as_bytes())?;
        log.sync_all()?;
        // (Written at its end, wherever that is after a line was taken back.)
        std::fs::OpenOptions::new().append(true).open(path)
    }

    pub fn start(data: &Path, about: About, entries: Vec<Entry>, made: Vec<PathBuf>) -> io::Result<Journal> {
        let dir = folder(data);
        std::fs::create_dir_all(&dir)?;
        let id = crate::sharing::find::new_announced_name().map_err(io::Error::other)?;
        let head = Head { version: VERSION, id, round: 0, about, entries, made, gone: vec![] };
        let log = Self::new_log(&dir, &head, "")?;
        if let Err(e) = Self::write_head(&dir, &head) {
            let _ = std::fs::remove_file(Self::log_file(&dir, &head));
            return Err(e);
        }
        Ok(Journal { dir, head, log, len: 0, torn: false })
    }

    /// The copies that were begun, those that can't be read left out.
    pub fn all(data: &Path) -> Vec<Head> {
        let Ok(files) = std::fs::read_dir(folder(data)) else { return vec![] };
        let ids = files.flatten().filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".json")?.to_string()));
        let mut all: Vec<Head> = ids.filter_map(|id| Self::read_head(&folder(data), &id).ok()).collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    /// How many copies [`Journal::all`] leaves out: their notes are damaged, or a newer Lodestar's.
    pub fn unread(data: &Path) -> usize {
        let Ok(files) = std::fs::read_dir(folder(data)) else { return 0 };
        let notes = files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json")).count();
        notes.saturating_sub(Self::all(data).len())
    }

    /// Whether there are no notes on it any more, readable or not.
    pub fn is_gone(data: &Path, id: &str) -> bool {
        let there = std::fs::symlink_metadata(Self::head_file(&folder(data), id));
        there.is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    fn read_head(dir: &Path, id: &str) -> io::Result<Head> {
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        if !is_id(id) {
            return Err(bad());
        }
        let head: Head = serde_json::from_slice(&std::fs::read(Self::head_file(dir, id))?)?;
        if head.version == VERSION && head.id == id { Ok(head) } else { Err(bad()) }
    }

    pub fn open(data: &Path, id: &str) -> io::Result<(Journal, Log)> {
        let dir = folder(data);
        let head = Self::read_head(&dir, id)?;
        let path = Self::log_file(&dir, &head);
        let text = match std::fs::read(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e),
        };
        let log = std::fs::OpenOptions::new().append(true).create(true).open(&path)?;
        // (A line that was cut off doesn't become a whole one with what is written next.)
        let len = text.iter().rposition(|b| *b == b'\n').map_or(0, |n| n as u64 + 1);
        log.set_len(len)?;
        Ok((Journal { dir, head, log, len, torn: false }, Log::read(&String::from_utf8_lossy(&text))))
    }

    /// Another list, what of the blocks is still good (by the new list's numbers), and what isn't.
    pub fn relist(
        &mut self,
        entries: Vec<Entry>,
        main: String,
        blocks: &Blocks,
        gone: Vec<String>,
        stay: &[String],
    ) -> io::Result<()> {
        let mut head = self.head.clone();
        (head.round, head.entries, head.about.main) = (head.round + 1, entries, main);
        let mut all: BTreeSet<String> = std::mem::take(&mut head.gone).into_iter().collect();
        all.extend(gone);
        head.gone = all.into_iter().collect();
        let mut text = stay_lines(stay) + "made\n";
        text.extend(blocks.iter().map(|(at, hash)| block_line(*at, hash)));
        let log = Self::new_log(&self.dir, &head, &text)?;
        Self::write_head(&self.dir, &head)?;
        let _ = std::fs::remove_file(Self::log_file(&self.dir, &self.head));
        (self.head, self.log, self.len, self.torn) = (head, log, text.len() as u64, false);
        Ok(())
    }

    /// A whole line, or none: what a full drive took of it goes again before the next.
    fn line(&mut self, line: &str) -> io::Result<()> {
        #[cfg(test)]
        if FULL.get() > 0 {
            FULL.set(FULL.get() - 1);
            return Err(io::ErrorKind::StorageFull.into());
        }
        if self.torn {
            self.log.set_len(self.len)?;
        }
        self.torn = true;
        self.log.write_all(line.as_bytes())?;
        self.torn = false;
        self.len += line.len() as u64;
        Ok(())
    }

    /// (Not waited for until it is on the drive: a block whose line is lost is only got again.)
    pub fn block(&mut self, at: (usize, u64), hash: &Hash) -> io::Result<()> {
        self.line(&block_line(at, hash))
    }

    fn sure(&mut self, line: &str) -> io::Result<()> {
        self.line(line)?;
        self.log.sync_data()
    }

    /// The hidden folder is there.
    pub fn made(&mut self) -> io::Result<()> {
        self.sure("made\n")
    }

    /// `times`: see [`Log::times`].
    pub fn placing(&mut self, times: &HashMap<usize, i64>) -> io::Result<()> {
        let mut text: String = times.iter().map(|(n, at)| format!("time {n} {at}\n")).collect();
        text.push_str("placing\n");
        self.sure(&text)
    }

    /// `path` is put in its place next. (No path of a list has a line end in it.)
    pub fn place(&mut self, path: &str) -> io::Result<()> {
        self.sure(&format!("place {path}\n"))
    }

    pub fn claim(&mut self, path: &str) -> io::Result<()> {
        self.sure(&format!("claim {path}\n"))
    }

    /// The player had that name first.
    pub fn unclaim(&mut self, path: &str) -> io::Result<()> {
        self.sure(&format!("unclaim {path}\n"))
    }

    /// `stay`: see [`Log::stay`].
    pub fn back(&mut self, stay: &[String]) -> io::Result<()> {
        self.sure(&(stay_lines(stay) + "back\n"))
    }

    /// Given up, and nothing of it is outside the hidden folder any more. `stay`: see [`Log::stay`].
    pub fn out(&mut self, stay: &[String]) -> io::Result<()> {
        self.sure(&(stay_lines(stay) + "out\n"))
    }

    /// As if nothing was got yet. The hidden folder still has to be there. (Also a full drive takes a file that gets
    /// shorter.)
    pub fn nothing_got(&mut self) -> io::Result<()> {
        let text = std::fs::read(Self::log_file(&self.dir, &self.head))?;
        let mut len = 0;
        let made = text.split_inclusive(|b| *b == b'\n').find(|line| {
            len += line.len() as u64;
            *line == b"made\n"
        });
        self.shorten(if made.is_some() { len } else { 0 })
    }

    /// … as if it was only just begun: that folder may be missing.
    pub fn anew(&mut self) -> io::Result<()> {
        self.shorten(0)
    }

    fn shorten(&mut self, len: u64) -> io::Result<()> {
        self.log.set_len(len)?;
        (self.len, self.torn) = (len, false);
        self.log.sync_data()
    }

    pub fn cleared(&mut self) -> io::Result<()> {
        self.sure("cleared\n")
    }

    pub fn done(&mut self) -> io::Result<()> {
        self.sure("done\n")
    }

    pub fn give_up(&mut self) -> io::Result<()> {
        self.sure("giveup\n")
    }

    /// It is done, or given up: nothing is remembered of it.
    pub fn forget(&self) -> io::Result<()> {
        // (The head first: a log alone is nothing.)
        std::fs::remove_file(Self::head_file(&self.dir, &self.head.id))?;
        sync_dir(Some(&self.dir));
        let _ = std::fs::remove_file(Self::log_file(&self.dir, &self.head));
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    /// So many of the next lines find no room.
    pub static FULL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn stay_lines(paths: &[String]) -> String {
    paths.iter().map(|p| format!("stay {p}\n")).collect()
}

fn block_line((file, block): (usize, u64), hash: &Hash) -> String {
    format!("block {file} {block} {}\n", hex(hash))
}

#[cfg(test)]
mod tests {
    use super::super::list::tests::file;
    use super::*;

    fn about() -> About {
        About {
            pc: 1,
            game: 5,
            name: "Quest".into(),
            into: "/roms/snes".into(),
            main: "q.sfc".into(),
            rom: true,
            proton: None,
            saves: false,
            prefix: None,
        }
    }

    #[test]
    fn what_was_written_is_read_again() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::start(t.path(), about(), vec![file("q.sfc", 9)], vec![]).unwrap();
        let id = j.head.id.clone();
        j.block((0, 0), &[1; 32]).unwrap();
        j.block((0, 7), &[2; 32]).unwrap();
        j.made().unwrap();
        j.placing(&HashMap::from([(3, -5)])).unwrap();
        j.place("with space.sfc").unwrap();
        j.claim("with space.sfc").unwrap();
        drop(j);
        let (j, log) = Journal::open(t.path(), &id).unwrap();
        assert_eq!((&j.head.about, j.head.entries.len()), (&about(), 1));
        assert_eq!(log.blocks, HashMap::from([((0, 0), [1; 32]), ((0, 7), [2; 32])]));
        assert_eq!((log.phase, log.times), (Phase::Placing, HashMap::from([(3, -5)])));
        assert_eq!((&log.placed, &log.claimed), (&vec!["with space.sfc".to_string()], &log.placed));
        assert_eq!(Journal::all(t.path()).len(), 1);
        j.forget().unwrap();
        assert!(Journal::all(t.path()).is_empty());
        assert_eq!(std::fs::read_dir(folder(t.path())).unwrap().count(), 0);
    }

    /// The log cut at any byte: each whole line counts, the rest doesn't, and what is written after it does.
    #[test]
    fn a_line_that_was_cut_off_is_left_out() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::start(t.path(), about(), vec![file("q.sfc", 9)], vec![]).unwrap();
        let (id, path) = (j.head.id.clone(), Journal::log_file(&j.dir, &j.head));
        for n in 0..3 {
            j.block((0, n), &[n as u8; 32]).unwrap();
        }
        drop(j);
        let all = std::fs::read(&path).unwrap();
        for cut in 0..=all.len() {
            std::fs::write(&path, &all[..cut]).unwrap();
            let whole = all[..cut].iter().filter(|b| **b == b'\n').count();
            let (mut j, log) = Journal::open(t.path(), &id).unwrap();
            assert_eq!(log.blocks.len(), whole, "{cut}");
            j.block((1, 1), &[9; 32]).unwrap();
            let log = Journal::open(t.path(), &id).unwrap().1;
            assert_eq!((log.blocks.len(), log.blocks[&(1, 1)]), (whole + 1, [9; 32]), "{cut}");
        }
    }

    /// A full drive took a part of a line: the next one is whole all the same.
    #[test]
    fn a_line_that_couldnt_be_written_doesnt_spoil_the_next() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::start(t.path(), about(), vec![file("q.sfc", 9)], vec![]).unwrap();
        j.made().unwrap();
        j.log.write_all(b"placi").unwrap();
        j.torn = true;
        j.placing(&HashMap::new()).unwrap();
        j.place("q.sfc").unwrap();
        let log = Journal::open(t.path(), &j.head.id).unwrap().1;
        assert_eq!((log.phase, log.placed), (Phase::Placing, vec!["q.sfc".to_string()]));
    }

    #[test]
    fn a_new_list_keeps_what_is_still_good() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::start(t.path(), about(), vec![file("q.sfc", 9)], vec![]).unwrap();
        j.block((0, 0), &[1; 32]).unwrap();
        j.relist(
            vec![file("a", 1), file("q.sfc", 9)],
            "a".into(),
            &HashMap::from([((1, 0), [1; 32])]),
            vec!["old".into()],
            &["the player's".into()],
        )
        .unwrap();
        j.block((0, 0), &[3; 32]).unwrap();
        let (j, log) = Journal::open(t.path(), &j.head.id).unwrap();
        assert_eq!((j.head.entries.len(), j.head.about.main.as_str(), log.phase), (2, "a", Phase::Getting));
        assert_eq!((j.head.gone, log.stay), (vec!["old".to_string()], vec!["the player's".to_string()]));
        assert_eq!(log.blocks, HashMap::from([((1, 0), [1; 32]), ((0, 0), [3; 32])]));
        assert_eq!(std::fs::read_dir(folder(t.path())).unwrap().count(), 2, "the old log is gone");
    }

    #[test]
    fn what_was_got_can_be_forgotten() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::start(t.path(), about(), vec![file("q.sfc", 9)], vec![]).unwrap();
        j.nothing_got().unwrap();
        j.made().unwrap();
        j.block((0, 0), &[1; 32]).unwrap();
        j.placing(&HashMap::new()).unwrap();
        j.nothing_got().unwrap();
        let read = |j: &Journal| Journal::open(t.path(), &j.head.id).unwrap().1;
        assert_eq!(read(&j), Log { phase: Phase::Getting, ..Default::default() });
        j.block((0, 0), &[2; 32]).unwrap();
        assert_eq!(read(&j).blocks, HashMap::from([((0, 0), [2; 32])]));
        j.anew().unwrap();
        assert_eq!(read(&j), Log::default());
    }

    #[test]
    fn a_strange_file_is_no_copy() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder(t.path())).unwrap();
        for name in ["x.json", "0123456789abcdef0123.json"] {
            std::fs::write(folder(t.path()).join(name), "{}").unwrap();
        }
        assert!(Journal::all(t.path()).is_empty());
        assert!(Journal::open(t.path(), "../../secret").is_err());
        assert_eq!(Log::read("block 1 2\nblock x 1 00\nwhat\n\nblock 1 1 00 1\n"), Log::default());
    }
}
