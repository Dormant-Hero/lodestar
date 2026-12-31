//! `game.*`: the selected game's facts, labels and achievement counts.

use super::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

/// The field a `game.*` name reads; `consoleart.<kind>` reads the game's console's art.
pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    if let Some(kind) = name.strip_prefix("consoleart.") {
        return Some((Field::path(|b, kind, _, out| b.console_art_value(kind, true, out)), kind));
    }
    match name {
        "genre" | "genres" => {
            let items: Items = |b, _, f| b.game.iter().flat_map(|g| &g.meta.genres).for_each(|x| f(x));
            return Some((Field::list(|b, _, _, out| joined(b.game.map(|g| &g.meta.genres[..]), out), items), ""));
        }
        "tags" => {
            let items: Items = |b, _, f| b.game.iter().flat_map(|g| &g.tags).for_each(|x| f(x));
            return Some((Field::list(|b, _, _, out| joined(b.game.map(|g| &g.tags[..]), out), items), ""));
        }
        // The store's feature list (modes and perspectives; the user's own when edited).
        "features" => {
            let items: Items = |b, _, f| b.game.iter().flat_map(|g| &g.meta.features).for_each(|x| f(x));
            return Some((Field::list(|b, _, _, out| joined(b.game.map(|g| &g.meta.features[..]), out), items), ""));
        }
        // The game's links by name, as its page lists them.
        "links" => {
            let items: Items = |b, _, f| links(b).iter().for_each(|l| f(&l.name));
            let records: Records = |b, _, f| {
                for l in links(b) {
                    f(&l.name, &[("name", &l.name), ("url", &l.url)]);
                }
            };
            let write: Write = |b, _, _, out| {
                let names: Vec<String> = links(b).into_iter().map(|l| l.name).collect();
                joined(Some(&names), out);
            };
            return Some((Field::with_records(write, items, records), ""));
        }
        _ => {}
    }
    let write: Write = match name {
        "name" => |b, _, _, out| {
            if let Some(g) = b.game {
                out.push_str(g.display_name());
            }
        },
        "description" => |b, _, _, out| {
            if let Some(g) = b.game
                && let Some(d) = g.meta.description.as_deref()
            {
                out.push_str(d.trim());
                // Wikipedia's text is CC BY-SA: it is credited wherever it is shown.
                if g.meta.wikipedia.is_some() {
                    out.push_str(crate::metadata::wikipedia::CREDIT_LINE);
                }
            }
        },
        "developer" => |b, _, _, out| out.push_str(b.game.and_then(|g| g.meta.developer.as_deref()).unwrap_or("")),
        "publisher" => |b, _, _, out| out.push_str(b.game.and_then(|g| g.meta.publisher.as_deref()).unwrap_or("")),
        // Up to three genres separated by "|": each becomes its own pill in `chips` text.
        "genrelist" => |b, _, _, out| {
            if let Some(g) = b.game {
                for (i, genre) in g.meta.genres.iter().filter(|s| !s.trim().is_empty()).take(3).enumerate() {
                    if i > 0 {
                        out.push('|');
                    }
                    out.push_str(genre.trim());
                }
            }
        },
        "criticscore" => |b, _, _, out| {
            if let Some(v) = b.game.and_then(|g| g.meta.critic_score) {
                let _ = write!(out, "{}", v.min(100));
            }
        },
        "communityscore" => |b, _, _, out| {
            if let Some(v) = b.game.and_then(|g| g.meta.community_score) {
                let _ = write!(out, "{}", v.min(100));
            }
        },
        "year" => |b, _, _, out| {
            if let Some(y) = b.game.and_then(|g| g.meta.release_year) {
                let _ = write!(out, "{y}");
            }
        },
        "playtime" => |b, _, form, out| {
            if let Some(g) = b.game {
                if form == Form::Raw {
                    let _ = write!(out, "{}", g.total_secs());
                } else {
                    out.push_str(&format_playtime(g.total_secs()));
                }
            }
        },
        "played" => {
            |b, _, _, out| flag(b.game.is_some_and(|g| g.total_secs() > 0 || g.last_played_anywhere().is_some()), out)
        }
        "lastplayed" => |b, _, form, out| {
            if let Some(g) = b.game {
                if form == Form::Raw {
                    if let Some(t) = g.last_played_anywhere() {
                        let _ = write!(out, "{t}");
                    }
                } else {
                    out.push_str(&format_last_played(g.last_played_anywhere()));
                }
            }
        },
        "added" => |b, _, form, out| {
            if let Some(added) = b.game.and_then(Game::added_here) {
                if form == Form::Raw {
                    let _ = write!(out, "{added}");
                } else {
                    out.push_str(&format_last_played(Some(added)));
                }
            }
        },
        // "1", "1-4", "1+"; empty when unknown.
        "players" => |b, _, _, out| {
            if let Some(p) = b
                .game
                .and_then(|g| g.meta.players.clone().or_else(|| crate::model::players_from_features(&g.meta.features)))
            {
                out.push_str(&p);
            }
        },
        "playcount" => |b, _, _, out| {
            if let Some(g) = b.game {
                let _ = write!(out, "{}", g.total_count());
            }
        },
        "source" => |b, _, _, out| {
            if let Some(g) = b.game {
                out.push_str(&source_text(g));
            }
        },
        "sourcekey" => |b, _, _, out| out.push_str(b.game.map(|g| g.source.key()).unwrap_or("")),
        // Star rating, else the 0..100 user score from Edit Game Details.
        "rating" => |b, _, _, out| {
            if let Some(r) = b.game.and_then(|g| g.user_rating) {
                let _ = write!(out, "{}", r.min(5) as f32 / 5.0);
            } else if let Some(s) = b.game.and_then(|g| g.edits.user_score) {
                let _ = write!(out, "{}", s.min(100) as f32 / 100.0);
            }
        },
        "completion" => |b, _, _, out| {
            if let Some(c) = b.game.and_then(|g| g.completion()) {
                out.push_str(c.label());
            }
        },
        "completionkey" => |b, _, _, out| {
            if let Some(c) = b.game.and_then(|g| g.completion()) {
                out.push_str(completion_key(c));
            }
        },
        "score" => |b, _, _, out| {
            if let Some(s) = b.game.and_then(|g| g.edits.user_score) {
                let _ = write!(out, "{}", s.min(100));
            }
        },
        "favorite" => |b, _, _, out| flag(b.game.is_some_and(|g| g.favorite), out),
        "installed" => |b, _, _, out| flag(b.game.is_some_and(|g| g.installed), out),
        "status" => |b, _, _, out| {
            if let Some(g) = b.game {
                out.push_str(if g.installed { "Installed" } else { "Not installed" });
            }
        },
        // As people read it ("Windows", "Sony PlayStation 2"); in machine form and in picture
        // paths (theme files are named after it) as stored ("windows").
        "platform" => |b, _, form, out| {
            let p = b.game.and_then(|g| g.platform.as_deref()).unwrap_or("");
            out.push_str(if form == Form::Text { crate::emulation::platforms::display_name(p) } else { p })
        },
        "size" => |b, _, _, out| {
            if let Some(n) = b.game.and_then(|g| g.size_bytes) {
                out.push_str(&format_size(n));
            }
        },
        "id" => |b, _, _, out| {
            if let Some(g) = b.game {
                let _ = write!(out, "{}", g.id);
            }
        },
        "letter" => |b, _, _, out| {
            if let Some(c) = b.game.and_then(|g| crate::names::first_letter(&g.sort_name)) {
                out.push(c);
            }
        },
        _ => return detail_field(name),
    };
    Some((Field::new(write), ""))
}

/// `game.*` details the game page lists under its facts: the user's notes and the values of
/// Edit game details.
fn detail_field(name: &str) -> Option<(Field, &str)> {
    let write: Write = match name {
        "notes" => |b, _, _, out| text(b.game.map(|g| g.edits.notes.as_str()), out),
        "series" => |b, _, _, out| text(b.game.and_then(|g| g.meta.series.as_deref()), out),
        "version" => |b, _, _, out| text(b.game.and_then(|g| g.edits.version.as_deref()), out),
        "region" => |b, _, _, out| text(b.game.and_then(|g| g.edits.region.as_deref()), out),
        // The user's age rating, else the one the game's store gave.
        "agerating" => |b, _, _, out| {
            text(b.game.and_then(|g| g.edits.age_rating.as_deref().or(g.meta.age_rating.as_deref())), out)
        },
        "installdir" => |b, _, _, out| {
            if let Some(d) = b.game.and_then(|g| g.install_dir.as_deref()) {
                out.push_str(&d.to_string_lossy());
            }
        },
        // The full date where it is known ("2011-04-19"), else the year.
        "releasedate" => |b, _, _, out| {
            if let Some(g) = b.game {
                match (g.meta.release_date.as_deref().filter(|d| !d.trim().is_empty()), g.meta.release_year) {
                    (Some(d), _) => out.push_str(d.trim()),
                    (None, Some(y)) => {
                        let _ = write!(out, "{y}");
                    }
                    (None, None) => {}
                }
            }
        },
        // The last change to the game's data, else when it was added; written as `added` is.
        "modified" => |b, _, form, out| {
            if let Some(g) = b.game {
                let t = g.modified.unwrap_or(g.added);
                if form == Form::Raw {
                    let _ = write!(out, "{t}");
                } else {
                    out.push_str(&format_last_played(Some(t)));
                }
            }
        },
        _ => return label_field(name),
    };
    Some((Field::new(write), ""))
}

fn text(v: Option<&str>, out: &mut String) {
    out.push_str(v.map(str::trim).unwrap_or(""));
}

/// `game.*` labels in words: scores, play time, last played, favourite, controller / Steam
/// Deck / ProtonDB ratings, achievements.
fn label_field(name: &str) -> Option<(Field, &str)> {
    use ControllerSupport as C;
    use DeckRating as D;
    let write: Write = match name {
        "achievements" => |b, _, _, out| achievements(b, out, |n, total, out| write!(out, "{n} / {total}")),
        "achievementsunlocked" => |b, _, _, out| achievements(b, out, |n, _, out| write!(out, "{n}")),
        "achievementstotal" => |b, _, _, out| achievements(b, out, |_, total, out| write!(out, "{total}")),
        "achievementspercent" => |b, _, _, out| {
            if let Some(done) = achievements_done(b) {
                let _ = write!(out, "{done}");
            }
        },
        "achievementslabel" => {
            |b, _, _, out| achievements(b, out, |n, total, out| write!(out, "{n} of {total} achievements"))
        }
        // The best known score in words: critics, else players, else the user's own.
        "scorelabel" => |b, _, _, out| {
            if let Some(g) = b.game {
                if let Some(v) = g.meta.critic_score {
                    let _ = write!(out, "Critics {}", v.min(100));
                } else if let Some(v) = g.meta.community_score {
                    let _ = write!(out, "Players {}", v.min(100));
                } else if let Some(v) = g.edits.user_score {
                    let _ = write!(out, "Your score {}", v.min(100));
                }
            }
        },
        "playtimelabel" => |b, _, _, out| {
            if let Some(g) = b.game.filter(|g| g.total_secs() > 0) {
                out.push_str(&format_playtime(g.total_secs()));
                out.push_str(" played");
            }
        },
        "lastplayedlabel" => |b, _, _, out| {
            if let Some(t) = b.game.and_then(Game::last_played_anywhere) {
                out.push_str("Last played ");
                let s = format_last_played(Some(t));
                // "Last played Today" reads oddly capitalised.
                if matches!(s.as_str(), "Today" | "Yesterday") || s.ends_with("ago") {
                    out.push_str(&s.to_lowercase());
                } else {
                    out.push_str(&s);
                }
            }
        },
        "favoritelabel" => |b, _, _, out| {
            if b.game.is_some_and(|g| g.favorite) {
                out.push_str("★ Favourite");
            }
        },
        "controller" => |b, _, _, out| {
            controller(b, out, |c| match c {
                C::Full => "full",
                C::Partial => "partial",
                C::None => "none",
            })
        },
        "controllerlabel" => |b, _, _, out| controller(b, out, C::label),
        "controllershort" => |b, _, _, out| {
            controller(b, out, |c| match c {
                C::Full => "Full support",
                C::Partial => "Partial support",
                C::None => "No support",
            })
        },
        "deck" => |b, _, _, out| {
            deck(b, out, |d| match d {
                D::Verified => "verified",
                D::Playable => "playable",
                D::Unsupported => "unsupported",
            })
        },
        "decklabel" => |b, _, _, out| {
            deck(b, out, |d| match d {
                D::Verified => "Deck Verified",
                D::Playable => "Deck Playable",
                D::Unsupported => "Deck Unsupported",
            })
        },
        "deckshort" => |b, _, _, out| {
            deck(b, out, |d| match d {
                D::Verified => "Verified",
                D::Playable => "Playable",
                D::Unsupported => "Unsupported",
            })
        },
        // ProtonDB tier: "gold" / "ProtonDB Gold" / "Gold"; empty when unknown.
        "protondb" => |b, _, _, out| protondb(b, out, |tier, _, out| out.push_str(&tier.trim().to_ascii_lowercase())),
        "protondblabel" => |b, _, _, out| {
            protondb(b, out, |_, label, out| {
                out.push_str("ProtonDB ");
                out.push_str(label);
            })
        },
        "protondbshort" => |b, _, _, out| protondb(b, out, |_, label, out| out.push_str(label)),
        _ => return None,
    };
    Some((Field::new(write), ""))
}

/// The game's links, counted as read.
fn links(b: &Binder) -> Vec<GameLink> {
    let links = b.game.map(Game::links).unwrap_or_default();
    b.charge(links.len() * reading::LINK);
    links
}

/// A list as text: its items joined by ", ".
fn joined(items: Option<&[String]>, out: &mut String) {
    for (i, x) in items.unwrap_or_default().iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(x);
    }
}

/// How far along the game's achievements are (0..1).
pub(super) fn achievements_done(b: &Binder) -> Option<f32> {
    let (unlocked, total) = b.game.and_then(|g| achievements_of(g.id, b.page))?;
    Some(unlocked.min(total) as f32 / total.max(1) as f32)
}

fn flag(b: bool, out: &mut String) {
    if b {
        out.push_str("true");
    }
}

fn controller(b: &Binder, out: &mut String, words: fn(ControllerSupport) -> &'static str) {
    if let Some(c) = b.game.and_then(|g| g.controller()) {
        out.push_str(words(c));
    }
}

fn deck(b: &Binder, out: &mut String, words: fn(DeckRating) -> &'static str) {
    if let Some(d) = b.game.and_then(|g| g.meta.deck) {
        out.push_str(words(d));
    }
}

/// The game's ProtonDB tier as stored and in words.
fn protondb(b: &Binder, out: &mut String, write: fn(&str, &str, &mut String)) {
    if let Some((tier, label)) = b
        .game
        .and_then(|g| g.meta.protondb.as_deref())
        .and_then(|t| Some((t, crate::metadata::protondb::tier_label(t)?)))
    {
        write(tier, label, out);
    }
}

/// One `{game.achievements…}` binding from (unlocked, total): "12 / 40", "12", "40", "0.3",
/// "12 of 40 achievements".
fn achievements(b: &Binder, out: &mut String, write: fn(u32, u32, &mut String) -> std::fmt::Result) {
    if let Some((unlocked, total)) = b.game.and_then(|g| achievements_of(g.id, b.page)) {
        let _ = write(unlocked.min(total), total, out);
    }
}

/// Stable machine key of a completion status (`{game.completionkey}`, image paths, `visible_if`).
pub fn completion_key(c: CompletionStatus) -> &'static str {
    match c {
        CompletionStatus::NotPlayed => "not_played",
        CompletionStatus::PlanToPlay => "plan_to_play",
        CompletionStatus::Playing => "playing",
        CompletionStatus::OnHold => "on_hold",
        CompletionStatus::Beaten => "beaten",
        CompletionStatus::Completed => "completed",
        CompletionStatus::Abandoned => "abandoned",
    }
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// `{game.source}`: the library a game comes from, and for emulated games their console
/// ("PlayStation 2", "GameCube") instead of "Emulators".
pub fn source_text(g: &Game) -> Cow<'static, str> {
    let Some(p) = g.emu.as_ref().and_then(|e| crate::emulation::platforms::by_id(&e.platform)) else {
        return g.source_name().into();
    };
    if p.id == "nintendo_nes" {
        return "NES".into();
    }
    // Without the maker when the rest still names the console ("Nintendo 64" stays).
    // Same rule as the controller's console cards (ui/controller/lists.rs `console_label`).
    const MAKERS: &[&str] = &[
        "Sony",
        "Nintendo",
        "Microsoft",
        "Sega",
        "NEC",
        "SNK",
        "Bandai",
        "Atari",
        "Commodore",
        "Mattel",
        "Coleco",
        "Magnavox",
        "GCE",
        "Sharp",
        "Sinclair",
        "Amstrad",
        "Thomson",
        "Watara",
    ];
    MAKERS
        .iter()
        .find_map(|m| p.name.strip_prefix(m)?.strip_prefix(' '))
        .filter(|rest| rest.chars().count() >= 3 && rest.starts_with(|c: char| c.is_alphabetic()))
        .unwrap_or(p.name)
        .into()
}

/// Achievements per game ("unlocked of total") for the `{game.achievements…}` bindings, as the
/// UI last published them (`ui::achievements::publish_binding`): the renderer never waits for
/// a lookup, a game not looked up yet reads empty.
static ACHIEVEMENTS: std::sync::LazyLock<parking_lot::RwLock<std::collections::HashMap<GameId, (u32, u32)>>> =
    std::sync::LazyLock::new(Default::default);

/// Publish (or forget, `None`) a game's achievement count for theme bindings.
pub fn set_achievements(id: GameId, v: Option<(u32, u32)>) {
    if ACHIEVEMENTS.read().get(&id).copied() == v {
        return;
    }
    let mut m = ACHIEVEMENTS.write();
    match v {
        Some(v) => {
            m.insert(id, v);
        }
        None => {
            m.remove(&id);
        }
    }
}

/// The library's counts (`achievements::Hub::counts`: only what the settings let the library
/// show), for game lists and every view but a game's page.
type Counts = Arc<HashMap<GameId, (u32, u32)>>;
static LIBRARY: std::sync::LazyLock<parking_lot::RwLock<Counts>> = std::sync::LazyLock::new(Default::default);

/// Publish the library's counts (when they or the settings change).
pub fn set_library_achievements(counts: Counts) {
    *LIBRARY.write() = counts;
}

/// On a game's page its own answer (published by the page), else the library's count; in lists
/// only the library's.
fn achievements_of(id: GameId, page: bool) -> Option<(u32, u32)> {
    let own = page.then(|| ACHIEVEMENTS.read().get(&id).copied()).flatten();
    own.or_else(|| LIBRARY.read().get(&id).copied()).filter(|&(_, t)| t > 0)
}
