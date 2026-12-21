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
                seen.extend(slots.into_iter().map(String::from));
            }
        }
    }
    let all: std::collections::BTreeSet<String> = crate::theme::SLOTS.map(String::from).into();
    assert_eq!(seen, all);
}
