//! Where shadPS4 keeps its games' saves (its `src/core/libraries/save_data`, `src/core/user_manager.cpp`,
//! `src/common/config.cpp` and `src/emulator.cpp` of the versions 0.10 to 0.22, read December 2026): in
//! `<home>/<user>/savedata/<id>` from version 0.16 on, in `savedata/<user>/<id>` before. The id is in the game's
//! `param.sfo`. The first start of a version with users copies or moves the older saves, or leaves them, as the player
//! says.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real};
use crate::emulation::roots;
use crate::scan::emulation::identify::{self, title_id};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const NAME: &str = "shadPS4";

pub const SAVER: Saver = Saver { id: "shadps4", name: NAME, program: "shadps4", place };

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| ["--override-root", "--mount"].iter().any(|a| w.starts_with(a)))?;
    named::in_the_usual_folders(way, NAME, NAME)?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let id = save_folder(&way.e.rom).ok_or_else(no_number)?;
    let home = real(&named::there(way, roots::saves::shadps4_home(way.emu, &way.reg.home))?);
    let before = roots::saves::shadps4_before(way.emu, &way.reg.home);
    let users = named::folders(way, &home, named::is_number)?;
    // The game's folder of the user, in the folder of all.
    let set = |dir: &Path, names: &str| SaveSet::new(dir.to_path_buf(), names, &id, NAME).ok_or_else(no_number);
    if users.is_empty() {
        // No version with users has run here.
        let before = real(&named::there(way, before)?);
        for user in named::folders(way, &before, named::is_number)? {
            out.sets.push(set(&before, &format!("{user}/{{id}}"))?.of(format!("user {user}")));
        }
        out.unused.push((set(&before, "[0-9]*/{id}")?, Unplaced::Profile(way.emu.name.clone())));
        return Ok(());
    }
    // One that ran before that one too: its saves count only when nothing newer is in the folder used since.
    // (Moved with a link left behind, they are the same.)
    let before = before.filter(|f| !f.away()).map(|f| f.path);
    let older = before.as_ref().and_then(|dir| match std::fs::read_dir(dir) {
        Ok(all) => {
            let all = all.flatten().map(|e| e.path()).filter(|d| !real(d).starts_with(&home));
            Some(all.filter_map(|d| newest(&d.join(&id))).max())
        }
        Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then_some(None),
    });
    let now = users.iter().filter_map(|u| newest(&home.join(u).join("savedata").join(&id))).max();
    // (Where those can't be looked at, there may be some.)
    if older.map_or(now.is_none(), |older| older > now) {
        return Err(named::unknown(way));
    }
    for user in &users {
        out.sets.push(set(&home, &format!("{user}/savedata/{{id}}"))?.of(format!("user {user}")));
    }
    out.unused.push((set(&home, "[0-9]*/savedata/{id}")?, Unplaced::Profile(way.emu.name.clone())));
    if let Some(before) = before {
        out.unused.push((set(&real(&before), "[0-9]*/{id}")?, Unplaced::Moved(way.emu.name.clone())));
    }
    Ok(())
}

/// When a file in `dir` was last written. None: there is none.
fn newest(dir: &Path) -> Option<SystemTime> {
    let all = std::fs::read_dir(dir).ok()?.flatten();
    let time = |e: std::fs::DirEntry| {
        let m = e.metadata().ok()?;
        if m.is_dir() { newest(&e.path()) } else { m.modified().ok() }
    };
    all.filter_map(time).max()
}

/// The folder the game `rom` saves in, by its `param.sfo`. An update beside it has one of its own, which counts then:
/// None too when they don't agree.
fn save_folder(rom: &Path) -> Option<String> {
    let dir = if rom.is_dir() { rom } else { rom.parent()? };
    let name = dir.file_name()?.to_str()?;
    let sfo = |end: &str| dir.with_file_name(format!("{name}{end}")).join("sce_sys/param.sfo");
    let all: Vec<PathBuf> = ["", "-UPDATE", "-patch", "-mods"].map(sfo).into_iter().filter(|f| f.is_file()).collect();
    let mut ids = all.iter().map(|f| {
        let mut sfo = identify::sfo_file(f);
        // (Where it names none, shadPS4 takes the number in this before the title id.)
        if let Some(id) = sfo.get("CONTENT_ID").and_then(|c| c.get(7..16)).map(str::to_string) {
            sfo.insert("TITLE_ID".into(), id);
        }
        title_id::sfo_save_folder(&sfo)
    });
    let first = ids.next()??;
    ids.all(|id| id.as_ref() == Some(&first)).then_some(first)
}

#[cfg(test)]
mod tests;
