//! A save that is here in a file of another name than in the backup that is restored. The emulator uses one of the two
//! only, and that may be the one the restore leaves as it is.

use super::{By, Saves, dolphin};
use crate::saves::aim::Left;
use crate::saves::archive::{self, Index, Reader, RootRec};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a restore does about them, and what the player is told before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Twins {
    /// Files here that hold a save of the backup under another name. They go away with the restore.
    pub away: Vec<PathBuf>,
    /// Said before it.
    pub said: Vec<String>,
    /// … and after it: the emulator may go on using another file than the one restored.
    pub unsure: Vec<String>,
}

/// Those of the backup `backup`, whose list is `idx` and whose folders are `roots` now, without what is `left` as it is.
/// What is in `skip`, the player's choice, stays, and that is said. (Another PC's saves never get here: such games' aren't
/// shared, [`No::NotYet`](crate::saves::received::No::NotYet).)
pub fn of(saves: &Saves, backup: &Path, idx: &Index, roots: &[RootRec], left: &[Left], skip: &[PathBuf]) -> Twins {
    let mut out = Twins::default();
    if saves.told.iter().all(|t| matches!(t.by, By::Name(_))) {
        return out;
    }
    let to = |f: &archive::FileRec| {
        let rel = archive::plain_rel(&f.rel)?;
        let stays = |l: &Left| l.root == f.root && l.files.as_ref().is_none_or(|v| v.contains(&rel));
        (!left.iter().any(stays)).then_some(Path::new(&roots.get(f.root)?.path).join(rel))
    };
    let files: Vec<_> = idx.files.iter().filter_map(|f| Some((to(f)?, f))).collect();
    let comes = |p: &PathBuf| files.iter().any(|(to, _)| to == p);
    let mut zip = None;
    for told in &saves.told {
        let its = files.iter().filter(|(to, _)| to.parent() == Some(&told.dir));
        let mut here = told.find().unwrap_or_default();
        here.retain(|p| !comes(p));
        if here.is_empty() {
            continue;
        }
        match &told.by {
            By::Name(_) => {}
            By::Code(code) => {
                if zip.is_none() {
                    zip = Reader::open(backup).ok();
                }
                let Some(zip) = &mut zip else { return out };
                let then: BTreeSet<_> = its
                    .filter(|(to, _)| to.extension().is_some_and(|e| e == "gci"))
                    .filter_map(|(_, f)| dolphin::save_of(&zip.head(f, dolphin::HEAD).ok()?, code))
                    .collect();
                here.retain(|p| dolphin::save_in(p, code).is_some_and(|s| then.contains(&s)));
                for p in here {
                    if skip.iter().any(|s| p.starts_with(s)) {
                        out.unsure.push(format!(
                            "“{}” holds a save of this backup too, and stays because you left it out. Dolphin uses only \
                             one file for a save, and that may be this one.",
                            name(&p)
                        ));
                    } else if !out.away.contains(&p) {
                        out.away.push(p);
                    }
                }
            }
            By::Cards(slot, _) => {
                let time = |p: &Path| p.symlink_metadata().and_then(|m| m.modified()).ok();
                let ending = format!("_{slot}.mcd");
                // (The one used last, of several.)
                let its = its.filter(|(to, _)| to.to_string_lossy().ends_with(&ending));
                let Some((to, _)) = its.max_by_key(|(_, f)| (f.mtime, f.mtime_nsec)) else { continue };
                here.retain(|p| time(p) > time(to) || !skip.iter().any(|s| p.starts_with(s)));
                let Some(now) = here.iter().max_by_key(|p| time(p)) else { continue };
                // (Whichever is newer: a restored card has the time it had in the backup.)
                let line = format!(
                    "{} names a memory card after the game's title in its own list. The one in this backup is “{}”, and \
                     there is also “{}” here. If that is the game's title now, {0} goes on using it, and the restored \
                     saves don't show up. To use them then, close {0}, move “{2}” to another folder and give the \
                     restored card its name.",
                    told.core,
                    name(to),
                    name(now)
                );
                if !out.unsure.contains(&line) {
                    out.unsure.push(line);
                }
            }
        }
    }
    if !out.away.is_empty() {
        let names: Vec<String> = out.away.iter().map(|p| format!("“{}”", name(p))).collect();
        out.said.push(format!(
            "A save in this backup has another file name here: {}. Dolphin uses only one file for a save, so the one here \
             is put away. The copy Lodestar makes first has it.",
            names.join(", ")
        ));
    }
    out.said.extend(out.unsure.iter().cloned());
    out
}

/// The file's name, to be shown. (The backup may be anyone's.)
fn name(p: &Path) -> String {
    let name = p.file_name().unwrap_or_default().to_string_lossy();
    name.chars().filter(|c| !c.is_control()).take(80).collect()
}
