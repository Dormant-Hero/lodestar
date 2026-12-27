//! The values a theme can show (`{game.name}`, `{art.cover}` …), in plain words, for the
//! bindings picker. The list follows theme/model.rs.

use crate::theme::render::expr::{bindings_in, indexed, without_filters};

/// What a value is good for (which fields the picker offers it in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Text,
    Picture,
    /// 0..1 (progress bars, ratings).
    Share,
    /// True / empty (conditions).
    Flag,
    /// Only a picture's whole value: offered in the picture's own list, never added to a text.
    Whole,
}

pub struct Binding {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub kind: Use,
}

const fn b(group: &'static str, key: &'static str, label: &'static str, kind: Use) -> Binding {
    Binding { key, label, group, kind }
}

use Use::*;

pub const ALL: &[Binding] = &[
    b("Game", "game.name", "Name", Text),
    b("Game", "game.description", "Description", Text),
    b("Game", "game.developer", "Developer", Text),
    b("Game", "game.publisher", "Publisher", Text),
    b("Game", "game.genre", "Genres (comma separated)", Text),
    b("Game", "game.genrelist", "Genres (one pill each)", Text),
    b("Game", "game.genres", "Genres (a list: [0] is the first)", Text),
    b("Game", "game.year", "Release year", Text),
    b("Game", "game.platform", "Platform", Text),
    b("Game", "game.source", "Store / library", Text),
    b("Game", "game.sourcekey", "Store / library key (steam, gog …)", Text),
    b("Game", "game.tags", "Tags", Text),
    b("Game", "game.letter", "First letter", Text),
    b("Game", "game.size", "Install size", Text),
    b("Game", "game.status", "Install status", Text),
    b("Game", "game.players", "Number of players", Text),
    b("Game", "game.id", "Lodestar's number for the game", Text),
    b("Game", "game.series", "Series", Text),
    b("Game", "game.releasedate", "Release date (else the year)", Text),
    b("Game", "game.features", "Features (single player, co-op …)", Text),
    b("Game", "game.agerating", "Age rating", Text),
    b("Game", "game.region", "Region", Text),
    b("Game", "game.version", "Version", Text),
    b("Game", "game.links", "Links (their names)", Text),
    b("Game", "game.installdir", "Install folder", Text),
    b("Game", "game.notes", "Your notes", Text),
    b("Play", "game.modified", "Last changed (else added)", Text),
    b("Play", "game.playtimelabel", "Play time (“12h 30m played”)", Text),
    b("Play", "game.playtime", "Play time", Text),
    b("Play", "game.lastplayedlabel", "Last played (“Last played today”)", Text),
    b("Play", "game.lastplayed", "Last played", Text),
    b("Play", "game.playcount", "Times played", Text),
    b("Play", "game.added", "Added to the library", Text),
    b("Play", "game.completion", "Completion (“Beaten”)", Text),
    b("Play", "game.completionkey", "Completion (plan_to_play, beaten …)", Flag),
    b("Play", "game.played", "Ever played", Flag),
    b("Play", "game.favorite", "Is a favourite", Flag),
    b("Play", "game.favoritelabel", "“★ Favourite”", Text),
    b("Play", "game.installed", "Is installed", Flag),
    b("Scores", "game.rating", "Rating (0 to 1)", Share),
    b("Scores", "game.score", "Your score (0–100)", Text),
    b("Scores", "game.criticscore", "Critics' score", Text),
    b("Scores", "game.communityscore", "Players' score", Text),
    b("Scores", "game.scorelabel", "Best score (“Critics 85”)", Text),
    b("Achievements", "game.achievements", "Achievements (“12 / 40”)", Text),
    b("Achievements", "game.achievementslabel", "“12 of 40 achievements”", Text),
    b("Achievements", "game.achievementsunlocked", "Unlocked", Text),
    b("Achievements", "game.achievementstotal", "Total", Text),
    b("Achievements", "game.achievementspercent", "Share unlocked (0 to 1)", Share),
    b("Controller", "game.controllerlabel", "Controller support (“Full controller support”)", Text),
    b("Controller", "game.controllershort", "Controller support (“Full support”)", Text),
    b("Controller", "game.controller", "Controller support (full / partial / none)", Flag),
    b("Controller", "game.deck", "Steam Deck rating (verified / playable / unsupported)", Flag),
    b("Controller", "game.decklabel", "Steam Deck rating (“Deck Verified”)", Text),
    b("Controller", "game.deckshort", "Steam Deck rating (“Verified”)", Text),
    b("Controller", "game.protondb", "ProtonDB tier (platinum / gold …)", Flag),
    b("Controller", "game.protondblabel", "ProtonDB tier (“ProtonDB Gold”)", Text),
    b("Controller", "game.protondbshort", "ProtonDB tier (“Gold”)", Text),
    b("Game art", "art.cover", "Cover", Picture),
    b("Game art", "art.hero", "Background", Picture),
    b("Game art", "art.logo", "Logo", Picture),
    b("Game art", "art.banner", "Banner", Picture),
    b("Game art", "art.icon", "Icon", Picture),
    b("Game art", "art.sourceicon", "The store's add-on icon", Picture),
    b("Game art", "art.platformicon", "The console's outline (none for PC games)", Picture),
    b("Game art", "art.video", "The game's own video (a picture's video: video:{art.video})", Picture),
    b("Game art", "game.backdrop", "The game's background, in the order of the Game background page", Whole),
    b("Collection", "collection.name", "Name", Text),
    b("Collection", "collection.countlabel", "Games (“12 games”)", Text),
    b("Collection", "collection.count", "Number of games", Text),
    b("Collection", "collection.key", "Key (“platform:sony_playstation2”)", Text),
    b("Console art", "collection.art.card", "Card (the theme's, else Lodestar's)", Picture),
    b("Console art", "collection.art.hero", "Background (the theme's, else Lodestar's)", Picture),
    b("Console art", "collection.art.mark", "Name badge (the theme's, else Lodestar's)", Picture),
    b("Console art", "collection.art.device", "Device (the theme's, else Lodestar's)", Picture),
    b("Console art", "game.consoleart.card", "The game's console: card", Picture),
    b("Console art", "game.consoleart.hero", "The game's console: background", Picture),
    b("Console art", "game.consoleart.mark", "The game's console: name badge", Picture),
    b("Console art", "game.consoleart.device", "The game's console: device", Picture),
    b("Collection art", "collection.hero", "Background of a recent game", Picture),
    b("Collection art", "collection.cover", "Cover of a recent game", Picture),
    b("Collection art", "collection.logo", "Logo of a recent game", Picture),
    b("Collection art", "collection.banner", "Banner of a recent game", Picture),
    b("Collection art", "collection.icon", "Icon of a recent game", Picture),
    b("List", "list.index", "Position of the selection", Text),
    b("List", "list.count", "Number of items", Text),
    b("List", "list.countlabel", "“283 games”", Text),
    b("List", "section.name", "Open section of the rail", Text),
    b("List", "item.focused", "This item has the focus (item parts)", Flag),
    b("List", "item.hovered", "The pointer is on this tile or row", Flag),
    b("List", "item.selected", "This tile's or row's game is the selected one", Flag),
    b("List", "item.index", "This tile's or row's place in the list, from 0", Text),
    b("List", "item.first", "The first tile or row", Flag),
    b("List", "item.last", "The last tile or row", Flag),
    b("List", "item.alt", "Every other tile or row, from the second", Flag),
    b("System", "system.battery", "Battery level (“82%”)", Text),
    b("System", "system.charging", "Charging", Flag),
    b("System", "theme.dir", "The theme's folder", Text),
    b("Desktop window", "ui.show_names", "Names shown under covers", Flag),
    b("Desktop window", "ui.background_image", "The game's art shown behind the window", Flag),
    b("Desktop window", "ui.cover_width", "Cover width in the grid", Text),
    b("Desktop window", "ui.cover_height", "Cover height in the grid", Text),
    b("Repeated box", "each", "The item this copy is laid out for", Text),
    b("Repeated box", "each.index", "This copy's place, from 0", Text),
    b("Repeated box", "each.name", "A link's name", Text),
    b("Repeated box", "each.url", "A link's address", Text),
    b("This element", "self.hovered", "The pointer is on it (a box: on anything in it)", Flag),
    b("This element", "self.pressed", "It is held down (an element with an action)", Flag),
    b("This element", "self.active", "Its “Active when” holds", Flag),
];

pub fn find(key: &str) -> Option<&'static Binding> {
    ALL.iter().find(|b| b.key == key)
}

/// `b` is always empty on a controller screen: the values of a desktop part, and of an item's
/// place in a list all but the focus, which a controller screen's items have too.
fn desktop_only(b: &Binding) -> bool {
    matches!(b.group, "Desktop window" | "Repeated box" | "This element")
        || b.key.starts_with("item.") && b.key != "item.focused"
}

/// The picker offers `b` for a field that takes `kind`, of a desktop part (`desktop`) or of a
/// controller screen: a condition (`Flag`) can test every value but a picture's whole one.
pub fn offered(b: &Binding, kind: Use, desktop: bool) -> bool {
    let fits = if kind == Flag { b.kind != Whole } else { b.kind == kind };
    fits && (desktop || !desktop_only(b))
}

/// A value as the picker shows it beside its binding: a file by its name only, and an empty
/// value as "empty", with what that means in a condition for a value made for conditions.
pub fn shown(b: &Binding, value: &str) -> String {
    if value.is_empty() {
        return if b.kind == Flag { "empty (false)" } else { "empty" }.to_string();
    }
    if b.kind == Picture || b.key == "theme.dir" {
        return std::path::Path::new(value)
            .file_name()
            .map_or_else(|| value.to_string(), |n| n.to_string_lossy().into_owned());
    }
    value.to_string()
}

/// The heading of the values a condition's list opens with.
const TESTED_MOST: &str = "Yes or no, or one of a few words";

/// The values the picker lists for a field that takes `kind` (`offered`), under their headings:
/// those `search` finds, by group. A condition's list opens with the values made for conditions
/// (`Flag`), the ones tested most.
pub fn listed(kind: Use, desktop: bool, search: &str) -> Vec<(&'static str, Vec<&'static Binding>)> {
    let search = search.to_lowercase();
    let flags_first = kind == Flag && search.is_empty();
    let found = |b: &&Binding| b.label.to_lowercase().contains(&search) || b.key.contains(&search);
    let mut values: Vec<&Binding> = ALL.iter().filter(|b| offered(b, kind, desktop)).filter(found).collect();
    if flags_first {
        values.sort_by_key(|b| b.kind != Flag);
    }
    let mut out: Vec<(&str, Vec<&Binding>)> = vec![];
    for b in values {
        let heading = if flags_first && b.kind == Flag { TESTED_MOST } else { b.group };
        match out.iter_mut().find(|(h, _)| *h == heading) {
            Some((_, under)) => under.push(b),
            None => out.push((heading, vec![b])),
        }
    }
    out
}

/// Lodestar has the value `key` names, or the list it names an item of (`game.tags[0]`).
pub fn known(key: &str) -> bool {
    find(indexed(key).0).is_some()
}

/// The `{…}` keys in a text that Lodestar doesn't know (typos), once each.
pub fn unknown_in(text: &str) -> Vec<&str> {
    let mut out = vec![];
    for key in bindings_in(text).map(without_filters) {
        if !key.is_empty() && !known(key) && !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{ALL, TESTED_MOST, Use, find, listed, offered, shown, unknown_in};
    use crate::theme::render::Binder;

    #[test]
    fn an_empty_value_says_so_and_what_it_means_in_a_condition() {
        let at = |key| find(key).expect("a value");
        assert_eq!(shown(at("game.favorite"), ""), "empty (false)");
        assert_eq!(shown(at("game.played"), "true"), "true");
        assert_eq!(shown(at("game.completion"), ""), "empty");
        assert_eq!(shown(at("art.logo"), "/home/someone/art/logo.png"), "logo.png");
        assert_eq!(shown(at("theme.dir"), "/home/someone/themes/mine"), "mine");
    }

    fn keys(kind: Use, desktop: bool) -> Vec<&'static str> {
        ALL.iter().filter(|b| offered(b, kind, desktop)).map(|b| b.key).collect()
    }

    #[test]
    fn a_condition_is_offered_every_value_its_place_has() {
        let every: Vec<&str> = ALL.iter().map(|b| b.key).filter(|k| *k != "game.backdrop").collect();
        assert_eq!(keys(Use::Flag, true), every);
        let left_out: Vec<&str> = every.into_iter().filter(|k| !keys(Use::Flag, false).contains(k)).collect();
        let list = ["item.hovered", "item.selected", "item.index", "item.first", "item.last", "item.alt"];
        let window = ["ui.show_names", "ui.background_image", "ui.cover_width", "ui.cover_height"];
        let each = ["each", "each.index", "each.name", "each.url"];
        let this = ["self.hovered", "self.pressed", "self.active"];
        assert_eq!(left_out, [&list[..], &window, &each, &this].concat());
    }

    /// The headings of a list and, beside each, the keys under it.
    fn list(kind: Use, search: &str) -> Vec<(&'static str, Vec<&'static str>)> {
        let keys = |under: Vec<&super::Binding>| under.iter().map(|b| b.key).collect();
        listed(kind, false, search).into_iter().map(|(h, under)| (h, keys(under))).collect()
    }

    #[test]
    fn a_conditions_list_opens_with_the_yes_no_values_and_lists_each_value_once() {
        let whole = list(Use::Flag, "");
        assert_eq!(whole[0].0, TESTED_MOST);
        assert_eq!(whole[0].1[..4], ["game.completionkey", "game.played", "game.favorite", "game.installed"]);
        assert!(whole[0].1.iter().all(|k| find(k).is_some_and(|b| b.kind == Use::Flag)));
        assert_eq!(whole[1].0, "Game");
        assert_eq!(whole[1].1[0], "game.name");
        assert!(whole[1..].iter().flat_map(|(_, under)| under).all(|k| find(k).is_some_and(|b| b.kind != Use::Flag)));
        let mut listed: Vec<&str> = whole.into_iter().flat_map(|(_, under)| under).collect();
        let mut every = keys(Use::Flag, false);
        listed.sort_unstable();
        every.sort_unstable();
        assert_eq!(listed, every);
    }

    #[test]
    fn a_search_and_a_text_fields_list_go_by_group() {
        let played =
            vec!["game.playtimelabel", "game.lastplayedlabel", "game.lastplayed", "game.playcount", "game.played"];
        assert_eq!(list(Use::Flag, "Played"), [("Play", played)]);
        let texts = list(Use::Text, "");
        let headings: Vec<&str> = texts.iter().map(|(h, _)| *h).collect();
        assert_eq!(headings, ["Game", "Play", "Scores", "Achievements", "Controller", "Collection", "List", "System"]);
        assert_eq!(texts.into_iter().flat_map(|(_, under)| under).collect::<Vec<_>>(), keys(Use::Text, false));
    }

    #[test]
    fn a_text_field_is_offered_the_texts_its_place_has() {
        let texts: Vec<&str> = ALL.iter().filter(|b| b.kind == Use::Text).map(|b| b.key).collect();
        assert_eq!(keys(Use::Text, true), texts);
        let left_out: Vec<&str> = texts.into_iter().filter(|k| !keys(Use::Text, false).contains(k)).collect();
        assert_eq!(
            left_out,
            ["item.index", "ui.cover_width", "ui.cover_height", "each", "each.index", "each.name", "each.url"]
        );
    }

    #[test]
    fn a_value_not_offered_for_a_controller_screen_is_empty_in_a_focused_item_of_one() {
        let game = crate::model::Game::blank("Portal");
        let item = Binder { game: Some(&game), list: Some((1, 3)), focused: true, ..Default::default() };
        for b in ALL.iter().filter(|b| !offered(b, Use::Flag, false) && b.kind != Use::Whole) {
            assert_eq!(item.resolve(&format!("{{{}}}", b.key), false), "", "{}", b.key);
        }
        assert_eq!(item.resolve("{item.focused}{game.name}{list.index}", false), "truePortal2");
    }

    #[test]
    fn an_item_of_a_known_value_is_no_typo() {
        assert!(unknown_in("{game.tags[0]} {game.name[2]} {game.genres[1]} {game.genres}").is_empty());
        assert_eq!(
            unknown_in("{game.nmae[0]} {game.tags[x]} {game.nmae}"),
            ["game.nmae[0]", "game.tags[x]", "game.nmae"]
        );
    }

    #[test]
    fn a_value_is_read_from_its_braces_as_the_renderer_reads_it() {
        assert!(
            unknown_in("{ game.name | upper } {game.year|default:\\}} {game.tags[0]|lower} {} {|upper}").is_empty()
        );
        assert_eq!(unknown_in("{game.nmae|upper} {game.nmae|default:{game.name}}"), ["game.nmae"]);
        assert!(unknown_in("{game.name} {game.nmae").is_empty(), "an unclosed brace is plain text");
    }

    #[test]
    fn every_value_a_theme_can_bind_is_known() {
        for key in crate::theme::render::bind::KEYS {
            assert!(super::find(key).is_some(), "{key}");
        }
    }
}
