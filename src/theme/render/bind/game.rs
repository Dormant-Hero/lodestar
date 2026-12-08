//! `game.*`: the selected game's facts, labels and achievement counts.

use super::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

impl Binder<'_> {
    /// `game.*`: the selected game's facts.
    pub(super) fn game_value(&self, key: &str, raw: bool, out: &mut String) {
        let g = self.game;
        let flag = |b: bool, out: &mut String| {
            if b {
                out.push_str("true");
            }
        };
        match key {
            "game.name" => {
                if let Some(g) = g {
                    out.push_str(g.display_name());
                }
            }
            "game.description" => {
                if let Some(g) = g
                    && let Some(d) = g.meta.description.as_deref()
                {
                    out.push_str(d.trim());
                    // Wikipedia's text is CC BY-SA: it is credited wherever it is shown.
                    if g.meta.wikipedia.is_some() {
                        out.push_str(crate::metadata::wikipedia::CREDIT_LINE);
                    }
                }
            }
            "game.developer" => out.push_str(g.and_then(|g| g.meta.developer.as_deref()).unwrap_or("")),
            "game.publisher" => out.push_str(g.and_then(|g| g.meta.publisher.as_deref()).unwrap_or("")),
            "game.genre" | "game.genres" => {
                if let Some(g) = g {
                    out.push_str(&g.meta.genres.join(", "));
                }
            }
            // Up to three genres separated by "|": each becomes its own pill in `chips` text.
            "game.genrelist" => {
                if let Some(g) = g {
                    for (i, genre) in g.meta.genres.iter().filter(|s| !s.trim().is_empty()).take(3).enumerate() {
                        if i > 0 {
                            out.push('|');
                        }
                        out.push_str(genre.trim());
                    }
                }
            }
            "game.criticscore" | "game.communityscore" => {
                let v = g
                    .and_then(|g| if key == "game.criticscore" { g.meta.critic_score } else { g.meta.community_score });
                if let Some(v) = v {
                    let _ = write!(out, "{}", v.min(100));
                }
            }
            "game.year" => {
                if let Some(y) = g.and_then(|g| g.meta.release_year) {
                    let _ = write!(out, "{y}");
                }
            }
            "game.playtime" => {
                if let Some(g) = g {
                    if raw {
                        let _ = write!(out, "{}", g.playtime_secs);
                    } else {
                        out.push_str(&format_playtime(g.playtime_secs));
                    }
                }
            }
            "game.played" => flag(g.is_some_and(|g| g.playtime_secs > 0 || g.last_played.is_some()), out),
            "game.lastplayed" => {
                if let Some(g) = g {
                    if raw {
                        if let Some(t) = g.last_played {
                            let _ = write!(out, "{t}");
                        }
                    } else {
                        out.push_str(&format_last_played(g.last_played));
                    }
                }
            }
            "game.added" => {
                if let Some(g) = g {
                    if raw {
                        let _ = write!(out, "{}", g.added);
                    } else {
                        out.push_str(&format_last_played(Some(g.added)));
                    }
                }
            }
            // "1", "1-4", "1+"; empty when unknown.
            "game.players" => {
                if let Some(p) = g.and_then(|g| {
                    g.meta.players.clone().or_else(|| crate::model::players_from_features(&g.meta.features))
                }) {
                    out.push_str(&p);
                }
            }
            "game.playcount" => {
                if let Some(g) = g {
                    let _ = write!(out, "{}", g.play_count);
                }
            }
            "game.source" => {
                if let Some(g) = g {
                    out.push_str(&source_text(g));
                }
            }
            "game.sourcekey" => out.push_str(g.map(|g| g.source.key()).unwrap_or("")),
            "game.rating" => {
                // Star rating, else the 0..100 user score from Edit Game Details.
                if let Some(r) = g.and_then(|g| g.user_rating) {
                    let _ = write!(out, "{}", r.min(5) as f32 / 5.0);
                } else if let Some(s) = g.and_then(|g| g.edits.user_score) {
                    let _ = write!(out, "{}", s.min(100) as f32 / 100.0);
                }
            }
            "game.completion" => {
                if let Some(c) = g.and_then(|g| g.completion()) {
                    out.push_str(c.label());
                }
            }
            "game.completionkey" => {
                if let Some(c) = g.and_then(|g| g.completion()) {
                    out.push_str(completion_key(c));
                }
            }
            "game.score" => {
                if let Some(s) = g.and_then(|g| g.edits.user_score) {
                    let _ = write!(out, "{}", s.min(100));
                }
            }
            "game.favorite" => flag(g.is_some_and(|g| g.favorite), out),
            "game.installed" => flag(g.is_some_and(|g| g.installed), out),
            "game.status" => {
                if let Some(g) = g {
                    out.push_str(if g.installed { "Installed" } else { "Not installed" });
                }
            }
            // As people read it ("Windows", "Sony PlayStation 2"); raw (and in picture paths:
            // theme files are named after it) as stored ("windows").
            "game.platform" => {
                let p = g.and_then(|g| g.platform.as_deref()).unwrap_or("");
                out.push_str(if raw { p } else { crate::emulation::platforms::display_name(p) })
            }
            "game.tags" => {
                if let Some(g) = g {
                    out.push_str(&g.tags.join(", "));
                }
            }
            "game.size" => {
                if let Some(b) = g.and_then(|g| g.size_bytes) {
                    out.push_str(&format_size(b));
                }
            }
            "game.id" => {
                if let Some(g) = g {
                    let _ = write!(out, "{}", g.id);
                }
            }
            "game.letter" => {
                if let Some(c) = g.and_then(|g| crate::names::first_letter(&g.sort_name)) {
                    out.push(c);
                }
            }
            _ => self.game_label_value(key, out),
        }
    }

    /// `game.*` labels in words: scores, play time, last played, favourite, controller /
    /// Steam Deck / ProtonDB ratings.
    pub(super) fn game_label_value(&self, key: &str, out: &mut String) {
        let g = self.game;
        match key {
            "game.achievements"
            | "game.achievementsunlocked"
            | "game.achievementstotal"
            | "game.achievementspercent"
            | "game.achievementslabel" => {
                if let Some((n, total)) = g.and_then(|g| achievements_of(g.id, self.page)) {
                    achievements_value(key, n, total, out);
                }
            }
            // The best known score in words: critics, else players, else the user's own.
            "game.scorelabel" => {
                if let Some(g) = g {
                    if let Some(v) = g.meta.critic_score {
                        let _ = write!(out, "Critics {}", v.min(100));
                    } else if let Some(v) = g.meta.community_score {
                        let _ = write!(out, "Players {}", v.min(100));
                    } else if let Some(v) = g.edits.user_score {
                        let _ = write!(out, "Your score {}", v.min(100));
                    }
                }
            }
            "game.playtimelabel" => {
                if let Some(g) = g.filter(|g| g.playtime_secs > 0) {
                    out.push_str(&format_playtime(g.playtime_secs));
                    out.push_str(" played");
                }
            }
            "game.lastplayedlabel" => {
                if let Some(t) = g.and_then(|g| g.last_played) {
                    out.push_str("Last played ");
                    let s = format_last_played(Some(t));
                    // "Last played Today" reads oddly capitalised.
                    if matches!(s.as_str(), "Today" | "Yesterday") || s.ends_with("ago") {
                        out.push_str(&s.to_lowercase());
                    } else {
                        out.push_str(&s);
                    }
                }
            }
            "game.favoritelabel" => {
                if g.is_some_and(|g| g.favorite) {
                    out.push_str("★ Favourite");
                }
            }
            "game.controller" | "game.controllerlabel" | "game.controllershort" => {
                if let Some(c) = g.and_then(|g| g.controller()) {
                    out.push_str(match (key, c) {
                        ("game.controller", ControllerSupport::Full) => "full",
                        ("game.controller", ControllerSupport::Partial) => "partial",
                        ("game.controller", ControllerSupport::None) => "none",
                        ("game.controllershort", ControllerSupport::Full) => "Full support",
                        ("game.controllershort", ControllerSupport::Partial) => "Partial support",
                        ("game.controllershort", ControllerSupport::None) => "No support",
                        _ => c.label(),
                    });
                }
            }
            "game.deck" | "game.decklabel" | "game.deckshort" => {
                if let Some(d) = g.and_then(|g| g.meta.deck) {
                    out.push_str(match (key, d) {
                        ("game.deck", DeckRating::Verified) => "verified",
                        ("game.deck", DeckRating::Playable) => "playable",
                        ("game.deck", DeckRating::Unsupported) => "unsupported",
                        ("game.decklabel", DeckRating::Verified) => "Deck Verified",
                        ("game.decklabel", DeckRating::Playable) => "Deck Playable",
                        ("game.decklabel", DeckRating::Unsupported) => "Deck Unsupported",
                        (_, DeckRating::Verified) => "Verified",
                        (_, DeckRating::Playable) => "Playable",
                        (_, DeckRating::Unsupported) => "Unsupported",
                    });
                }
            }
            // ProtonDB tier: "gold" / "ProtonDB Gold" / "Gold"; empty when unknown.
            "game.protondb" | "game.protondblabel" | "game.protondbshort" => {
                if let Some((t, label)) = g
                    .and_then(|g| g.meta.protondb.as_deref())
                    .and_then(|t| Some((t, crate::metadata::protondb::tier_label(t)?)))
                {
                    match key {
                        "game.protondb" => out.push_str(&t.trim().to_ascii_lowercase()),
                        "game.protondblabel" => {
                            out.push_str("ProtonDB ");
                            out.push_str(label);
                        }
                        _ => out.push_str(label),
                    }
                }
            }
            _ => {}
        }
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

/// `{game.source}`: the library a game comes from — for emulated games their console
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

/// One `{game.achievements…}` binding: "12 / 40", "12", "40", "0.3", "12 of 40 achievements".
fn achievements_value(key: &str, unlocked: u32, total: u32, out: &mut String) {
    let n = unlocked.min(total);
    let _ = match key {
        "game.achievements" => write!(out, "{n} / {total}"),
        "game.achievementsunlocked" => write!(out, "{n}"),
        "game.achievementstotal" => write!(out, "{total}"),
        "game.achievementspercent" => write!(out, "{}", n as f32 / total.max(1) as f32),
        _ => write!(out, "{n} of {total} achievements"),
    };
}
