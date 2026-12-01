//! Which modes a theme has a look for: the desktop window, controller mode, or both. The
//! desktop theme picker offers the themes with a desktop part, the controller theme picker
//! those with a controller part.
//!
//! A theme says whether it has a controller part (`[theme] controller_mode`). The desktop part
//! is worked out from where the theme comes from:
//! * Lodestar's default built-in is Lodestar's own desktop look as well as a controller theme;
//!   the other built-ins are controller layouts, except the desktop-only Lodestar Ambient.
//! * A Playnite import is one of Playnite's two kinds: a desktop theme (no controller part) or
//!   a fullscreen theme (controller only).
//! * Any other theme in the themes folder (made in the theme creator, installed, written by
//!   hand) is for both modes, or for the desktop only when it has no controller part.

use super::{ThemeInfo, builtin};

/// One of the two modes a theme can have a look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Desktop,
    Controller,
}

/// The modes a theme has a look for. Every theme has at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub desktop: bool,
    pub controller: bool,
}

impl Parts {
    pub fn of(info: &ThemeInfo) -> Parts {
        let controller = info.meta.controller_mode;
        let desktop = !controller
            || match &info.dir {
                None => info.key == builtin::SOURCES[0].0,
                Some(_) => info.meta.origin.trim() != "playnite",
            };
        Parts { desktop, controller }
    }

    pub fn has(self, part: Part) -> bool {
        match part {
            Part::Desktop => self.desktop,
            Part::Controller => self.controller,
        }
    }

    /// Whether a picker for `part` lists the theme `key`: when it has that part, or when the
    /// mode uses it now (`in_use`).
    pub fn offered(self, part: Part, key: &str, in_use: &str) -> bool {
        self.has(part) || key == in_use
    }

    /// What the theme covers, in a word or three ("Desktop and controller").
    pub fn label(self) -> &'static str {
        match (self.desktop, self.controller) {
            (true, true) => "Desktop and controller",
            (false, true) => "Controller",
            _ => "Desktop",
        }
    }
}

/// The themes a picker for `part` lists: those with that part, and `in_use` (the theme the
/// mode uses now) even without one. A choice made before the pickers were split stays as it
/// was and stays visible; once something else is picked it is no longer offered.
pub fn offered<'a>(themes: &'a [ThemeInfo], part: Part, in_use: &str) -> Vec<&'a ThemeInfo> {
    themes.iter().filter(|i| Parts::of(i).offered(part, &i.key, in_use)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{TempThemes, ThemeManager, ThemeMeta};
    use std::path::PathBuf;

    fn folder_theme(key: &str, origin: &str, controller_mode: bool) -> ThemeInfo {
        ThemeInfo {
            key: key.into(),
            meta: ThemeMeta { name: key.into(), origin: origin.into(), controller_mode, ..Default::default() },
            dir: Some(PathBuf::from("/themes").join(key)),
            identity: format!("dir.{key}"),
            imported: origin == "playnite",
            identity_note: None,
        }
    }

    fn builtins() -> Vec<ThemeInfo> {
        ThemeManager::new(TempThemes::new().path().to_path_buf()).list().to_vec()
    }

    fn parts_of(list: &[ThemeInfo], key: &str) -> Parts {
        Parts::of(list.iter().find(|i| i.key == key).unwrap_or_else(|| panic!("{key} listed")))
    }

    const BOTH: Parts = Parts { desktop: true, controller: true };
    const DESKTOP: Parts = Parts { desktop: true, controller: false };
    const CONTROLLER: Parts = Parts { desktop: false, controller: true };

    #[test]
    fn built_in_themes_are_controller_layouts_apart_from_lodestar_and_ambient() {
        let list = builtins();
        assert_eq!(parts_of(&list, "Lodestar"), BOTH);
        assert_eq!(parts_of(&list, "Lodestar Ambient"), DESKTOP);
        for key in ["Shelf", "Classic", "Fullscreen", "Top Bar", "Single Row", "Meridian", "Atlas", "Northline"] {
            assert_eq!(parts_of(&list, key), CONTROLLER, "{key}");
        }
        assert_eq!(list.len(), builtin::SOURCES.len(), "every built-in is classified above");
    }

    #[test]
    fn playnite_imports_have_one_part_and_lodestar_themes_both() {
        assert_eq!(Parts::of(&folder_theme("harmony", "playnite", false)), DESKTOP);
        assert_eq!(Parts::of(&folder_theme("aniki-remake", "playnite", true)), CONTROLLER);
        // Made in the theme creator, or a Lodestar theme put in the themes folder.
        assert_eq!(Parts::of(&folder_theme("my-meridian", "lodestar", true)), BOTH);
        assert_eq!(Parts::of(&folder_theme("hand-made", "", true)), BOTH);
        assert_eq!(Parts::of(&folder_theme("desk-only", "lodestar", false)), DESKTOP);
    }

    #[test]
    fn a_themes_parts_are_read_from_its_folder_header() {
        let dir = TempThemes::new();
        let write = |key: &str, header: &str| {
            crate::test_support::write_file(&dir.path().join(key).join("theme.toml"), header);
        };
        write("desk", "[theme]\nname = \"Desk\"\norigin = \"playnite\"\ncontroller_mode = false\n");
        write("full", "[theme]\nname = \"Full\"\norigin = \"playnite\"\n");
        write("mine", "[theme]\nname = \"Mine\"\norigin = \"lodestar\"\n");
        // A theme written for an older Lodestar says `controller`; it is read the same way.
        write("old", "[theme]\nname = \"Old\"\norigin = \"playnite\"\ncontroller = false\n");
        let list = ThemeManager::new(dir.path().to_path_buf()).list().to_vec();
        assert_eq!(parts_of(&list, "desk"), DESKTOP);
        assert_eq!(parts_of(&list, "full"), CONTROLLER);
        assert_eq!(parts_of(&list, "mine"), BOTH);
        assert_eq!(parts_of(&list, "old"), DESKTOP);
    }

    #[test]
    fn labels_say_what_a_theme_covers() {
        assert_eq!(BOTH.label(), "Desktop and controller");
        assert_eq!(DESKTOP.label(), "Desktop");
        assert_eq!(CONTROLLER.label(), "Controller");
    }

    fn keys(list: Vec<&ThemeInfo>) -> Vec<&str> {
        list.into_iter().map(|i| i.key.as_str()).collect()
    }

    fn library() -> Vec<ThemeInfo> {
        let mut list = builtins();
        list.extend([
            folder_theme("harmony", "playnite", false),
            folder_theme("aniki-remake", "playnite", true),
            folder_theme("my-meridian", "lodestar", true),
        ]);
        list
    }

    #[test]
    fn each_picker_lists_the_themes_made_for_its_mode() {
        let list = library();
        assert_eq!(
            keys(offered(&list, Part::Desktop, "Lodestar")),
            ["Lodestar", "Lodestar Ambient", "harmony", "my-meridian"]
        );
        assert_eq!(
            keys(offered(&list, Part::Controller, "Lodestar")),
            [
                "Lodestar",
                "Shelf",
                "Classic",
                "Fullscreen",
                "Top Bar",
                "Single Row",
                "Meridian",
                "Atlas",
                "Northline",
                "aniki-remake",
                "my-meridian"
            ]
        );
    }

    #[test]
    fn a_theme_with_both_parts_is_in_both_pickers() {
        let list = library();
        for part in [Part::Desktop, Part::Controller] {
            let offered = keys(offered(&list, part, ""));
            assert!(offered.contains(&"Lodestar") && offered.contains(&"my-meridian"), "{part:?}: {offered:?}");
        }
    }

    #[test]
    fn a_pick_made_before_the_split_stays_in_its_picker() {
        let list = library();
        // The desktop uses a controller-only theme: it stays listed there, the other
        // controller-only themes don't come back with it.
        let desktop = keys(offered(&list, Part::Desktop, "Meridian"));
        assert_eq!(desktop, ["Lodestar", "Lodestar Ambient", "Meridian", "harmony", "my-meridian"]);
        assert_eq!(keys(offered(&list, Part::Desktop, "aniki-remake")).len(), 5);
        // The same the other way round: controller mode using a desktop-only theme.
        let controller = keys(offered(&list, Part::Controller, "harmony"));
        assert!(controller.contains(&"harmony") && !controller.contains(&"Lodestar Ambient"), "{controller:?}");
        assert!(keys(offered(&list, Part::Controller, "Lodestar Ambient")).contains(&"Lodestar Ambient"));
        // Once something else is picked, it is gone from the list.
        assert!(!keys(offered(&list, Part::Desktop, "Lodestar")).contains(&"Meridian"));
        assert!(!keys(offered(&list, Part::Controller, "Lodestar")).contains(&"harmony"));
    }
}
