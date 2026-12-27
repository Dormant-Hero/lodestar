//! The Check page's lines about what the desktop window can't use in a desktop part: actions,
//! slots, states and the part's variables.

use super::{Finding, Level, Listed, bindings, condition_said, note_place, plain_reason};
use crate::theme::model::notes::element_place;
use crate::theme::model::states::{NOT_CHANGED_YET, NOT_OVERRIDABLE};
use crate::theme::render::actions::{self, Act, Context, Problem};
use crate::theme::render::bind::read_var_as;
use crate::theme::render::expr::{bindings_in, each_written, without_filters};
use crate::theme::render::{AHEAD, TEXT_SHOWN, looks_ahead};
use crate::theme::*;
use std::collections::BTreeSet;

/// The repeat whose items carry a link's address (`{each.url}`).
const LINKS: &str = "{game.links}";

pub(super) fn lines(file: &ThemeFile, listed: &mut Listed) {
    for part in DeskPart::ALL {
        if let Some(view) = file.desktop.views.get(part) {
            let place = format!("[desktop.views.{}] ", part.key());
            Walk { file, view, listed: &mut *listed }.elements(&place, &view.elements, false);
            if fixed_texts_too_long(file, part) {
                let text = format!(
                    "{place}the fixed texts of this part are longer than Lodestar shows in one part ({} KB). \
                     It is cut off there, and nothing after it is drawn. Shorten them.",
                    TEXT_SHOWN / 1000
                );
                let key = note_place(file, &place).1;
                listed.add(Level::Warning, || Finding { level: Level::Warning, text, at: None, key });
            }
            if fixed_looks_past_ahead(file, part) {
                let text = format!(
                    "{place}the states of this part give it more than 1,000 looks for the pointer (hover and press). \
                     Lodestar makes 1,000 at most ahead, and the others when the pointer first needs them. Nothing is \
                     left out. To have them all made ahead, give fewer elements such states."
                );
                let key = note_place(file, &place).1;
                listed.add(Level::Note, || Finding { level: Level::Note, text, at: None, key });
            }
        }
    }
}

/// The texts `part` shows whatever the game, those in no condition and without a value in them,
/// come to more than it may show (`TEXT_SHOWN`).
pub fn fixed_texts_too_long(file: &ThemeFile, part: DeskPart) -> bool {
    file.desktop.views.get(part).is_some_and(|v| fixed_text(&v.elements) > TEXT_SHOWN)
}

/// The elements `part` draws whatever the game ask for more looks ahead than it makes (`AHEAD`).
pub fn fixed_looks_past_ahead(file: &ThemeFile, part: DeskPart) -> bool {
    file.desktop.views.get(part).is_some_and(|v| fixed_looks(&v.elements) > AHEAD)
}

/// Whether an element shows whatever the game, as far as its own keys say.
fn always_shows(c: &Common) -> bool {
    let hides = |s: &State| s.set.contains_key("visible");
    c.visible && c.visible_if.is_none() && c.hidden_if.is_none() && !c.states.iter().flatten().any(hides)
}

fn fixed_looks(els: &[Element]) -> usize {
    els.iter()
        .filter(|e| always_shows(e.common()))
        .map(|e| match e {
            Element::Rect { .. } => looks_ahead(e),
            Element::Text { text, .. } if !text.contains('{') && !text.trim().is_empty() => looks_ahead(e),
            Element::Box { keys, .. } | Element::Scroll { keys, .. } if keys.repeat.is_some() => looks_ahead(e),
            Element::Box { .. } | Element::Scroll { .. } => looks_ahead(e) + fixed_looks(e.children()),
            // What the others draw follows the game.
            _ => 0,
        })
        .sum()
}

fn fixed_text(els: &[Element]) -> usize {
    els.iter()
        .filter(|e| always_shows(e.common()) && e.common().states.is_none())
        .map(|e| match e {
            Element::Text { text, .. } if !text.contains('{') => text.len(),
            Element::Box { keys, .. } | Element::Scroll { keys, .. } if keys.repeat.is_some() => 0,
            _ => fixed_text(e.children()),
        })
        .sum()
}

struct Walk<'a, 'l> {
    file: &'a ThemeFile,
    view: &'a View,
    listed: &'l mut Listed,
}

impl Walk<'_, '_> {
    /// `in_links`: the innermost box repeated around `els` repeats over the game's links.
    fn elements(&mut self, place: &str, els: &[Element], in_links: bool) {
        for (i, e) in els.iter().enumerate() {
            let at = element_place(place, i, &e.common().id);
            self.element(&at, e, in_links);
            let inner = match e {
                Element::Box { keys, .. } | Element::Scroll { keys, .. } => {
                    keys.repeat.as_deref().map_or(in_links, |r| r == LINKS)
                }
                _ => in_links,
            };
            self.elements(&at, e.children(), inner);
            self.elements(&at, &e.common().item_elements, in_links);
        }
    }

    fn element(&mut self, at: &str, e: &Element, in_links: bool) {
        let c = e.common();
        if let Some(action) = &c.action {
            match actions::parse(action, Context { vars: &self.view.vars, in_links }) {
                Err(problem) => {
                    let level = if matches!(problem, Problem::Later(_)) { Level::Warning } else { Level::Problem };
                    self.add(level, at, refused(&problem));
                }
                Ok(acts) => {
                    for act in acts {
                        if let Act::Set(name, _) | Act::Toggle(name) = &act {
                            self.undeclared(at, name);
                        }
                        // A value with bindings is known only when the element is clicked.
                        if let Act::Set(name, value) = &act
                            && !value.contains('{')
                            && self.view.vars.get(name).is_some_and(|v| read_var_as(v, value).is_none())
                        {
                            let text = format!(
                                "set:var.{name}={value} changes nothing: the part gives “{name}” another kind of value."
                            );
                            self.add(Level::Problem, at, text);
                        }
                    }
                }
            }
        }
        if let Element::Slot { slot, .. } = e
            && !SLOTS.contains(&slot.as_str())
        {
            self.add(Level::Problem, at, format!("Lodestar has no control called “{slot}” to draw in a slot."));
        }
        if matches!(e, Element::Slot { .. }) {
            for (key, set) in [("action", c.action.is_some()), ("tooltip", c.tooltip.is_some())] {
                if set {
                    self.add(
                        Level::Warning,
                        at,
                        format!("“{key}” does nothing on a slot: Lodestar's control has its own."),
                    );
                }
            }
        }
        for (key, cond, never) in [
            ("visible_if", c.visible_if.as_deref(), "shows"),
            ("hidden_if", c.hidden_if.as_deref(), "hides"),
            ("active_if", c.active_if.as_deref(), "counts as active"),
        ] {
            for said in condition_said(cond, never, None) {
                self.add(Level::Warning, at, format!("{key}: {said}"));
            }
            if cond.is_some_and(|c| c.contains("{self.")) {
                let text = "{self.…} is always empty here; set “visible” in a state instead.";
                self.add(Level::Warning, at, format!("{key}: {text}"));
            }
        }
        let own = e.without_children();
        let states: Vec<Element> =
            c.states.iter().flatten().enumerate().map(|(i, s)| self.state(at, &own, i + 1, s)).collect();
        let mut read: Vec<(&str, &str)> = vec![];
        each_written(e, &mut |setting, text, _| read.push((setting, text)));
        for set in &states {
            each_written(set, &mut |_, text, _| read.push(("states", text)));
        }
        match c.action.as_deref() {
            Some(model::Action::One(a)) => read.push(("action", a)),
            Some(model::Action::Many(list)) => read.extend(list.iter().map(|a| ("action", a.as_str()))),
            None => {}
        }
        let (mut vars, mut typos) = (BTreeSet::new(), BTreeSet::new());
        for (setting, text) in read {
            for key in bindings_in(text).map(without_filters) {
                match key.strip_prefix("var.") {
                    Some(name) => {
                        vars.insert(name);
                    }
                    None if !key.is_empty() && !bindings::known(key) => {
                        typos.insert((key, setting));
                    }
                    None => {}
                }
            }
        }
        for name in vars {
            self.undeclared(at, name);
        }
        for (key, setting) in typos {
            let text = format!("“{setting}” uses {{{key}}}, a value Lodestar doesn't know. A typo?");
            self.add(Level::Warning, at, text);
        }
    }

    /// The lines about state `n` of `own` (an element without its children); an element of its
    /// kind with only what the state sets.
    fn state(&mut self, at: &str, own: &Element, n: usize, s: &State) -> Element {
        if s.when.is_none() {
            self.add(Level::Warning, at, format!("State {n} has no condition (when), so it never applies."));
        }
        for said in condition_said(s.when.as_deref(), "applies", None) {
            self.add(Level::Warning, at, format!("State {n}: {said}"));
        }
        for k in s.fixed_keys() {
            self.add(Level::Warning, at, format!("A state can't change “{k}”; it stays as the element has it."));
        }
        for k in s.extra.keys() {
            self.add(Level::Warning, at, format!("State {n}: “{k}” is outside set, so it changes nothing."));
        }
        let mut set = s.set.clone();
        set.retain(|k, _| !NOT_OVERRIDABLE.contains(&k));
        for k in set.keys().filter(|k| NOT_CHANGED_YET.contains(&k.as_str())) {
            self.add(Level::Note, at, format!("A state doesn't change “{k}” yet; it stays as the element has it."));
        }
        let mut alone = set.clone();
        alone.insert("type".into(), own.kind().into());
        let alone = Element::from_table(alone);
        let with = own.to_table().map(|mut t| {
            model::merge_table(&mut t, &set);
            Element::from_table(t)
        });
        let Ok(with) = with else { return alone };
        let unread = |e: &Element| -> Vec<(String, String)> {
            e.unread_values().map(|(k, u)| (k.to_string(), plain_reason(&u.reason))).collect()
        };
        let already = unread(own);
        for (k, reason) in unread(&with).into_iter().filter(|u| !already.contains(u)) {
            self.add(Level::Warning, at, format!("State {n}: “{k}” can't be read ({reason}), so it changes nothing."));
        }
        for k in with.common().extra.keys().filter(|k| set.contains_key(*k)) {
            self.add(Level::Warning, at, format!("State {n}: this element has no “{k}”, so it changes nothing."));
        }
        alone
    }

    /// A line for a variable the part doesn't list under `vars`: it still works, starting empty.
    fn undeclared(&mut self, at: &str, name: &str) {
        if !self.view.vars.contains_key(name) {
            self.add(
                Level::Warning,
                at,
                format!("“{name}” isn't one of the part's variables (vars), so it starts empty."),
            );
        }
    }

    fn add(&mut self, level: Level, at: &str, text: String) {
        let key = note_place(self.file, at).1;
        self.listed.add(level, || Finding { level, text: format!("{at}: {text}"), at: None, key });
    }
}

/// Why an action can't run, for its line.
fn refused(problem: &Problem) -> String {
    match problem {
        Problem::Unknown(text) => format!("“{text}” isn't an action Lodestar has; clicking it does nothing."),
        Problem::ControllerOnly(text) => {
            format!("“{text}” works only in controller mode; clicking it does nothing in the desktop window.")
        }
        Problem::Later(text) => format!("“{text}” needs a newer Lodestar; clicking it does nothing in this one."),
        Problem::BadName(name) => {
            format!("“{name}” can't be a variable's name: use letters, digits, _ and - only.")
        }
        Problem::NotOnOff(name) => {
            format!("toggle:var.{name} flips true and false, but the part gives “{name}” another kind of value.")
        }
        Problem::LinkNotAlone => "A link: has to be the element's only action.".to_string(),
        Problem::LinkNotWeb => {
            "A link: opens only an http:// or https:// address of at most 2,048 characters.".to_string()
        }
        Problem::LinkBound => {
            "A link: can't hold values such as {game.name}; only {each.url}, in a box repeated over {game.links}, can."
                .to_string()
        }
        Problem::LinkOutsideLinks => "link:{each.url} works only inside a box repeated over {game.links}.".to_string(),
    }
}
