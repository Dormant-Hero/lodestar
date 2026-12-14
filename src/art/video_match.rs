//! Matching video files to games by their names, for the "Add videos" screen.
//!
//! A file is a **sure** match when, after both are cleaned the same way, its name is the
//! game's name or the name of the game's ROM (an emulated game's ROM file or its No-Intro /
//! Redump name: ES-DE names its videos after the ROM). Cleaning folds case and accents, drops ™
//! ® ©, apostrophes, full stops and commas, reads any other punctuation and `_` as a space, and
//! for the file also drops `(…)` / `[…]` groups ("(USA)", "[1080p]") and words videos are
//! often named with at its end ("trailer", "gameplay", "1080p" …), putting those back one by
//! one when the shorter name is no game's ("Pokémon Snap", "Cyberpunk 2077"). A file that isn't sure gets
//! the game the search box would put first as a **guess**, when that is at least a whole-word
//! match and not a near tie; anything else is left over for the user to place. Nothing is
//! applied from here: the screen shows sure matches ticked and guesses unticked.
//!
//! CONTRACT:
//!   pub struct Named { id, name, roms }       one game as the matcher sees it
//!   pub enum Found { Sure(GameId), Guess(GameId), None }
//!   pub fn match_file(stem, games) -> Found
//!   pub fn clean(s) -> String                  the cleaning, for names and file names alike

use crate::model::GameId;

/// One game as the matcher sees it.
#[derive(Clone, Debug)]
pub struct Named {
    pub id: GameId,
    pub name: String,
    /// An emulated game's ROM names (`art::sources::rom_names`).
    pub roms: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Sure(GameId),
    Guess(GameId),
    None,
}

/// Words a video's file name often ends with that aren't part of the game's name.
const NOISE: [&str; 24] = [
    "trailer",
    "teaser",
    "launch",
    "official",
    "gameplay",
    "reveal",
    "announce",
    "announcement",
    "video",
    "clip",
    "snap",
    "hd",
    "4k",
    "1080p",
    "720p",
    "2160p",
    "60fps",
    "30fps",
    "final",
    "loop",
    "intro",
    "preview",
    "story",
    "cinematic",
];

/// `s` lower case without accents, ™ ® ©, apostrophes, full stops or commas, other punctuation
/// and `_` as one space between words.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in crate::names::folded(s) {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else if !matches!(c, '\'' | '’' | '.' | ',' | '™' | '®' | '©') {
            gap = true;
        }
    }
    out
}

/// A file name cleaned for matching: without bracketed groups and trailing noise words.
#[cfg(test)]
fn clean_file(stem: &str) -> String {
    let words = file_words(stem);
    words[..kept(&words)].join(" ")
}

/// A file name's words without its bracketed groups, cleaned.
fn file_words(stem: &str) -> Vec<String> {
    let mut plain = String::with_capacity(stem.len());
    let mut depth = 0u32;
    for c in stem.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => plain.push(' '),
        }
    }
    clean(&plain).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// How many of `words` are left once the noise words at the end are dropped (one at least).
/// "v2", "2015": a version or year at the very end goes with the noise before it.
fn kept(words: &[String]) -> usize {
    let noise = |w: &str| {
        NOISE.contains(&w)
            || (w.len() > 1 && w.starts_with('v') && w[1..].bytes().all(|b| b.is_ascii_digit()))
            || (w.len() == 4 && w.starts_with("20") && w.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut n = words.len();
    while n > 1 && noise(&words[n - 1]) {
        n -= 1;
    }
    n
}

/// "the witcher 3" and "witcher 3" are the same name.
fn without_the(s: &str) -> &str {
    s.strip_prefix("the ").unwrap_or(s)
}

/// The game a video file (`stem`: its name without the extension) belongs to.
pub fn match_file(stem: &str, games: &[Named]) -> Found {
    let whole = clean(stem);
    let words = file_words(stem);
    if words.is_empty() {
        return Found::None;
    }
    let file = words[..kept(&words)].join(" ");
    // Sure: the ROM's own name (with its groups: ES-DE names videos exactly after the ROM),
    // else the game's name. Two games with that name: not sure which.
    let rom_hit: Vec<GameId> =
        games.iter().filter(|g| g.roms.iter().any(|r| clean(r) == whole)).map(|g| g.id).collect();
    if let [one] = rom_hit.as_slice() {
        return Found::Sure(*one);
    }
    // The name, with the noise words put back one by one, the longest name first: "Pokémon
    // Snap" ends in one, and "Cyberpunk 2077 official trailer" names Cyberpunk 2077.
    // The whole name first, brackets and all: "Prey (2006)" is that game, not "Prey".
    let names: Vec<(GameId, String)> = games.iter().map(|g| (g.id, clean(&g.name))).collect();
    let tries = (kept(&words)..=words.len()).rev().map(|n| words[..n].join(" "));
    for file in std::iter::once(whole.clone()).chain(tries) {
        let hit: Vec<GameId> =
            names.iter().filter(|(_, name)| without_the(name) == without_the(&file)).map(|(id, _)| *id).collect();
        match hit.as_slice() {
            [one] => return Found::Sure(*one),
            [first, ..] => return Found::Guess(*first),
            [] => {}
        }
    }
    // Guess: the search box's best answer, when it is at least a whole word and clearly ahead.
    const WORD: i32 = 2_000;
    let mut best: Option<(i32, GameId)> = None;
    let mut second = i32::MIN;
    for g in games {
        let s = crate::search::score(&file, &g.name)
            .into_iter()
            .chain(g.roms.iter().filter_map(|r| crate::search::score(&file, r)))
            // The other way round: "fallout 4 nuka world" names a video of Fallout 4.
            .chain(contains_words(&file, &clean(&g.name)).then_some(WORD + 500))
            .max();
        let Some(s) = s else { continue };
        match best {
            Some((b, _)) if s <= b => second = second.max(s),
            _ => {
                if let Some((b, _)) = best {
                    second = second.max(b);
                }
                best = Some((s, g.id));
            }
        }
    }
    match best {
        Some((s, id)) if s >= WORD && s - second.max(0) >= 50 => Found::Guess(id),
        _ => Found::None,
    }
}

/// `name`'s words start `file`'s ("fallout 4" in "fallout 4 nuka world"), at least two words or
/// one of five letters or more, so a short word alone ("doom" in "doom eternal") doesn't count.
fn contains_words(file: &str, name: &str) -> bool {
    let name = without_the(name);
    let file = without_the(file);
    !name.is_empty()
        && (name.contains(' ') || name.len() >= 5)
        && file.strip_prefix(name).is_some_and(|rest| rest.starts_with(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Vec<Named> {
        let g = |id, name: &str| Named { id, name: name.into(), roms: vec![] };
        vec![
            g(1, "Halo: The Master Chief Collection"),
            g(2, "DOOM Eternal"),
            g(3, "DOOM"),
            g(4, "Fallout 4"),
            g(5, "NieR:Automata™"),
            g(6, "Sekiro™: Shadows Die Twice"),
            g(7, "Tomb Raider"),
            g(8, "Rise of the Tomb Raider"),
            g(9, "Shadow of the Tomb Raider"),
            g(10, "The Witcher 3: Wild Hunt — Remastered"),
            g(11, "Baldur's Gate 3"),
            g(12, "Dragon's Dogma 2"),
            g(13, "Dragon's Dogma: Dark Arisen"),
            Named {
                id: 20,
                name: "Chrono Trigger".into(),
                roms: vec!["Chrono Trigger (USA)".into(), "chrono_trigger_us".into()],
            },
            g(30, "Pokémon Snap"),
            g(31, "Cyberpunk 2077"),
            g(32, "Prey"),
            g(33, "Prey (2006)"),
        ]
    }

    #[test]
    fn file_names_are_cleaned_like_game_names() {
        assert_eq!(clean("NieR:Automata™"), "nier automata");
        assert_eq!(clean("Baldur's Gate 3"), "baldurs gate 3");
        assert_eq!(clean("Warhammer 40,000: Rogue Trader"), "warhammer 40000 rogue trader");
        assert_eq!(clean("Pokémon_Snap"), "pokemon snap");
        assert_eq!(clean_file("Halo MCC - Trailer [1080p]"), "halo mcc");
        assert_eq!(clean_file("DOOM_Eternal_launch_trailer"), "doom eternal");
        assert_eq!(clean_file("Chrono Trigger (USA)"), "chrono trigger");
        assert_eq!(clean_file("ff7_rebirth_teaser_v2"), "ff7 rebirth");
        assert_eq!(clean_file("Fallout 4 Official Trailer 2015"), "fallout 4");
        assert_eq!(clean_file("trailer"), "trailer", "a name made only of noise keeps its last word");
    }

    #[test]
    fn exact_names_are_sure() {
        let l = lib();
        assert_eq!(match_file("Fallout 4", &l), Found::Sure(4));
        assert_eq!(match_file("DOOM_Eternal_launch_trailer", &l), Found::Sure(2));
        assert_eq!(match_file("doom", &l), Found::Sure(3), "DOOM, not DOOM Eternal");
        assert_eq!(match_file("NieR Automata", &l), Found::Sure(5));
        assert_eq!(match_file("Sekiro Shadows Die Twice", &l), Found::Sure(6));
        assert_eq!(match_file("baldurs_gate_3 [4K]", &l), Found::Sure(11));
        assert_eq!(match_file("Witcher 3 - Wild Hunt - Remastered", &l), Found::Sure(10));
        assert_eq!(match_file("Pokemon Snap", &l), Found::Sure(30), "accents fold");
        assert_eq!(match_file("Cyberpunk 2077 official trailer", &l), Found::Sure(31), "2077 is no year");
        assert_eq!(match_file("Prey (2006)", &l), Found::Sure(33), "brackets of the game's own name");
        assert_eq!(match_file("Prey [1080p]", &l), Found::Sure(32));
    }

    #[test]
    fn rom_names_are_sure_as_es_de_names_its_videos() {
        let l = lib();
        assert_eq!(match_file("Chrono Trigger (USA)", &l), Found::Sure(20));
        assert_eq!(match_file("chrono_trigger_us", &l), Found::Sure(20));
    }

    #[test]
    fn close_names_are_only_guesses_and_unclear_ones_are_left_over() {
        let l = lib();
        // The year and "trailer" go: the plain Tomb Raider, not its sequels.
        assert_eq!(match_file("tomb raider 2013 trailer", &l), Found::Sure(7));
        assert_eq!(match_file("Witcher 3", &l), Found::Guess(10));
        assert_eq!(match_file("Fallout 4 Nuka World DLC", &l), Found::Guess(4));
        // Initials alone are too loose to guess from.
        assert_eq!(match_file("Halo MCC - Trailer [1080p]", &l), Found::None);
        // Equally good for two games: left for the user.
        assert_eq!(match_file("dragons dogma", &l), Found::None);
        assert_eq!(match_file("intro_loop_final", &l), Found::None);
        assert_eq!(match_file("[1080p]", &l), Found::None);
        assert_eq!(match_file("", &l), Found::None);
        assert_eq!(match_file("Fallout 4", &[]), Found::None);
    }

    #[test]
    fn two_games_of_one_name_are_never_sure() {
        let g = |id| Named { id, name: "Tetris".into(), roms: vec![] };
        assert_eq!(match_file("Tetris", &[g(1), g(2)]), Found::Guess(1));
    }
}
