//! Battle.net in a Wine prefix: `drive_c/ProgramData/Battle.net/Agent/product.db` is a protobuf
//! `Database` written by the Blizzard Agent. Only the parts needed here are decoded:
//!
//! ```text
//! message Database        { repeated ProductInstall product_install = 1; … }
//! message ProductInstall  { string uid = 1; string product_code = 2; UserSettings settings = 3;
//!                           CachedProductState cached_product_state = 4; … }
//! message UserSettings    { string install_path = 1; string play_region = 2; … }
//! message CachedProductState { BaseProductState base_product_state = 1; … UpdateProgress update_progress = 4; }
//! message BaseProductState   { bool installed = 1; bool playable = 2; … }
//! message UpdateProgress     { … double progress = 2; … uint64 total = 4; uint64 remaining = 5; }
//! ```
//!
//! Games launch through the client: `Battle.net.exe --exec="launch <CODE>"`.

use super::{Found, Loading};
use crate::model::Source;
use crate::scan::winprefix::win_to_unix;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------------------------
// Minimal protobuf wire-format reader

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

fn varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*pos)?;
        *pos += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// The fields of one message, in order. `None` when the bytes aren't a well-formed message
/// (truncated, groups, field number 0) — so a corrupt file never yields garbage.
pub fn fields(b: &[u8]) -> Option<Vec<(u32, Wire<'_>)>> {
    let mut out = vec![];
    let mut pos = 0;
    while pos < b.len() {
        let key = varint(b, &mut pos)?;
        let field = u32::try_from(key >> 3).ok().filter(|f| *f != 0)?;
        let w = match key & 7 {
            0 => Wire::Varint(varint(b, &mut pos)?),
            1 => {
                let s = b.get(pos..pos + 8)?;
                pos += 8;
                Wire::Fixed64(u64::from_le_bytes(s.try_into().ok()?))
            }
            2 => {
                let len = usize::try_from(varint(b, &mut pos)?).ok()?;
                let end = pos.checked_add(len)?;
                let s = b.get(pos..end)?;
                pos = end;
                Wire::Bytes(s)
            }
            5 => {
                let s = b.get(pos..pos + 4)?;
                pos += 4;
                Wire::Fixed32(u32::from_le_bytes(s.try_into().ok()?))
            }
            _ => return None,
        };
        out.push((field, w));
    }
    Some(out)
}

fn bytes_of<'a>(f: &[(u32, Wire<'a>)], n: u32) -> Option<&'a [u8]> {
    f.iter().find_map(|(k, w)| match w {
        Wire::Bytes(b) if *k == n => Some(*b),
        _ => None,
    })
}

fn string_of(f: &[(u32, Wire<'_>)], n: u32) -> String {
    bytes_of(f, n).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default()
}

fn number_of(f: &[(u32, Wire<'_>)], n: u32) -> Option<u64> {
    f.iter().find_map(|(k, w)| match w {
        Wire::Varint(v) if *k == n => Some(*v),
        _ => None,
    })
}

fn double_of(f: &[(u32, Wire<'_>)], n: u32) -> Option<f64> {
    f.iter().find_map(|(k, w)| match w {
        Wire::Fixed64(v) if *k == n => Some(f64::from_bits(*v)),
        _ => None,
    })
}

// ---------------------------------------------------------------------------------------------
// product.db

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Install {
    pub uid: String,
    pub product_code: String,
    /// Windows path as the Agent stores it (`C:/Program Files (x86)/Overwatch`).
    pub install_path: String,
    /// `cached_product_state.base_product_state.installed` when present.
    pub installed: Option<bool>,
    pub update: Update,
}

/// How far its download is. (Written when one starts, pauses and ends, not while it runs.)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Update {
    /// 0 to 1.
    pub part: f32,
    /// In bytes. 0 for both once it goes on.
    pub total: u64,
    pub left: u64,
}

impl Update {
    /// Some of it is there, and not all.
    pub fn begun(&self) -> bool {
        self.left > 0 || (self.part > 0.0 && self.part < 1.0)
    }

    /// It is paused, unless the log of updates is further than this, `told`. (That log's "Cancel" is a pause too.)
    pub fn paused(&self, told: Option<f32>) -> bool {
        self.total > 0 && self.left > 0 && told.is_none_or(|t| t <= self.part + 0.0001)
    }
}

/// Decode the product installs of a `product.db`. Errors only when the file isn't a protobuf
/// message at all; individual broken installs are skipped.
pub fn decode_product_db(bytes: &[u8]) -> anyhow::Result<Vec<Install>> {
    let top = fields(bytes).ok_or_else(|| anyhow::anyhow!("product.db is not a protobuf message"))?;
    let mut out = vec![];
    for (n, w) in &top {
        let (1, Wire::Bytes(b)) = (n, w) else {
            continue;
        };
        let Some(f) = fields(b) else { continue };
        let install_path = bytes_of(&f, 3).and_then(fields).map(|s| string_of(&s, 1)).unwrap_or_default();
        let state = bytes_of(&f, 4).and_then(fields).unwrap_or_default();
        let installed = bytes_of(&state, 1).and_then(fields).and_then(|b| number_of(&b, 1)).map(|v| v != 0);
        let far = bytes_of(&state, 4).and_then(fields).unwrap_or_default();
        let part = double_of(&far, 2).filter(|p| (0.0..=1.0).contains(p)).unwrap_or(0.0) as f32;
        let update = Update { part, total: number_of(&far, 4).unwrap_or(0), left: number_of(&far, 5).unwrap_or(0) };
        out.push(Install { uid: string_of(&f, 1), product_code: string_of(&f, 2), install_path, installed, update });
    }
    Ok(out)
}

/// (launch code, product.db uids, name). Codes are what `--exec="launch …"` takes.
const PRODUCTS: &[(&str, &[&str], &str)] = &[
    ("Pro", &["prometheus"], "Overwatch 2"),
    ("WoW", &["wow"], "World of Warcraft"),
    ("WoWC", &["wow_classic"], "World of Warcraft Classic"),
    ("D3", &["diablo3"], "Diablo III"),
    ("Fen", &["fenris"], "Diablo IV"),
    ("OSI", &["osi"], "Diablo II: Resurrected"),
    ("ANBS", &["anbs"], "Diablo Immortal"),
    ("Hero", &["heroes"], "Heroes of the Storm"),
    ("WTCG", &["hs_beta", "hs"], "Hearthstone"),
    ("S2", &["s2"], "StarCraft II"),
    ("S1", &["s1"], "StarCraft"),
    ("W3", &["w3"], "Warcraft III: Reforged"),
    ("GRY", &["gryphon"], "Warcraft Rumble"),
    ("RTRO", &["rtro"], "Blizzard Arcade Collection"),
    ("WLBY", &["wlby"], "Crash Bandicoot 4: It's About Time"),
    ("VIPR", &["viper"], "Call of Duty: Black Ops 4"),
    ("ODIN", &["odin"], "Call of Duty: Modern Warfare"),
    ("LAZR", &["lazarus"], "Call of Duty: Modern Warfare 2 Campaign Remastered"),
    ("ZEUS", &["zeus"], "Call of Duty: Black Ops Cold War"),
    ("FORE", &["fore"], "Call of Duty: Vanguard"),
    ("AUKS", &["auks"], "Call of Duty"),
];

/// Products that are the client / agent itself, not games.
fn is_client(i: &Install) -> bool {
    let c = i.product_code.to_ascii_lowercase();
    let u = i.uid.to_ascii_lowercase();
    ["agent", "bna", "battle.net"].iter().any(|x| c == *x || u == *x)
}

/// Canonical launch code and known name of an install.
pub fn product_info(i: &Install) -> (String, Option<&'static str>) {
    let hit = PRODUCTS.iter().find(|(code, uids, _)| {
        code.eq_ignore_ascii_case(&i.product_code) || uids.iter().any(|u| u.eq_ignore_ascii_case(&i.uid))
    });
    match hit {
        Some((code, _, name)) => ((*code).to_string(), Some(*name)),
        None => {
            let code = if i.product_code.is_empty() { i.uid.clone() } else { i.product_code.clone() };
            (code, None)
        }
    }
}

/// The client: next to the `bna` install the Agent knows, else the default folders.
pub fn client_exe(prefix: &Path, installs: &[Install]) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = installs
        .iter()
        .filter(|i| is_client(i) && !i.install_path.is_empty())
        .filter_map(|i| win_to_unix(prefix, &format!("{}/Battle.net.exe", i.install_path)))
        .collect();
    for dir in ["C:\\Program Files (x86)\\Battle.net", "C:\\Program Files\\Battle.net"] {
        cands.extend(win_to_unix(prefix, &format!("{dir}\\Battle.net.exe")));
    }
    cands.into_iter().find(|p| p.is_file())
}

pub fn db_path(prefix: &Path) -> Option<PathBuf> {
    win_to_unix(prefix, "C:\\ProgramData\\Battle.net\\Agent\\product.db").filter(|p| p.is_file())
}

/// The client, when this prefix has Battle.net.
pub fn launcher(prefix: &Path) -> Option<PathBuf> {
    let db = db_path(prefix);
    let installs = db
        .and_then(|p| crate::scan::util::read_bytes(p).ok())
        .and_then(|b| decode_product_db(&b).ok())
        .unwrap_or_default();
    client_exe(prefix, &installs)
}

/// The newest `Agent.<n>/Logs/AgentUpdate-<time>.log`. Nothing in it is of the sign-in. (Of the Agent's own big log
/// beside it that can't be said: it is never opened.)
pub fn update_log(prefix: &Path) -> Option<PathBuf> {
    let named = |p: &Path, start: &str, end: &str| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(start) && n.ends_with(end))
    };
    let agent = win_to_unix(prefix, "C:\\ProgramData\\Battle.net\\Agent")?;
    let versions = super::dirs_in(&agent).into_iter().filter(|d| named(d, "Agent.", ""));
    let logs = versions.flat_map(|d| super::files_in(&d.join("Logs"))).filter(|f| named(f, "AgentUpdate-", ".log"));
    logs.max_by_key(|f| (std::fs::metadata(f).and_then(|m| m.modified()).ok(), f.clone()))
}

/// How much of the product `uid` is loaded, 0 to 1, in a line of that log:
/// `[I 2026-12-31 13:34:49.0477] s1 Update Progress - 0.5095 (0.5095)`
pub fn update_progress(line: &str, uid: &str) -> Option<f32> {
    let (_, said) = line.split_once("] ")?;
    let (who, far) = said.split_once(" Update Progress - ")?;
    let far: f32 = far.split_whitespace().next()?.parse().ok()?;
    (who == uid && (0.0..=1.0).contains(&far)).then_some(far)
}

/// How far its list says that `uid` is. None: it can't be read now.
pub fn update_in_list(db: &Path, uid: &str) -> Option<Update> {
    let bytes = crate::scan::util::read_bytes(db).ok().filter(|b| !b.is_empty())?;
    let all = decode_product_db(&bytes).ok()?;
    Some(all.into_iter().find(|i| i.uid == uid).map(|i| i.update).unwrap_or_default())
}

/// Battle.net's games of a prefix: those installed, and those its list names as not installed (yet).
pub fn scan(prefix: &Path) -> anyhow::Result<Vec<Found>> {
    let Some(db) = db_path(prefix) else {
        return Ok(vec![]);
    };
    let bytes = crate::scan::util::read_bytes(&db)?;
    // Battle.net itself is always in it: an empty one is being written.
    anyhow::ensure!(!bytes.is_empty(), "product.db is empty");
    let installs = decode_product_db(&bytes)?;
    let Some(client) = client_exe(prefix, &installs) else {
        return Ok(vec![]);
    };
    let mut out: Vec<Found> = vec![];
    let mut log: Option<String> = None;
    for i in &installs {
        if is_client(i) || i.install_path.is_empty() {
            continue;
        }
        let missing = i.installed == Some(false);
        let Some(dir) = win_to_unix(prefix, &i.install_path).filter(|d| missing || d.is_dir()) else {
            continue;
        };
        let loading = if missing {
            let read = || update_log(prefix).and_then(|f| crate::scan::util::read_text(f).ok()).unwrap_or_default();
            let log = log.get_or_insert_with(read);
            if i.update.begun() || log.lines().any(|l| update_progress(l, &i.uid).is_some()) {
                Loading::Yes
            } else {
                Loading::Left
            }
        } else {
            Loading::No
        };
        let (code, name) = product_info(i);
        if code.is_empty() || out.iter().any(|f| f.id == code) {
            continue;
        }
        let name = name.map(str::to_string).unwrap_or_else(|| super::folder_title(&dir));
        out.push(Found {
            source: Source::BattleNet,
            id: code.clone(),
            name,
            install_dir: dir,
            exe: client.clone(),
            args: vec![format!("--exec=launch {code}")],
            launch_ids: vec![i.uid.clone()],
            loading,
        });
    }
    Ok(out)
}
