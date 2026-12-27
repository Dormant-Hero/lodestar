//! The saves of a Windows game the itch app has run so far, for starting it with Proton: what there is of them,
//! and copying them into the prefix it gets there. By a backup and a restore like any other, so only files known as
//! saves are copied, each one checked. In itch's prefix, which all its games share, nothing is changed.

use super::*;
use crate::model::LaunchSpec;
use crate::saves::find::{InRegistry, PrefixNow};

/// What the itch app's prefix has of a game's saves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItchSaves {
    pub files: usize,
    pub bytes: u64,
    /// The game keeps saves in its own folder: they stay its saves however it starts.
    pub beside: bool,
    /// It has saves in another place, where the new prefix may not reach.
    pub elsewhere: bool,
    /// How much of its progress is in the registry, which is never copied.
    pub registry: Option<InRegistry>,
    /// There are saves of it in its own prefix already.
    pub already: bool,
    /// A copy into its own prefix was cut off and isn't settled, or saves can't be looked at now: what is there
    /// says nothing.
    pub unsettled: bool,
}

/// What `f` comes to; None when it panicked. (The game's start waits for an answer.)
pub(super) fn caught<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

/// A game as the itch app runs it, and as Lodestar does.
#[derive(Clone, Debug)]
pub struct Ways {
    /// `[app, own]`
    pub games: Box<[GameInfo; 2]>,
}

/// Where the backup made for the copy stays, in Lodestar's data folder: also with save backups off, or their
/// folder away.
const KEPT_IN: &str = "itch-saves";

/// How long the files of a closing Wine may stay open after the prefix is made.
const SETTLES: std::time::Duration = std::time::Duration::from_secs(20);

pub(super) fn look(ways: &Ways, env: &Env, m: Option<&Manifest>) -> ItchSaves {
    let [app, own] = &*ways.games;
    let l = find::locate(app, env, m);
    let prefix = find::itch_prefix(app, env);
    // (Wine makes a prefix's Documents a link to the home folder's; Proton doesn't.)
    let documents = crate::emulation::detect::xdg_user_dir(&env.home, "xdg-documents");
    let linked = |root: &Path| {
        documents.as_ref().is_some_and(|d| root.starts_with(d)) && !app.own.iter().any(|o| root.starts_with(o))
    };
    let real = !l.shipped && !l.only_settings;
    let mut out = ItchSaves { registry: l.registry, already: has_saves(own, env, m), ..Default::default() };
    for (root, files) in l.found.roots.iter().filter(|(_, fs)| real && !fs.is_empty()) {
        if app.install_dir.as_ref().is_some_and(|d| root.starts_with(d)) {
            out.beside = true;
        } else if root.starts_with(&prefix) || linked(root) {
            out.files += files.len();
            out.bytes +=
                files.iter().filter_map(|f| root.join(f).symlink_metadata().ok()).map(|m| m.len()).sum::<u64>();
        } else {
            out.elsewhere = true;
        }
    }
    out
}

/// Whether the prefix Lodestar runs the game in has saves of it.
fn has_saves(own: &GameInfo, env: &Env, m: Option<&Manifest>) -> bool {
    let PrefixNow::At(prefix) = find::prefix_now(own, env) else { return false };
    let l = find::locate(own, env, m);
    // (Settings alone, or what came with the game: a tool of the game's may have made them.)
    if l.shipped || l.only_settings {
        return false;
    }
    l.found.roots.iter().any(|(root, files)| !files.is_empty() && root.starts_with(&prefix))
}

/// Copies them. `launch`: how the game is started, for making its prefix; `make`: makes it. How many files were
/// copied, or why none.
pub(super) fn copy(
    ctx: &Ctx,
    ways: &Ways,
    launch: &LaunchSpec,
    make: &dyn Fn(&LaunchSpec) -> Result<(), String>,
    m: Option<&Manifest>,
    running: &Mutex<HashSet<GameId>>,
) -> Result<usize, String> {
    let ctx = &Ctx { folder: ctx.paths.data_dir.join(KEPT_IN), chosen: false, ..ctx.clone() };
    // What it saves in its own folder stays as it is: it is there for both.
    let mut ways = ways.clone();
    ways.games.iter_mut().for_each(|g| g.off.extend(g.install_dir.clone()));
    let [app, own] = &*ways.games;
    let env = ctx.env();
    let l = find::locate(app, &env, m);
    let roots: Vec<PathBuf> = l.found.roots.keys().cloned().collect();
    let idle = |w: &Watch| match process_in(Path::new("/proc"), w) {
        Some(name) => Err(format!("something that may write them is running ({name}). Close it and try again")),
        None if !running.lock().is_empty() => Err("another game is running. Close it and try again".to_string()),
        None => Ok(()),
    };
    // (Also while another game runs in itch's prefix: it can't be told that it leaves these alone.)
    idle(&Watch::of(&roots, app.install_dir.iter().cloned().collect(), None, &env.home))?;
    let (mut made, mut seen, mut unread) = Default::default();
    let backed = &CloudSource::ALL;
    let folder = &ctx.folder;
    match back_up_into(app, &env, m, folder, Kind::Manual, now(), backed, &mut made, &mut seen, &mut unread) {
        Outcome::Made(_) | Outcome::Same => {}
        Outcome::Failed(why) | Outcome::Changing(why) => return Err(why),
        _ => return Err("none were found there".into()),
    }
    if !unread.is_empty() {
        return Err("one of their folders can't be read".into());
    }
    let newest = store::list_game(folder, &app.game, &app.split).into_iter().find(|b| b.kind != Kind::BeforeRestore);
    let backup = made.pop().or(newest.map(|b| b.path)).ok_or("their backup isn't there")?;

    if !matches!(find::prefix_now(own, &env), PrefixNow::At(_)) {
        make(launch)?;
    }
    // (What it looked through before that prefix was there doesn't count any more.)
    let env = ctx.env();
    let PrefixNow::At(prefix) = find::prefix_now(own, &env) else {
        return Err("the game's own Windows folder couldn't be made".into());
    };
    if has_saves(own, &env, m) {
        return Err("its own Windows folder has saves already".into());
    }
    let index = archive::read_index(&backup).map_err(|e| e.to_string())?;
    // All of it or nothing: no folder that a restore would ask about or leave alone.
    let aim = crate::saves::aim::aim(own, &env, m, &index);
    let to = aim.roots.map_err(|e| e.to_string())?;
    if !aim.left.is_empty() || !aim.offers.is_empty() || !to.iter().all(|r| Path::new(&r.path).starts_with(&prefix)) {
        return Err("Lodestar can't tell for certain where they go".into());
    }
    let till = std::time::Instant::now() + SETTLES;
    let watch = Watch::of(&[], vec![prefix], None, &env.home);
    while process_in(Path::new("/proc"), &watch).is_some() && std::time::Instant::now() < till {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    put_back(ctx, &mut own.clone(), &backup, &[], &env, m, running).result.map(|r| r.written)
}

#[cfg(test)]
mod tests;
