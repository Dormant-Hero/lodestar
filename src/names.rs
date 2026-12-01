//! Game names compared the way people read them: an accented letter counts as its base letter,
//! so "Ōkami" sorts among the O's and "Élan" among the E's instead of after Z, and a number by
//! its value, so "Crystal Sky 44" comes before "Crystal Sky 120".

use std::cmp::Ordering;
use std::iter::Peekable;

/// `c` in lower case without its accent: 'Ō' → 'o', 'ß' → "ss", 'Æ' → "ae". Combining accents
/// (names written with separate accent marks) give nothing; other characters stay as they are.
pub fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).flat_map(|c| {
        let (a, b) = base_letter(c);
        std::iter::once(a).chain(b)
    })
}

/// `s` in lower case without accents (see [`fold_char`]).
pub fn folded(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().flat_map(fold_char)
}

/// The first letter of a name for letter jumps and `{game.letter}`, upper case and without its
/// accent ('Ō' → 'O').
pub fn first_letter(s: &str) -> Option<char> {
    folded(s).next().map(|c| c.to_uppercase().next().unwrap_or(c))
}

/// Order of two sort names (`Game::sort_name`). Names that only differ in accents or in leading
/// zeros keep a fixed order: the plain spelling first.
pub fn cmp_names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (folded(a).peekable(), folded(b).peekable());
    loop {
        let (c, d) = match (x.peek(), y.peek()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&c), Some(&d)) => (c, d),
        };
        let o = if c.is_ascii_digit() && d.is_ascii_digit() {
            cmp_numbers(&mut x, &mut y)
        } else {
            x.next();
            y.next();
            c.cmp(&d)
        };
        if o != Ordering::Equal {
            return o;
        }
    }
}

/// Compare the runs of digits both iterators start with by their value, consuming them.
fn cmp_numbers<I: Iterator<Item = char>>(x: &mut Peekable<I>, y: &mut Peekable<I>) -> Ordering {
    while x.next_if_eq(&'0').is_some() {}
    while y.next_if_eq(&'0').is_some() {}
    // The longer number is bigger; of two as long, the first differing digit decides.
    let mut first = Ordering::Equal;
    loop {
        match (x.next_if(char::is_ascii_digit), y.next_if(char::is_ascii_digit)) {
            (None, None) => return first,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) => first = first.then(c.cmp(&d)),
        }
    }
}

/// The base letter(s) of a lower-case Latin letter with an accent or a ligature.
fn base_letter(c: char) -> (char, Option<char>) {
    let base = match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'æ' => return ('a', Some('e')),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ð' | 'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĳ' => return ('i', Some('j')),
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'œ' => return ('o', Some('e')),
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ß' => return ('s', Some('s')),
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'þ' => return ('t', Some('h')),
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    };
    (base, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_fold_to_their_base_letter() {
        assert_eq!(folded("Ōkami HD").collect::<String>(), "okami hd");
        assert_eq!(folded("Pokémon Légendes").collect::<String>(), "pokemon legendes");
        assert_eq!(folded("Straße Æon").collect::<String>(), "strasse aeon");
        // Written with a separate accent mark (U+0304).
        assert_eq!(folded("O\u{304}kami").collect::<String>(), "okami");
        assert_eq!(folded("東方 Project").collect::<String>(), "東方 project");
        assert_eq!(first_letter("élan"), Some('E'));
        assert_eq!(first_letter(""), None);
    }

    #[test]
    fn accented_names_sort_with_their_base_letter() {
        let mut v = vec!["yakuza 0", "ōkami hd", "élan vital", "okami", "outer wilds", "elden ring", "zork"];
        v.sort_by(|a, b| cmp_names(a, b));
        assert_eq!(v, ["élan vital", "elden ring", "okami", "ōkami hd", "outer wilds", "yakuza 0", "zork"]);
        assert_eq!(cmp_names("okami", "ōkami"), Ordering::Less, "the plain spelling first");
    }

    #[test]
    fn numbers_sort_by_their_value() {
        let mut v =
            vec!["crystal sky 120", "crystal sky 44", "crystal sky 11", "crystal sky", "crystal sky 9b", "2064"];
        v.sort_by(|a, b| cmp_names(a, b));
        assert_eq!(v, ["2064", "crystal sky", "crystal sky 9b", "crystal sky 11", "crystal sky 44", "crystal sky 120"]);
        assert_eq!(cmp_names("fifa 07", "fifa 7"), Ordering::Less, "same value: the plain spelling decides");
        assert_eq!(cmp_names("game 2 b", "game 02 a"), Ordering::Greater, "then the rest of the name");
        assert_eq!(cmp_names("x 99999999999999999999999", "x 100000000000000000000000"), Ordering::Less);
    }
}
