//! The window's sizes: the top bar, the status bar, the side panels and their room, the grid's
//! covers and headers, and the lists' rows.
//! `ResolvedFrame::default()` is the window Lodestar draws.

use egui::Margin;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedFrame {
    pub topbar: BarFrame,
    pub status_margin: Margin,
    pub explorer: SideFrame,
    /// Above and below the explorer's sections.
    pub explorer_margin: Margin,
    /// The Details view's list of games.
    pub details_list: SideFrame,
    /// The details panel beside the grid and the list.
    pub panel: PanelFrame,
    pub grid: GridFrame,
    pub rows: RowFrame,
    /// Room left at the top of the games and of the game page, for a bar drawn over them.
    pub content_top: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarFrame {
    pub margin: Margin,
    pub height: f32,
}

/// A resizable side panel: its first width and the widths it can be dragged to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SideFrame {
    pub default: f32,
    pub min: f32,
    pub max: f32,
}

impl SideFrame {
    /// The widest it may be with `room` across for it and the rest of the window, which keeps
    /// `rest` of it; never less than its usual width.
    pub fn widest(&self, room: f32, rest: f32) -> f32 {
        (room - rest).clamp(self.default, self.max)
    }
}

/// The details panel: like a [`SideFrame`], but it gives way in a narrow window so that the
/// games keep `games_room`, down to `floor` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelFrame {
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub games_room: f32,
    pub floor: f32,
}

/// The grid's tiles: a cover `cover_aspect` times as tall as wide, the name under it, and the
/// group headers above them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GridFrame {
    pub cover_aspect: f32,
    pub name_h: f32,
    pub group_h: f32,
}

impl Default for GridFrame {
    fn default() -> Self {
        GridFrame { cover_aspect: 1.5, name_h: 24.0, group_h: 36.0 }
    }
}

/// The List view's rows, group headers and column header, and the Details view's list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowFrame {
    pub row_h: f32,
    pub group_h: f32,
    pub header_h: f32,
    pub compact_row_h: f32,
    pub compact_group_h: f32,
}

impl Default for RowFrame {
    fn default() -> Self {
        RowFrame { row_h: 32.0, group_h: 34.0, header_h: 30.0, compact_row_h: 30.0, compact_group_h: 30.0 }
    }
}

impl Default for ResolvedFrame {
    fn default() -> Self {
        ResolvedFrame {
            topbar: BarFrame { margin: Margin::symmetric(8, 6), height: super::topbar::BAR_H },
            status_margin: Margin::symmetric(10, 4),
            explorer: SideFrame { default: 220.0, min: 160.0, max: 380.0 },
            explorer_margin: Margin::symmetric(0, 8),
            details_list: SideFrame { default: 290.0, min: 200.0, max: 520.0 },
            panel: PanelFrame { default: 380.0, min: 300.0, max: 620.0, games_room: 240.0, floor: 220.0 },
            grid: GridFrame::default(),
            rows: RowFrame::default(),
            content_top: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_frame_is_todays_window() {
        let f = ResolvedFrame::default();
        assert_eq!(f.topbar.margin, Margin { left: 8, right: 8, top: 6, bottom: 6 });
        assert_eq!(f.topbar.height, 28.0);
        assert_eq!(f.status_margin, Margin { left: 10, right: 10, top: 4, bottom: 4 });
        assert_eq!((f.explorer.default, f.explorer.min, f.explorer.max), (220.0, 160.0, 380.0));
        assert_eq!(f.explorer_margin, Margin { left: 0, right: 0, top: 8, bottom: 8 });
        assert_eq!((f.details_list.default, f.details_list.min, f.details_list.max), (290.0, 200.0, 520.0));
        let p = f.panel;
        assert_eq!((p.default, p.min, p.max, p.games_room, p.floor), (380.0, 300.0, 620.0, 240.0, 220.0));
        assert_eq!((f.grid.cover_aspect, f.grid.name_h, f.grid.group_h), (1.5, 24.0, 36.0));
        let r = f.rows;
        assert_eq!((r.row_h, r.group_h, r.header_h), (32.0, 34.0, 30.0));
        assert_eq!((r.compact_row_h, r.compact_group_h), (30.0, 30.0));
        assert_eq!(f.content_top, 0.0);
    }

    #[test]
    fn a_side_panel_leaves_the_rest_its_room_but_never_shrinks_under_its_usual_width() {
        let side = ResolvedFrame::default().explorer;
        assert_eq!(side.widest(2000.0, 460.0), 380.0);
        assert_eq!(side.widest(760.0, 460.0), 300.0);
        assert_eq!(side.widest(600.0, 460.0), 220.0);
    }
}
