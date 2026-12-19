//! How text looks: `TextStyle`, held by every element that draws text, and what a text
//! element does with text too long for its box (`Overflow`). (Re-exported from model.rs.)

use super::lenient::lenient_section;
use super::{Align, Color, Own, Ref, Shadow, Unread, VAlign};
use serde::{Deserialize, Deserializer, Serialize};

/// Text styling shared by text-bearing elements. A key it doesn't know is one it can't read
/// (`colour` for `color`): the style keeps it and the notes name it, as for a wrong value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default, deny_unknown_fields)]
pub struct TextStyle {
    /// Font name from `[fonts]` or a relative font path. None = theme regular font.
    pub font: Option<String>,
    /// Fraction of screen height.
    pub font_size: Ref<f32>,
    pub color: Ref<Color>,
    pub align: Align,
    pub valign: VAlign,
    /// Letter case it is drawn in.
    pub case: Case,
    /// Line height multiplier.
    pub line_spacing: Ref<f32>,
    /// Letter spacing in fractions of the font size.
    pub letter_spacing: Ref<f32>,
    /// Soft drop shadow behind the glyphs (legibility over artwork). Its `blur` and `offset`
    /// are drawn by a later version.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "text_shadow")]
    pub shadow: Option<Box<Shadow>>,
    /// A `[text_styles]` name whose keys this style takes, its own keys winning (`based.rs`).
    /// `style = "strong"` is the shorthand for a style with nothing of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// The keys this style set itself (`based.rs`); only a based style uses them.
    #[serde(skip)]
    pub own: Own,
    #[serde(skip)]
    pub unread: Unread,
}
lenient_section!(@drop TextStyle);

impl TextStyle {
    /// Its keys, as a file writes them.
    pub const FIELDS: [&'static str; 10] = [
        "font",
        "font_size",
        "color",
        "align",
        "valign",
        "case",
        "line_spacing",
        "letter_spacing",
        "shadow",
        "based_on",
    ];

    /// The keys that differ from a style's defaults: with a base, those are the style's own,
    /// whether the file set them or the creator did (fill adds them).
    pub(crate) fn set_keys(&self) -> impl Iterator<Item = &'static str> {
        let d = TextStyle::default();
        [
            ("font", self.font != d.font),
            ("font_size", self.font_size != d.font_size),
            ("color", self.color != d.color),
            ("align", self.align != d.align),
            ("valign", self.valign != d.valign),
            ("case", self.case != d.case),
            ("line_spacing", self.line_spacing != d.line_spacing),
            ("letter_spacing", self.letter_spacing != d.letter_spacing),
            ("shadow", self.shadow != d.shadow),
        ]
        .into_iter()
        .filter_map(|(key, set)| set.then_some(key))
    }
}

/// A based style writes its base's name and its own keys only, and the name alone when it has
/// no own keys (`style = "strong"`). One that names no base writes every key, as any section
/// does.
impl Serialize for TextStyle {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        struct Fields<'a>(&'a TextStyle);
        impl Serialize for Fields<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                TextStyle::serialize(self.0, s)
            }
        }
        let mut v = toml::Value::try_from(Fields(self)).map_err(serde::ser::Error::custom)?;
        super::lenient::shorten_floats(&mut v);
        if let toml::Value::Table(t) = &mut v {
            if let Some(base) = &self.based_on {
                t.retain(|k, _| k == "based_on" || self.own.has(k));
                if t.len() == 1 && self.unread.is_empty() {
                    return base.serialize(s);
                }
            }
            self.unread.write_into(t);
        }
        v.serialize(s)
    }
}

/// A TextStyle reads `"strong"` as `{ based_on = "strong" }`, and remembers which keys its
/// table set (`based.rs`).
impl<'de> Deserialize<'de> for TextStyle {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = <toml::Value as Deserialize>::deserialize(d)?;
        let v = match v {
            toml::Value::String(name) => {
                let mut t = toml::Table::new();
                t.insert("based_on".into(), toml::Value::String(name));
                toml::Value::Table(t)
            }
            other => other,
        };
        let own = match &v {
            toml::Value::Table(t) => Own::of(t, &TextStyle::FIELDS),
            _ => Own::default(),
        };
        let mut out = super::lenient::read_section(v, <TextStyle>::deserialize, |s| &mut s.unread)
            .map_err(serde::de::Error::custom)?;
        // Which keys are the table's own only means something against a base: a style that
        // names none holds every key itself, and the writer leaves out what a style would get
        // anyway, so remembering them would make a written style differ from the one read back.
        if out.based_on.is_some() {
            out.own = own;
        }
        Ok(out)
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font: None,
            font_size: Ref::new(0.035),
            color: Ref::new(Color::WHITE),
            align: Align::Left,
            valign: VAlign::Top,
            case: Case::None,
            line_spacing: Ref::new(1.2),
            letter_spacing: Ref::new(0.0),
            shadow: None,
            based_on: None,
            own: Own::default(),
            unread: Unread::default(),
        }
    }
}

/// What a text does when it doesn't fit its box's width. A text with no width (`size[0] = 0`)
/// is one whole line whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overflow {
    /// One line, ending in "…" when cut.
    #[default]
    Ellipsis,
    /// The lines that fit (the box's height, at most `max_lines`), the last one ending in "…"
    /// when cut.
    Wrap,
    /// Every line, moving slowly upwards when they don't fit.
    Scroll,
    /// One line cut at the box's edge. Drawn as `ellipsis` until a later version.
    Clip,
    /// One line moving sideways. Drawn as `ellipsis` until a later version.
    Ticker,
}

impl Overflow {
    /// It breaks into lines (`wrap` and `scroll`).
    pub fn wraps(self) -> bool {
        matches!(self, Overflow::Wrap | Overflow::Scroll)
    }
}

/// The letter case a text is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    /// As the text has it.
    #[default]
    None,
    Upper,
    /// Drawn as `none` until a later version.
    Lower,
    /// Each word starting with a capital. Drawn as `none` until a later version.
    Title,
    /// Small letters as small capitals. Drawn as `none` until a later version.
    SmallCaps,
}

/// A text's shadow: any shadow but one with a `spread`, which only boxes and pictures have.
fn text_shadow<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<Shadow>>, D::Error> {
    let s = Option::<Box<Shadow>>::deserialize(d)?;
    if s.as_ref().is_some_and(|s| s.spread.is_some()) {
        return Err(serde::de::Error::custom("text has no spread: a shadow's spread is for boxes and pictures"));
    }
    Ok(s)
}

impl TextStyle {
    /// The colour of the soft shadow behind the glyphs, when there is one.
    pub fn shadow_color(&self) -> Option<Color> {
        self.shadow.as_ref().map(|s| s.color.as_ref().map_or(Shadow::TEXT_COLOR, Ref::get))
    }

    /// It is drawn in capitals.
    pub fn upper(&self) -> bool {
        self.case == Case::Upper
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::model::notes::NoteKind;
    use crate::theme::{Element, ThemeFile};

    fn style_of(file: &ThemeFile) -> &TextStyle {
        file.games.elements[0].text_styles()[0].1
    }

    #[test]
    fn a_text_style_names_a_base_and_writes_its_own_keys_only() {
        let src = "[[games.elements]]\ntype = \"text\"\nid = \"t\"\nstyle = \"strong\"\n";
        let (file, notes) = ThemeFile::load(src).unwrap();
        let style = style_of(&file);
        assert_eq!(style.based_on.as_deref(), Some("strong"));
        assert!(!style.own.has("color"), "it set nothing of its own");
        // The style is its defaults until [text_styles] arrives, and the Check page says so.
        assert_eq!(style.color.get(), Color::WHITE);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].key, "[games] t.style.based_on");
        assert!(matches!(notes[0].kind, NoteKind::LaterVersion { .. }));
        // The shorthand is written back as the shorthand.
        let text = file.to_theme_toml(None).unwrap();
        assert!(text.contains("style = \"strong\""), "{text}");
        assert_eq!(ThemeFile::parse(&text).unwrap(), file);
    }

    #[test]
    fn the_keys_a_based_style_sets_itself_are_the_only_ones_it_writes() {
        let src = "[[games.elements]]\ntype = \"text\"\nid = \"t\"\n\
                   style = { based_on = \"strong\", color = \"#ffffff\", align = \"center\" }\n";
        let file = ThemeFile::parse(src).unwrap();
        let style = style_of(&file);
        // `color` is the default white, and the file still set it: a base would otherwise win.
        assert!(style.own.has("color") && style.own.has("align"));
        assert!(!style.own.has("font_size"));
        let text = file.to_theme_toml(None).unwrap();
        assert!(text.contains("based_on = \"strong\""), "{text}");
        assert!(text.contains("color = \"#ffffff\""), "{text}");
        assert!(!text.contains("font_size"), "{text}");
        assert_eq!(ThemeFile::parse(&text).unwrap(), file);

        // An edit joins the own keys at the next fill, so the writer keeps it.
        let mut edited = file.clone();
        if let Element::Text { style, .. } = &mut edited.games.elements[0] {
            style.font_size.set(0.08);
        }
        crate::theme::fill::load(&mut edited);
        let text = edited.to_theme_toml(None).unwrap();
        assert!(text.contains("font_size = 0.08"), "{text}");
        assert_eq!(ThemeFile::parse(&text).unwrap(), edited);
    }
}
