//! The theme's own settings, shown with nothing selected: its details, palette, fonts, the
//! desktop window and the rest, a line each, each opening to its rows (one of the window's
//! controls one level further). They belong to the theme itself, whichever layer is edited.

use super::super::super::Pal;
use super::super::doc::Doc;
use super::super::fields::{self, INDENT, Row, Widget};
use super::super::ops::{self, keys};
use super::super::widgets::{heading, note};
use super::super::{Banner, CreatorDlg};
use super::controls::{Edit, Panel};
use super::{kept, layers, row, search, units};
use crate::theme::{FontScale, ThemeFile};
use egui::{Id, RichText, Ui};
use std::collections::HashMap;
use std::sync::OnceLock;
use toml::{Table, Value};

/// The sections listed: the screens are changed by selecting on them, and variants, screen
/// shapes and console looks on their own page.
const LISTED: [&str; 8] =
    ["theme", "palette", "fonts", "desktop", "sounds", "music", "color_schemes", "collection_art"];

/// What an open section shows: its rows, where their values are in the file (`desktop`,
/// `desktop.controls.play`, or the file itself for a list of the theme's own), and its heading.
struct Open {
    rows: &'static [Row],
    at: String,
    title: String,
}

/// The rows the file's path `path` opens to, or None for a path that opens nothing.
fn open_at(path: &str) -> Option<Open> {
    let file: Vec<&'static Row> = fields::rows_for_file().iter().collect();
    let row = fields::row_at(&file, path)?;
    let name = path.rsplit('.').next().unwrap_or(path);
    let title = if row.path == path { row.label.to_string() } else { name.to_string() };
    match (row.widget, row.path == path) {
        (Widget::Table(rows), true) => Some(Open { rows, at: path.to_string(), title }),
        (Widget::Map(entry), false) if name != row.path => {
            Some(Open { rows: entry.table()?, at: path.to_string(), title })
        }
        (_, true) => Some(Open { rows: std::slice::from_ref(row), at: String::new(), title }),
        _ => None,
    }
}

/// The section a key of the theme's own (`desktop.controls.play.fill`) is shown in, and the
/// key within it.
pub fn section_of(key: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = key.split('.').collect();
    for n in (1..parts.len()).rev() {
        let path = parts[..n].join(".");
        if let Some(open) = open_at(&path) {
            let rest = if open.at.is_empty() { key.to_string() } else { parts[n..].join(".") };
            return Some((path, rest));
        }
    }
    open_at(key).map(|o| (key.to_string(), if o.at.is_empty() { key.to_string() } else { String::new() }))
}

/// The theme file as a table, every key written (not only those away from their defaults).
fn table_of(file: &ThemeFile) -> Table {
    match Value::try_from(file) {
        Ok(Value::Table(t)) => t,
        _ => Table::new(),
    }
}

/// A theme with nothing set, as a table: what each key of the theme's own shows unset. The
/// desktop window's text sizes, unset, are Lodestar's own.
fn defaults() -> &'static Table {
    static DEFAULTS: OnceLock<Table> = OnceLock::new();
    DEFAULTS.get_or_init(|| {
        let mut file = ThemeFile::default();
        file.desktop.font_scale = Some(FontScale::default());
        table_of(&file)
    })
}

/// The table at the dotted path `at` of `t` (`t` itself for an empty path).
fn table_at<'a>(t: &'a Table, at: &str) -> Option<&'a Table> {
    if at.is_empty() {
        return Some(t);
    }
    layers::value_at(t, at).and_then(Value::as_table)
}

/// The theme's own settings: the list of sections, or the one open. `desktop_theme` names the
/// theme the desktop window uses, when that isn't this one.
pub fn show(ui: &mut Ui, d: &mut CreatorDlg, desktop_theme: Option<&str>, pal: &Pal) {
    if let Some(key) = d.insp.reveal.clone()
        && let Some((section, rest)) = section_of(&key)
    {
        d.insp.section = Some(section);
        d.insp.reveal = Some(rest);
    }
    match d.insp.section.clone().and_then(|path| Some((open_at(&path)?, path))) {
        Some((open, path)) => {
            if let Some(words) = shown_where(&open.at, desktop_theme) {
                note(ui, &words, pal);
            }
            section(ui, d, &path, open, pal)
        }
        None => list(ui, d, pal),
    }
}

/// A line per section, saying how much of it the theme sets, or how much a search finds;
/// while searching, the elements of the screen it finds settings of come first.
fn list(ui: &mut Ui, d: &mut CreatorDlg, pal: &Pal) {
    let query = search::Query::new(&d.insp.search);
    if query.is_some() {
        on_this_screen(ui, d, pal);
    }
    let Some(doc) = d.doc.as_ref() else { return };
    heading(ui, "The theme's own settings", pal);
    let file = d.insp.file_table(doc);
    for row in fields::rows_for_file().iter().filter(|r| LISTED.contains(&r.path)) {
        let Some(open) = open_at(row.path) else { continue };
        let Some(words) = summary(&file, query.as_ref(), &open) else { continue };
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(format!("▸ {}", row.label)).small()).on_hover_text(row.help).clicked() {
                d.insp.section = Some(row.path.to_string());
            }
            ui.label(RichText::new(words).size(11.0).color(pal.dim));
        });
    }
}

/// The elements of the screen shown whose settings the search finds, a line each, which
/// selects the element with the search kept.
fn on_this_screen(ui: &mut Ui, d: &mut CreatorDlg, pal: &Pal) {
    let Some(doc) = d.doc.as_ref() else { return };
    let found = d.insp.found_in_elements(doc, d.view, &d.insp.search.clone());
    let Some(els) = doc.file.view(d.view).map(|v| v.elements.as_slice()).filter(|_| !found.is_empty()) else {
        return;
    };
    heading(ui, "Elements on this screen", pal);
    if found.len() > kept::SHOWN {
        note(ui, &format!("The first {} of {}; select an element to search it.", kept::SHOWN, found.len()), pal);
    }
    let mut select = None;
    for (p, n) in found.iter().take(kept::SHOWN) {
        let Some(e) = ops::get(els, p) else { continue };
        let name = match e.common().name.trim() {
            "" => ops::summary(e),
            name => name.to_string(),
        };
        ui.horizontal(|ui| {
            ui.add_space(INDENT * p.sub.len() as f32);
            if ui.add(egui::Button::new(format!("▸ {name}")).small()).clicked() {
                select = Some(p.clone());
            }
            let words = format!("{} · {n} found", ops::kind_word(e));
            ui.label(RichText::new(words).size(11.0).color(pal.dim));
        });
    }
    if select.is_some() {
        d.sel = select;
    }
}

/// How much of the section `open` the theme sets, or how much of it `query` finds: None when
/// a search finds nothing there. A row is set as its own line says it is: the file holds a
/// value for it, and not the one it would have anyway.
fn summary(file: &Table, query: Option<&search::Query>, open: &Open) -> Option<String> {
    let table = table_at(file, &open.at);
    match (query, table) {
        (Some(q), Some(t)) => match search::in_section(q, open.rows, t).len() {
            0 => None,
            n => Some(format!("{n} found")),
        },
        (_, t) => {
            let base = table_at(defaults(), &open.at);
            let set = open
                .rows
                .iter()
                .filter(|r| t.and_then(|t| t.get(r.path)).is_some_and(|v| Some(v) != base.and_then(|b| b.get(r.path))))
                .count();
            Some(format!("{set} set"))
        }
    }
}

/// What to say over the section at `at` about where its changes show: the preview draws
/// controller screens only, so the desktop window's settings show on the window itself, when
/// it uses this theme rather than `elsewhere`, the desktop theme.
fn shown_where(at: &str, elsewhere: Option<&str>) -> Option<String> {
    (at == "desktop" || at.starts_with("desktop.")).then(|| match elsewhere {
        Some(name) => format!(
            "These settings are for the desktop window, which uses “{name}” now, not this theme, and the preview \
             shows controller screens only. To see them, choose this theme in Settings ▸ Appearance ▸ Desktop \
             theme."
        ),
        None => "These settings are for the desktop window behind this one, which uses this theme: it shows each \
                 change once it is saved. The preview shows controller screens only."
            .to_string(),
    })
}

/// One section open: back to where it was opened from, then its rows.
fn section(ui: &mut Ui, d: &mut CreatorDlg, path: &str, open: Open, pal: &Pal) {
    let Some(doc) = d.doc.as_ref() else { return };
    let mut up = path.rsplit_once('.').map(|(up, _)| up.to_string());
    while let Some(u) = up.clone().filter(|u| open_at(u).is_none()) {
        up = u.rsplit_once('.').map(|(up, _)| up.to_string());
    }
    let back = up.as_deref().and_then(open_at).map_or("The theme's own settings".to_string(), |o| o.title);
    if ui.button(format!("◀ {back}")).clicked() {
        d.insp.section = up;
        return;
    }
    let file = d.insp.file_table(doc);
    let empty = Table::new();
    let shown = table_at(&file, &open.at).unwrap_or(&empty);
    let base = table_at(defaults(), &open.at).unwrap_or(&empty);
    let found = search::Query::new(&d.insp.search).map(|q| search::in_section(&q, open.rows, shown));
    if found.as_ref().is_some_and(Vec::is_empty) {
        note(ui, &format!("Nothing here matches “{}”.", d.insp.search.trim()), pal);
    }
    let palette = doc.file.palette.clone();
    let mut fonts: Vec<String> = vec!["regular".into(), "bold".into(), "title".into()];
    fonts.extend(doc.file.fonts.extra.keys().cloned());
    let values = HashMap::new();
    let desktop = open.at.starts_with("desktop");
    let parent = super::super::fields::Parent::Screen;
    let mut panel = Panel {
        pal,
        palette: &palette,
        body_text: doc.file.desktop.body_text(),
        fonts: &fonts,
        values: &values,
        condition: None,
        view: d.view,
        base: units::Base::new(parent, desktop, d.pv.shape.ratio()),
        reading: d.insp.reading,
        bind: &mut d.bind,
        pick: &mut d.bind_pick,
        picked: None,
        salt: Id::unique(("ls_creator_section", path)),
        top: false,
        unfold: false,
        edits: vec![],
        files: vec![],
        select: None,
        drawn: vec![],
        shows: row::Shows { everything: true, all: true, groups: &d.insp.groups, found: found.as_deref() },
        toggled: None,
        held: vec![],
        marks: Some(layers::Marks {
            layered: layers::Layered::Section { shown, defaults: base },
            editing: layers::Source::Base,
            console: None,
        }),
        problems: &[],
        flash: d.insp.flash.as_ref(),
        reveal: d.insp.reveal_now(ui.ctx()),
        revealed: false,
        reset: None,
        jump: None,
        drill: None,
        gutter_unlinks: false,
    };
    row::section(ui, &mut panel, &open.title, open.rows, shown, base);
    let asked = panel.asked();
    if asked.revealed {
        d.insp.reveal = None;
    }
    if let Some(entry) = asked.drill {
        let at = if open.at.is_empty() { entry } else { format!("{}.{entry}", open.at) };
        d.insp.section = Some(at);
    }
    if let Some(doc) = d.doc.as_mut() {
        apply(doc, &open.at, asked.edits, &mut d.banner);
        if let Some(key) = asked.reset {
            take_back(doc, &open.at, &key, &mut d.banner);
        }
    }
}

/// Take the key `key` of the section at `at` out of the theme, so its default shows, as one
/// undo step.
fn take_back(doc: &mut Doc, at: &str, key: &str, banner: &mut Option<Banner>) {
    let full = if at.is_empty() { key.to_string() } else { format!("{at}.{key}") };
    let mut refused = None;
    doc.change_key(&full, 0, "Take a setting back", |f| {
        if let Err(r) = keys::set_section_key(f, &full, None) {
            refused = Some(r.0);
        }
    });
    if let Some(text) = refused {
        *banner = Some(Banner { text, error: true });
    }
}

/// Make the changes a section's rows asked for, as one undo step. `at` is where its keys are.
fn apply(doc: &mut Doc, at: &str, edits: Vec<Edit>, banner: &mut Option<Banner>) {
    let Some(first) = edits.first() else { return };
    let full = |key: &str| if at.is_empty() { key.to_string() } else { format!("{at}.{key}") };
    let tag = full(&first.key);
    let mut refused = None;
    doc.change_key(&tag, first.gesture, "Change a setting", |f| {
        for e in edits {
            if let Err(r) = keys::set_section_key(f, &full(&e.key), e.value) {
                refused = Some(r.0);
            }
        }
    });
    if let Some(text) = refused {
        *banner = Some(Banner { text, error: true });
    }
}

#[cfg(test)]
mod tests;
