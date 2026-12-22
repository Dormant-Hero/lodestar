//! The hand-written desktop theme in tests/fixtures/themes/desk-views, which uses every part of
//! the desktop format: it loads with nothing to say, writes back as it reads, and every part lays
//! out with each of its slots and actions usable.

use super::*;
use crate::model::{GameLink, Metadata};
use crate::theme::model::Action;
use crate::theme::render::actions::{self, Context};

fn source() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/desk-views/theme.toml");
    std::fs::read_to_string(path).unwrap()
}

fn game() -> Game {
    Game {
        id: 4,
        favorite: true,
        meta: Metadata {
            genres: vec!["Puzzle".into(), "Platformer".into()],
            links: vec![
                GameLink { name: "Wiki".into(), url: "https://wiki.example/game".into() },
                GameLink { name: "Store".into(), url: "https://store.example/game".into() },
            ],
            ..Default::default()
        },
        ..Game::blank("Celeste")
    }
}

#[test]
fn it_loads_with_nothing_to_say() {
    let (_, notes) = ThemeFile::load(&source()).unwrap();
    assert_eq!(notes, []);
}

#[test]
fn it_writes_back_as_it_reads() {
    let text = source();
    let raw: toml::Table = text.parse().unwrap();
    let file = ThemeFile::parse(&text).unwrap();
    let written = file.to_theme_toml(Some(&raw)).unwrap();
    let again = ThemeFile::parse(&written).unwrap();
    assert!(again == file, "reads back equal");
    assert_eq!(again.to_theme_toml(Some(&written.parse().unwrap())).unwrap(), written, "writes the same text twice");
}

/// Every element of every desktop part, with its part's view and whether it is in a box
/// repeated over the game's links.
fn elements(file: &ThemeFile, f: &mut dyn FnMut(&View, &Element, bool)) {
    fn walk(view: &View, el: &Element, in_links: bool, f: &mut dyn FnMut(&View, &Element, bool)) {
        f(view, el, in_links);
        let in_links = match el {
            Element::Box { keys, .. } | Element::Scroll { keys, .. } if keys.repeat.is_some() => {
                keys.repeat.as_deref() == Some("{game.links}")
            }
            _ => in_links,
        };
        for c in el.children() {
            walk(view, c, in_links, f);
        }
    }
    for part in DeskPart::ALL {
        let view = file.desktop.views.get(part).unwrap_or_else(|| panic!("{part:?}"));
        for el in &view.elements {
            walk(view, el, false, f);
        }
    }
}

#[test]
fn every_action_reads_and_every_kind_of_action_is_there() {
    let file = ThemeFile::parse(&source()).unwrap();
    let mut words = std::collections::BTreeSet::new();
    let mut acts = vec![];
    elements(&file, &mut |view, el, in_links| {
        let Some(action) = el.common().action.as_deref() else { return };
        let read = actions::parse(action, Context { vars: &view.vars, in_links });
        assert!(read.is_ok(), "{action:?}: {read:?}");
        acts.extend(read.unwrap());
        let texts = match action {
            Action::One(a) => vec![a.clone()],
            Action::Many(list) => list.clone(),
        };
        for t in texts {
            let mut parts = t.splitn(3, ':');
            let word = parts.next().unwrap().to_string();
            let what = match word.as_str() {
                "filter" | "open" | "view" => format!("{word}:{}", parts.next().unwrap()),
                _ => word,
            };
            words.insert(what);
        }
    });
    let want = "play more edit select menu search filters random favorite install_folder link set toggle \
        open:library open:stats open:addons open:settings view:grid view:list view:details \
        filter:genre filter:platform filter:developer filter:publisher filter:tag filter:source filter:year \
        filter:completion filter:score filter:playtime filter:size filter:feature filter:timetobeat";
    let want: std::collections::BTreeSet<String> = want.split_whitespace().map(String::from).collect();
    assert_eq!(words, want);
    assert!(acts.iter().any(|a| matches!(a, Act::Filter(_, Some(v)) if v == "{each}")), "a value from a repeat");
    assert!(acts.iter().any(|a| matches!(a, Act::Filter(_, None))), "the game's own value");
}

#[test]
fn every_state_sets_keys_its_element_has() {
    let file = ThemeFile::parse(&source()).unwrap();
    let mut states = 0;
    elements(&file, &mut |_, el, _| {
        for s in el.common().states.iter().flatten() {
            states += 1;
            // Loaded as a page's only element, the element says no more with what the state
            // sets than without.
            let notes = |el: toml::Table| {
                let mut theme = toml::toml! { [desktop.views.page] };
                theme["desktop"]["views"]["page"].as_table_mut().unwrap().insert("elements".into(), vec![el].into());
                ThemeFile::load_table(&theme).unwrap().1
            };
            let own = el.to_table().unwrap();
            let mut merged = own.clone();
            crate::theme::model::merge_table(&mut merged, &s.set);
            assert_eq!(notes(merged), notes(own), "{:?} {:?}", el.common().id, s.set);
        }
    });
    assert_eq!(states, 9, "every state of the fixture");
}

#[test]
fn the_pages_facts_show_the_year_a_game_came_out() {
    for (date, year) in [(Some("2011-04-19"), None), (None, Some(2011))] {
        let mut h = Harness::new(&source());
        h.game = game();
        (h.game.meta.release_date, h.game.meta.release_year) = (date.map(String::from), year);
        h.settle_fonts();
        let shown = texts_drawn(&h.draw(vec2(800.0, 1600.0)));
        assert!(shown.iter().any(|t| t == "2011"), "{date:?} {year:?} {shown:?}");
    }
}

#[test]
fn every_part_lays_out_at_three_sizes_with_each_of_its_slots_once() {
    let mut h = Harness::new(&source());
    h.game = game();
    (h.ui.cover_width, h.ui.cover_height) = (120.0, 160.0);
    let mut seen = std::collections::BTreeSet::new();
    for part in DeskPart::ALL {
        h.part = part;
        // What Lodestar's controls come out at, for the slots that take their size from them.
        for slot in crate::theme::SLOTS {
            h.r.slot_size(part, slot, vec2(90.0, 30.0));
        }
        let tabs: &[i64] = if part == DeskPart::Page { &[1, 2, 3] } else { &[1] };
        for size in [vec2(320.0, 200.0), vec2(800.0, 600.0), vec2(1600.0, 1000.0)] {
            for &tab in tabs {
                if let Some(vars) = h.r.vars.get_mut(&DeskPart::Page) {
                    vars.insert("tab".into(), crate::theme::VarValue::Integer(tab));
                }
                h.draw(size);
                let slots: Vec<&str> = h.last_output.slots.iter().map(|s| s.slot.as_str()).collect();
                let mut once = slots.clone();
                once.sort();
                once.dedup();
                assert_eq!(once.len(), slots.len(), "{part:?} {size:?} {slots:?}");
                if size.y >= 600.0 {
                    let gone = h.last_output.slots.iter().find(|s| !s.rect.is_positive());
                    assert_eq!(gone, None, "{part:?} {size:?}: no room for the control");
                }
                seen.extend(slots.into_iter().map(String::from));
            }
        }
    }
    let all: std::collections::BTreeSet<String> = crate::theme::SLOTS.map(String::from).into();
    assert_eq!(seen, all);
}

#[test]
fn the_guide_lists_every_slot_with_the_parts_it_is_for() {
    let guide = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/themes/desktop.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    let table = guide.split("\n## Slots\n").nth(1).unwrap().split("\n## ").next().unwrap();
    let rows: Vec<Vec<&str>> =
        table.lines().filter(|l| l.starts_with("| `")).map(|l| l.trim_matches('|').split(" | ").collect()).collect();
    assert!(rows.iter().all(|r| r.len() == 4), "{rows:?}");
    let names: Vec<&str> = rows.iter().map(|r| r[0].trim().trim_matches('`')).collect();
    assert_eq!(names, crate::theme::SLOTS);
    let file = ThemeFile::parse(&source()).unwrap();
    for part in DeskPart::ALL {
        for el in &file.desktop.views.get(part).unwrap().elements {
            el.for_each_nested(&mut |el| {
                if let Element::Slot { slot, .. } = el {
                    let parts = rows[names.iter().position(|n| n == slot).unwrap()][1];
                    assert!(parts.contains(&format!("`{}`", part.key())), "{slot} is for {parts}, not {part:?}");
                }
            });
        }
    }
}

#[test]
fn no_two_elements_of_a_part_have_the_same_id() {
    let file = ThemeFile::parse(&source()).unwrap();
    for part in DeskPart::ALL {
        let elements = &file.desktop.views.get(part).unwrap().elements;
        assert_eq!(crate::theme::model::ident::duplicate_ids(elements), Vec::<String>::new(), "{part:?}");
    }
}

/// The colour of each text the last frame drew.
fn text_colours(out: &egui::FullOutput) -> Vec<(String, Color32)> {
    let texts = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.job.sections.first()?.format.color)),
        _ => None,
    });
    texts.collect()
}

#[test]
fn the_shown_tab_the_rows_name_and_a_favourites_glow_can_be_seen() {
    let mut h = Harness::new(&source());
    h.game = game();
    h.settle_fonts();
    for (tab, name) in [(1, "About"), (2, "Progress"), (3, "Extras")] {
        h.draw(vec2(800.0, 600.0));
        h.r.vars.get_mut(&DeskPart::Page).unwrap().insert("tab".into(), crate::theme::VarValue::Integer(tab));
        let texts = text_colours(&h.draw(vec2(800.0, 600.0)));
        let white: Vec<&str> =
            texts.iter().take(3).filter(|(_, c)| *c == Color32::WHITE).map(|(t, _)| t.as_str()).collect();
        assert_eq!(white, [name], "{texts:?}");
    }
    h.part = DeskPart::Row;
    assert_eq!(texts_drawn(&h.draw(vec2(800.0, 30.0))), ["Celeste"]);
    assert!(rect_of("name").width() > 600.0, "it takes the room the rest leaves");
    h.part = DeskPart::Tile;
    (h.ui.cover_width, h.ui.cover_height, h.ui.show_names) = (120.0, 160.0, true);
    let out = h.draw(vec2(160.0, 240.0));
    let glow = out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Rect(r) if r.blur_width > 0.0 => Some((s.clip_rect, r.rect.expand(r.blur_width))),
        _ => None,
    });
    let (clip, glow) = glow.expect("a favourite glows");
    assert!(clip.contains_rect(glow), "{glow:?} cut to {clip:?}");
    let (tile, name) = (rect_of("tile"), rect_of("name"));
    assert_eq!(h.last_output.slots.len(), 2, "the cover and the badges");
    for s in &h.last_output.slots {
        assert!(s.rect.is_positive() && tile.contains_rect(s.rect), "{s:?} in {tile:?}");
        assert!(!name.intersects(s.rect.shrink(0.5)), "{s:?} over {name:?}");
    }
}
