//! Lodestar's own music folder (`<data>/music`): songs added in desktop mode (Add music).
//! They are copies: adding never moves or changes the user's files, a song already there is
//! skipped, and removing deletes only the copy in this folder.
//!
//! Automatic plays them with every controller theme that has no music of its own, and with one
//! that has when chosen (Add music → "Music for the theme", `ThemeMusic`). A song can also be
//! chosen for a place: everywhere, a category or a game (`PlaceSongs`, `place_song`).

use crate::config::{ControllerConfig, PlaceSongs, SongPriority, ThemeMusic, YourSongs};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The folder's name in Lodestar's data folder.
pub const DIR: &str = "music";

/// The song files Add music takes.
pub const EXTS: [&str; 4] = ["mp3", "ogg", "flac", "wav"];

/// The most files one folder brings in, and how deep it is read.
const MAX_FILES: usize = 5_000;
const MAX_DEPTH: usize = 6;
/// The most songs of a theme's own music listed.
const MAX_THEME_SONGS: usize = 5_000;

/// The songs in Lodestar's music folder.
#[derive(Clone, Debug, Default)]
pub struct OwnMusic {
    pub dir: PathBuf,
    /// Sorted.
    pub songs: Vec<PathBuf>,
    /// Their names (`name`), for the choices kept per theme.
    names: HashSet<String>,
    /// Counts the times the folder was read (a screen showing the songs reads their lengths
    /// again when it changes).
    pub generation: u64,
}

/// What adding songs did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Added {
    /// The copies made.
    pub added: Vec<PathBuf>,
    /// Songs already in the folder (the same file under any name).
    pub already: usize,
    /// Songs that couldn't be copied, and why.
    pub failed: Vec<(PathBuf, String)>,
}

impl OwnMusic {
    /// The folder in `data_dir`, read now (it may not exist yet: no songs).
    pub fn at(data_dir: &Path) -> OwnMusic {
        let mut m = OwnMusic { dir: data_dir.join(DIR), ..Default::default() };
        m.refresh();
        m
    }

    /// Read the folder again (after songs were added or removed).
    pub fn refresh(&mut self) {
        self.songs = super::audio::find_music(std::slice::from_ref(&self.dir));
        self.names = self.songs.iter().map(|s| self.name(s)).collect();
        self.generation += 1;
    }

    /// A song's name for lists and the settings file: its path in the folder.
    pub fn name(&self, song: &Path) -> String {
        song.strip_prefix(&self.dir).unwrap_or(song).to_string_lossy().into_owned()
    }

    /// The added songs a theme plays: all of them, or the ones picked for it.
    pub fn picked(&self, choice: &ThemeMusic) -> Vec<PathBuf> {
        match &choice.songs {
            None => self.songs.clone(),
            Some(names) => {
                let names: HashSet<&str> = names.iter().map(String::as_str).collect();
                self.songs.iter().filter(|s| names.contains(self.name(s).as_str())).cloned().collect()
            }
        }
    }

    /// The added songs play with this theme (Automatic then plays music). Cheap: asked on
    /// every logic pass.
    pub fn play_with(&self, theme: &crate::theme::Theme, choice: &ThemeMusic) -> bool {
        yours_play(theme, choice)
            && match &choice.songs {
                None => !self.songs.is_empty(),
                Some(names) => names.iter().any(|n| self.names.contains(n)),
            }
    }

    /// The song named `name` in the folder, while it is there.
    pub fn song(&self, name: &str) -> Option<PathBuf> {
        self.names.contains(name).then(|| self.dir.join(name))
    }
}

/// Where controller mode is, for the songs chosen per place: the category shown or focused and
/// the game whose page is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// `Collection::key`.
    pub category: Option<String>,
    /// `game_key`.
    pub game: Option<String>,
}

/// A game's key for its song: its store and the store's id for it.
pub fn game_key(g: &crate::model::Game) -> String {
    format!("{}:{}", g.source.key(), g.source_id)
}

/// The song chosen for `place`, if one is (and still in the folder): the game's, else the
/// category's, else the one for everywhere; or that one first when it is preferred.
pub fn place_song(songs: &PlaceSongs, own: &OwnMusic, place: &Place) -> Option<PathBuf> {
    if !songs.any() {
        return None;
    }
    let everywhere = || songs.everywhere.as_deref().and_then(|n| own.song(n));
    let of = |map: &std::collections::BTreeMap<String, String>, key: &Option<String>| {
        key.as_ref().and_then(|k| map.get(k)).and_then(|n| own.song(n))
    };
    let specific = || of(&songs.games, &place.game).or_else(|| of(&songs.categories, &place.category));
    match songs.priority {
        SongPriority::Specific => specific().or_else(everywhere),
        SongPriority::Everywhere => everywhere().or_else(specific),
    }
}

/// A song chosen for some place is in the folder (Automatic then plays music). Cheap: asked on
/// every logic pass.
pub fn any_place_song(songs: &PlaceSongs, own: &OwnMusic) -> bool {
    songs.everywhere.iter().chain(songs.categories.values()).chain(songs.games.values()).any(|n| own.names.contains(n))
}

/// The added songs play with `theme`: it has no music of its own, or they were chosen to play
/// instead of it or as well.
fn yours_play(theme: &crate::theme::Theme, choice: &ThemeMusic) -> bool {
    theme.file.music.is_empty() || choice.yours != YourSongs::No
}

/// Where Automatic finds music for `theme`: its own songs (unless yours play instead), the
/// added songs it plays, and `~/ES-DE/music` (songs kept there keep playing, unless only some
/// of the added songs were picked to play with the theme).
pub fn sources(c: &ControllerConfig, theme: &crate::theme::Theme, home: &Path, own: &OwnMusic) -> Vec<PathBuf> {
    let choice = c.theme_music(&theme.key);
    let mut v =
        if choice.yours == YourSongs::Instead && !theme.file.music.is_empty() { vec![] } else { theme_songs(theme) };
    let yours = yours_play(theme, &choice);
    if yours {
        v.extend(own.picked(&choice));
    }
    if !(yours && choice.songs.is_some()) {
        v.push(home.join("ES-DE/music"));
    }
    v
}

/// The theme's own music, listed from its folder's index: a link in a music folder of a shared
/// theme can point anywhere. Only songs are counted towards the 5,000, or a folder of pictures
/// would leave no room for them.
fn theme_songs(theme: &crate::theme::Theme) -> Vec<PathBuf> {
    theme
        .file
        .music
        .iter()
        .flat_map(|p| theme.resolve_all(p))
        .filter(|p| super::ext_in(&p.to_string_lossy(), &super::AUDIO_EXTS))
        .take(MAX_THEME_SONGS)
        .collect()
}

/// A song file Add music takes.
pub fn is_song(p: &Path) -> bool {
    super::ext_in(&p.to_string_lossy(), &EXTS)
}

/// The songs among `paths` (folders read with their subfolders), sorted. Links to folders
/// aren't followed.
pub fn songs_in(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if out.len() >= MAX_FILES {
                return;
            }
            let Ok(t) = e.file_type() else { continue };
            let p = e.path();
            if t.is_dir() {
                if depth < MAX_DEPTH {
                    walk(&p, depth + 1, out);
                }
            } else if is_song(&p) && p.is_file() {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for p in paths {
        if p.is_dir() {
            walk(p, 1, &mut out);
        } else if is_song(p) && p.is_file() {
            out.push(p.clone());
        }
    }
    out.truncate(MAX_FILES);
    out
}

/// Copy the songs among `paths` into `dir`. A song whose bytes are already there (under any
/// name) is skipped; one whose name is taken gets "name (2).mp3". A copy is written under a
/// temporary name first, so a half-copied song is never played.
pub fn add(dir: &Path, paths: &[PathBuf]) -> Added {
    let mut r = Added::default();
    let songs = songs_in(paths);
    if songs.is_empty() {
        return r;
    }
    if let Err(e) = std::fs::create_dir_all(dir) {
        r.failed = songs.into_iter().map(|s| (s, e.to_string())).collect();
        return r;
    }
    // Copies a crash left half-made.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().ends_with(".part") && e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    // The songs there by size: only songs of the same size are compared.
    let mut there: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for p in super::audio::find_music(&[dir.to_path_buf()]) {
        if let Ok(m) = std::fs::metadata(&p) {
            there.entry(m.len()).or_default().push(p);
        }
    }
    let real_dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    for song in songs {
        if song.canonicalize().is_ok_and(|p| p.starts_with(&real_dir)) {
            r.already += 1; // a song of this folder itself
            continue;
        }
        let size = std::fs::metadata(&song).map(|m| m.len()).unwrap_or(0);
        if there.get(&size).is_some_and(|v| v.iter().any(|t| same_file(t, &song).unwrap_or(false))) {
            r.already += 1;
            continue;
        }
        match copy_in(dir, &song) {
            Ok(p) => {
                there.entry(size).or_default().push(p.clone());
                r.added.push(p);
            }
            Err(e) => r.failed.push((song, e.to_string())),
        }
    }
    r
}

/// The same bytes (sizes first, then the contents).
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut fa, mut fb) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = read_full(&mut fa, &mut ba)?;
        let m = read_full(&mut fb, &mut bb)?;
        if n != m || ba[..n] != bb[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Copy `song` into `dir` under a free name.
fn copy_in(dir: &Path, song: &Path) -> io::Result<PathBuf> {
    let stem = song.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
    let ext = song.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let target = (1..10_000)
        .map(|i| if i == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({i}).{ext}") })
        .map(|n| dir.join(n))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .ok_or_else(|| io::Error::other("no free name"))?;
    let part = target.with_extension(format!("{ext}.part"));
    let copied = std::fs::copy(song, &part).and_then(|_| std::fs::rename(&part, &target));
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied.map(|_| target)
}

/// Remove an added song: only a file in `dir` itself (a link there is removed, never what it
/// points at). Anything else is refused.
pub fn remove(dir: &Path, song: &Path) -> io::Result<()> {
    let real_dir = dir.canonicalize()?;
    let parent = song.parent().ok_or_else(|| io::Error::other("not a song"))?.canonicalize()?;
    let meta = std::fs::symlink_metadata(song)?;
    if !parent.starts_with(&real_dir) || meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not in Lodestar's music folder"));
    }
    std::fs::remove_file(song)
}

/// "3:07".
pub fn length_text(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests;
