//! What a file is by its name alone: settings, a log, a save.

/// Endings of settings files.
pub const SETTINGS_ENDINGS: &[&str] = &["ini", "cfg", "conf", "config", "settings", "reg", "inf", "properties", "bnd"];
/// Parts of a settings file's name.
pub const SETTINGS_NAMES: &[&str] = &[
    "setting",
    "config",
    "option",
    "preference",
    "prefs",
    "keybind",
    "key_bind",
    "binding",
    "keymap",
    "controls",
    "input",
    "graphics",
    "gfx",
    "audio",
    "video",
    "display",
    "resolution",
    "language",
];

/// A file's name and ending, in lower case.
pub fn split(name: &str) -> (String, String) {
    let n = name.to_lowercase();
    match n.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => (stem.into(), end.into()),
        _ => (n, String::new()),
    }
}

/// A file's name (without its ending, in lower case) says it is a save.
pub fn save_stem(stem: &str) -> bool {
    // (`saver`: a screen saver.)
    let save = stem.match_indices("save").any(|(i, _)| !stem[i + 4..].starts_with('r'));
    let slot = stem
        .strip_prefix("slot")
        .is_some_and(|r| r.strip_prefix([' ', '_', '-']).unwrap_or(r).starts_with(|c: char| c.is_ascii_digit()));
    save || stem.contains("checkpoint") || slot
}
