//! The settings panel's description of every theme key: one `Row` per key, saying what the key
//! is called on screen, which group it sits in, how it is edited, what unit it is in and what
//! an unset key shows. The panel is drawn from these rows, so a key the format gains is one row
//! here rather than a hand-written control.
//!
//! Rows are written once per shared block (`common`) and composed per element kind (`kinds`)
//! and per theme section (`sections`). A row's `path` is relative to the table it describes;
//! a nested table's rows (`Widget::Table`) are relative to that table.

use super::editors;
use crate::theme::limits::{ByUnit, Range, Unit as Units};

mod common;
mod kinds;
mod sections;

pub use kinds::{KINDS, Kind};

/// The first release that reads a format-3 theme: every key that exists in it is `since` this.
pub const FORMAT_3_RELEASE: &str = "0.18.2";

/// One key of a theme file, as the settings panel shows it.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The key in its table (`font_size`); a nested table's keys are relative to it.
    pub path: &'static str,
    /// One line on screen ("Text size").
    pub label: &'static str,
    pub group: Group,
    /// Up to three wrapped lines, in the row's menu; search reads it too.
    pub help: &'static str,
    pub widget: Widget,
    /// The axis or kind of the number; the panel supplies the base (pixels, points, shares).
    pub unit: Unit,
    /// What the row shows while the key is not set.
    pub ghost: Ghost,
    /// What setting an unset key puts in, as the file writes it, when that isn't its ghost
    /// (`"@border"` for a border switched on).
    pub adds: Option<&'static str>,
    /// A state ("when focused", "when hovered") may change it.
    pub overridable: bool,
    /// A theme may let players change it.
    #[expect(dead_code, reason = "players can't change a theme's settings yet")]
    pub option_target: bool,
    /// It may name a `[palette]` entry (`"@accent"`, `"@gap"`) instead of holding a value.
    pub reference: bool,
    /// The first release that reads it.
    #[expect(dead_code, reason = "saving doesn't yet say which Lodestar a theme needs")]
    pub since: &'static str,
    /// Where it does something.
    pub applies: Applies,
    /// The one row whose control keeps a fixed widget id (the bindings test hook finds it).
    pub fixed_id: Option<&'static str>,
}

impl Row {
    /// A row with the usual columns: no unit, the kind's default as its ghost, a palette name
    /// for colours only, everywhere, since the format-3 release; whether a state may change it follows
    /// `overridable_by_rule`.
    pub const fn new(path: &'static str, label: &'static str, group: Group, widget: Widget, help: &'static str) -> Row {
        Row {
            path,
            label,
            group,
            help,
            widget,
            unit: Unit::None,
            ghost: Ghost::Model,
            adds: None,
            overridable: overridable_by_rule(path, group, &widget),
            option_target: false,
            reference: matches!(widget, Widget::Color | Widget::Brush),
            since: FORMAT_3_RELEASE,
            applies: Applies::Always,
            fixed_id: None,
        }
    }

    pub const fn unit(mut self, unit: Unit) -> Row {
        self.unit = unit;
        self
    }

    pub const fn ghost(mut self, ghost: Ghost) -> Row {
        self.ghost = ghost;
        self
    }

    pub const fn adds(mut self, value: &'static str) -> Row {
        self.adds = Some(value);
        self
    }

    /// It may name a `[palette]` entry.
    pub const fn reference(mut self) -> Row {
        self.reference = true;
        self
    }

    pub const fn applies(mut self, applies: Applies) -> Row {
        self.applies = applies;
        self
    }

    pub const fn fixed_id(mut self, id: &'static str) -> Row {
        self.fixed_id = Some(id);
        self
    }

    /// A key of the theme's own sections: states are per element, so none changes it, and
    /// it names a palette entry only where `reference` says so (the palette's own colours
    /// are values).
    pub const fn section(mut self) -> Row {
        self.overridable = false;
        self.reference = false;
        self
    }
}

/// Whether a state may change a key: how a thing looks and where it is, never what it is or
/// what it holds. Paint, text, pictures, placement and size may change; the keys that make an
/// element what it is may not; any other key goes by its group.
const fn overridable_by_rule(path: &str, group: Group, widget: &Widget) -> bool {
    const NEVER: &[&str] = &[
        "type",
        "id",
        "children",
        "item_elements",
        "repeat",
        "rows",
        "action",
        "visible_if",
        "hidden_if",
        "transitions",
    ];
    const FAMILIES: &[&str] = &[
        "opacity",
        "tint",
        "brightness",
        "saturation",
        "blur",
        "shadow",
        "mask",
        "rotation",
        "rotation_origin",
        "text",
        "style",
        "item_text_style",
        "path",
        "pos",
        "size",
        "width",
        "height",
        "min",
        "max",
        "margin",
        "padding",
        "dock",
        "cell",
        "halign",
        "valign",
        "visible",
    ];
    if one_of(path, NEVER) {
        return false;
    }
    if matches!(widget, Widget::Color | Widget::Brush) || one_of(path, FAMILIES) {
        return true;
    }
    matches!(group, Group::Look | Group::Place | Group::WhenItShows)
}

const fn one_of(s: &str, list: &[&str]) -> bool {
    let mut i = 0;
    while i < list.len() {
        if same(s, list[i]) {
            return true;
        }
        i += 1;
    }
    false
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The eight groups of the panel, always in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    /// Named after the kind ("Carousel", "Text"): what makes the element what it is.
    Own,
    /// What one item of a list looks like.
    Items,
    Look,
    Place,
    WhenItShows,
    Motion,
    /// What clicking or resting the pointer on it does (desktop parts).
    DoesSomething,
    /// Keys Lodestar doesn't use, and values it couldn't read.
    Kept,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Own,
        Group::Items,
        Group::Look,
        Group::Place,
        Group::WhenItShows,
        Group::Motion,
        Group::DoesSomething,
        Group::Kept,
    ];

    /// Its heading; the first group is headed by the kind's own name.
    pub fn title(self, own: &'static str) -> &'static str {
        match self {
            Group::Own => own,
            Group::Items => "Items",
            Group::Look => "Look",
            Group::Place => "Place",
            Group::WhenItShows => "When it shows",
            Group::Motion => "Motion",
            Group::DoesSomething => "Does something",
            Group::Kept => "Kept from the file",
        }
    }
}

/// How a key is edited.
#[derive(Clone, Copy, Debug)]
pub enum Widget {
    Number {
        range: Limit,
        step: f32,
    },
    /// Two numbers (`pos`, `size`).
    Points2,
    /// One number, or four sides (`padding`).
    Sides4,
    /// One number, or four corners (`corner_radius`).
    Corners4,
    Text,
    /// Text that may hold values like `{game.name}`.
    Binding,
    /// `visible_if` / `hidden_if`.
    Condition,
    /// A picture: a theme file or a value like `{art.cover}`.
    Picture,
    /// Pictures tried in order until one gives a picture.
    Chain,
    Font,
    Color,
    /// A colour or a gradient.
    Brush,
    Bool,
    /// (the word in the file, the words on screen).
    Choice(&'static [(&'static str, &'static str)]),
    /// A key written in a short form or a long one (`style = "name"` or a whole table).
    Shorthand(&'static Widget, &'static Widget),
    Table(&'static [Row]),
    List(&'static Widget),
    /// Entries under names of the theme's own (`icons`, `[desktop.controls]`).
    Map(&'static Widget),
    /// Elements inside this one: each is selected and edited on its own.
    Children,
    /// A hand-made editor, registered by name in `editors`; until one is, the key is edited
    /// with `fallback`.
    #[cfg_attr(not(test), expect(dead_code, reason = "no row asks for a hand-made editor yet"))]
    Editor {
        name: &'static str,
        fallback: &'static Widget,
    },
}

impl Widget {
    /// The widget that draws the key: a registered editor, or what its type takes.
    pub fn drawn(&self) -> &Widget {
        match self {
            Widget::Editor { name, fallback } if editors::editor(name).is_none() => fallback.drawn(),
            w => w,
        }
    }

    /// The rows of the table the key holds in its long form, for its sub-panel.
    pub fn table(&self) -> Option<&'static [Row]> {
        match self {
            Widget::Table(rows) => Some(rows),
            Widget::Brush => Some(common::GRADIENT),
            Widget::Shorthand(_, long) => long.table(),
            Widget::Editor { fallback, .. } => fallback.table(),
            _ => None,
        }
    }
}

impl Widget {
    /// Which of the four values a side (`left`) or a corner (`top_left`) of a four-value key
    /// is, in the order the file writes them.
    pub fn side(&self, word: &str) -> Option<usize> {
        let order: &[&str] = match self.drawn() {
            Widget::Sides4 => &["left", "top", "right", "bottom"],
            Widget::Corners4 => &["top_left", "top_right", "bottom_right", "bottom_left"],
            _ => return None,
        };
        order.iter().position(|w| *w == word)
    }

    /// The long form of `short`, a value in the key's short form, losing nothing: one number
    /// four times, a colour as a gradient of that one colour, a style's name as a style based
    /// on it, a shadow's colour as a shadow of that colour. None when the key has no long form
    /// or the value isn't its short form.
    pub fn long_form(&self, short: &toml::Value) -> Option<toml::Value> {
        use toml::Value;
        let table = |key: &str, v: Value| Value::Table(toml::Table::from_iter([(key.to_string(), v)]));
        match (self.drawn(), short) {
            (Widget::Sides4 | Widget::Corners4, Value::Integer(_) | Value::Float(_) | Value::String(_)) => {
                Some(Value::Array(vec![short.clone(); 4]))
            }
            (Widget::Brush, Value::String(_)) => {
                let stop = |at: f64| Value::Array(vec![short.clone(), Value::Float(at)]);
                Some(table("stops", Value::Array(vec![stop(0.0), stop(1.0)])))
            }
            (Widget::Shorthand(_, long), Value::Boolean(true))
                if long.table().is_some_and(|rows| same_rows(rows, common::TILE)) =>
            {
                Some(Value::Table(toml::Table::new()))
            }
            (Widget::Shorthand(_, long), Value::String(_) | Value::Integer(_) | Value::Float(_)) => {
                let rows = long.table()?;
                let into = common::SHORT_FORM_KEYS.iter().find(|(r, _)| same_rows(r, rows))?.1;
                Some(table(into, short.clone()))
            }
            _ => None,
        }
    }
}

/// The two lists are the same table's rows. Not by address: a table's rows reached through
/// a row built by a `const fn` may be a copy.
fn same_rows(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.path == b.path)
}

/// A switch between a key's two forms, as the row's menu offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub words: &'static str,
    /// The value in the other form.
    pub to: toml::Value,
    /// Switching loses something: what to say before doing it.
    pub asks: Option<String>,
}

impl Widget {
    /// What the menu calls switching to the long form and back.
    fn form_words(&self) -> Option<(&'static str, &'static str)> {
        Some(match self.drawn() {
            Widget::Sides4 => ("Change to four sides", "Change back to one number"),
            Widget::Corners4 => ("Change to four corners", "Change back to one number"),
            Widget::Brush => ("Change to a gradient", "Change back to one colour"),
            Widget::Shorthand(_, long) => match long.table()? {
                rows if same_rows(rows, common::TEXT_STYLE) => {
                    ("Change to a style of its own", "Change back to a named style")
                }
                rows if same_rows(rows, common::TILE) => {
                    ("Change to a tile of its own", "Change back to the usual tile")
                }
                rows if same_rows(rows, common::LIMITED_TRACK) => {
                    ("Change to a size with limits", "Change back to a size alone")
                }
                rows if common::SHORT_FORM_KEYS.iter().any(|(r, _)| same_rows(r, rows)) => {
                    ("Change to a whole shadow", "Change back to a colour alone")
                }
                _ => return None,
            },
            _ => return None,
        })
    }

    /// `long`, a value in the key's long form, in its short form, and what switching would
    /// lose (None: nothing).
    pub fn short_form(&self, long: &toml::Value) -> Option<(toml::Value, Option<String>)> {
        use toml::Value;
        let said = |v: &Value| v.as_str().map_or_else(|| v.to_string(), |s| format!("“{s}”"));
        match (self.drawn(), long) {
            (Widget::Sides4 | Widget::Corners4, Value::Array(four)) if four.len() == 4 => {
                let first = four[0].clone();
                let corner = if matches!(self.drawn(), Widget::Corners4) { "top-left" } else { "left" };
                let asks = four.iter().any(|v| *v != first).then(|| {
                    format!("These four are not the same. Keeping the {corner}, {}. Switch anyway?", said(&first))
                });
                Some((first, asks))
            }
            (Widget::Brush, Value::Table(t)) => {
                let stops = t.get("stops")?.as_array()?;
                let colour = |v: &Value| v.as_array().and_then(|s| s.first()).cloned();
                let first = colour(stops.first()?)?;
                let more = stops.iter().any(|s| colour(s).as_ref() != Some(&first)) || t.len() > 1;
                let asks = more.then(|| {
                    format!(
                        "This gradient is more than one colour. Keeping the first, {}. Switch anyway?",
                        said(&first)
                    )
                });
                Some((first, asks))
            }
            (Widget::Shorthand(_, long), Value::Table(t)) => {
                let rows = long.table()?;
                if same_rows(rows, common::TILE) {
                    let asks =
                        (!t.is_empty()).then(|| "This tile has settings of its own. Leave them out?".to_string());
                    return Some((Value::Boolean(true), asks));
                }
                let into = common::SHORT_FORM_KEYS.iter().find(|(r, _)| same_rows(r, rows))?.1;
                let kept = t.get(into)?.clone();
                let label = rows.iter().find(|r| r.path == into).map_or(into, |r| r.label).to_lowercase();
                let asks = (t.len() > 1).then(|| {
                    format!("This sets more than its {label}. Keeping only that, {}. Switch anyway?", said(&kept))
                });
                Some((kept, asks))
            }
            _ => None,
        }
    }

    /// The switch the row's menu offers for a key holding `now`: to the long form, filling
    /// every part from the short one, or back to the short form.
    pub fn switch(&self, now: &toml::Value) -> Option<Switch> {
        let (up, down) = self.form_words()?;
        if let Some(to) = self.long_form(now) {
            return Some(Switch { words: up, to, asks: None });
        }
        let (to, asks) = self.short_form(now)?;
        Some(Switch { words: down, to, asks })
    }
}

/// The row of the key at `path` (`item_text_style.font_size`, `padding.left`,
/// `controls.play.fill`) among `rows`, through the tables they hold: a side or a corner of a
/// four-value key is that key's row, and a map's entry name is passed over.
pub fn row_at(rows: &[&'static Row], path: &str) -> Option<&'static Row> {
    let (head, rest) = path.split_once('.').map_or((path, None), |(h, r)| (h, Some(r)));
    let row = *rows.iter().find(|r| r.path == head)?;
    let Some(rest) = rest else { return Some(row) };
    let (inner, rest) = match row.widget.drawn() {
        w if w.side(rest).is_some() => return Some(row),
        Widget::Map(entry) => match rest.split_once('.') {
            Some((_, rest)) => (entry.table()?, rest),
            None => return Some(row),
        },
        w => (w.table()?, rest),
    };
    row_at(&inner.iter().collect::<Vec<_>>(), rest)
}

/// A row's measures, in points: its label column, a control beside the label, a control on
/// a line of its own (the label above it), and the label's text size. A nested table's rows
/// are indented, their label column narrower by `INDENT` per level.
pub const LABEL_WIDTH: f32 = 100.0;
pub const INLINE_WIDTH: f32 = 180.0;
pub const WIDE_WIDTH: f32 = 346.0;
pub const INDENT: f32 = 14.0;
pub const LABEL_SIZE: f32 = 12.5;

/// How a control sits in its row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// Beside the label, this wide.
    Inline(f32),
    /// On a line of its own: text that may hold values, a picture or a list of them, a
    /// condition.
    Wide,
}

impl Widget {
    pub fn form(&self) -> Form {
        match self.drawn() {
            Widget::Number { .. } => Form::Inline(72.0),
            Widget::Points2 => Form::Inline(152.0),
            Widget::Bool => Form::Inline(24.0),
            Widget::Binding | Widget::Condition | Widget::Picture | Widget::Chain => Form::Wide,
            _ => Form::Inline(INLINE_WIDTH),
        }
    }
}

/// The values a number may take.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    /// The model holds the key to this range when a theme loads (a `limits` const).
    Model(Range),
    /// The same, with a range per unit of the view (`limits::FONT_SIZE`).
    ModelByUnit(ByUnit),
    /// The model doesn't hold it: the control stops at these ends.
    Widget(Range),
    None,
}

impl Limit {
    /// The range the model holds the key to in a view sized in `unit`.
    pub fn held(self, unit: Units) -> Option<Range> {
        match self {
            Limit::Model(range) => Some(range),
            Limit::ModelByUnit(by) => Some(by.of(unit)),
            Limit::Widget(_) | Limit::None => None,
        }
    }
}

/// What an unset key shows.
#[derive(Clone, Copy, Debug)]
pub enum Ghost {
    /// The kind's default, read from a bare element of the kind.
    Model,
    /// The value drawn when the key is unset, which lives in code rather than in the model's
    /// defaults, and where.
    Drawn {
        value: &'static str,
        /// Read by whoever moves that value, to change the row with it.
        #[expect(dead_code, reason = "it is for the people who change the code, not the panel")]
        source: &'static str,
    },
    /// Unset means "none" or "automatic": the dim word.
    Absent(&'static str),
}

/// The kind of value a number is. Lengths say only their axis; the panel supplies the base
/// from where the element sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Length(Axis),
    /// An array whose entries differ (`pos`: across, then down).
    Each(&'static [Unit]),
    /// Fractions of the font size.
    FontSizes,
    /// A multiplier.
    Factor,
    /// A share from 0 to 1.
    Fraction,
    Degrees,
    Ms,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Horizontal sizes and positions.
    X,
    /// Vertical ones.
    Y,
    /// Every other length (font sizes, gaps, corners).
    Any,
}

/// Where a key does something.
#[derive(Clone, Copy, Debug)]
pub enum Applies {
    Always,
    /// Only for an element inside a box or a scroll box.
    InBox,
    /// Only for an element inside a stack.
    InStack,
    /// Only where the element places itself: not inside a stack, which places it.
    Placed,
    /// Only in the desktop window's parts.
    DesktopView,
    /// Only on the theme itself, not in a variant, screen shape or console look.
    BaseOnly,
    /// Only while the key named (a sibling) passes the test.
    While(&'static str, Test),
    /// Lodestar writes it; the panel shows it with the reason and never changes it.
    ReadOnly(&'static str),
}

/// What holds the element being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parent {
    /// The view itself: it places itself on the screen.
    Screen,
    Stack,
    /// A box or a scroll box.
    Box,
    /// A list's item: it is drawn over each item.
    Item,
}

/// Where the element being edited sits, and which layer is being edited.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub parent: Parent,
    /// In one of the desktop window's parts.
    pub desktop: bool,
    /// Edits go to the theme itself, not a variant, screen shape or console look.
    pub base: bool,
}

/// Whether a row does something where the element sits.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Applies,
    /// It does nothing here whatever its value: the panel leaves it out (search finds it,
    /// with the reason).
    Absent(String),
    /// It does nothing now, or can't be changed here: drawn greyed, with the reason.
    Greyed(String),
}

impl Row {
    /// Whether the row does something for an element at `place`. `rows` are the element's
    /// rows, `set` its table as the file holds it and `defaults` its kind's defaults, for a
    /// row that depends on another key's value.
    pub fn verdict(&self, place: Place, rows: &[&Row], set: &toml::Table, defaults: &toml::Table) -> Verdict {
        let absent = |why: &str| Verdict::Absent(why.to_string());
        match self.applies {
            Applies::Always => Verdict::Applies,
            Applies::InBox if place.parent != Parent::Box => absent("takes effect when this sits in a box"),
            Applies::InStack if place.parent != Parent::Stack => absent("takes effect when this sits in a stack"),
            Applies::Placed if place.parent == Parent::Stack => absent("the stack it sits in places it"),
            Applies::DesktopView if !place.desktop => absent("takes effect in the desktop window's parts"),
            Applies::BaseOnly if !place.base => Verdict::Greyed("only the theme itself names its elements".to_string()),
            Applies::ReadOnly(why) => Verdict::Greyed(why.to_string()),
            Applies::While(key, test) => {
                let value = set.get(key).or_else(|| defaults.get(key));
                if test.passes(value) {
                    return Verdict::Applies;
                }
                let sibling = rows.iter().find(|r| r.path == key);
                let label = sibling.map_or(key, |r| r.label);
                Verdict::Greyed(match test {
                    Test::Set => format!("Only used when {label} is set"),
                    Test::OneOf(words) => format!("Only used when {label} is {}", said(sibling, words)),
                    Test::NoneOf(words) => format!("Not used when {label} is {}", said(sibling, words)),
                })
            }
            Applies::InBox | Applies::InStack | Applies::Placed | Applies::DesktopView | Applies::BaseOnly => {
                Verdict::Applies
            }
        }
    }
}

impl Test {
    fn passes(self, value: Option<&toml::Value>) -> bool {
        let word = |v: &toml::Value| match v {
            toml::Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        match self {
            Test::Set => value.is_some_and(|v| v.as_str() != Some("")),
            Test::OneOf(words) => value.is_some_and(|v| words.contains(&word(v).as_str())),
            Test::NoneOf(words) => !value.is_some_and(|v| words.contains(&word(v).as_str())),
        }
    }
}

/// `words` as the sibling's control says them: "“On a curve” or “Wheel, down”", "off".
fn said(sibling: Option<&&Row>, words: &[&str]) -> String {
    let on_screen = |w: &str| match sibling.map(|r| &r.widget) {
        Some(Widget::Choice(c)) => c.iter().find(|(v, _)| *v == w).map_or(w, |(_, l)| *l).to_string(),
        Some(Widget::Bool) if w == "true" => "on".to_string(),
        Some(Widget::Bool) if w == "false" => "off".to_string(),
        _ => w.to_string(),
    };
    let all: Vec<String> = words.iter().map(|w| format!("“{}”", on_screen(w))).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

/// A test on a sibling key's value, as the file writes it.
#[derive(Clone, Copy, Debug)]
pub enum Test {
    OneOf(&'static [&'static str]),
    NoneOf(&'static [&'static str]),
    /// The sibling is set.
    Set,
}

/// The rows of an element kind (`"carousel"`), in the panel's order.
pub fn rows_for_kind(kind: &str) -> Vec<&'static Row> {
    kinds::kind(kind).map(kinds::Kind::rows).unwrap_or_default()
}

/// The theme's own sections that have rows of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(dead_code, reason = "the theme's own sections aren't drawn from rows yet")]
pub enum Section {
    Theme,
    Palette,
    Fonts,
    /// A view's own keys (its background, its scaling).
    View,
    Desktop,
}

/// The rows of one of the theme's own sections.
#[cfg_attr(not(test), expect(dead_code, reason = "the theme's own sections aren't drawn from rows yet"))]
pub fn rows_for_section(section: Section) -> &'static [Row] {
    match section {
        Section::Theme => sections::THEME,
        Section::Palette => sections::PALETTE,
        Section::Fonts => sections::FONTS,
        Section::View => sections::VIEW,
        Section::Desktop => sections::DESKTOP,
    }
}

/// The rows of the whole file, one per section; each section's rows are its table's.
pub fn rows_for_file() -> &'static [Row] {
    sections::THEME_FILE
}

#[cfg(test)]
pub(super) mod tests;
