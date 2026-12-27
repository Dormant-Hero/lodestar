//! The desktop window's theme parts, under `[desktop]`: where its regions go
//! (`[desktop.frame]`), how its controls look (`[desktop.controls]`) and the parts a theme
//! draws itself (`[desktop.views.<part>]`). Everything is optional; a region the theme says
//! nothing about is drawn by Lodestar as it always was.
//!
//! Each part view is read on its own. One that can't be used as a whole (an element this
//! Lodestar can't read or that doesn't belong in a desktop view, a value of the wrong type) is
//! kept as it was, with the reason: its region falls back to Lodestar's own drawing, the rest
//! of the theme is unaffected, and saving the theme writes it back unchanged. Part names this
//! Lodestar doesn't know are kept the same way, so a theme made for a newer Lodestar survives
//! being opened and saved by an older one.

use super::allow;
use super::{Brush, Color, Corners, Element, Ref, Sides, Unread, View, ViewKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use toml::{Table, Value};

/// A part of the desktop window a theme can draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeskPart {
    /// Extra background layers over the game art.
    Backdrop,
    Topbar,
    /// The icon strip.
    Strip,
    /// One grid tile.
    Tile,
    /// One list row.
    Row,
    /// One group header.
    Group,
    /// The details view's game page.
    Page,
    /// The game panel beside the grid or list.
    Panel,
}

impl DeskPart {
    pub const ALL: [DeskPart; 8] = [
        DeskPart::Backdrop,
        DeskPart::Topbar,
        DeskPart::Strip,
        DeskPart::Tile,
        DeskPart::Row,
        DeskPart::Group,
        DeskPart::Page,
        DeskPart::Panel,
    ];

    /// Its name under `[desktop.views]`.
    pub fn key(self) -> &'static str {
        match self {
            DeskPart::Backdrop => "backdrop",
            DeskPart::Topbar => "topbar",
            DeskPart::Strip => "strip",
            DeskPart::Tile => "tile",
            DeskPart::Row => "row",
            DeskPart::Group => "group",
            DeskPart::Page => "page",
            DeskPart::Panel => "panel",
        }
    }

    fn from_key(key: &str) -> Option<DeskPart> {
        DeskPart::ALL.into_iter().find(|p| p.key() == key)
    }
}

/// The controls a desktop part can have Lodestar draw in a `slot`, by the slot's name.
pub const SLOTS: [&str; 19] = [
    "play",
    "more",
    "edit",
    "notices",
    "description",
    "achievements",
    "features",
    "favorite",
    "completion",
    "extras",
    "search",
    "menu",
    "main_items",
    "filters_toggle",
    "progress",
    "zoom",
    "strip_items",
    "cover",
    "badges",
];

/// Which view: one of the controller screens, or a part of the desktop window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewRef {
    Controller(ViewKind),
    Desktop(DeskPart),
}

impl From<ViewKind> for ViewRef {
    fn from(k: ViewKind) -> ViewRef {
        ViewRef::Controller(k)
    }
}

impl ViewRef {
    /// A view about one game, whose bindings show the game page's own answers.
    pub fn is_game_page(self) -> bool {
        matches!(self, ViewRef::Controller(ViewKind::Details) | ViewRef::Desktop(DeskPart::Page | DeskPart::Panel))
    }
}

/// One `[desktop.views.<part>]` as it was read.
#[derive(Clone, Debug, PartialEq)]
pub enum DeskView {
    Ok(View),
    /// Not used: its region falls back. Written back from `raw`.
    Broken {
        raw: Value,
        reason: String,
    },
}

/// `[desktop.views]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesktopViews {
    pub parts: BTreeMap<DeskPart, DeskView>,
    /// Parts this Lodestar doesn't know, kept as they were.
    pub unknown: Table,
}

impl DesktopViews {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.unknown.is_empty()
    }

    /// The part's view, when the theme has one Lodestar can use.
    pub fn get(&self, part: DeskPart) -> Option<&View> {
        match self.parts.get(&part)? {
            DeskView::Ok(v) => Some(v),
            DeskView::Broken { .. } => None,
        }
    }

    pub fn get_mut(&mut self, part: DeskPart) -> Option<&mut View> {
        match self.parts.get_mut(&part)? {
            DeskView::Ok(v) => Some(v),
            DeskView::Broken { .. } => None,
        }
    }
}

impl DesktopViews {
    /// Read `[desktop.views]` part by part (`read_part`). Fails only when it isn't a table,
    /// handing the value back with the reason.
    pub(super) fn read(&mut self, v: Value) -> Result<(), (Value, String)> {
        let Value::Table(t) = v else {
            let why = format!("expected a table, found {}", v.type_str());
            return Err((v, why));
        };
        *self = DesktopViews::default();
        for (k, v) in t {
            match DeskPart::from_key(&k) {
                Some(part) => {
                    self.parts.insert(part, read_part(part, v));
                }
                None => {
                    self.unknown.insert(k, v);
                }
            }
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for DesktopViews {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut out = DesktopViews::default();
        out.read(Value::Table(Table::deserialize(d)?)).map_err(|(_, why)| serde::de::Error::custom(why))?;
        Ok(out)
    }
}

impl Serialize for DesktopViews {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut t = self.unknown.clone();
        for (part, view) in &self.parts {
            let v = match view {
                DeskView::Ok(v) => Value::try_from(v).map_err(serde::ser::Error::custom)?,
                DeskView::Broken { raw, .. } => raw.clone(),
            };
            t.insert(part.key().to_string(), v);
        }
        t.serialize(s)
    }
}

/// A part view, or why it can't be used.
fn read_part(part: DeskPart, raw: Value) -> DeskView {
    let broken = |reason: String| DeskView::Broken { raw: raw.clone(), reason };
    // Read leniently (the trait, not the strict reader the remote derive gives `View`), so the
    // reason can name the key at fault.
    let view = match <View as Deserialize>::deserialize(raw.clone()) {
        Ok(v) => v,
        Err(e) => return broken(e.message().trim().to_string()),
    };
    if let Some((k, u)) = view.unread.iter().next() {
        return broken(format!("“{k}”: {}", u.reason));
    }
    let mut problem = None;
    for e in &view.elements {
        e.for_each_nested(&mut |x| {
            if problem.is_some() {
                return;
            }
            problem = match x {
                Element::Unknown { reason, .. } => Some(reason.clone()),
                _ if !allow::allowed(ViewRef::Desktop(part), x.kind()) => {
                    Some(format!("a {} can't be used in a desktop view", x.kind()))
                }
                _ => x.common().unread.iter().next().map(|(k, u)| format!("“{k}” on a {}: {}", x.kind(), u.reason)),
            };
        });
    }
    match problem {
        Some(reason) => broken(reason),
        None => DeskView::Ok(view),
    }
}

/// `[desktop.frame]`: where the window's regions are. A region left out is where Lodestar
/// puts it; sizes are in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct DesktopFrame {
    /// The icon strip (absent: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topbar: Option<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer: Option<Region>,
    /// The filter panel, opened by its toggle (absent: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<Region>,
    /// The details view's game list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<Region>,
    /// The game panel beside the grid and the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<Region>,
    /// The grid view's row with the cover size and the counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_row: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separators: Option<Separators>,
    /// Room around the whole content, with its own corners and border.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inset: Option<Inset>,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(DesktopFrame);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// One region of the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Region {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// Across the side it sits on (a bar's height).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Drawn over the content (art and lists run under it) instead of beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlay: Option<bool>,
    /// Closed (`false`) the first time the theme is used; after that the player's own choice
    /// counts. For `explorer`, `filters` and `panel`; the other regions ignore it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Separators {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Ref<Color>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin: Option<Sides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<Corners>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Ref<Color>>,
}

/// `[desktop.controls]`: how each kind of control looks, by its name (`button`, `play`,
/// `play_menu`, `field`, `combo`, `check`, `slider`, `tab`, `list_item`, `scrollbar`, `menu`,
/// `tooltip`, `strip_item`, `bar_item`). A control left out looks as Lodestar draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ControlLooks {
    pub looks: BTreeMap<String, ControlLook>,
    /// Entries that couldn't be read, by name.
    pub unread: Unread,
}

impl ControlLooks {
    pub fn is_empty(&self) -> bool {
        self.looks.is_empty() && self.unread.is_empty()
    }
}

impl<'de> Deserialize<'de> for ControlLooks {
    /// Read entry by entry, so one control of the wrong shape costs only itself. Fails only
    /// when `[desktop.controls]` isn't a table at all: there is nothing to salvage then, and
    /// `[desktop]` keeps the whole value.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut out = ControlLooks::default();
        for (k, v) in Table::deserialize(d)? {
            // Read leniently (the trait, not the strict reader the remote derive gives
            // `ControlLook`), so a key it can't read costs only that key.
            match <ControlLook as Deserialize>::deserialize(v.clone()) {
                Ok(look) => {
                    out.looks.insert(k, look);
                }
                Err(e) => out.unread.insert(k, v, e.message().trim().to_string()),
            }
        }
        Ok(out)
    }
}

impl Serialize for ControlLooks {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut t = Table::new();
        for (name, look) in &self.looks {
            t.insert(name.clone(), Value::try_from(look).map_err(serde::ser::Error::custom)?);
        }
        self.unread.write_into(&mut t);
        t.serialize(s)
    }
}

/// The look of one kind of control. Every key is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct ControlLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Room inside the control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<Sides>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<Corners>,
    /// Between the parts of a split control (0: joined).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    /// Show the control's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<bool>,
    /// Where a selected list item's marker sits (`left`, `right`, `top`, `bottom`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<StateLook>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<StateLook>,
    /// A scroll bar's thumb and track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<Ref<Color>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb_hover: Option<Ref<Color>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Ref<Color>>,
    /// Kept as they are: keys of a newer Lodestar.
    #[serde(flatten)]
    pub extra: Table,
    #[serde(skip)]
    pub unread: Unread,
}
super::lenient_section!(ControlLook);

/// A control in one state; what is left out is the normal state's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StateLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Brush>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Ref<Color>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<Ref<Color>>,
}

#[cfg(test)]
mod tests;
