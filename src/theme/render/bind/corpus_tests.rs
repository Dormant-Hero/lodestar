//! The table of what every condition and binding text gives (`tests/fixtures/expressions/corpus.txt`):
//! each row is a state, a use, an input text and what the renderer gives for it. The inputs are the
//! built-in themes' texts, texts in the shapes the Playnite importer writes, the edge cases of the
//! syntax, and the size words and `repeat` / `order` values a desktop box's layout reads (those of
//! the expressions fixture). A row that panics reads `PANIC`. Lodestar's own pictures are
//! written as `$ART` (console art) and `$ICONS` (platform outlines).

use super::system::battery;
use super::*;
use crate::library::{Collection, CollectionKind};
use crate::theme::console_art::ArtKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

const FILE: &str = "tests/fixtures/expressions/corpus.txt";
const STATES: [&str; 6] = ["S0", "S1", "S2", "S3", "S4", "S5"];
/// Stands in for `{system.battery}` while a row is written, so the table holds `{battery}` there.
const BATTERY: &str = "\u{1}";

struct World {
    games: [Game; 3],
    platform: CollectionItem,
    all: CollectionItem,
    theme: crate::theme::Theme,
    own_dir: PathBuf,
    _dir: tempfile::TempDir,
}

fn world() -> World {
    let mut full = Game {
        id: 900_001,
        source: Source::Steam,
        source_id: "620".into(),
        art: Art {
            cover: Some("/art/cover.jpg".into()),
            hero: Some("/art/hero.jpg".into()),
            logo: Some("/art/logo.png".into()),
            ..Default::default()
        },
        meta: Metadata {
            description: Some("A puzzle game.".into()),
            developer: Some("Valve".into()),
            publisher: Some("Valve".into()),
            genres: vec!["Puzzle".into(), "FPS".into()],
            release_year: Some(2011),
            critic_score: Some(95),
            community_score: Some(90),
            controller: Some(ControllerSupport::Full),
            deck: Some(DeckRating::Verified),
            protondb: Some("gold".into()),
            ..Default::default()
        },
        playtime_secs: 3600 * 3,
        last_played: Some(1_000_000_000),
        added: 1_000_000_000,
        play_count: 2,
        size_bytes: Some(12 * 1024 * 1024 * 1024),
        platform: Some("windows".into()),
        favorite: true,
        tags: vec!["RPG".into(), "Co-op".into()],
        user_rating: Some(4),
        ..Game::blank("Portal 2")
    };
    full.edits.background_placement = Some(BackgroundPlacement { x: 0.2, y: 0.9, zoom: 1.5 });
    full.edits.notes = "Finish the co-op campaign.".into();
    full.edits.version = Some("1.2".into());
    full.edits.region = Some("Europe".into());
    full.edits.age_rating = Some("PEGI 12".into());
    full.meta.series = Some("Portal".into());
    full.meta.release_date = Some("2011-04-19".into());
    full.meta.features = vec!["Steam Cloud".into(), "Achievements".into()];
    full.meta.links = vec![GameLink { name: "Wiki".into(), url: "https://wiki.example/portal-2".into() }];
    full.install_dir = Some("/games/Portal 2".into());
    full.modified = Some(1_100_000_000);
    full.edits.user_score = Some(85);
    full.edits.completion = Some(CompletionStatus::Beaten);
    set_achievements(full.id, Some((12, 40)));
    let bare = Game { id: 900_002, installed: false, ..Game::blank("Bare") };
    let emulated = Game {
        id: 900_003,
        source: Source::Emulator,
        platform: Some("sony_playstation2".into()),
        emu: Some(EmuRef { platform: "sony_playstation2".into(), ..Default::default() }),
        ..Game::blank("Okami")
    };
    let platform = CollectionItem {
        collection: Collection {
            kind: CollectionKind::Platform("sony_playstation2".into()),
            name: "PlayStation 2".into(),
        },
        name: "PlayStation 2".into(),
        count: 12,
        art: Art {
            cover: Some("/art/ps2-cover.jpg".into()),
            hero: Some("/art/ps2-hero.jpg".into()),
            ..Default::default()
        },
    };
    let all = CollectionItem {
        collection: Collection { kind: CollectionKind::All, name: "All games".into() },
        name: "All games".into(),
        count: 40,
        art: Art::default(),
    };
    let dir = tempfile::tempdir().unwrap();
    let own_dir = dir.path().join("theme");
    crate::test_support::write_file(&own_dir.join("art/all-card.png"), b"x");
    let file = crate::theme::ThemeFile::parse("[collection_art.all]\ncard = \"art/all-card.png\"\n").unwrap();
    let theme = crate::theme::Theme::new("t", file, Some(crate::theme::paths::ThemeFolder::open(own_dir.clone())));
    World { games: [full, bare, emulated], platform, all, theme, own_dir, _dir: dir }
}

fn binder<'a>(w: &'a World, state: &str) -> Binder<'a> {
    let base = Binder { theme_dir: Some(Path::new("/theme")), ..Default::default() };
    match state {
        "S1" => Binder { game: Some(&w.games[0]), page: true, ..base },
        "S2" => Binder { game: Some(&w.games[1]), ..base },
        "S3" => Binder { game: Some(&w.games[2]), ..base },
        "S4" => Binder {
            collection: Some(&w.platform),
            list: Some((2, 12)),
            section: Some("Platforms"),
            focused: true,
            ..base
        },
        "S5" => Binder { collection: Some(&w.all), collection_art: Some(w.theme.own_art()), ..base },
        _ => base,
    }
}

/// What one row gives, machine-dependent folders written as `$ART` (Lodestar's console art) and
/// `$OWN` (the test theme's folder).
fn eval(w: &World, state: &str, usage: &str, input: &str) -> String {
    let b = binder(w, state);
    let got = catch_unwind(AssertUnwindSafe(|| match usage {
        "cond" => b.condition(input).to_string(),
        "text" => b.resolve(input, false).into_owned(),
        "raw" => b.resolve(input, true).into_owned(),
        "path" => {
            let mut cands = vec![];
            b.path_candidates(input, &mut cands);
            let background = b.game.and_then(|g| g.art.background()).cloned().unwrap_or_default();
            let stored = crate::theme::render::expr::template(input).stored();
            let crop = b.image_crop(input, &[], &background).is_some();
            let mut s = format!("stored={} crop={}", u8::from(stored), u8::from(crop));
            for c in cands {
                s.push_str(" ⟂ ");
                s.push_str(&c);
            }
            s
        }
        "chips" => super::super::stack::chip_parts(&b, input)
            .into_iter()
            .map(|(text, icon)| format!("{text}[{}]", icon_name(icon)))
            .collect::<Vec<_>>()
            .join(" ⟂ "),
        other => panic!("unknown use {other}"),
    }));
    let Ok(got) = got else { return "PANIC".into() };
    let art = crate::theme::console_art::path("all", ArtKind::Card)
        .and_then(|p| Some(p.parent()?.parent()?.display().to_string()));
    let got = match art {
        Some(art) => got.replace(&art, "$ART"),
        None => got,
    };
    let icons = crate::ui::platform_icons::file(crate::ui::platform_icons::Shape::Console)
        .and_then(|p| Some(p.parent()?.display().to_string()));
    let got = match icons {
        Some(icons) => got.replace(&icons, "$ICONS"),
        None => got,
    };
    got.replace(&w.own_dir.display().to_string(), "$OWN")
}

fn icon_name(icon: Option<super::super::elements::ChipIcon>) -> String {
    use super::super::elements::ChipIcon;
    match icon {
        None => "-".into(),
        Some(ChipIcon::Gamepad) => "pad".into(),
        Some(ChipIcon::Deck(d)) => format!("deck:{d:?}"),
        Some(ChipIcon::ProtonDb([r, g, b])) => format!("pdb:{r},{g},{b}"),
        Some(ChipIcon::Progress(p)) => format!("bar:{p}"),
    }
}

/// The table's expected value for a row: `{system.battery}` reads `{battery}` and a condition
/// that is only the battery or charging flag reads `battery?` / `charging?`, as these depend on
/// the machine.
fn expected_now(w: &World, state: &str, usage: &str, input: &str) -> String {
    match (usage, input.trim()) {
        ("cond", "{system.battery}") => return "battery?".into(),
        ("cond", "{system.charging}") => return "charging?".into(),
        _ => {}
    }
    if usage != "cond" && input.contains("{system.battery}") {
        let input = input.replace("{system.battery}", BATTERY);
        return eval(w, state, usage, &input).replace(BATTERY, "{battery}");
    }
    eval(w, state, usage, input)
}

/// The expected value with this machine's battery filled in.
fn on_this_machine(expected: &str) -> String {
    let battery = battery();
    match expected {
        "battery?" => battery.is_some().to_string(),
        "charging?" => battery.is_some_and(|(_, c)| c).to_string(),
        _ => expected.replace("{battery}", &battery.map(|(p, _)| format!("{p}%")).unwrap_or_default()),
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// (state, use, input, expected) per row.
fn rows() -> Vec<[String; 4]> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 4, "a row has four fields: {l:?}");
            [f[0].to_string(), f[1].to_string(), unescape(f[2]), unescape(f[3])]
        })
        .collect()
}

#[test]
fn every_text_gives_what_the_table_says() {
    let w = world();
    let rows = rows();
    assert!(rows.len() > 900, "{}", rows.len());
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|[state, usage, input, expected]| {
            let got = eval(&w, state, usage, input);
            let want = on_this_machine(expected);
            (got != want).then(|| format!("{state} {usage} {input:?}: got {got:?}, the table says {want:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} rows differ:\n{}", wrong.len(), wrong.join("\n"));
}

/// Writes the table anew from the code as it is now, keeping its inputs, to a temporary file (tests can't write to the
/// source) and says how to put it in place. Run it only when a value is meant to change
/// (`cargo test --release regenerate_corpus_table -- --ignored --nocapture`), and say in the commit which rows changed and
/// why.
#[test]
#[ignore]
fn regenerate_corpus_table() {
    let w = world();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
    let old = std::fs::read_to_string(&path).unwrap();
    let mut out: String = old.lines().take_while(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect();
    let mut inputs: Vec<(String, String)> = vec![];
    for [_, usage, input, _] in rows() {
        if !inputs.iter().any(|(u, i)| *u == usage && *i == input) {
            inputs.push((usage, input));
        }
    }
    for (usage, input) in &inputs {
        for state in STATES {
            let expected = expected_now(&w, state, usage, input);
            out.push_str(&format!("{state}\t{usage}\t{}\t{}\n", escape(input), escape(&expected)));
        }
    }
    let (_, new) = tempfile::Builder::new().prefix("lodestar-corpus-").tempfile().unwrap().keep().unwrap();
    std::fs::write(&new, out).unwrap();
    println!("cp {} {}", new.display(), path.display());
}
