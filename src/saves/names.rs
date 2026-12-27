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

/// Settings or a log beyond a reasonable doubt: its ending and its name both say so (`keyBind.bnd`,
/// `AppConfig.ini`), never one alone, as some games keep their progress in an `.ini`. Where the list
/// names such a file, its word counts ([`super::manifest::Entry::names_save`]).
pub fn surely_no_save(name: &str) -> bool {
    let (stem, end) = split(name);
    let settings = SETTINGS_ENDINGS.contains(&end.as_str()) && SETTINGS_NAMES.iter().any(|w| stem.contains(w));
    !save_stem(&stem) && (settings || is_log(name))
}

/// It may be settings: its ending or its name says so, and it isn't named as a save. Too much to leave a file
/// out for ([`surely_no_save`]), and enough not to take it for a save.
pub fn maybe_settings(name: &str) -> bool {
    let (stem, end) = split(name);
    !save_stem(&stem) && (SETTINGS_ENDINGS.contains(&end.as_str()) || SETTINGS_NAMES.iter().any(|w| stem.contains(w)))
}

/// A log by its ending, or by the end of its name.
pub fn is_log(name: &str) -> bool {
    let (stem, end) = split(name);
    end == "log" || (end == "txt" && (stem == "log" || ["_log", "-log", " log"].iter().any(|l| stem.ends_with(l))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_need_both_their_ending_and_their_name() {
        for n in
            ["keyBind.bnd", "AppConfig.ini", "Player.log", "Player-prev.log", "output_log.txt", "GameUserSettings.ini"]
        {
            assert!(surely_no_save(n), "{n}");
        }
        for n in [
            "progress.ini",
            "player.cfg",
            "options.dat",
            "SaveSettings.ini",
            "slot1_config.ini",
            "savegame.log",
            "dialog.txt",
            "config",
            "user1.dat",
            ".ini",
        ] {
            assert!(!surely_no_save(n), "{n}");
        }
    }
}
