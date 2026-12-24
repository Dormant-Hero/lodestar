//! Online-only games: their progress is on their servers, and what they keep on the computer is
//! settings, caches or replays. They are left out of automatic backups; the player can still back
//! one up by hand, add a folder or give it a schedule of its own.
//!
//! To add a game: a line in [`GAMES`], with its exact name (any others after it) and its Steam app
//! id, if it has one. Only games whose progress is all on their servers. In doubt (an offline mode,
//! worlds, characters or gear sets kept on the computer) leave it out: a missed save is worse than a
//! small needless backup.

use crate::model::{Game, player_modes};

/// Names, Steam app id (0: not on Steam).
const GAMES: &[(&[&str], u32)] = &[
    (&["Albion Online"], 761890),
    (&["Apex Legends"], 1172470),
    (&["Black Desert", "Black Desert Online"], 582660),
    (&["Brawlhalla"], 291550),
    (&["Counter-Strike 2"], 730),
    (&["Dead by Daylight"], 381210),
    (&["Destiny 2"], 1085660),
    (&["Dota 2"], 570),
    (&["EVE Online"], 8500),
    (&["Fall Guys", "Fall Guys: Ultimate Knockout"], 1097150),
    (&["Fortnite", "Fortnite Battle Royale"], 0),
    (&["Genshin Impact"], 0),
    (&["Honkai: Star Rail"], 0),
    (&["League of Legends"], 0),
    (&["Lost Ark"], 1599340),
    (&["Marvel Rivals"], 2767030),
    (&["Old School RuneScape"], 1343370),
    (&["Overwatch 2"], 2357570),
    (&["Path of Exile"], 238960),
    (&["Path of Exile 2"], 2694490),
    (&["PUBG: Battlegrounds"], 578080),
    (&["Rocket League"], 252950),
    (&["RuneScape"], 1343400),
    (&["SMITE"], 386360),
    (&["SMITE 2"], 2437170),
    (&["THE FINALS"], 2073850),
    (&["Throne and Liberty"], 2429640),
    (&["Valorant"], 0),
    (&["War Thunder"], 236390),
    (&["Warframe"], 230410),
    (&["World of Tanks"], 1407200),
    (&["World of Warships"], 552990),
    (&["Wuthering Waves"], 3513350),
    (&["Zenless Zone Zero"], 0),
];

/// Said on the game's page.
pub const NOTE: &str = "This is an online game. Its progress is kept on its servers, so Lodestar doesn't back it up by \
                        itself.";

/// The list has the game: by its Steam app id when it has one, else by the name its launcher gives it.
fn listed(g: &Game) -> bool {
    if g.emu.is_some() {
        return false;
    }
    let plain = |s: &str| s.replace(['®', '™', '©'], "").trim().to_lowercase();
    match g.steam_appid() {
        Some(id) => GAMES.iter().any(|(_, steam)| *steam == id),
        None => {
            let name = plain(&g.name);
            GAMES.iter().any(|(names, _)| names.iter().any(|n| plain(n) == name))
        }
    }
}

/// An online game that automatic backups leave out: not when the player added a save folder for it or
/// set when it is backed up.
pub fn left_out(g: &Game, c: &super::SavesConfig) -> bool {
    if !listed(g) {
        return false;
    }
    let key = c.key(g);
    let own = c.own.get(&key).is_some_and(|v| !v.is_empty());
    let when = c.games.get(&key).and_then(super::GameRules::when);
    !own && when.is_none_or(|w| w == super::rules::When::ByHand)
}

/// Its details say it has several players and no single-player mode: no folder is guessed to be its
/// saves. Nothing else goes by this, as such a game may keep worlds or characters on the computer.
pub fn never_alone(g: &Game) -> bool {
    g.emu.is_none() && player_modes(&g.meta.features) == (false, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;

    #[test]
    fn games_are_listed_once_by_id_or_exact_name() {
        let mut names: Vec<String> = GAMES.iter().flat_map(|(n, _)| n.iter().map(|n| n.to_lowercase())).collect();
        let mut ids: Vec<u32> = GAMES.iter().map(|(_, id)| *id).filter(|id| *id != 0).collect();
        let (n, i) = (names.len(), ids.len());
        names.sort();
        names.dedup();
        ids.sort();
        ids.dedup();
        assert_eq!((names.len(), ids.len()), (n, i));
        let named = |source, id: &str, name: &str| Game { source, source_id: id.into(), ..Game::blank(name) };
        for name in ["Rocket League", "Rocket League®", "fall guys", "Brawlhalla"] {
            assert!(listed(&named(Source::Lutris, "5", name)), "{name}");
        }
        for name in ["Rocket League 2", "Rocket", "SMITE Tactics", ""] {
            assert!(!listed(&named(Source::Lutris, "5", name)), "{name}");
        }
        assert!(listed(&named(Source::Steam, "291550", "Any name")));
        assert!(!listed(&named(Source::Steam, "4242", "Brawlhalla")), "another game's id");
    }
}
