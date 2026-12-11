//! Where a setting's value comes from. The theme itself holds every element; the variant, the
//! screen shape and the console look the preview shows each lay a patch over it, in that
//! order, and a key that names a palette entry takes the colour scheme's value for that entry
//! when the scheme shown sets one. The last layer that sets a key is the one drawn.

use super::super::doc::Doc;
use super::super::fields::Group;
use super::super::ops::{self, ElPath, Layer, Nest};
use crate::theme::{Element, ThemeFile, ViewKind};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use toml::{Table, Value};

/// A layer a value may come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The theme itself.
    Base,
    Variant(String),
    /// A screen shape (an `aspects` key, "4:3").
    Aspect(String),
    /// A console look (an `overrides` key).
    Console(String),
    /// A colour scheme, through the palette entry a key names.
    Scheme(String),
}

impl Source {
    /// Its place in the order the layers are laid: a later one wins.
    fn rank(&self) -> u8 {
        match self {
            Source::Base => 0,
            Source::Variant(_) => 1,
            Source::Aspect(_) => 2,
            Source::Console(_) => 3,
            Source::Scheme(_) => 4,
        }
    }

    /// How the panel names it: "the 4:3 shape". `console` is the name of the console a
    /// console look is for, when it is known.
    pub fn words(&self, console: Option<&str>) -> String {
        match self {
            Source::Base => "the theme itself".into(),
            Source::Variant(k) => format!("the variant “{k}”"),
            Source::Aspect(k) => format!("the {k} shape"),
            Source::Console(k) => format!("the {} look", console.unwrap_or(k)),
            Source::Scheme(k) => format!("the colour scheme “{k}”"),
        }
    }

    /// The layer that edits go to, as a source of values.
    pub fn of(layer: &Layer) -> Source {
        match layer {
            Layer::Base => Source::Base,
            Layer::Variant(k) => Source::Variant(k.clone()),
            Layer::Aspect(k) => Source::Aspect(k.clone()),
            Layer::Console(k) => Source::Console(k.clone()),
        }
    }
}

/// What the preview lays on the view being edited: its variant, screen shape and console
/// look, and the colour scheme it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shown {
    pub variant: Option<String>,
    pub aspect: Option<String>,
    pub console: Option<String>,
    pub scheme: Option<String>,
}

/// The selected element's tables, worked out once for each state of the theme and selection.
pub struct Tables {
    /// The element as the layer being edited shows it, as the file writes it.
    pub shown: Table,
    /// A bare element of its kind, as the file writes it.
    pub defaults: Table,
    /// The theme's own table of the element, then the table each patch the preview lays on it
    /// holds for it, and whether that table came inside a list of parts the patch replaces
    /// whole (so a key it holds at the value below changes nothing).
    layers: Vec<(Source, Table, bool)>,
    /// The scheme shown, and the palette entries it sets.
    scheme: Option<(String, Table)>,
}

impl Tables {
    /// The element at `path` of view `view` as `layer` is being edited, with the patches and
    /// the scheme `shown` laid on it. None when there is no such element.
    pub fn new(file: &ThemeFile, view: ViewKind, path: &ElPath, layer: &Layer, shown: &Shown) -> Option<Tables> {
        let top = file.view(view)?.elements.get(path.top)?;
        let sub = ElPath { top: 0, sub: path.sub.clone() };
        let in_layer = ops::shown_in_layer(file, layer, view, top);
        let element = ops::get(std::slice::from_ref(&in_layer), &sub)?;
        let bare = Table::from_iter([("type".to_string(), Value::String(element.kind().to_string()))]);
        let base = top.to_table().ok()?;
        let mut layers = vec![(Source::Base, descend(&base, &path.sub)?.clone(), false)];
        let id = &top.common().id;
        let mut stack = [
            (shown.variant.clone(), Source::Variant as fn(String) -> Source, &file.variants),
            (shown.aspect.clone(), Source::Aspect, &file.aspects),
            (shown.console.clone(), Source::Console, &file.overrides),
        ];
        match layer {
            Layer::Base => {}
            Layer::Variant(k) => stack[0].0 = Some(k.clone()),
            Layer::Aspect(k) => stack[1].0 = Some(k.clone()),
            Layer::Console(k) => stack[2].0 = Some(k.clone()),
        }
        for (key, source, sets) in stack {
            let Some(key) = key.filter(|_| !id.is_empty()) else { continue };
            let patch = sets.get(&key).and_then(|o| ops::tables(o, view).get(id));
            if let Some(t) = patch.and_then(|p| descend(p, &path.sub)) {
                layers.push((source(key), t.clone(), !path.sub.is_empty()));
            }
        }
        let scheme = shown.scheme.as_ref().and_then(|k| Some((k.clone(), file.color_schemes.get(k)?.palette.clone())));
        Some(Tables {
            shown: element.to_table().ok()?,
            defaults: Element::from_table(bare).to_table().ok()?,
            layers,
            scheme,
        })
    }

    /// How many of the element's own keys `source` sets (its parts aside).
    pub fn set_by(&self, source: &Source) -> usize {
        let own = |k: &String| !matches!(k.as_str(), "children" | "item_elements");
        self.layers.iter().filter(|(s, ..)| s == source).map(|(_, t, _)| t.keys().filter(|k| own(k)).count()).sum()
    }

    /// Every layer that sets the key at `path` (`style.font_size`), with the value it gives,
    /// in the order they are laid: the last one is drawn. Empty when nothing sets it.
    pub fn sources(&self, path: &str) -> Vec<(Source, Value)> {
        let mut out: Vec<(Source, Value)> = Vec::new();
        let default = value_at(&self.defaults, path);
        for (source, table, whole) in &self.layers {
            let Some(v) = value_at(table, path) else { continue };
            // The theme's own table holds every key; one at its kind's default isn't set.
            if *source == Source::Base && Some(v) == default {
                continue;
            }
            if *whole && out.last().is_some_and(|(_, below)| below == v) {
                continue;
            }
            out.push((source.clone(), v.clone()));
        }
        let named = match out.last().map(|(_, v)| v).or(default) {
            Some(Value::String(s)) => s.strip_prefix('@').map(|n| n.split('/').next().unwrap_or(n)),
            _ => None,
        };
        if let (Some(name), Some((scheme, palette))) = (named, &self.scheme)
            && let Some(v) = palette.get(name)
        {
            out.push((Source::Scheme(scheme.clone()), v.clone()));
        }
        out
    }
}

/// What a row's gutter says about where its value comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// Nothing to say: the theme itself is being edited, or what shows comes from a layer
    /// under the one being edited, or nothing sets it.
    Plain,
    /// The layer being edited, not the theme itself, sets it, and that is what shows.
    Here,
    /// A layer laid over the one being edited wins: what is set here doesn't show.
    Above(Source),
}

/// The mark of a key whose value `sources` give (in the order they are laid), while
/// `editing` is being edited.
pub fn mark(sources: &[(Source, Value)], editing: &Source) -> Mark {
    match sources.last() {
        Some((winner, _)) if winner.rank() > editing.rank() => Mark::Above(winner.clone()),
        Some((winner, _)) if winner == editing && *editing != Source::Base => Mark::Here,
        _ => Mark::Plain,
    }
}

/// What a row's reset takes back, and what shows afterwards.
#[derive(Clone, Debug, PartialEq)]
pub enum Reset {
    /// The layer being edited sets nothing here: there is nothing to take back.
    Nothing,
    /// Take out what the layer being edited sets: `gone`; `then` shows afterwards (the theme's
    /// own value, or the default when None).
    TakeOut { gone: Value, then: Option<Value> },
    /// The theme itself sets it: back to the kind's default, `to` (None: unset means none).
    Default { to: Option<Value> },
    /// A layer laid over the one being edited wins: that is where to change it.
    EditIn(Source),
    /// It follows the palette entry `name`: keep what it shows and stop following.
    Unlink { name: String },
    /// The file holds a value here that couldn't be read: drop it, and the default shows.
    UseDefault,
}

/// The reset of a key whose value `sources` give while `editing` is being edited; `default`
/// is the kind's default for it.
pub fn reset(sources: &[(Source, Value)], editing: &Source, default: Option<&Value>) -> Reset {
    if let Mark::Above(winner) = mark(sources, editing) {
        return Reset::EditIn(winner);
    }
    let Some(i) = sources.iter().position(|(s, _)| s == editing) else { return Reset::Nothing };
    let own = &sources[i].1;
    if let Some(name) = own.as_str().and_then(|s| s.strip_prefix('@')) {
        return Reset::Unlink { name: name.split('/').next().unwrap_or(name).to_string() };
    }
    if *editing == Source::Base {
        return Reset::Default { to: default.cloned() };
    }
    let then = sources[..i].last().map(|(_, v)| v.clone());
    Reset::TakeOut { gone: own.clone(), then: then.or_else(|| default.cloned()) }
}

/// The table of the part at `sub` inside the element table `t`.
fn descend<'a>(t: &'a Table, sub: &[(Nest, usize)]) -> Option<&'a Table> {
    let mut t = t;
    for (nest, i) in sub {
        let list = match nest {
            Nest::Children => "children",
            Nest::Items => "item_elements",
        };
        t = t.get(list)?.as_array()?.get(*i)?.as_table()?;
    }
    Some(t)
}

/// The value at a dotted key path of `t`.
pub fn value_at<'a>(t: &'a Table, path: &str) -> Option<&'a Value> {
    let mut keys = path.split('.');
    let mut v = t.get(keys.next()?)?;
    for k in keys {
        v = v.as_table()?.get(k)?;
    }
    Some(v)
}

/// The elements a search finds settings of, and how many in each.
pub type FoundElements = Arc<Vec<(ElPath, usize)>>;

/// What the settings panel keeps while the creator is open.
#[derive(Default)]
pub struct Memory {
    /// The selection's tables and the state they were worked out for.
    tables: Option<(Key, Arc<Tables>)>,
    /// How lengths read: in pixels or as shares.
    pub reading: super::units::Reading,
    /// The groups the author opened or closed, by name: the same for every element. A group
    /// not in here is open when the element sets anything in it, or while it is `held`.
    pub groups: HashMap<Group, bool>,
    /// The groups of one element of a screen held open with nothing set in them, since a
    /// change in the panel took out their last setting. A group joins with a change in it and
    /// leaves once it is drawn with something set; another selection lets go of them all.
    pub held: Option<((ViewKind, ElPath), Vec<Group>)>,
    /// The header's count was clicked: every group is open and every setting drawn.
    pub everything: bool,
    /// The kinds "All settings" is open for.
    pub all: HashSet<&'static str>,
    /// What is typed in the search box; it stays while other elements are selected.
    pub search: String,
    /// Where the settings were scrolled to in the last frame, and before the search began
    /// (put back when it is cleared).
    pub scroll: f32,
    pub before_search: Option<f32>,
    /// How far the settings could be scrolled in the last frame.
    pub scroll_end: f32,
    /// How many settings of the theme's own the search finds, and for which theme state and
    /// text.
    found_in_sections: Option<((u64, u64, String), usize)>,
    /// The elements of the screen shown whose settings the search finds, and how many in
    /// each, for which theme state, screen and text.
    found_in_elements: Option<((u64, u64, ViewKind, String), FoundElements)>,
    /// A row to scroll to once (a jump to the layer that sets it).
    pub reveal: Option<String>,
    /// A row lit for a moment, with words under it (a value held to its range).
    pub flash: Option<Flash>,
    /// The section of the theme's own settings open with nothing selected (`desktop`,
    /// `desktop.controls.play`); None: the list of them.
    pub section: Option<String>,
    /// The theme file as a table, and the state of the theme it was made for.
    file: Option<((u64, u64), Arc<Table>)>,
    /// "Paste over this element" asked the system for its clipboard: the element it goes to,
    /// and the pass it asked in.
    pub paste: Option<(ElPath, u64)>,
}

/// Where the values the rows show are laid from.
pub enum Layered<'a> {
    /// An element, through the layers the preview lays on it.
    Element(&'a Tables),
    /// One of the theme's own sections: they have no layers, so a key the theme holds at
    /// other than its default is set by the theme itself.
    Section { shown: &'a Table, defaults: &'a Table },
}

/// What the rows read to mark where their values come from.
pub struct Marks<'a> {
    pub layered: Layered<'a>,
    /// The layer being edited.
    pub editing: Source,
    /// The name of the console the preview shows, for a console look's words.
    pub console: Option<String>,
}

impl Marks<'_> {
    pub fn words(&self, source: &Source) -> String {
        source.words(self.console.as_deref())
    }

    /// Every layer that sets the key at `path`, with the value it gives (`Tables::sources`).
    pub fn sources(&self, path: &str) -> Vec<(Source, Value)> {
        match &self.layered {
            Layered::Element(tables) => tables.sources(path),
            Layered::Section { shown, defaults } => value_at(shown, path)
                .filter(|v| Some(*v) != value_at(defaults, path))
                .map(|v| vec![(Source::Base, v.clone())])
                .unwrap_or_default(),
        }
    }
}

/// A row lit for a moment after something happened to it.
pub struct Flash {
    pub key: String,
    pub words: Option<String>,
    pub until: std::time::Instant,
}

impl Flash {
    /// Lit for this long.
    pub const FOR: std::time::Duration = std::time::Duration::from_millis(1500);

    pub fn new(key: &str, words: Option<String>) -> Flash {
        Flash { key: key.to_string(), words, until: std::time::Instant::now() + Flash::FOR }
    }

    /// The row at `key` is lit now.
    pub fn lights(&self, key: &str) -> bool {
        self.key == key && std::time::Instant::now() < self.until
    }
}

/// A state of a theme and a selection: the document and its revision, the view, the element,
/// the layer being edited and what the preview lays on it.
#[derive(Clone, PartialEq)]
struct Key {
    serial: u64,
    rev: u64,
    view: ViewKind,
    path: ElPath,
    layer: Layer,
    shown: Shown,
}

impl Memory {
    /// The row to scroll to in this frame: none while a mouse button is held, so the settings
    /// never move under a press and a click lands on what was drawn under the pointer.
    pub fn reveal_now(&self, ctx: &egui::Context) -> Option<&str> {
        self.reveal.as_deref().filter(|_| !ctx.input(|i| i.pointer.any_down()))
    }

    /// The theme file as a table, every key written, made again only when the theme changed.
    pub fn file_table(&mut self, doc: &Doc) -> Arc<Table> {
        let key = (doc.serial, doc.rev);
        if let Some((k, t)) = &self.file
            && *k == key
        {
            return t.clone();
        }
        let t = Arc::new(match Value::try_from(&doc.file) {
            Ok(Value::Table(t)) => t,
            _ => Table::new(),
        });
        self.file = Some((key, t.clone()));
        t
    }

    /// Where to scroll the settings to this frame: back to where they were before a search
    /// that was just cleared.
    pub fn scroll_back(&mut self, searching: bool) -> Option<f32> {
        match (searching, self.before_search) {
            (true, None) => {
                self.before_search = Some(self.scroll);
                None
            }
            (false, Some(y)) => {
                self.before_search = None;
                Some(y)
            }
            _ => None,
        }
    }

    /// How many settings of the theme's own sections `text` finds in `doc`, worked out again
    /// only when the theme or the text changed.
    pub fn found_in_sections(&mut self, doc: &Doc, text: &str) -> usize {
        let key = (doc.serial, doc.rev, text.to_string());
        if let Some((k, n)) = &self.found_in_sections
            && *k == key
        {
            return *n;
        }
        let n = match (super::search::Query::new(text), Value::try_from(&doc.file)) {
            (Some(q), Ok(Value::Table(t))) => super::search::in_sections(&q, &t),
            _ => 0,
        };
        self.found_in_sections = Some((key, n));
        n
    }

    /// The elements of the screen `view` whose settings `text` finds (`search::in_elements`),
    /// worked out again only when the theme, the screen or the text changed.
    pub fn found_in_elements(&mut self, doc: &Doc, view: ViewKind, text: &str) -> FoundElements {
        let key = (doc.serial, doc.rev, view, text.to_string());
        if let Some((k, found)) = &self.found_in_elements
            && *k == key
        {
            return found.clone();
        }
        let found = match (super::search::Query::new(text), doc.file.view(view)) {
            (Some(q), Some(v)) => super::search::in_elements(&q, &v.elements),
            _ => Vec::new(),
        };
        let found = Arc::new(found);
        self.found_in_elements = Some((key, found.clone()));
        found
    }

    /// The tables of the element at `path`, worked out again only when the theme, the
    /// selection, the layer or what the preview shows has changed since the last call.
    pub fn tables(
        &mut self,
        doc: &Doc,
        view: ViewKind,
        path: &ElPath,
        layer: &Layer,
        shown: &Shown,
    ) -> Option<Arc<Tables>> {
        let key = Key {
            serial: doc.serial,
            rev: doc.rev,
            view,
            path: path.clone(),
            layer: layer.clone(),
            shown: shown.clone(),
        };
        if let Some((k, t)) = &self.tables
            && *k == key
        {
            return Some(t.clone());
        }
        let t = Arc::new(Tables::new(&doc.file, view, path, layer, shown)?);
        self.tables = Some((key, t.clone()));
        Some(t)
    }
}

#[cfg(test)]
mod tests;
