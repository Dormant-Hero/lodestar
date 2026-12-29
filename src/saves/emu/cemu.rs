//! Where Cemu keeps its games' saves (its `Cafe/OS/libs/nn_save/nn_save.cpp`, `Cafe/IOSU/legacy/iosu_acp.cpp`,
//! `Cafe/Account/Account.cpp` and `config/ActiveSettings.cpp`, read December 2026): in its copy of the console's
//! storage, in `usr/save/<first half of the title id>/<second half>/user`, a folder for each account and `common`. What
//! is in `meta` beside `user` isn't the game's: Cemu makes the title's name and picture again when the game starts, and
//! keeps a list of the accounts' times there.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real, users::EVERYONES, whole};
use crate::emulation::roots;
use crate::scan::emulation::identify::title_id;
use std::path::PathBuf;

const NAME: &str = "Cemu";

pub const SAVER: Saver = Saver { id: "cemu", name: NAME, program: "cemu", place };

/// Said before a restore.
pub const OLD_ACCOUNT: &str = "Cemu also has saves of this game from an account that was deleted. Cemu doesn't read those, so \
                           they aren't backed up.";

/// The account Cemu makes when there is none.
const FIRST: &str = "80000001";

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(moves_saves)?;
    named::in_the_usual_folders(way, NAME, NAME)?;
    let home = &way.reg.home;
    let user = roots::user_dir(way.emu, home).ok_or_else(|| named::unknown(way))?;
    let config = match user.how {
        roots::Where::Portable => user.path,
        _ => roots::saves::config_folder(way.emu, home, NAME),
    };
    way.settings_text(&config.join("settings.xml"))?;
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let title = title_id::wiiu(&way.e.rom).ok_or_else(no_number)?;
    let saves = named::there(way, roots::saves::cemu_mlc(way.emu, home))?.join("usr/save");
    let dir = real(&saves.join(format!("{:08x}", title >> 32)));
    let id = format!("{:08x}", title & 0xFFFF_FFFF);
    let set_of = |id: &str, names: &str| SaveSet::new(dir.clone(), names, id, NAME).ok_or_else(no_number);
    let set = |names: &str| set_of(&id, names);
    // (Only the names of these folders: the files in them hold logins.)
    let mut accounts = named::folders(way, &saves.join("system/act"), is_account)?;
    accounts.iter_mut().for_each(|a| a.make_ascii_lowercase());
    accounts.sort();
    accounts.dedup();
    if accounts.is_empty() {
        accounts.push(FIRST.into());
    }
    out.sets.push(set("{id}/user/common")?.of(EVERYONES.into()));
    for a in &accounts {
        out.sets.push(set(&format!("{{id}}/user/{a}"))?.of(format!("account {a}")));
    }
    // Those of an account that is gone: nothing reads them.
    let gone = Unplaced::Profile(way.emu.name.clone());
    out.unused.push((set("{id}/user/*")?, gone.clone()));
    // (The game's start makes empty folders. One that can't be read may have saves.)
    let some = |dir: PathBuf| whole::list(&dir, &[]).map_or(true, |l| !l.files.is_empty());
    // The game's folder in capitals, as on a PC with Windows: Cemu makes one in small letters beside it at the game's
    // next start, and reads only that.
    let capitals = named::folders(way, &dir, |n| n != id && n.eq_ignore_ascii_case(&id))?;
    let moved = Unplaced::Moved(way.emu.name.clone());
    for c in &capitals {
        out.unused.push((set_of(c, "{id}/user/*")?, moved.clone()));
    }
    let its = dir.join(&id).join("user");
    if capitals.iter().any(|c| some(dir.join(c).join("user"))) && !some(its.clone()) {
        return Err(moved);
    }
    let left = named::folders(way, &its, |a| is_account(a) && !accounts.iter().any(|b| a == b))?;
    if !left.iter().any(|a| some(its.join(a))) {
        return Ok(());
    }
    if !accounts.iter().any(|a| some(its.join(a))) && !some(its.join("common")) {
        return Err(gone);
    }
    out.notes.push(OLD_ACCOUNT);
    Ok(())
}

/// `-m`/`--mlc` moves the storage, and `--cos-mounts` puts a folder in the place of any in it. (Cemu takes them in
/// capitals too.)
fn moves_saves(w: &str) -> bool {
    let w = w.to_lowercase();
    ["-m", "--m", "-cos-m", "--cos-m"].iter().any(|o| w.starts_with(o))
}

fn is_account(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit()) && name >= FIRST
}

#[cfg(test)]
mod tests;
