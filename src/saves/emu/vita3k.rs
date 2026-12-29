//! Where Vita3K keeps its games' saves (its `vita3k/io/src/io.cpp`, `vita3k/packages/src/sfo.cpp`,
//! `vita3k/app/src/user.cpp` and `vita3k/config`, read December 2026): in `ux0/user/<user>/savedata/<id>` in its folder
//! of the console's files. The id is in the `param.sfo` of the installed game.

use super::saver::{Saver, Way};
use super::{SaveSet, Saves, Unplaced, named, real};
use crate::emulation::roots;
use crate::scan::emulation::identify::{self, title_id};
use std::path::Path;

const NAME: &str = "Vita3K";

pub const SAVER: Saver = Saver { id: "vita3k", name: NAME, program: "vita3k", place };

fn place(way: &Way, out: &mut Saves) -> Result<(), Unplaced> {
    way.unmoved(|w| w.starts_with("-c") || w.starts_with("--config-location"))?;
    named::in_the_usual_folders(way, "Vita3K/Vita3K", NAME)?;
    let home = &way.reg.home;
    let usual = roots::user_dir(way.emu, home).ok_or_else(|| named::unknown(way))?;
    let files = roots::vita3k_fs(way.emu, home).ok_or_else(|| named::unknown(way))?;
    let config = roots::vita3k_config(way.emu, home).filter(|_| usual.how != roots::Where::Portable);
    if let Some(config) = config {
        // (One it names that can't be told where it is.)
        let text = way.settings_text(&config)?.unwrap_or_default();
        let set = text
            .lines()
            .filter_map(|l| l.strip_prefix("pref-path:"))
            .any(|v| !v.trim().trim_matches(['"', '\'']).is_empty());
        if set && roots::vita3k_pref_path(&config, home).is_none() {
            return Err(named::unknown(way));
        }
    }
    if files != usual.path && !files.is_dir() {
        return Err(Unplaced::Away(way.emu.name.clone()));
    }
    let no_number = || Unplaced::Number(way.emu.name.clone());
    let id = save_folder(way, &files).ok_or_else(no_number)?;
    let dir = real(&files.join("ux0/user"));
    let set = |names: &str| SaveSet::new(dir.clone(), names, &id, NAME).ok_or_else(no_number);
    for user in named::folders(way, &dir, named::is_number)? {
        out.sets.push(set(&format!("{user}/savedata/{{id}}"))?.of(called(&dir.join(&user), &user)).reused());
    }
    out.unused.push((set("[0-9]*/savedata/{id}")?, Unplaced::Profile(way.emu.name.clone())));
    Ok(())
}

/// A user, by the name in its `user.xml` too: Vita3K gives a new user the number of one that was deleted.
fn called(dir: &Path, number: &str) -> String {
    let text = roots::saves::if_there(&dir.join("user.xml")).unwrap_or_default();
    let doc = roxmltree::Document::parse(&text).ok();
    let name = doc.as_ref().and_then(|d| d.root_element().attribute("name")).map(str::trim).filter(|n| !n.is_empty());
    name.map_or_else(|| format!("user {number}"), |n| format!("{n} (user {number})"))
}

/// The folder the game saves in: as its installed copy says, else its folder or archive.
fn save_folder(way: &Way, files: &Path) -> Option<String> {
    static ARCHIVES: named::Once<Option<String>> = named::Once::new();
    let folder = |dir: &Path| {
        let sfo = dir.join("sce_sys/param.sfo");
        sfo.is_file().then(|| title_id::sfo_save_folder(&identify::sfo_file(&sfo)))
    };
    let title = way.number().filter(|t| t.bytes().all(|b| b.is_ascii_alphanumeric()));
    let installed = title.filter(|t| !t.is_empty()).and_then(|t| folder(&files.join("ux0/app").join(t)));
    let rom = &way.e.rom;
    installed
        .or_else(|| folder(rom))
        .unwrap_or_else(|| ARCHIVES.get(rom, |f| title_id::sfo_save_folder(&identify::vita_archive_sfo(f)?))?)
}

#[cfg(test)]
mod tests;
