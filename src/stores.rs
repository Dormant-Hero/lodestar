//! The stores' own apps on this computer: the one list every place in Lodestar that offers them
//! reads (which are here, where from, how to open one).
//!
//! * Linux apps (Steam, Heroic, Epic's launcher, itch) are found the way their games' links are
//!   opened (`app_locate`).
//! * Windows apps (Battle.net, EA app, Ubisoft Connect, Rockstar …) live in a Windows folder (a
//!   Wine prefix) that Lodestar, Lutris, Bottles, Faugus, Heroic or the player made
//!   (`scan::winprefix`). One store can be there more than once, each in a folder of its own.
//!
//! A store app isn't a game: it never goes in the library or the play history, and one the player
//! opened is never closed by Lodestar (`client_launch`, kind `open`).
//!
//! [`watch`] notices games installed or removed in a Windows store app.

pub mod download;
pub mod installer;
pub mod set_up;
pub mod watch;

use crate::client_launch::procs::{Proc, main_procs};
use crate::client_launch::{Args, Kind, client_name};
use crate::model::{LaunchSpec, ScannedGame, Source};
use crate::scan::wine_launchers::{self, Loading};
use crate::scan::winprefix::{self, Prefix};
use crate::scan::{ScanContext, ScanReport};
use std::path::{Path, PathBuf};

/// One store app on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreApp {
    /// The store: whose games it installs (Heroic: `Source::Heroic`).
    pub store: Source,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A Linux app: its command.
    Linux { program: String, args: Vec<String> },
    /// A Windows app: its program (a Unix path) in its Windows folder.
    Windows { prefix: Prefix, exe: PathBuf },
}

/// The store apps on this computer: Linux ones first, then the Windows ones in the order their
/// folders are found, those of one store together. Reads files: not on the UI thread.
pub fn apps(ctx: &ScanContext) -> Vec<StoreApp> {
    let mut v = linux_apps(ctx);
    v.extend(windows_apps(ctx));
    together(v)
}

/// The apps of a store that is here more than once follow its first one: the one Lodestar set up
/// before all others.
fn together(mut v: Vec<StoreApp>) -> Vec<StoreApp> {
    let mut order: Vec<Source> = vec![];
    for a in &v {
        if !order.contains(&a.store) {
            order.push(a.store);
        }
    }
    v.sort_by_cached_key(|a| (order.iter().position(|s| *s == a.store), !a.is_ours()));
    v
}

fn linux_apps(ctx: &ScanContext) -> Vec<StoreApp> {
    use crate::app_locate::{HEROIC, ITCH, command};
    use crate::launch::{Host, SteamCmd};
    let steam = match Host::detect().steam {
        SteamCmd::Native => Some(("steam".to_string(), vec![])),
        SteamCmd::Flatpak => Some(("flatpak".to_string(), vec!["run".into(), "com.valvesoftware.Steam".into()])),
        SteamCmd::XdgOpen => None,
    };
    [
        (Source::Steam, steam),
        (Source::Heroic, command(&HEROIC, &ctx.home)),
        (Source::Epic, crate::scan::epic_launcher::open_command(ctx)),
        (Source::Itch, command(&ITCH, &ctx.home)),
    ]
    .into_iter()
    .filter_map(|(store, c)| c.map(|(program, args)| StoreApp { store, place: Place::Linux { program, args } }))
    .collect()
}

/// The Windows store apps, each with what runs its folder.
pub fn windows_apps(ctx: &ScanContext) -> Vec<StoreApp> {
    let mut found: Vec<(Prefix, Vec<(Source, PathBuf)>)> = winprefix::find_prefixes(ctx)
        .into_iter()
        .map(|p| {
            let apps = wine_launchers::launchers_in(&p.path);
            (p, apps)
        })
        .filter(|(_, apps)| !apps.is_empty())
        .inspect(|(p, _)| set_up::found_in(&winprefix::compat_root(&p.path)))
        .collect();
    let mut prefixes: Vec<Prefix> = found.iter().map(|(p, _)| p.clone()).collect();
    winprefix::resolve_runners(ctx, &mut prefixes);
    prefixes
        .into_iter()
        .zip(found.iter_mut())
        .flat_map(|(prefix, (_, apps))| {
            std::mem::take(apps)
                .into_iter()
                .map(move |(store, exe)| StoreApp { store, place: Place::Windows { prefix: prefix.clone(), exe } })
        })
        .collect()
}

/// The name of a store's app.
fn name(store: Source) -> &'static str {
    match store {
        Source::Epic => "Epic Games Launcher",
        Source::Itch => "itch",
        Source::Rockstar => "Rockstar Games Launcher",
        Source::Riot => "Riot Client",
        s => s.display(),
    }
}

/// … in a sentence: "the EA app", "Battle.net".
pub fn said(store: Source) -> &'static str {
    match store {
        Source::Ea => "the EA app",
        Source::Epic => "the Epic Games Launcher",
        Source::Rockstar => "the Rockstar Games Launcher",
        Source::Riot => "the Riot Client",
        _ => name(store),
    }
}

/// … at its start: "The EA app", "Battle.net".
pub fn said_first(store: Source) -> &'static str {
    match store {
        Source::Ea => "The EA app",
        Source::Epic => "The Epic Games Launcher",
        Source::Rockstar => "The Rockstar Games Launcher",
        Source::Riot => "The Riot Client",
        _ => name(store),
    }
}

impl StoreApp {
    pub fn name(&self) -> &'static str {
        name(self.store)
    }

    /// Its name in a sentence: "the EA app", "Battle.net".
    pub fn said(&self) -> &'static str {
        said(self.store)
    }

    /// … at the start of a sentence: "The EA app", "Battle.net".
    pub fn said_first(&self) -> &'static str {
        said_first(self.store)
    }

    /// Lodestar set it up. Reads its note: not on the UI thread.
    pub fn is_ours(&self) -> bool {
        match &self.place {
            Place::Windows { prefix, .. } => set_up::Record::of(&winprefix::compat_root(&prefix.path)).is_some(),
            Place::Linux { .. } => false,
        }
    }

    /// Where a Windows app is and who made its folder: "From Lutris, in ~/Games/battlenet".
    pub fn where_from(&self, home: &Path) -> Option<String> {
        let Place::Windows { prefix, .. } = &self.place else { return None };
        let at = winprefix::tilde(&winprefix::compat_root(&prefix.path), home);
        Some(match maker(&prefix.origin) {
            Some("Lodestar") => format!("Set up by Lodestar, in {at}"),
            Some(m) => format!("From {m}, in {at}"),
            None => format!("In {at}"),
        })
    }

    /// What opens it. A Windows app goes through Lodestar's helper, which brings up the one that
    /// runs already.
    pub fn open_spec(&self) -> LaunchSpec {
        match &self.place {
            Place::Linux { program, args } => {
                LaunchSpec::Command { program: program.clone(), args: args.clone(), cwd: None, env: vec![] }
            }
            Place::Windows { prefix, exe } => open_args(self.store, prefix, exe).spec(),
        }
    }

    /// Runs right now (a Windows app; `procs`: every process).
    pub fn runs(&self, procs: &[Proc]) -> bool {
        let Place::Windows { prefix, exe } = &self.place else { return false };
        !main_procs(procs, &prefix.path, &open_args(self.store, prefix, exe).mains()).is_empty()
    }
}

/// What tells the apps of one store apart when it is here more than once: who made each one's
/// folder ("from Lutris"), or the folder's name where that says too little. None for a store that
/// is here once, and for the only one that Lodestar set up.
pub fn told_apart(apps: &[StoreApp], home: &Path) -> Vec<Option<String>> {
    fn of(a: &StoreApp) -> Option<(Option<&str>, PathBuf)> {
        match &a.place {
            Place::Linux { .. } => None,
            Place::Windows { prefix, .. } => Some((maker(&prefix.origin), winprefix::compat_root(&prefix.path))),
        }
    }
    let folder = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ours: Vec<Source> = apps.iter().filter(|a| a.is_ours()).map(|a| a.store).collect();
    apps.iter()
        .enumerate()
        .map(|(i, a)| {
            let (by, at) = of(a)?;
            if a.is_ours() && ours.iter().filter(|s| **s == a.store).count() == 1 {
                return None;
            }
            let others: Vec<_> = apps
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != i && o.store == a.store)
                .filter_map(|(_, o)| of(o))
                .collect();
            if others.is_empty() {
                None
            } else if let Some(by) = by.filter(|_| others.iter().all(|(o, _)| *o != by)) {
                Some(format!("from {by}"))
            } else if others.iter().all(|(_, o)| folder(o) != folder(&at)) {
                Some(folder(&at))
            } else {
                Some(winprefix::tilde(&at, home))
            }
        })
        .collect()
}

/// The helper's arguments that open the store app `exe` in `prefix`.
pub fn open_args(store: Source, prefix: &Prefix, exe: &Path) -> Args {
    // EA's own shortcut starts the launcher beside the app.
    let exe = if store == Source::Ea && exe.ends_with("EADesktop.exe") {
        wine_launchers::ea::link_handler(exe, true)
    } else {
        exe.to_path_buf()
    };
    let mut a = Args::new(Kind::Open, &prefix.path, &exe, &prefix.runner);
    a.client = client_name(store).unwrap_or("").into();
    a
}

/// The launcher that made a Windows folder, from its origin ("Lutris: battlenet"). None for a
/// folder found by its place alone ("~/Games/x").
pub fn maker(origin: &str) -> Option<&str> {
    if origin.starts_with("Steam shortcut") {
        return Some("Steam");
    }
    origin.split_once(": ").map(|(m, _)| m)
}

/// A game its store app still loads isn't installed yet: it is listed as not installed until it is
/// there ([`watch`] sees that). One the library has as installed stays as it is, unless the store
/// itself says that it isn't.
///
/// An entry that was loading goes when the store's own files don't name its game any more. Where they
/// can't be asked, or its drive isn't there, it stays as it is.
pub fn settle_loading(db: &crate::db::Db, report: &mut ScanReport) -> anyhow::Result<()> {
    let rows = db.downloads()?;
    let was_loading = |g: &ScannedGame| rows.iter().any(|r| (r.source, &r.source_id) == (g.source, &g.source_id));
    let mut not_there: Vec<Source> = vec![];
    report.games.retain_mut(|g| {
        let loads = match g.loading {
            Loading::No => return true,
            Loading::Maybe => !db.has_installed(g.source, &g.source_id),
            Loading::Closed => was_loading(g),
            Loading::Yes => true,
            Loading::Left if was_loading(g) => true,
            Loading::Left => {
                not_there.push(g.source);
                return false;
            }
        };
        g.loading = if loads { Loading::Yes } else { Loading::No };
        g.installed = !loads;
        if loads {
            log::info!("{} is still loading in its store app", g.name);
            not_there.push(g.source);
        }
        true
    });
    for s in not_there {
        if let Some((_, r)) = report.per_source.iter_mut().find(|(x, _)| *x == s) {
            r.found = r.found.saturating_sub(1);
        }
    }
    for row in rows.iter().filter(|r| report.ok_sources.contains(&r.source)) {
        if report.games.iter().any(|g| (g.source, &g.source_id) == (row.source, &row.source_id)) {
            continue;
        }
        if gave_up(row, report) {
            log::info!("{} is no longer loading in its store app", row.name);
            db.end_download(row.id)?;
        } else {
            report.left_alone.push((row.source, row.source_id.clone()));
        }
    }
    Ok(())
}

/// The store's files, all there to be read, don't name the game of `row` any more.
fn gave_up(row: &crate::db::DownloadRow, report: &ScanReport) -> bool {
    let Some(folder) = &row.folder else { return true };
    if winprefix::is_gone(folder) {
        return true;
    }
    let unread = report.part_errors.iter().any(|e| e.folder.as_ref() == Some(folder));
    let has_app = || wine_launchers::launchers_in(folder).iter().any(|(s, _)| *s == row.source);
    let drive = row.install_dir.as_deref().and_then(Path::parent).is_none_or(Path::is_dir);
    !unread && drive && has_app()
}

/// `--store-apps`: the list as text.
pub fn report(ctx: &ScanContext, procs: &[Proc]) -> String {
    let mut out = String::new();
    for a in apps(ctx) {
        out.push_str(a.name());
        if let Some(w) = a.where_from(&ctx.home) {
            out.push_str(&format!(": {w}"));
        }
        if a.runs(procs) {
            out.push_str(" (open)");
        }
        out.push('\n');
        if let LaunchSpec::Command { program, args, .. } = a.open_spec() {
            let words: Vec<String> =
                std::iter::once(&program).chain(&args).map(|w| crate::launch::shell_quote(w)).collect();
            out.push_str(&format!("  opens with: {}\n", words.join(" ")));
        }
    }
    if out.is_empty() { "No store apps found.\n".into() } else { out }
}

#[cfg(test)]
mod tests;
