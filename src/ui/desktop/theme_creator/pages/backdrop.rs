//! The Game background page: the theme's `[backdrop]`, the pictures a picture naming
//! `{game.backdrop}` shows, in order, for every game and for the games of one console or store.

use super::*;
use crate::library::CollectionKind;
use crate::theme::model::backdrop::{Pick, system_key};
use crate::ui::game_background::pick_words;

/// A change the page asks for: the list for every game (None) or for one system.
type Change = (Option<String>, Option<Vec<String>>);

pub(super) fn page(ui: &mut Ui, st: &AppState, d: &mut CreatorDlg, pal: &Pal) {
    let Some(doc) = d.doc.as_mut() else { return };
    heading(ui, "Game background", pal);
    note(
        ui,
        "A picture whose value is “The game's background” ({game.backdrop}) shows the first of these the game \
         has. Players can put another first, or the game's video, in their own choices for the theme.",
        pal,
    );
    let shown = pictures_showing_it(&doc.file);
    note(
        ui,
        &match shown {
            0 => "No picture shows it yet: pick “The game's background” as a picture's value on the Layout page."
                .to_string(),
            1 => "1 picture shows it.".to_string(),
            n => format!("{n} pictures show it."),
        },
        pal,
    );
    let mut change: Option<Change> = None;
    heading(ui, "For every game", pal);
    if let Some(v) = order_editor(ui, "all", &doc.file.backdrop.order, pal) {
        change = Some((None, Some(v)));
    }
    if doc.file.backdrop.order.is_empty() {
        let words: Vec<&str> = Pick::DEFAULT.iter().map(|p| pick_words(*p)).collect();
        note(ui, &format!("Empty: Lodestar's order, {}.", words.join(", ")), pal);
    }
    heading(ui, "For one console or store", pal);
    note(ui, "Its games use this order instead.", pal);
    for (key, list) in &doc.file.backdrop.systems {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(system_name(key)).size(12.5).strong().color(pal.text));
            if system_key(key).is_none() {
                ui.label(RichText::new("(Lodestar doesn't know this one)").size(11.5).color(pal.danger));
            }
            if ui.small_button("Remove").clicked() {
                change = Some((Some(key.clone()), None));
            }
        });
        if let Some(v) = order_editor(ui, key, list, pal) {
            change = Some((Some(key.clone()), Some(v)));
        }
    }
    let mut add: Option<String> = None;
    egui::ComboBox::from_id_salt("backdrop_add_system").selected_text("Add a console or store…").show_ui(ui, |ui| {
        for (key, name) in systems(st) {
            if !doc.file.backdrop.systems.contains_key(&key) && ui.selectable_label(false, name).clicked() {
                add = Some(key);
            }
        }
    });
    if let Some(key) = add {
        // It starts from the order for every game, so the author changes only what differs.
        let start = if doc.file.backdrop.order.is_empty() {
            Pick::DEFAULT.iter().map(|p| p.name().to_string()).collect()
        } else {
            doc.file.backdrop.order.clone()
        };
        change = Some((Some(key), Some(start)));
    }
    if let Some((key, list)) = change {
        doc.change("Change the game background", |f| apply(f, key, list));
    }
}

/// Put `list` as the order for every game (`key` None) or for one system; None takes the
/// system out.
fn apply(f: &mut ThemeFile, key: Option<String>, list: Option<Vec<String>>) {
    match (key, list) {
        (None, list) => f.backdrop.order = list.unwrap_or_default(),
        (Some(k), Some(list)) => {
            f.backdrop.systems.insert(k, list);
        }
        (Some(k), None) => {
            f.backdrop.systems.remove(&k);
        }
    }
}

/// How many pictures of the theme name `{game.backdrop}`.
fn pictures_showing_it(f: &ThemeFile) -> usize {
    let mut n = 0;
    f.each_element(&mut |_, e| {
        if let Element::Image { path, .. } = e
            && path.0.iter().any(|p| p == BACKDROP)
        {
            n += 1;
        }
    });
    n
}

/// One order: each picture with up / down / remove, then a list to add one it hasn't got. The
/// new order when the author changed it.
fn order_editor(ui: &mut Ui, id: &str, cur: &[String], pal: &Pal) -> Option<Vec<String>> {
    let mut out: Option<Vec<String>> = None;
    for (i, name) in cur.iter().enumerate() {
        ui.horizontal(|ui| {
            let (text, color) = match Pick::parse(name) {
                Some(p) => (capitalised(pick_words(p)), pal.text),
                None => (format!("“{name}” (Lodestar doesn't know it)"), pal.danger),
            };
            ui.label(RichText::new(format!("{}. {text}", i + 1)).size(12.5).color(color));
            if i > 0 && ui.small_button("↑").on_hover_text("Try it earlier").clicked() {
                let mut v = cur.to_vec();
                v.swap(i - 1, i);
                out = Some(v);
            }
            if i + 1 < cur.len() && ui.small_button("↓").on_hover_text("Try it later").clicked() {
                let mut v = cur.to_vec();
                v.swap(i, i + 1);
                out = Some(v);
            }
            if ui.small_button("✕").on_hover_text("Take it out").clicked() {
                let mut v = cur.to_vec();
                v.remove(i);
                out = Some(v);
            }
        });
    }
    let missing: Vec<Pick> =
        Pick::ALL.into_iter().filter(|p| !cur.iter().any(|n| Pick::parse(n) == Some(*p))).collect();
    if !missing.is_empty() {
        egui::ComboBox::from_id_salt(("backdrop_add", id)).selected_text("＋ Add").show_ui(ui, |ui| {
            for p in missing {
                if ui.selectable_label(false, capitalised(pick_words(p))).clicked() {
                    let mut v = cur.to_vec();
                    v.push(p.name().to_string());
                    out = Some(v);
                }
            }
        });
    }
    out
}

/// The consoles and stores of the library, by the key `systems` writes and the name shown.
fn systems(st: &AppState) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for c in st.library.collections() {
        let key = match &c.kind {
            CollectionKind::Platform(id) => id.clone(),
            CollectionKind::Source(s) => s.key().to_string(),
            _ => continue,
        };
        if !out.iter().any(|(k, _)| *k == key) {
            out.push((key.clone(), system_name(&key)));
        }
    }
    out.sort_by_key(|a| a.1.to_lowercase());
    out
}

/// A `systems` key in words: the console's or the store's name, else the key itself.
fn system_name(key: &str) -> String {
    match system_key(key) {
        Some(k) if crate::emulation::platforms::by_id(k).is_some() => crate::ui::platform_icons::console_name(k),
        Some(k) => crate::model::Source::from_key(k).map_or_else(|| key.to_string(), |s| s.display().to_string()),
        None => key.to_string(),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_writes_the_order_for_every_game_and_for_one_console() {
        let mut f = ThemeFile::default();
        apply(&mut f, None, Some(vec!["video".into(), "hero".into()]));
        apply(&mut f, Some("sony_playstation2".into()), Some(vec!["cover".into()]));
        let text = f.to_theme_toml(None).unwrap();
        assert!(text.contains("[backdrop]\norder = [\"video\", \"hero\"]"), "{text}");
        assert_eq!(f.backdrop.systems.get("sony_playstation2"), Some(&vec!["cover".to_string()]));
        let back = ThemeFile::parse(&text).unwrap();
        assert_eq!(back.backdrop, f.backdrop);
        apply(&mut f, Some("sony_playstation2".into()), None);
        apply(&mut f, None, None);
        assert!(f.backdrop.is_empty());
        assert_eq!(system_name("steam"), "Steam");
        assert_eq!(system_name("snes"), crate::ui::platform_icons::console_name("nintendo_super_nes"));
        assert_eq!(system_name("nowhere"), "nowhere");
        assert_eq!(capitalised("console picture"), "Console picture");
    }

    #[test]
    fn the_page_counts_the_pictures_that_show_it() {
        let f = ThemeFile::parse(
            "[[games.elements]]\ntype = \"image\"\npath = \"{game.backdrop}\"\n\n\
             [[games.elements]]\ntype = \"image\"\npath = [\"{art.logo}\", \"{game.backdrop}\"]\n\n\
             [[games.elements]]\ntype = \"image\"\npath = \"{art.cover}\"\n",
        )
        .unwrap();
        assert_eq!(pictures_showing_it(&f), 2);
    }
}
