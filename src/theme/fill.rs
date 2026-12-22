//! Fill: where a theme's references become the values it draws with.
//!
//! A colour or a length of the format may name a `[palette]` entry instead of holding a
//! literal (`color = "@accent"`, `gap = "@gap"`, spec §1.7). The loader reads the name into the
//! value (`Ref`), and this
//! is the one walk that puts the entry's value in: at load with the theme's own palette, again
//! with a colour scheme's palette over it, on a view when it is prepared, and in the creator
//! after every change.
//!
//! The same walk is what tells a reference field from a text field that happens to hold `"@x"`
//! (`ThemeFile::references`): a field is a reference field exactly when its type holds a `Ref`,
//! so no list of them is kept by hand anywhere.

use super::model::limits::{self, Range, Unit};
use super::model::notes::{Note, NoteKind, Notes, Wants, element_place};
use super::model::{
    Brush, Color, Common, Corners, Element, GridTiles, Palette, Ref, Shadow, Sides, TextStyle, ThemeFile, View,
};

/// Fill every reference in `file` from `palette`, with a note for each name the palette
/// hasn't got as the kind the key takes (that key keeps nothing and the Check page names it).
pub fn fill(file: &mut ThemeFile, palette: &Palette) -> Vec<Note> {
    let mut f = Fill::new(palette);
    walk(file, &mut f);
    let mut notes = f.unknown.into_vec();
    notes.extend(f.held.into_vec());
    notes
}

/// Fill one view's references, for a view a patch may have brought its own into (spec §1.10,
/// step 4). A patch is a table laid over the element's own, so a patched element comes back
/// from serde with its names and no values, and the whole view is filled again.
pub fn fill_view(view: &mut View, palette: &Palette) {
    let mut f = Fill::new(palette);
    let mut w = Walk { at: String::new(), unit: Unit::Screen, v: &mut f };
    w.view("", view, Unit::Screen);
}

/// Fill one element of a screen view and the elements inside it: the creator's view of an
/// element in a variant, a screen shape or a console look, which it rebuilds from the patch
/// like `fill_view`'s. A value changed since this fill set it is an edit, and the next fill
/// of the same element unlinks it, as in the theme's own elements.
pub fn fill_element(e: &mut Element, palette: &Palette) {
    let mut f = Fill::new(palette);
    let mut w = Walk { at: String::new(), unit: Unit::Screen, v: &mut f };
    elements(&mut w, "", std::slice::from_mut(e));
}

/// `fill_element` for an element of a desktop part, whose lengths are points: the renderer's
/// copy of one with a state laid over it. Its texts without a size take `body`.
pub fn fill_desktop_element(e: &mut Element, palette: &Palette, body: f32) {
    for v in [&mut Fill::new(palette) as &mut dyn Visit, &mut BodySize { size: body, color: palette.text }] {
        let mut w = Walk { at: String::new(), unit: Unit::Points, v };
        elements(&mut w, "", std::slice::from_mut(e));
    }
}

/// Give every text of a desktop part's `view` that has no size of its own the size `body`. It is
/// for the renderer's copy of the view: the theme's own keeps the key unset.
pub fn size_desktop_texts(view: &mut View, palette: &Palette, body: f32) {
    let mut v = BodySize { size: body, color: palette.text };
    let mut w = Walk { at: String::new(), unit: Unit::Points, v: &mut v };
    w.view("", view, Unit::Points);
}

/// The load's fill: the theme's own `[palette]`, no choices (spec §1.10, step 1). It is also
/// the creator's fill after every change, which is where the edit finding earns its keep: a
/// value that differs from what the last fill set has been typed in, and its key stops
/// following the palette.
pub fn load(file: &mut ThemeFile) -> Vec<Note> {
    let palette = file.palette.clone();
    fill(file, &palette)
}

/// A theme as plain values: every reference resolved to the value it draws and its name
/// dropped, every text style standing on its own.
///
/// The importer lays a Playnite theme over one of Lodestar's built-ins, and what it writes is
/// a theme of its own: it works out every colour and size from the package, so its base holds
/// no name of a palette entry or of a style that the import's own palette would change under
/// it.
pub fn flatten(file: &mut ThemeFile) {
    let palette = file.palette.clone();
    fill(file, &palette);
    walk(file, &mut Freeze);
}

/// What a walk does at each reference.
trait Visit {
    fn color(&mut self, at: &str, key: &str, r: &mut Ref<Color>);
    /// `range`: the values the key may take, for the keys that have one (§14.6 rule 4). A
    /// literal was already held to it on the table; a number that comes from the palette is
    /// held here.
    fn number(&mut self, at: &str, key: &str, r: &mut Ref<f32>, range: Option<Range>);

    /// A table that may take its keys from another by name (`model/based.rs`).
    fn based(&mut self, _style: &mut TextStyle) {}

    /// The style of the text an image shows when it has no picture.
    fn stand_in(&mut self, _style: &mut Option<TextStyle>) {}

    /// The four values of a `padding` or a `corner_radius` that come next, until
    /// `shorthand_done`, are one value written for all four sides (`padding = "@gap"`): one
    /// thing to tell its author, not four.
    fn shorthand(&mut self) {}

    fn shorthand_done(&mut self) {}
}

/// Puts each entry's value in, naming the entries the palette hasn't got.
struct Fill<'a> {
    palette: &'a Palette,
    /// The names the palette hasn't got as the kind the key takes. A list keeps its first
    /// `limits::NOTES` notes, so these are kept apart from `held`: a palette number held to
    /// the range of a thousand keys must not push a name nothing is drawn for out of the list.
    unknown: Notes,
    /// The palette numbers held to a key's range.
    held: Notes,
    /// In a shorthand of one value for all four sides: whether its note is made. The four
    /// values are the same, so they make the same note, and the first stands for them.
    shorthand: Option<bool>,
}

impl<'a> Fill<'a> {
    fn new(palette: &'a Palette) -> Fill<'a> {
        Fill { palette, unknown: Notes::default(), held: Notes::default(), shorthand: None }
    }

    /// A note on `{at}{key}` in `list`. Its kind is made only when the list keeps it: past the
    /// first `limits::NOTES` a note is only counted, so a theme that makes one mistake a
    /// hundred thousand times costs a fill a count, not a hundred thousand notes thrown away.
    fn note(list: &mut Notes, shorthand: &mut Option<bool>, at: &str, key: &str, kind: impl FnOnce() -> NoteKind) {
        let (at, key) = match shorthand {
            Some(true) => return,
            // Its values are walked as `{shorthand}.{side}`: the note is the shorthand's own.
            Some(noted) => {
                *noted = true;
                (at.strip_suffix('.').unwrap_or(at), "")
            }
            None => (at, key),
        };
        list.push_with(|| Note { key: format!("{at}{key}"), kind: kind() });
    }

    /// The key `{at}{key}`, which `wants` a colour or a number, names `name`, which the
    /// palette hasn't got as one.
    fn unknown(&mut self, at: &str, key: &str, name: &str, wants: Wants) {
        let palette = self.palette;
        Fill::note(&mut self.unknown, &mut self.shorthand, at, key, || {
            let other_kind = match wants {
                Wants::Colour => palette.number_named(name).is_some(),
                Wants::Number => palette.color_named(name).is_some(),
            };
            let name = name.to_string();
            if other_kind { NoteKind::OtherKind { name, wants } } else { NoteKind::UnknownName { name, wants } }
        });
    }
}

impl Visit for Fill<'_> {
    fn shorthand(&mut self) {
        self.shorthand = Some(false);
    }

    fn shorthand_done(&mut self) {
        self.shorthand = None;
    }

    /// F7c fills a based style's other keys from `[text_styles]`; until then a base reaches
    /// nothing, so a key that differs from the defaults is one someone set, and it is the
    /// style's own (based.rs). The writer keeps exactly those.
    fn based(&mut self, style: &mut TextStyle) {
        if style.based_on.is_some() {
            let set: Vec<&'static str> = style.set_keys().collect();
            for key in set {
                style.own.add(key);
            }
        }
    }

    fn color(&mut self, at: &str, key: &str, r: &mut Ref<Color>) {
        if r.edited() {
            return r.unlink();
        }
        let Some(name) = r.name() else { return };
        match self.palette.color_named(name) {
            Some(entry) => r.fill(entry),
            None => {
                self.unknown(at, key, name, Wants::Colour);
                r.unresolved();
            }
        }
    }

    fn number(&mut self, at: &str, key: &str, r: &mut Ref<f32>, range: Option<Range>) {
        if r.edited() {
            return r.unlink();
        }
        let Some(name) = r.name() else { return };
        let Some(entry) = self.palette.number_named(name) else {
            self.unknown(at, key, name, Wants::Number);
            return r.unresolved();
        };
        let held = range.map_or(entry, |range| range.hold(entry));
        if held != entry {
            Fill::note(&mut self.held, &mut self.shorthand, at, key, || NoteKind::Clamped {
                value: f64::from(entry),
                range: range.expect("a value is held only against a range"),
                entry: Some(name.to_string()),
            });
        }
        r.fill(held);
    }
}

/// Puts Lodestar's body text size, in points, in every desktop text that sets none. A size the
/// theme sets is held to at least a point when it loads, so one below that is the model's
/// default (a share of a screen's height) or a name the palette hasn't got.
struct BodySize {
    size: f32,
    /// The colour of a picture's stand-in text without a style.
    color: Color,
}

impl Visit for BodySize {
    fn color(&mut self, _at: &str, _key: &str, _r: &mut Ref<Color>) {}

    fn number(&mut self, _at: &str, key: &str, r: &mut Ref<f32>, _range: Option<Range>) {
        if key == "font_size" && r.get() < limits::FONT_SIZE.points.min {
            r.set(self.size);
        }
    }

    fn stand_in(&mut self, style: &mut Option<TextStyle>) {
        style.get_or_insert_with(|| TextStyle { color: self.color.into(), ..TextStyle::default() });
    }
}

/// Keeps every value and drops what it came from (`flatten`).
struct Freeze;

impl Visit for Freeze {
    fn color(&mut self, _at: &str, _key: &str, r: &mut Ref<Color>) {
        r.unlink();
    }

    fn number(&mut self, _at: &str, _key: &str, r: &mut Ref<f32>, _range: Option<Range>) {
        r.unlink();
    }

    fn based(&mut self, style: &mut TextStyle) {
        style.based_on = None;
        style.own = Default::default();
    }
}

/// Collects the references a theme holds, for `ThemeFile::references`.
struct Names(Vec<(String, String)>);

impl Visit for Names {
    fn color(&mut self, at: &str, key: &str, r: &mut Ref<Color>) {
        if let Some(name) = r.name() {
            self.0.push((format!("{at}{key}"), name.to_string()));
        }
    }

    fn number(&mut self, at: &str, key: &str, r: &mut Ref<f32>, _range: Option<Range>) {
        if let Some(name) = r.name() {
            self.0.push((format!("{at}{key}"), name.to_string()));
        }
    }
}

impl ThemeFile {
    /// Every reference the theme holds: the key path a note names it by, and the `[palette]`
    /// entry it names.
    ///
    /// This is fill's own walk, so a key is listed exactly when its type holds a `Ref` — which
    /// is what tells a reference field from a text field holding `"@x"` (`text`, `path`,
    /// `visible_if` and the font values all read `"@x"` as text). The walk takes the model by
    /// `&mut` because filling writes through it; listing changes nothing, so it runs on a copy.
    ///
    /// Nothing in this version asks: it is the creator's way (C0) to show which keys follow a
    /// palette entry, and the model test's way to pin which keys can.
    #[allow(dead_code)]
    pub fn references(&self) -> Vec<(String, String)> {
        let mut names = Names(Vec::new());
        walk(&mut self.clone(), &mut names);
        names.0
    }
}

/// Walk every reference of `file`.
fn walk(file: &mut ThemeFile, v: &mut dyn Visit) {
    let mut w = Walk { at: String::new(), unit: Unit::Screen, v };
    for (name, view) in [("collections", Some(&mut file.collections)), ("games", Some(&mut file.games))]
        .into_iter()
        .chain([("details", file.details.as_mut()), ("home", file.home.as_mut())])
    {
        if let Some(view) = view {
            w.view(name, view, Unit::Screen);
        }
    }
    for part in super::DeskPart::ALL {
        if let Some(view) = file.desktop.views.get_mut(part) {
            w.view(&format!("desktop.views.{}", part.key()), view, Unit::Points);
        }
    }
    w.desktop(&mut file.desktop);
}

/// Where the walk is: the key path up to the key it is about, as notes write it (ending in the
/// separator, so `[games] title.` and `[desktop] `). It is built as the walk goes down and
/// made into a key only where a visitor asks for one.
struct Walk<'a> {
    at: String,
    /// The unit the view sizes its keys in: a desktop part's are points, a screen's fractions
    /// of its height (§1.9), and the ranges of some keys differ by unit.
    unit: Unit,
    v: &'a mut dyn Visit,
}

impl Walk<'_> {
    /// The keys of a table inside the one being walked (`style.color`).
    fn table(&mut self, key: &str, f: impl FnOnce(&mut Walk)) {
        let keep = self.at.len();
        self.at.push_str(key);
        self.at.push('.');
        f(self);
        self.at.truncate(keep);
    }

    fn color(&mut self, key: &str, r: &mut Ref<Color>) {
        self.v.color(&self.at, key, r);
    }

    /// A number with no range of its own.
    fn number(&mut self, key: &str, r: &mut Ref<f32>) {
        self.v.number(&self.at, key, r, None);
    }

    fn held(&mut self, key: &str, r: &mut Ref<f32>, range: Range) {
        self.v.number(&self.at, key, r, Some(range));
    }

    fn opt_number(&mut self, key: &str, r: Option<&mut Ref<f32>>) {
        if let Some(r) = r {
            self.number(key, r);
        }
    }

    /// The four values of a `padding`, a `margin` or a `border_width`.
    fn sides(&mut self, key: &str, s: Option<&mut Sides>) {
        if let Some(s) = s {
            self.four(key, s.each_mut());
        }
    }

    fn corners(&mut self, key: &str, c: Option<&mut Corners>) {
        if let Some(c) = c {
            self.four(key, c.each_mut());
        }
    }

    /// A side's or a corner's values, as `{key}.{side}`.
    fn four(&mut self, key: &str, values: [(&'static str, &mut Ref<f32>); 4]) {
        let one = values.iter().all(|(_, r)| **r == *values[0].1);
        if one {
            self.v.shorthand();
        }
        self.table(key, |w| {
            for (side, r) in values {
                w.number(side, r);
            }
        });
        if one {
            self.v.shorthand_done();
        }
    }

    /// A pair of numbers (`badge_gap`, `min`, `max`, a shadow's `offset`).
    fn pair(&mut self, key: &str, p: Option<&mut [Ref<f32>; 2]>) {
        if let Some(p) = p {
            self.table(key, |w| {
                for (i, r) in p.iter_mut().enumerate() {
                    w.number(&i.to_string(), r);
                }
            });
        }
    }

    fn opt_color(&mut self, key: &str, r: Option<&mut Ref<Color>>) {
        if let Some(r) = r {
            self.color(key, r);
        }
    }

    /// One colour, or every stop of a gradient.
    fn brush(&mut self, key: &str, b: &mut Brush) {
        match b {
            Brush::Solid(c) => self.color(key, c),
            Brush::Gradient(g) => self.table(key, |w| {
                for (i, stop) in g.stops.iter_mut().enumerate() {
                    w.color(&format!("stops[{i}]"), &mut stop.color);
                }
            }),
        }
    }

    fn opt_brush(&mut self, key: &str, b: Option<&mut Brush>) {
        if let Some(b) = b {
            self.brush(key, b);
        }
    }

    fn shadow(&mut self, key: &str, s: Option<&mut Shadow>) {
        if let Some(s) = s {
            let (blur, spread) = (limits::SHADOW_BLUR.of(self.unit), limits::SHADOW_SPREAD.of(self.unit));
            self.table(key, |w| {
                w.opt_color("color", s.color.as_mut());
                if let Some(r) = s.blur.as_mut() {
                    w.held("blur", r, blur);
                }
                if let Some(r) = s.spread.as_mut() {
                    w.held("spread", r, spread);
                }
                w.pair("offset", s.offset.as_mut());
            });
        }
    }

    fn text_style(&mut self, key: &str, s: &mut TextStyle) {
        self.v.based(s);
        let size = limits::FONT_SIZE.of(self.unit);
        self.table(key, |w| {
            w.color("color", &mut s.color);
            w.held("font_size", &mut s.font_size, size);
            w.held("line_spacing", &mut s.line_spacing, limits::LINE_SPACING);
            w.held("letter_spacing", &mut s.letter_spacing, limits::LETTER_SPACING);
            w.shadow("shadow", s.shadow.as_deref_mut());
        });
    }

    fn view(&mut self, name: &str, view: &mut View, unit: Unit) {
        self.at = if name.is_empty() { String::new() } else { format!("[{name}] ") };
        self.unit = unit;
        self.opt_brush("background", view.background.as_mut());
        let place = self.at.clone();
        elements(self, &place, &mut view.elements);
    }

    fn element(&mut self, e: &mut Element) {
        self.common(e.common_mut());
        match e {
            Element::Image { tint, overlay, fallback_style, shadow, .. } => {
                self.opt_brush("tint", tint.as_mut());
                self.opt_brush("overlay", overlay.as_mut());
                self.v.stand_in(fallback_style);
                if let Some(s) = fallback_style {
                    self.text_style("fallback_style", s);
                }
                self.shadow("shadow", shadow.as_deref_mut());
            }
            Element::Text { style, background, .. } => {
                self.text_style("style", style);
                self.opt_brush("background", background.as_mut());
            }
            Element::Rect { color, border_color, border_width, track, shadow, .. } => {
                self.brush("color", color);
                self.opt_color("border_color", border_color.as_mut());
                self.sides("border_width", Some(border_width));
                self.opt_color("track", track.as_mut());
                self.shadow("shadow", shadow.as_deref_mut());
            }
            Element::Carousel { item_text_style, background, selected_border, item_tint, .. } => {
                self.text_style("item_text_style", item_text_style);
                self.opt_brush("background", background.as_mut());
                self.opt_color("selected_border", selected_border.as_mut());
                self.opt_color("item_tint", item_tint.as_mut());
            }
            Element::Grid { item_text_style, selected_border, spacing, tiles, .. } => {
                self.text_style("item_text_style", item_text_style);
                self.opt_color("selected_border", selected_border.as_mut());
                self.number("spacing", spacing);
                if let Some(t) = tiles {
                    self.tiles(t);
                }
            }
            Element::TextList {
                style,
                selected_color,
                selector_color,
                favorite_color,
                selected_background,
                item_padding,
                selector_width,
                selector_offset,
                ..
            } => {
                self.text_style("style", style);
                self.opt_color("selected_color", selected_color.as_mut());
                self.opt_brush("selector_color", selector_color.as_mut());
                self.opt_color("favorite_color", favorite_color.as_mut());
                self.opt_color("selected_background", selected_background.as_mut());
                self.number("item_padding", item_padding);
                self.opt_number("selector_width", selector_width.as_mut());
                self.number("selector_offset", selector_offset);
            }
            Element::Rating { color, .. } => self.color("color", color),
            Element::DateTime { style, background, .. } => {
                self.text_style("style", style);
                self.opt_brush("background", background.as_mut());
            }
            Element::Rail { style, current_color, selector_color, background, .. } => {
                self.text_style("style", style);
                self.opt_color("current_color", current_color.as_mut());
                self.opt_brush("selector_color", selector_color.as_mut());
                self.opt_brush("background", background.as_mut());
            }
            Element::Rows { title_style, item_text_style, selected_border, spacing, row_spacing, .. } => {
                self.text_style("title_style", title_style);
                self.text_style("item_text_style", item_text_style);
                self.opt_color("selected_border", selected_border.as_mut());
                self.number("spacing", spacing);
                self.number("row_spacing", row_spacing);
            }
            Element::Badges { color, badge_gap, .. } => {
                self.opt_color("color", color.as_mut());
                self.pair("badge_gap", Some(badge_gap));
            }
            Element::Stack { background, border_color, border_width, gap, max_width, shadow, .. } => {
                self.opt_brush("background", background.as_mut());
                self.opt_color("border_color", border_color.as_mut());
                self.sides("border_width", Some(border_width));
                self.number("gap", gap);
                self.number("max_width", max_width);
                self.shadow("shadow", shadow.as_deref_mut());
            }
            Element::HelpBar { style, icon_color, background, entry_spacing, label_spacing, .. } => {
                self.text_style("style", style);
                self.opt_color("icon_color", icon_color.as_mut());
                self.opt_brush("background", background.as_mut());
                self.opt_number("entry_spacing", entry_spacing.as_mut());
                self.opt_number("label_spacing", label_spacing.as_mut());
            }
            Element::Box { keys, .. } | Element::Scroll { keys, .. } => {
                self.opt_brush("background", keys.background.as_mut());
                self.opt_color("border_color", keys.border_color.as_mut());
                self.sides("border_width", keys.border_width.as_mut());
                self.opt_number("gap", keys.gap.as_mut());
                self.shadow("shadow", keys.shadow.as_deref_mut());
            }
            Element::Slot { .. } | Element::Unknown { .. } => {}
        }
    }

    fn common(&mut self, c: &mut Common) {
        self.opt_brush("item_background", c.item_background.as_deref_mut());
        self.opt_brush("caption_background", c.caption_background.as_deref_mut());
        self.opt_color("uninstalled_scrim", c.uninstalled_scrim.as_mut());
        let glow_blur = limits::GLOW_BLUR.of(self.unit);
        if let Some(g) = &mut c.selected_glow {
            self.table("selected_glow", |w| {
                w.color("color", &mut g.color);
                w.held("blur", &mut g.blur, glow_blur);
            });
        }
        self.number("opacity", &mut c.opacity);
        let blur = limits::BLUR.of(self.unit);
        self.held("blur", &mut c.blur, blur);
        self.sides("padding", c.padding.as_deref_mut());
        self.sides("margin", c.margin.as_deref_mut());
        self.corners("corner_radius", c.corner_radius.as_deref_mut());
        self.opt_number("selected_border_width", c.selected_border_width.as_mut());
        self.opt_number("selected_radius", c.selected_radius.as_mut());
        self.pair("min", c.min.as_deref_mut());
        self.pair("max", c.max.as_deref_mut());
    }

    fn tiles(&mut self, t: &mut GridTiles) {
        self.table("tiles", |w| {
            w.opt_color("background_color", t.background_color.as_mut());
            w.opt_brush("selector_color", t.selector_color.as_mut());
            w.opt_color("image_color", t.image_color.as_mut());
            w.opt_color("selected_image_color", t.selected_image_color.as_mut());
            w.opt_color("selected_text_color", t.selected_text_color.as_mut());
            w.opt_color("selected_text_background", t.selected_text_background.as_mut());
            w.corners("corner_radius", Some(&mut t.corner_radius));
        });
    }

    /// `[desktop]`: the window's own colours, its frame and its control looks.
    fn desktop(&mut self, d: &mut super::DesktopStyle) {
        self.at = "[desktop] ".to_string();
        self.opt_color("background_dim_color", d.background_dim_color.as_mut());
        for (i, mask) in d.background_image_masks.iter_mut().enumerate() {
            self.table(&format!("background_image_masks[{i}]"), |w| {
                for (s, stop) in mask.stops.iter_mut().enumerate() {
                    w.color(&format!("stops[{s}]"), &mut stop.color);
                }
            });
        }
        for (i, layer) in d.background_image_layers.iter_mut().enumerate() {
            self.brush(&format!("background_image_layers[{i}]"), layer);
        }
        for (key, fill) in [
            ("tile_fill", d.tile_fill.as_mut()),
            ("caption_fill", d.caption_fill.as_mut()),
            ("list_fill", d.list_fill.as_mut()),
            ("card_fill", d.card_fill.as_mut()),
            ("window_gradient", d.window_gradient.as_mut()),
            ("sidebar_fill", d.sidebar_fill.as_mut()),
            ("topbar_fill", d.topbar_fill.as_mut()),
            ("details_fill", d.details_fill.as_mut()),
        ] {
            self.opt_brush(key, fill);
        }
        for (key, border) in
            [("card_border", d.card_border.as_mut()), ("selection_border", d.selection_border.as_mut())]
        {
            if let Some(b) = border {
                self.table(key, |w| w.opt_color("color", b.color.as_mut()));
            }
        }
        if let Some(r) = &mut d.rows {
            self.table("rows", |w| {
                w.opt_color("selected_fill", r.selected_fill.as_mut());
                if let Some(b) = &mut r.selected_bar {
                    w.table("selected_bar", |w| w.opt_color("color", b.color.as_mut()));
                }
                w.opt_color("selected_text", r.selected_text.as_mut());
                w.opt_color("text", r.text.as_mut());
                w.opt_color("text_uninstalled", r.text_uninstalled.as_mut());
                w.corners("corner_radius", r.corner_radius.as_mut());
            });
        }
        if let Some(s) = &mut d.frame.separators {
            self.table("frame", |w| w.table("separators", |w| w.opt_color("color", s.color.as_mut())));
        }
        if let Some(i) = &mut d.frame.inset {
            self.table("frame", |w| {
                w.table("inset", |w| {
                    w.sides("margin", i.margin.as_mut());
                    w.corners("corner_radius", i.corner_radius.as_mut());
                    w.opt_color("border_color", i.border_color.as_mut());
                })
            });
        }
        for (name, look) in d.controls.looks.iter_mut() {
            self.at = format!("[desktop.controls.{name}] ");
            self.sides("padding", look.padding.as_mut());
            self.corners("corner_radius", look.corner_radius.as_mut());
            for (key, state) in [
                ("normal", look.normal.as_mut()),
                ("hover", look.hover.as_mut()),
                ("pressed", look.pressed.as_mut()),
                ("disabled", look.disabled.as_mut()),
                ("selected", look.selected.as_mut()),
            ] {
                if let Some(s) = state {
                    self.table(key, |w| {
                        w.opt_brush("fill", s.fill.as_mut());
                        w.opt_color("text", s.text.as_mut());
                        w.opt_color("border", s.border.as_mut());
                    });
                }
            }
            self.opt_color("thumb", look.thumb.as_mut());
            self.opt_color("thumb_hover", look.thumb_hover.as_mut());
            self.opt_color("track", look.track.as_mut());
        }
    }
}

/// Every element of `els` and the elements inside it, with the place notes name it by.
fn elements(w: &mut Walk, place: &str, els: &mut [Element]) {
    for (i, e) in els.iter_mut().enumerate() {
        let at = element_place(place, i, &e.common().id);
        w.at = format!("{at}.");
        w.element(e);
        elements(w, &at, e.children_mut());
        elements(w, &at, &mut e.common_mut().item_elements);
    }
}

#[cfg(test)]
mod tests;
