//! The settings panel's description of every theme key: one `Row` per key, saying what the key
//! is called on screen, which group it sits in, how it is edited, what unit it is in and what
//! an unset key shows. The panel is drawn from these rows, so a key the format gains is one row
//! here rather than a hand-written control.
//!
//! Rows are written once per shared block (`common`) and composed per element kind (`kinds`)
//! and per theme section (`sections`). A row's `path` is relative to the table it describes;
//! a nested table's rows (`Widget::Table`) are relative to that table.
#![expect(dead_code, reason = "the settings panel is not drawn from these rows yet")]

use super::editors;
use crate::theme::limits::{ByUnit, Range};

mod common;
mod kinds;
mod sections;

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
    pub option_target: bool,
    /// It may name a `[palette]` entry (`"@accent"`, `"@gap"`) instead of holding a value.
    pub reference: bool,
    /// The first release that reads it.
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
    /// On a line of its own: text that may hold values, a picture, a condition.
    Wide,
}

impl Widget {
    pub fn form(&self) -> Form {
        match self.drawn() {
            Widget::Number { .. } => Form::Inline(72.0),
            Widget::Points2 => Form::Inline(152.0),
            Widget::Bool => Form::Inline(24.0),
            Widget::Binding | Widget::Condition | Widget::Picture => Form::Wide,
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

/// What an unset key shows.
#[derive(Clone, Copy, Debug)]
pub enum Ghost {
    /// The kind's default, read from a bare element of the kind.
    Model,
    /// The value drawn when the key is unset, which lives in code rather than in the model's
    /// defaults, and where.
    Drawn { value: &'static str, source: &'static str },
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
    /// Only in the desktop window's parts.
    DesktopView,
    /// Only on the theme itself, not in a variant, screen shape or console look.
    BaseOnly,
    /// Only while the key named (a sibling) passes the test.
    While(&'static str, Test),
    /// Lodestar writes it; the panel shows it with the reason and never changes it.
    ReadOnly(&'static str),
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
pub enum Section {
    Theme,
    Palette,
    Fonts,
    /// A view's own keys (its background, its scaling).
    View,
    Desktop,
}

/// The rows of one of the theme's own sections.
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
mod tests;
