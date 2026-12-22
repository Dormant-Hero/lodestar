//! Binding resolution: `{game.name}`, `{art.cover}`, `{collection.count}` … (see theme/model.rs).

mod art;
mod collection;
mod dates;
mod each;
mod element;
mod game;
mod item;
mod list;
mod section;
mod system;
mod theme;
mod ui;
mod var;

pub use dates::{format_date, format_day, local_time};
pub(crate) use each::EachItem;
pub(crate) use element::SelfState;
pub use game::{format_size, set_achievements, set_library_achievements};
pub use system::fake_battery;
pub(crate) use var::{Vars, read_as as read_var_as, set as set_var, toggle as toggle_var};

use super::{expr, reading};
use crate::library::Collection;
use crate::model::*;
use std::borrow::Cow;
use std::path::Path;

/// How a value is written: as people read it ("3 days ago"), in machine form (unix seconds;
/// conditions, progress fills and dates read this), or as part of a picture's path (as people
/// read it, except values that name files, such as `{game.platform}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Text,
    Raw,
    Path,
}

type Write = fn(&Binder, &str, Form, &mut String);
/// Calls the function with each item of a value that is a list (genres, tags).
type Items = fn(&Binder, &str, &mut dyn FnMut(&str));
/// Calls the function with each item of a list of records (the game's links): its text and its
/// named fields.
type Records = fn(&Binder, &str, &mut OnRecord);
/// Called with an item of a list of records: its text and its named fields.
pub(crate) type OnRecord<'f> = dyn FnMut(&str, &[(&'static str, &str)]) + 'f;
type Namespace = fn(&str) -> Option<(Field, &str)>;

/// What a binding key reads: found once by `field`, then called for every value written.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    write: Write,
    items: Option<Items>,
    records: Option<Records>,
    /// The value is a path Lodestar stored (a game's art, a collection's pictures, console art),
    /// which may lie anywhere on the disk; a picture entry that is only this binding is used as
    /// stored, any other is a file of the theme's folder.
    stored: bool,
}

impl Field {
    /// An unknown key: writes nothing.
    pub(super) const NONE: Field = Field::new(|_, _, _, _| {});

    const fn new(write: Write) -> Field {
        Field { write, items: None, records: None, stored: false }
    }

    /// A value that is a list: written as text (`"Puzzle, FPS"`) and read item by item.
    const fn list(write: Write, items: Items) -> Field {
        Field { write, items: Some(items), records: None, stored: false }
    }

    /// A list of records: `list`, its items also read with their fields.
    const fn with_records(write: Write, items: Items, records: Records) -> Field {
        Field { write, items: Some(items), records: Some(records), stored: false }
    }

    /// A path Lodestar stored (`stored`).
    const fn path(write: Write) -> Field {
        Field { write, items: None, records: None, stored: true }
    }

    pub(super) fn is_stored(self) -> bool {
        self.stored
    }

    /// The field `key` names and its argument; an unknown key's field writes nothing.
    pub(super) fn of(key: &str) -> (Field, &str) {
        field(key).unwrap_or((Field::NONE, ""))
    }

    /// Write the value for `b`; `arg` is what `field` left of the key (`hero` in
    /// `collection.art.hero`).
    pub(super) fn write(self, b: &Binder, arg: &str, form: Form, out: &mut String) {
        (self.write)(b, arg, form, out)
    }

    /// Calls `f` with each item of a list value; None for a value that isn't a list.
    pub(super) fn items(self, b: &Binder, arg: &str, f: &mut dyn FnMut(&str)) -> Option<()> {
        (self.items?)(b, arg, f);
        Some(())
    }

    /// `items`, each with its fields (none for a list of texts).
    pub(super) fn records(self, b: &Binder, arg: &str, f: &mut OnRecord) -> Option<()> {
        match self.records {
            Some(records) => {
                records(b, arg, f);
                Some(())
            }
            None => self.items(b, arg, &mut |x| f(x, &[])),
        }
    }
}

/// Each binding namespace lives in its own file; the first word of a key names it. A
/// namespace's `field(name)` returns the field and what is left of the name as its argument
/// (for `collection.art.hero`: the console-art field and "hero"); a later stage adds a namespace
/// with one file and one row here.
const NAMESPACES: &[(&str, Namespace)] = &[
    ("art", art::field),
    ("collection", collection::field),
    ("each", each::field),
    ("self", element::field),
    ("game", game::field),
    ("item", item::field),
    ("list", list::field),
    ("section", section::field),
    ("system", system::field),
    ("theme", theme::field),
    ("ui", ui::field),
    ("var", var::field),
];

/// The field a key names and its argument. The key splits at its first `.` into namespace and
/// name; a key without a dot is a namespace with the name "". None for an unknown key.
fn field(key: &str) -> Option<(Field, &str)> {
    let (namespace, name) = key.split_once('.').unwrap_or((key, ""));
    NAMESPACES.iter().find(|(n, _)| *n == namespace).and_then(|(_, field)| field(name))
}

/// Every key a theme can bind, for tests that hold other lists of keys to this one.
#[cfg(test)]
pub(crate) const KEYS: &[&str] = &[
    "game.name",
    "game.description",
    "game.developer",
    "game.publisher",
    "game.genre",
    "game.genres",
    "game.genrelist",
    "game.criticscore",
    "game.communityscore",
    "game.year",
    "game.playtime",
    "game.played",
    "game.lastplayed",
    "game.added",
    "game.players",
    "game.playcount",
    "game.source",
    "game.sourcekey",
    "game.rating",
    "game.completion",
    "game.completionkey",
    "game.score",
    "game.favorite",
    "game.installed",
    "game.status",
    "game.platform",
    "game.tags",
    "game.size",
    "game.id",
    "game.letter",
    "game.achievements",
    "game.achievementsunlocked",
    "game.achievementstotal",
    "game.achievementspercent",
    "game.achievementslabel",
    "game.scorelabel",
    "game.playtimelabel",
    "game.lastplayedlabel",
    "game.favoritelabel",
    "game.controller",
    "game.controllerlabel",
    "game.controllershort",
    "game.deck",
    "game.decklabel",
    "game.deckshort",
    "game.protondb",
    "game.protondblabel",
    "game.protondbshort",
    "game.notes",
    "game.links",
    "game.series",
    "game.version",
    "game.region",
    "game.agerating",
    "game.installdir",
    "game.features",
    "game.releasedate",
    "game.modified",
    "game.consoleart.card",
    "game.consoleart.hero",
    "game.consoleart.mark",
    "game.consoleart.device",
    "collection.cover",
    "collection.hero",
    "collection.logo",
    "collection.banner",
    "collection.icon",
    "collection.name",
    "collection.key",
    "collection.count",
    "collection.countlabel",
    "collection.art.card",
    "collection.art.hero",
    "collection.art.mark",
    "collection.art.device",
    "art.cover",
    "art.hero",
    "art.logo",
    "art.icon",
    "art.banner",
    "art.video",
    "art.sourceicon",
    "art.platformicon",
    "item.focused",
    "item.hovered",
    "item.selected",
    "item.index",
    "item.first",
    "item.last",
    "item.alt",
    "each",
    "each.index",
    "each.name",
    "each.url",
    "self.hovered",
    "self.pressed",
    "self.active",
    "list.index",
    "list.count",
    "list.countlabel",
    "section.name",
    "system.battery",
    "system.charging",
    "theme.dir",
    "ui.show_names",
    "ui.background_image",
    "ui.cover_width",
    "ui.cover_height",
];

/// One entry of the collections view.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionItem {
    pub collection: Collection,
    /// Display name (theme `display_name` override already applied by the caller if wanted).
    pub name: String,
    /// Number of visible games.
    pub count: usize,
    /// Artwork of a representative game (for `{collection.cover}` / `{collection.hero}` …).
    pub art: Art,
}

/// What bindings resolve against.
#[derive(Clone, Copy, Default)]
pub struct Binder<'a> {
    pub game: Option<&'a Game>,
    pub collection: Option<&'a CollectionItem>,
    pub theme_dir: Option<&'a Path>,
    /// (0-based index, count) of the selection in the focused list.
    pub list: Option<(usize, usize)>,
    /// Name of the navigation rail's open section ("Platforms" …) for `{section.name}`.
    pub section: Option<&'a str>,
    /// Item templates (`Common::item_elements`): the item has the focus (`{item.focused}`).
    pub focused: bool,
    /// Drawing a game's page: `{game.achievements…}` show the page's own answer (the library's
    /// count elsewhere).
    pub page: bool,
    /// The theme's own pictures per collection (`Theme::own_art`) for `{collection.art.*}` /
    /// `{game.consoleart.*}`; None = Lodestar's console artwork only.
    pub collection_art: Option<&'a std::collections::BTreeMap<String, crate::theme::console_art::OwnArt>>,
    /// Drawing a desktop part: what its own bindings read (`{ui.*}`, `{item.*}`, `{each}`,
    /// `{var.*}`, `{self.*}`).
    pub desk: Option<DeskValues<'a>>,
}

/// What only a desktop part's bindings read.
#[derive(Clone, Copy, Debug, Default)]
pub struct DeskValues<'a> {
    pub ui: super::DeskUi,
    /// A tile's, a list row's or a group header's item (`{item.*}`).
    pub place: super::ItemPlace,
    /// The item of the innermost repeated box being laid out or drawn.
    pub each: Option<&'a EachItem>,
    /// The part's variables (`{var.*}`).
    pub vars: Option<&'a Vars>,
    /// The element being drawn (`{self.*}`).
    pub this: SelfState,
    /// What may still be read (None: as much as there is).
    pub reading: Option<&'a super::Reading>,
    /// The letters the window's parts have drawn in this frame.
    pub letters: Option<&'a super::Letters>,
}

impl<'a> Binder<'a> {
    pub fn with_game(mut self, g: Option<&'a Game>) -> Self {
        self.game = g;
        self
    }
    pub fn with_collection(mut self, c: Option<&'a CollectionItem>) -> Self {
        self.collection = c;
        self
    }

    /// Value of one binding key. `raw` = machine form (DateTime elements want unix seconds).
    pub fn value(&self, key: &str, raw: bool, out: &mut String) {
        let (field, arg) = Field::of(key);
        field.write(self, arg, if raw { Form::Raw } else { Form::Text }, out);
    }

    /// Resolve every `{key}` in `tpl`. Text without braces is returned borrowed.
    pub fn resolve<'t>(&self, tpl: &'t str, raw: bool) -> Cow<'t, str> {
        if !tpl.contains('{') {
            self.charge(if raw { tpl.len() } else { tpl.len() * reading::SHOWN });
            return Cow::Borrowed(tpl);
        }
        let mut out = String::with_capacity(tpl.len() + 16);
        expr::template(tpl).write(self, if raw { Form::Raw } else { Form::Text }, &mut out);
        Cow::Owned(out)
    }

    /// Candidate strings for an image path: the resolved template (nothing for an empty one).
    pub fn path_candidates(&self, tpl: &str, out: &mut Vec<String>) {
        self.candidates(&expr::template(tpl), out);
    }

    /// `path_candidates` of a compiled picture entry.
    pub(super) fn candidates(&self, t: &expr::Template, out: &mut Vec<String>) {
        if t.blank() {
            return;
        }
        let mut s = String::new();
        t.write(self, Form::Path, &mut s);
        out.push(s);
        // A theme's own console picture that is missing falls back to Lodestar's.
        if self.collection_art.is_some() && t.console_art() {
            let mut s = String::new();
            t.write(&Binder { collection_art: None, ..*self }, Form::Path, &mut s);
            if out.last() != Some(&s) {
                out.push(s);
            }
        }
    }

    /// The part of the picture an image element shows ("focus"): the game's background
    /// placement when the element is bound to the game's background (`{art.hero}` in its path
    /// or a fallback) and `chosen` is that background (the hero, else the banner or cover
    /// standing in for it). None = the element's own automatic crop.
    pub fn image_crop(
        &self,
        tpl: &str,
        fallbacks: &[String],
        chosen: &Path,
    ) -> Option<crate::model::BackgroundPlacement> {
        let g = self.game?;
        let pl = g.edits.background_placement?;
        let bound = |t: &str| expr::template(t).binds_hero();
        if !(bound(tpl) || fallbacks.iter().any(|f| bound(f))) {
            return None;
        }
        (g.art.background().map(|p| p.as_path()) == Some(chosen)).then_some(pl)
    }

    /// Visibility rules of an element.
    pub fn visible(&self, c: &crate::theme::Common) -> bool {
        if !c.visible || c.opacity.get() <= 0.0 {
            return false;
        }
        if let Some(v) = &c.visible_if
            && !self.condition(v)
        {
            return false;
        }
        if let Some(h) = &c.hidden_if
            && self.condition(h)
        {
            return false;
        }
        true
    }

    /// How far along the game's achievements are (0..1), as `{game.achievementspercent}` gives.
    pub(super) fn achievements_done(&self) -> Option<f32> {
        game::achievements_done(self)
    }

    /// A `visible_if` / `hidden_if` condition (its rules: `expr/cond.rs`). One that can't be
    /// read is false.
    pub fn condition(&self, expr: &str) -> bool {
        expr::condition(expr).eval(self)
    }
}

#[cfg(test)]
mod corpus_tests;

#[cfg(test)]
mod tests;
