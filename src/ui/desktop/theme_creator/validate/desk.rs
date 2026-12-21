//! The Check page's lines about what the desktop window can't use in a desktop part: actions,
//! slots, states and the part's variables.

use super::{Finding, Level, Listed, note_place, texts};
use crate::theme::model::notes::element_place;
use crate::theme::render::actions::{self, Act, Context, Problem};
use crate::theme::render::expr::bindings_in;
use crate::theme::*;

/// The repeat whose items carry a link's address (`{each.url}`).
const LINKS: &str = "{game.links}";

pub(super) fn lines(file: &ThemeFile, listed: &mut Listed) {
    for part in DeskPart::ALL {
        if let Some(view) = file.desktop.views.get(part) {
            let place = format!("[desktop.views.{}] ", part.key());
            Walk { file, view, listed: &mut *listed }.elements(&place, &view.elements, false);
        }
    }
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
                        if let Act::Set(name, _) | Act::Toggle(name) = act {
                            self.undeclared(at, &name);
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
        for (i, s) in c.states.iter().flat_map(|s| s.iter()).enumerate() {
            if s.when.is_none() {
                self.add(Level::Warning, at, format!("State {} has no condition (when), so it never applies.", i + 1));
            }
            for k in s.fixed_keys() {
                self.add(Level::Warning, at, format!("A state can't change “{k}”; it stays as the element has it."));
            }
        }
        let mut read: Vec<&str> = texts(e);
        read.extend(c.active_if.as_deref());
        read.extend(c.states.iter().flat_map(|s| s.iter()).filter_map(|s| s.when.as_deref()));
        if let Some(Tooltip::Text(tip)) = c.tooltip.as_deref() {
            read.push(tip);
        }
        match c.action.as_deref() {
            Some(model::Action::One(a)) => read.push(a),
            Some(model::Action::Many(list)) => read.extend(list.iter().map(String::as_str)),
            None => {}
        }
        let keys = read.into_iter().flat_map(bindings_in).map(|b| b.split('|').next().unwrap_or(b).trim());
        let mut named: Vec<&str> = keys.filter_map(|k| k.strip_prefix("var.")).collect();
        named.sort_unstable();
        named.dedup();
        for name in named {
            self.undeclared(at, name);
        }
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
