//! What a view is drawn with for one frame: the items, the selection and the data the rail
//! and cover rows need (`Scene`, `Items`, `SceneExtra`). The UI builds one per frame; the
//! renderer only reads it.

use super::draw::Hint;
use super::{Binder, CollectionItem};
use crate::model::Game;
use crate::theme::{DeskPart, DesktopStyle, ViewKind, ViewRef};

/// The focusable items a view shows.
#[derive(Clone, Copy)]
pub enum Items<'a> {
    Collections(&'a [CollectionItem]),
    Games { games: &'a [Game], indices: &'a [usize] },
}

impl<'a> Items<'a> {
    pub fn len(&self) -> usize {
        match self {
            Items::Collections(c) => c.len(),
            Items::Games { indices, .. } => indices.len(),
        }
    }
    pub(super) fn binder(&self, i: usize, base: Binder<'a>) -> Binder<'a> {
        match self {
            Items::Collections(c) => base.with_collection(c.get(i)),
            Items::Games { games, indices } => base.with_game(indices.get(i).and_then(|&gi| games.get(gi))),
        }
    }
}

/// Everything a view needs for one frame.
pub struct Scene<'a> {
    pub kind: ViewKind,
    /// Selected game (games view) or the game shown (details).
    pub game: Option<&'a Game>,
    /// Current collection (games view) or selected collection (collections view).
    pub collection: Option<&'a CollectionItem>,
    pub items: Items<'a>,
    pub selected: usize,
    /// Changes whenever the item list is replaced (other collection, search, sort): the
    /// focused element then jumps to the selection instead of animating through the list.
    pub list_id: u64,
    pub hints: &'a [Hint],
    /// Which controller's labels the hints show.
    pub prompts: crate::input::Prompts,
    /// Whole-view opacity (screen transitions).
    pub opacity: f32,
    /// Mouse clicks / wheel are reported (false while an overlay is open).
    pub interactive: bool,
    /// Navigation rail and cover rows (Playnite Fullscreen-style views); empty otherwise.
    pub extra: SceneExtra<'a>,
}

/// One cover row of a `rows` element.
#[derive(Clone, Copy)]
pub struct RowScene<'a> {
    pub collection: &'a CollectionItem,
    /// Indices into `SceneExtra::games`.
    pub indices: &'a [usize],
    /// Selected item of the row (kept per row, so coming back to a row returns to it).
    pub selected: usize,
}

/// What a `rail` element shows this frame.
#[derive(Clone, Copy, Default)]
pub struct RailScene<'a> {
    /// Indices into the element's entries, in order (sections without games are left out).
    /// Empty = every entry.
    pub shown: &'a [usize],
    /// The open section (index into `shown`).
    pub current: Option<usize>,
    /// The highlighted section while the rail has the focus (index into `shown`).
    pub selected: usize,
    /// The rail has the focus (D-pad moves through its sections).
    pub focused: bool,
}

/// Data for the rail / rows elements (all empty for views that don't use them).
#[derive(Clone, Copy, Default)]
pub struct SceneExtra<'a> {
    /// The library's games (`RowScene::indices` point into it).
    pub games: &'a [Game],
    pub rows: &'a [RowScene<'a>],
    /// The focused row.
    pub row: usize,
    pub rail: Option<RailScene<'a>>,
    /// Name of the open rail section, for `{section.name}`.
    pub section: Option<&'a str>,
    /// Drawing a part of the desktop window, not the controller screen `Scene::kind`.
    pub desk: Option<DeskScene>,
}

/// A desktop part being drawn, and for a tile, a list row or a group header, the item it is
/// drawn for (a stable key, such as the game's id): each item's pictures fade on their own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeskScene {
    pub part: DeskPart,
    pub item: Option<u64>,
    /// The desktop's settings the part follows (`{ui.*}`).
    pub ui: DeskUi,
    /// For a tile, a list row or a group header: where its item is in the list (`{item.*}`).
    pub place: ItemPlace,
}

/// Where a tile's or a list row's item is in its list, and whether the pointer is on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemPlace {
    /// The pointer is over the item.
    pub hovered: bool,
    /// The item is the selected game.
    pub selected: bool,
    /// Its place in the list, from 0, and how many items the list has.
    pub index: usize,
    pub count: usize,
}

#[cfg(test)]
impl DeskScene {
    /// The part drawn once, with Lodestar's default settings.
    pub fn new(part: DeskPart) -> DeskScene {
        DeskScene { part, item: None, ui: DeskUi::default(), place: ItemPlace::default() }
    }
}

/// The desktop's settings a part follows instead of values of its own (`{ui.*}`), as the host
/// window has them: the covers sized as its grid sizes them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeskUi {
    /// Names under the covers.
    pub show_names: bool,
    /// The game's art behind the window.
    pub background_image: bool,
    /// The grid's cover size, in points.
    pub cover_width: f32,
    pub cover_height: f32,
}

impl DeskUi {
    /// Whether the game's art is drawn behind the window: the user's choice, else the theme's
    /// (`details`: the details view shows, where a theme may ask for it alone).
    pub fn background_image(choice: Option<bool>, style: &DesktopStyle, details: bool) -> bool {
        choice.unwrap_or(style.background_image && (!style.background_image_details_only || details))
    }
}

impl Scene<'_> {
    /// Which view is drawn.
    pub fn view_ref(&self) -> ViewRef {
        match self.extra.desk {
            Some(desk) => ViewRef::Desktop(desk.part),
            None => ViewRef::Controller(self.kind),
        }
    }
}
