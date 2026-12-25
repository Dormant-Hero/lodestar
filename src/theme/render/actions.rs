//! A desktop element's `action`, read into Lodestar's closed list. The renderer runs the
//! actions that set the view's variables itself; the rest go back to the host, which runs them
//! as Lodestar's own buttons do.

#[cfg(test)]
mod tests;

use crate::theme::model::ident::is_element_id;
use crate::theme::model::{Action, VarValue};
use crate::theme::render::bind::Vars;

/// The longest address a `link:` opens.
pub(crate) const LINK_CHARS: usize = 2_048;

/// One action a desktop part can run. Texts may hold bindings (`filter:genre:{each}`) until
/// `bound` writes them for the element clicked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    /// Play, Install or Stop, as the game's state says.
    Play,
    /// The game's menu.
    More,
    /// The Edit dialog.
    Edit,
    /// Select the tile's or row's game.
    Select,
    /// Lodestar's main menu.
    Menu,
    Search,
    /// Show or hide the filter panel.
    Filters,
    Random,
    Favorite,
    /// The game's install folder in the file manager.
    InstallFolder,
    /// Filter the library by a value of a field; without one written, by the game's own value.
    Filter(FilterField, Option<String>),
    /// Open the address in the browser.
    Link(String),
    Open(Section),
    View(Layout),
    /// Set a view variable (name, value as written).
    Set(String, String),
    /// Flip a view variable that holds true or false.
    Toggle(String),
}

/// What `filter:` can filter by: the fields a game page's values filter by when clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterField {
    Genre,
    Platform,
    Developer,
    Publisher,
    Tag,
    Source,
    Year,
    Completion,
    Score,
    Playtime,
    Size,
    /// Controller support and the Steam Deck rating.
    Feature,
    TimeToBeat,
}

impl FilterField {
    const ALL: [(&'static str, FilterField); 13] = [
        ("genre", FilterField::Genre),
        ("platform", FilterField::Platform),
        ("developer", FilterField::Developer),
        ("publisher", FilterField::Publisher),
        ("tag", FilterField::Tag),
        ("source", FilterField::Source),
        ("year", FilterField::Year),
        ("completion", FilterField::Completion),
        ("score", FilterField::Score),
        ("playtime", FilterField::Playtime),
        ("size", FilterField::Size),
        ("feature", FilterField::Feature),
        ("timetobeat", FilterField::TimeToBeat),
    ];

    fn read(word: &str) -> Option<FilterField> {
        FilterField::ALL.iter().find(|(w, _)| *w == word).map(|(_, f)| *f)
    }
}

/// The parts of the window `open:` shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Library,
    Stats,
    Addons,
    Settings,
}

/// The ways the desktop shows the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    Grid,
    List,
    Details,
}

/// Why an action can't run in the desktop window. The renderer leaves an element with one of
/// these unclickable; the Check page names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// Not an action Lodestar has.
    Unknown(String),
    /// An action of controller mode.
    ControllerOnly(String),
    /// An action a later Lodestar runs.
    Later(String),
    /// A variable name that isn't one: letters, digits, `_` and `-`.
    BadName(String),
    /// `toggle:` of a variable the view gives a value other than true or false.
    NotOnOff(String),
    /// A `link:` among other actions: it has to be the element's only one.
    LinkNotAlone,
    /// A `link:` whose address isn't an `http://` or `https://` one (or is too long).
    LinkNotWeb,
    /// A `link:` with a binding in it: only `{each.url}` over `{game.links}` may be one.
    LinkBound,
    /// `link:{each.url}` outside a box repeated over `{game.links}`.
    LinkOutsideLinks,
}

/// An element's actions, clicked: written for the element, for the host to run.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Acted {
    pub acts: Vec<Act>,
    /// The tile's, list row's or group header's item the part was drawn for.
    pub item: Option<u64>,
    /// The element's id, and the item of the repeated box it is in, from 0.
    pub id: String,
    pub copy: Option<usize>,
}

/// What an action is read against.
#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    /// The view's variables and their first values.
    pub vars: &'a Vars,
    /// The element is inside a box repeated over `{game.links}` (the innermost repeat).
    pub in_links: bool,
}

/// The only binding a `link:` may be: the address of one of the game's links.
const LINK_URL: &str = "{each.url}";

/// Read an element's action. One entry that can't run makes the whole action unusable.
pub(crate) fn parse(action: &Action, at: Context) -> Result<Vec<Act>, Problem> {
    match action {
        Action::One(a) => Ok(vec![one(a, at)?]),
        Action::Many(list) => list
            .iter()
            .map(|a| match one(a, at)? {
                Act::Link(_) if list.len() > 1 => Err(Problem::LinkNotAlone),
                act => Ok(act),
            })
            .collect(),
    }
}

fn one(text: &str, at: Context) -> Result<Act, Problem> {
    let unknown = || Problem::Unknown(text.to_string());
    let (word, rest) = match text.split_once(':') {
        Some((w, r)) => (w, Some(r)),
        None => (text, None),
    };
    let act = match (word, rest) {
        ("play", None) => Act::Play,
        ("more", None) => Act::More,
        ("edit", None) => Act::Edit,
        ("select", None) => Act::Select,
        ("menu", None) => Act::Menu,
        ("search", None) => Act::Search,
        ("filters", None) => Act::Filters,
        ("random", None) => Act::Random,
        ("favorite", None) => Act::Favorite,
        ("install_folder", None) => Act::InstallFolder,
        ("details" | "back" | "next_collection" | "previous_collection" | "letter_jump", None)
        | ("open", Some("home" | "collections" | "games")) => return Err(Problem::ControllerOnly(text.to_string())),
        ("cycle" | "sound", Some(_)) => return Err(Problem::Later(text.to_string())),
        ("filter", Some(rest)) => {
            let (field, value) = match rest.split_once(':') {
                Some((_, "")) => return Err(unknown()),
                Some((f, v)) => (f, Some(v.to_string())),
                None => (rest, None),
            };
            Act::Filter(FilterField::read(field).ok_or_else(unknown)?, value)
        }
        ("link", Some(url)) => link(url, at)?,
        ("open", Some(target)) => Act::Open(match target {
            "library" => Section::Library,
            "stats" => Section::Stats,
            "addons" => Section::Addons,
            "settings" => Section::Settings,
            _ => return Err(unknown()),
        }),
        ("view", Some(layout)) => Act::View(match layout {
            "grid" => Layout::Grid,
            "list" => Layout::List,
            "details" => Layout::Details,
            _ => return Err(unknown()),
        }),
        ("set", Some(rest)) => {
            let (name, value) = rest.split_once('=').ok_or_else(unknown)?;
            Act::Set(var_name(name, text)?, value.to_string())
        }
        ("toggle", Some(name)) => {
            let name = var_name(name, text)?;
            if at.vars.get(&name).is_some_and(|v| !matches!(v, VarValue::Bool(_))) {
                return Err(Problem::NotOnOff(name));
            }
            Act::Toggle(name)
        }
        _ => return Err(unknown()),
    };
    Ok(act)
}

/// The name in `var.<name>`, if it is one.
fn var_name(written: &str, text: &str) -> Result<String, Problem> {
    let name = written.strip_prefix("var.").ok_or_else(|| Problem::Unknown(text.to_string()))?;
    if is_element_id(name) { Ok(name.to_string()) } else { Err(Problem::BadName(name.to_string())) }
}

fn link(url: &str, at: Context) -> Result<Act, Problem> {
    if url == LINK_URL {
        return if at.in_links { Ok(Act::Link(url.to_string())) } else { Err(Problem::LinkOutsideLinks) };
    }
    if url.contains('{') {
        return Err(Problem::LinkBound);
    }
    web(url).map(|u| Act::Link(u.to_string())).ok_or(Problem::LinkNotWeb)
}

/// `url` when it is an `http://` or `https://` address a link may open: checked when the
/// action is read and again, written for the game, when it is clicked.
pub(crate) fn web(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let ok = (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !rest.is_empty()
        && url.len() <= LINK_CHARS
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(url)
}

impl Act {
    /// Change the part's variables if the action does; whether it does.
    pub(crate) fn set_vars(&self, vars: &mut Vars) -> bool {
        match self {
            Act::Set(name, value) => super::bind::set_var(vars, name, value),
            Act::Toggle(name) => super::bind::toggle_var(vars, name),
            _ => return false,
        }
        true
    }

    /// It filters by a value that came out empty: there is nothing to filter by, and the game's
    /// own value isn't what the theme asked for.
    pub(crate) fn filters_by_nothing(&self) -> bool {
        matches!(self, Act::Filter(_, Some(v)) if v.trim().is_empty())
    }

    /// The action with its texts written for the element clicked (`write` writes a template
    /// with the element's bindings). A link's address is checked again: it may have come from
    /// a store.
    pub(crate) fn bound(&self, write: &mut dyn FnMut(&str) -> String) -> Option<Act> {
        Some(match self {
            Act::Filter(field, Some(v)) => Act::Filter(*field, Some(write(v))),
            Act::Link(url) => Act::Link(web(&write(url))?.to_string()),
            Act::Set(name, v) => Act::Set(name.clone(), write(v)),
            act => act.clone(),
        })
    }
}
