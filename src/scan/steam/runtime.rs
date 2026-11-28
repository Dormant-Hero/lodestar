//! Valve's Steam Linux Runtimes, and which one a native Steam app runs in.
//!
//! Steam starts a native app inside the runtime its appinfo maps it to (`config/app_mappings`,
//! per branch) unless the user picked another one (`CompatToolMapping`). Outside Steam the same
//! container starts with the runtime's `run` script; Steam Linux Runtime 1.0 (scout) has no
//! `run` and runs a program with `steam-runtime/run.sh` instead. Each runtime's folder comes
//! from its own app manifest, in any library of the same Steam root.

use super::appinfo::AppMapping;
use super::tools::find_manifest;
use std::path::{Path, PathBuf};

/// How a runtime runs a program outside Steam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `<dir>/run -- <program> …` (pressure-vessel container).
    Container,
    /// `<dir>/steam-runtime/run.sh <program> …` (libraries only, no container).
    Scout,
}

/// One of Valve's runtimes (names and aliases from app 891390's `compat_tools`).
#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub appid: u32,
    pub form: Form,
    /// Its name in Steam's library.
    pub label: &'static str,
}

/// Steam Linux Runtime 1.0.
const SCOUT: u32 = 1_070_560;

const TOOLS: &[Tool] = &[
    Tool {
        name: "steamlinuxruntime",
        aliases: &["native", "scout", "steamlinuxruntime_scout"],
        appid: SCOUT,
        form: Form::Scout,
        label: "Steam Linux Runtime 1.0",
    },
    Tool {
        name: "steamlinuxruntime_soldier",
        aliases: &[],
        appid: 1_391_110,
        form: Form::Container,
        label: "Steam Linux Runtime 2.0",
    },
    Tool {
        name: "steamlinuxruntime_sniper",
        aliases: &["sniper"],
        appid: 1_628_350,
        form: Form::Container,
        label: "Steam Linux Runtime 3.0",
    },
    Tool {
        name: "steamlinuxruntime_4",
        aliases: &["steamrt4", "steamrt4-any"],
        appid: 4_183_110,
        form: Form::Container,
        label: "Steam Linux Runtime 4.0",
    },
];

/// The runtime a tool name stands for (any case; its aliases too). None: not one of Valve's
/// runtimes (a Proton, or one Lodestar doesn't know).
pub fn tool_named(name: &str) -> Option<&'static Tool> {
    let n = name.trim();
    TOOLS.iter().find(|t| t.name.eq_ignore_ascii_case(n) || t.aliases.iter().any(|a| a.eq_ignore_ascii_case(n)))
}

/// How a Steam app is started outside Steam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteamRun {
    /// In the runtime's container: `<run> -- <script> …`.
    Container { run: PathBuf, label: &'static str },
    /// With scout's libraries: `<run_sh> <script> …`.
    Scout { run_sh: PathBuf },
    /// No runtime it can run in, and why.
    Unusable(NoRuntime),
    /// Steam is set to run the app's Windows version (with Proton): not started outside Steam.
    WindowsBuild,
}

/// Why no runtime was found for an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRuntime {
    /// The runtime it needs isn't installed (or isn't complete).
    Missing(&'static Tool),
    /// It is mapped to a tool name Lodestar doesn't know.
    Unknown(String),
}

impl NoRuntime {
    /// For the log.
    pub fn describe(&self) -> String {
        match self {
            NoRuntime::Missing(t) => format!("needs {} (app {}), which isn't installed", t.label, t.appid),
            NoRuntime::Unknown(name) => format!("needs the Steam runtime {name:?}, which Lodestar doesn't know"),
        }
    }
}

fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// How `tool` runs things, when it is installed in a library of `root` and complete.
pub fn usable(root: &Path, tool: &'static Tool) -> Option<SteamRun> {
    let dir = find_manifest(root, tool.appid)?.install_path()?;
    match tool.form {
        Form::Container => {
            let run = dir.join("run");
            executable(&run).then_some(SteamRun::Container { run, label: tool.label })
        }
        Form::Scout => {
            let run_sh = dir.join("steam-runtime/run.sh");
            executable(&run_sh).then_some(SteamRun::Scout { run_sh })
        }
    }
}

/// The tool name appinfo maps a Linux app's `branch` to: that branch's entry, else the default
/// one. None: no Linux mapping at all.
pub fn mapped_tool<'a>(mappings: &'a [AppMapping], branch: &str) -> Option<&'a str> {
    let linux = |m: &&AppMapping| m.platform.is_empty() || m.platform.eq_ignore_ascii_case("linux");
    let is_default = |b: &str| b.is_empty() || b.eq_ignore_ascii_case("default");
    let on = |want: &dyn Fn(&str) -> bool| mappings.iter().filter(linux).find(|m| want(&m.branch));
    let branch = branch.trim();
    let hit = if is_default(branch) { None } else { on(&|b: &str| b.eq_ignore_ascii_case(branch)) };
    hit.or_else(|| on(&is_default)).map(|m| m.tool.as_str())
}

/// What the runtime choice is made from.
#[derive(Clone, Copy, Debug)]
pub struct Want<'a> {
    /// The branch installed ("" = default).
    pub branch: &'a str,
    /// The app's appinfo mappings (empty when appinfo couldn't be read).
    pub mappings: &'a [AppMapping],
    /// The user's compat tool for this app (`CompatToolMapping[appid]`, never key 0).
    pub user: Option<&'a str>,
    /// When appinfo has no mapping.
    pub default_tool: &'static str,
}

/// The runtime a native Steam app runs in, as Steam picks it: the user's choice when it is one
/// of Valve's runtimes, else appinfo's mapping for the installed branch, else `default_tool`.
/// When that one isn't installed, scout (it needs no container) when it is.
pub fn resolve(root: &Path, want: &Want) -> Result<SteamRun, NoRuntime> {
    let tool = match want.user.and_then(tool_named) {
        Some(t) => t,
        None => {
            let name = mapped_tool(want.mappings, want.branch).unwrap_or(want.default_tool);
            tool_named(name).ok_or_else(|| NoRuntime::Unknown(name.to_string()))?
        }
    };
    if let Some(run) = usable(root, tool) {
        return Ok(run);
    }
    let scout = TOOLS.iter().find(|t| t.appid == SCOUT).and_then(|t| usable(root, t));
    scout.ok_or(NoRuntime::Missing(tool))
}

#[cfg(test)]
pub(crate) mod tests;
