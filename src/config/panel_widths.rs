//! The widths the player dragged the desktop window's side panels to, per desktop theme.

use super::*;

/// A panel of the desktop window with an edge to drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidePanel {
    Sidebar,
    /// The Details view's list of games.
    List,
    /// The details panel beside the Grid and List views.
    Details,
}

/// What the player chose for one desktop theme. Widths are in points; one never dragged is left
/// out, and the panel has its usual width.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopThemeChoices {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details_width: Option<f32>,
}

impl DesktopConfig {
    /// The width `panel` was dragged to with the theme of this identity.
    pub fn panel_width(&self, identity: &str, panel: SidePanel) -> Option<f32> {
        let c = self.theme_choices.get(identity)?;
        let width = match panel {
            SidePanel::Sidebar => c.sidebar_width,
            SidePanel::List => c.list_width,
            SidePanel::Details => c.details_width,
        };
        width.filter(|w| w.is_finite())
    }

    pub fn set_panel_width(&mut self, identity: &str, panel: SidePanel, width: f32) {
        let c = self.theme_choices.entry(identity.to_string()).or_default();
        *match panel {
            SidePanel::Sidebar => &mut c.sidebar_width,
            SidePanel::List => &mut c.list_width,
            SidePanel::Details => &mut c.details_width,
        } = Some(width);
    }

    /// Whether the player dragged a panel with the theme of this identity.
    pub fn keeps_panel_widths(&self, identity: &str) -> bool {
        self.theme_choices.get(identity).is_some_and(|c| *c != DesktopThemeChoices::default())
    }

    /// Back to the usual widths with the theme of this identity; nothing about it is written
    /// then.
    pub fn forget_panel_widths(&mut self, identity: &str) {
        self.theme_choices.remove(identity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing is written until a panel is dragged; then only that panel of that theme is.
    #[test]
    fn a_dragged_width_is_written_for_its_theme_and_panel_only() {
        let mut c = Config::default();
        assert!(!toml::to_string_pretty(&c).unwrap().contains("theme_choices"));
        c.desktop.set_panel_width("lodestar.ambient", SidePanel::List, 412.5);
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("[desktop.theme_choices.\"lodestar.ambient\"]\nlist_width = 412.5\n"), "{text}");
        assert!(!text.contains("sidebar_width") && !text.contains("details_width"), "{text}");
        let (back, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.desktop.panel_width("lodestar.ambient", SidePanel::List), Some(412.5));
        assert_eq!(back.desktop.panel_width("lodestar.ambient", SidePanel::Sidebar), None);
        assert_eq!(back.desktop.panel_width("lodestar.lodestar", SidePanel::List), None);
        assert_eq!(toml::to_string_pretty(&back).unwrap(), text);

        c.desktop.set_panel_width("dir.night", SidePanel::Sidebar, 300.0);
        c.desktop.forget_panel_widths("lodestar.ambient");
        assert!(!c.desktop.keeps_panel_widths("lodestar.ambient") && c.desktop.keeps_panel_widths("dir.night"));
        c.desktop.forget_panel_widths("dir.night");
        assert_eq!(toml::to_string_pretty(&c).unwrap(), toml::to_string_pretty(&Config::default()).unwrap());
    }

    /// A file from before widths were kept says the same after a save, and what a later
    /// Lodestar keeps for a theme is no problem here.
    #[test]
    fn a_file_without_widths_is_saved_as_it_was_and_a_later_one_reads() {
        let mut before = Config::default();
        before.desktop.show_sidebar = false;
        let text = toml::to_string_pretty(&before).unwrap();
        let (c, problems) = Config::parse_lenient(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(toml::to_string_pretty(&c).unwrap(), text);

        let later = "[desktop.theme_choices.\"dir.night\"]\nsidebar_width = 300\nlayout = \"mine\"\n";
        let (c, problems) = Config::parse_lenient(later);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(c.desktop.panel_width("dir.night", SidePanel::Sidebar), Some(300.0));
    }

    #[test]
    fn a_width_that_is_no_number_is_the_usual_one() {
        let (c, _) = Config::parse_lenient("[desktop.theme_choices.a]\nsidebar_width = nan\nlist_width = inf\n");
        assert_eq!(c.desktop.panel_width("a", SidePanel::Sidebar), None);
        assert_eq!(c.desktop.panel_width("a", SidePanel::List), None);
    }
}
