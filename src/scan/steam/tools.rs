//! Steam's own installs that Lodestar runs things with: finding an app's manifest in a root's
//! libraries, and a compat tool's folder by its name.

use super::{SteamRoot, parse_manifest};
use crate::scan::vdf;
use std::path::{Path, PathBuf};

/// Libraries of a root (root first) that contain `appmanifest_<appid>.acf`.
pub(crate) fn find_manifest(root: &Path, appid: u32) -> Option<super::Manifest> {
    super::library_folders(root).into_iter().find_map(|lib| {
        let text = crate::scan::util::read_text(lib.join(format!("steamapps/appmanifest_{appid}.acf"))).ok()?;
        parse_manifest(&text, &lib).ok().filter(|m| m.installed())
    })
}

/// Map a compat tool internal name to its directory.
pub(crate) fn compat_tool_dir(roots: &[SteamRoot], name: &str) -> Option<PathBuf> {
    // Custom tools: compatibilitytools.d/<dir>/compatibilitytool.vdf declares internal names.
    let mut dirs: Vec<PathBuf> = roots.iter().map(|r| r.path.join("compatibilitytools.d")).collect();
    dirs.push("/usr/share/steam/compatibilitytools.d".into());
    dirs.push("/usr/local/share/steam/compatibilitytools.d".into());
    for d in &dirs {
        let Ok(rd) = std::fs::read_dir(d) else {
            continue;
        };
        for ent in rd.flatten() {
            let p = ent.path();
            let manifest = if p.is_dir() { p.join("compatibilitytool.vdf") } else { p.clone() };
            let Ok(text) = crate::scan::util::read_text(&manifest) else {
                continue;
            };
            let Ok(v) = vdf::parse(&text) else { continue };
            let Some(tools) = v.path(&["compatibilitytools", "compat_tools"]) else {
                continue;
            };
            for (internal, t) in tools.entries() {
                let display = t.get_str("display_name").unwrap_or("");
                if internal != name && display != name {
                    continue;
                }
                let base = manifest.parent().unwrap_or(d);
                let dir = match t.get_str("install_path").map(str::trim) {
                    None | Some("" | ".") => base.to_path_buf(),
                    Some(ip) => base.join(ip),
                };
                if dir.join("proton").is_file() {
                    return Some(dir);
                }
            }
        }
    }
    // Valve's Proton builds live in steamapps/common.
    let common_name = valve_proton_dir(name)?;
    roots
        .iter()
        .flat_map(|r| super::library_folders(&r.path))
        .map(|lib| lib.join("steamapps/common").join(&common_name))
        .find(|d| d.join("proton").is_file())
}

/// "proton_experimental" -> "Proton - Experimental", "proton_9" -> "Proton 9.0",
/// "proton_63" -> "Proton 6.3", "proton_513" -> "Proton 5.13", "proton_hotfix" -> "Proton Hotfix".
fn valve_proton_dir(name: &str) -> Option<String> {
    let rest = name.strip_prefix("proton_")?;
    Some(match rest {
        "experimental" => "Proton - Experimental".into(),
        "hotfix" => "Proton Hotfix".into(),
        "next" => "Proton Next".into(),
        r if r.bytes().all(|b| b.is_ascii_digit()) && !r.is_empty() => {
            if r.len() == 1 || (r.len() == 2 && r.starts_with('1')) {
                format!("Proton {r}.0")
            } else {
                let (maj, min) = r.split_at(1);
                format!("Proton {maj}.{min}")
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valve_proton_names() {
        assert_eq!(valve_proton_dir("proton_experimental").as_deref(), Some("Proton - Experimental"));
        assert_eq!(valve_proton_dir("proton_9").as_deref(), Some("Proton 9.0"));
        assert_eq!(valve_proton_dir("proton_10").as_deref(), Some("Proton 10.0"));
        assert_eq!(valve_proton_dir("proton_63").as_deref(), Some("Proton 6.3"));
        assert_eq!(valve_proton_dir("proton_513").as_deref(), Some("Proton 5.13"));
        assert_eq!(valve_proton_dir("GE-Proton9-1"), None);
    }
}
