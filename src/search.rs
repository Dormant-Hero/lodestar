//! Fuzzy matching for the search box. No allocations on the hot path beyond lowercasing.

use crate::names::{fold_char, folded};

/// Scores from here up are word or substring matches; below are the loose acronym ones.
const CLOSE: i32 = 2_000;

/// Narrow `games` (kept in their order) to those whose name, from `name`, matches `query`,
/// loose acronym matches included: [`leave_out_loose`] decides on those once the games shown
/// are known.
pub fn retain_matches<'a>(query: &str, games: &mut Vec<usize>, name: impl Fn(usize) -> &'a str) {
    games.retain(|&i| score(query, name(i)).is_some());
}

/// Leave out loose acronym matches from `games` (the games actually shown, every one a match)
/// when one of them matches `query` more closely: "dead" finds the Dead Rising games, not
/// "DRAGON QUEST … Definitive Edition" as well, while "tlou" still finds The Last of Us. It
/// has to see the shown games only: a closer match the view hides must not take the loose
/// ones away.
pub fn leave_out_loose<'a>(query: &str, games: &mut Vec<usize>, name: impl Fn(usize) -> &'a str) {
    if query.trim().is_empty() {
        return;
    }
    let scored: Vec<(usize, i32)> = games.iter().filter_map(|&i| score(query, name(i)).map(|s| (i, s))).collect();
    if scored.iter().any(|&(_, s)| s >= CLOSE) {
        games.clear();
        games.extend(scored.into_iter().filter(|&(_, s)| s >= CLOSE).map(|(i, _)| i));
    }
}

/// Score `query` against `text`; `None` = no match. Higher is better.
/// Prefers: exact > prefix > word-prefix > substring > in-order subsequence (with bonuses for
/// matches at word starts and consecutive runs). Ignores case, accents ("okami" finds "Ōkami",
/// "pokémon" finds "Pokemon") and punctuation ("baldurs gate" finds "Baldur's Gate 3", and a
/// stray comma at the end of the query changes nothing).
pub fn score(query: &str, text: &str) -> Option<i32> {
    let mut q_str = plain(query);
    let mut t_lower = plain(text);
    if q_str.is_empty() {
        // Only punctuation was typed: look for it as it is.
        q_str = folded(query.trim()).collect();
        t_lower = folded(text).collect();
        if q_str.is_empty() {
            return Some(0);
        }
    }
    let q: Vec<char> = q_str.chars().filter(|c| !c.is_whitespace()).collect();
    if t_lower == q_str {
        return Some(10_000);
    }
    if t_lower.starts_with(&q_str) {
        return Some(8_000 - t_lower.len() as i32);
    }
    // Word prefix ("ring" in "elden ring")
    if t_lower.split(|c: char| !c.is_alphanumeric()).any(|w| !w.is_empty() && w.starts_with(&q_str)) {
        return Some(6_000 - t_lower.len() as i32);
    }
    if t_lower.contains(&q_str) {
        return Some((4_000 - t_lower.len() as i32).max(CLOSE));
    }
    // Acronym / subsequence, ignoring spaces in the query. Word starts are taken from the original
    // text so camel-case humps count too ("osrs" → Old School RuneScape).
    let mut t: Vec<char> = Vec::with_capacity(text.len());
    let mut starts: Vec<bool> = Vec::with_capacity(text.len());
    let mut prev: Option<char> = None;
    for c in text.chars() {
        let mut lower = fold_char(c).peekable();
        if lower.peek().is_none() {
            // A separate accent mark: part of the letter before it.
            continue;
        }
        let word_start = match prev {
            None => true,
            Some(p) => {
                !p.is_alphanumeric()
                    || (c.is_ascii_digit() && !p.is_ascii_digit())
                    || (c.is_uppercase() && p.is_lowercase())
            }
        };
        for (k, l) in lower.enumerate() {
            t.push(l);
            starts.push(word_start && k == 0);
        }
        prev = Some(c);
    }
    let mut qi = 0;
    let mut s = 0i32;
    let mut prev_match: Option<usize> = None;
    for (ti, &c) in t.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            // Loose matches must stay meaningful: every matched char either starts a word
            // ("ff7" → Final Fantasy 7) or continues the previous match ("witch" in "witcher").
            let word_start = starts[ti];
            let consecutive = prev_match == Some(ti.wrapping_sub(1));
            if !word_start && !consecutive {
                continue;
            }
            s += 10;
            if word_start {
                s += 30;
            }
            if consecutive {
                s += 15;
            }
            prev_match = Some(ti);
            qi += 1;
        }
    }
    if qi == q.len() { Some((s - t.len() as i32).min(CLOSE - 1)) } else { None }
}

/// `s` as search compares it: folded (see [`folded`]), with apostrophes, full stops and commas
/// left out ("Baldur's" reads "baldurs", "40,000" reads "40000"), any other punctuation read as
/// a space ("Half-Life" reads "half life") and runs of spaces as one.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in folded(s) {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else if !matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '`' | '.' | ',') {
            gap = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn ranking() {
        let exact = score("doom", "DOOM").unwrap();
        let prefix = score("doom", "DOOM Eternal").unwrap();
        let word = score("ring", "ELDEN RING").unwrap();
        let sub = score("lden", "ELDEN RING").unwrap();
        let acr = score("ff7", "FINAL FANTASY VII 7").unwrap();
        assert!(exact > prefix && prefix > word && word > sub && sub > acr);
        assert!(score("xyz", "ELDEN RING").is_none());
        assert!(score("er", "ELDEN RING").is_some());
        assert!(score("wild hunt", "The Witcher 3 Wild Hunt").is_some());
        // Too-loose subsequences are rejected.
        assert!(score("dead", "Shadow of the Tomb Raider").is_none());
        assert!(score("dead", "Pathfinder Wrath of the Righteous").is_none());
        assert!(score("dead", "Dead Island Definitive Edition").is_some());
        assert!(score("tlou", "The Last of Us").is_some());
        assert!(score("bg3", "Baldur's Gate 3").is_some());
        assert!(score("osrs", "Old School RuneScape").is_some());
        assert!(score("mr", "Metaphor: ReFantazio").is_some());
        assert!(score("cape", "Old School RuneScape").is_some()); // substring
        assert!(score("İs", "İstanbul Stories").is_some()); // lowercase expands to two chars
    }

    #[test]
    fn accents_dont_matter() {
        assert!(score("okami", "Ōkami HD").is_some());
        assert!(score("pokemon", "Pokémon Légendes: Arceus").is_some());
        assert!(score("pokémon", "Pokemon Snap").is_some());
        assert!(score("ok", "O\u{304}kami").is_some(), "a separate accent mark");
        assert_eq!(score("élan vital", "Élan Vital"), Some(10_000), "still an exact match");
    }

    #[test]
    fn loose_matches_only_without_closer_ones() {
        let names = [
            "Dead Rising 2",
            "DRAGON QUEST XI S: Echoes of an Elusive Age Definitive Edition",
            "FIFA 22",
            "FINAL FANTASY VII REMAKE",
            "The Last of Us",
        ];
        let found = |q: &str| {
            let mut v: Vec<usize> = (0..names.len()).collect();
            super::retain_matches(q, &mut v, |i| names[i]);
            super::leave_out_loose(q, &mut v, |i| names[i]);
            v.into_iter().map(|i| names[i]).collect::<Vec<_>>()
        };
        assert_eq!(found("dead"), ["Dead Rising 2"]);
        assert_eq!(found("fifa"), ["FIFA 22"]);
        assert_eq!(found("tlou"), ["The Last of Us"], "an acronym alone still finds its game");
        assert_eq!(found("ffvii"), ["FINAL FANTASY VII REMAKE"]);
    }

    #[test]
    fn punctuation_doesnt_matter() {
        assert!(score("baldurs,", "Baldur's Gate 3").is_some(), "a stray comma at the end");
        assert!(score("dead.", "Dead Island").is_some());
        assert_eq!(score("baldurs gate 3", "Baldur's Gate 3"), Some(10_000));
        assert_eq!(score("half life", "Half-Life"), Some(10_000));
        assert_eq!(score("half-life", "Half-Life"), Some(10_000));
        assert!(
            score("40000", "Warhammer 40,000: Space Marine").unwrap() >= 4_000 - 40,
            "read as a word, not an acronym"
        );
        assert!(score("metaphor refantazio", "Metaphor: ReFantazio").is_some());
        assert!(score("?", "What?").is_some(), "only punctuation typed");
        assert!(score("?", "DOOM").is_none());
    }
}
