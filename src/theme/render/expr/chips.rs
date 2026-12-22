//! A `chips` text: its `|`-separated parts, each a template and the icon drawn in front of it.

use super::lex;
use super::template::Template;
use crate::theme::render::bind::{Binder, Form};
use crate::theme::render::elements::ChipIcon;
use crate::theme::render::reading;

pub(crate) struct Chips {
    parts: Box<[(Template, Icon)]>,
}

/// Which icon a part gets, decided from its text; what the icon shows comes from the game.
#[derive(Clone, Copy)]
enum Icon {
    None,
    /// A bar under the text, as far along as the game's achievements.
    Progress,
    /// `game.controller…`: a gamepad.
    Gamepad,
    /// `game.deck…`: the Steam Deck mark in the rating's colour.
    Deck,
    /// `game.protondb…`: a dot in the tier's colour.
    ProtonDb,
}

impl Icon {
    fn of(part: &str) -> Icon {
        if part.contains("game.achievements") {
            Icon::Progress
        } else if !part.contains('{') {
            Icon::None
        } else if part.contains("game.controller") {
            Icon::Gamepad
        } else if part.contains("game.deck") {
            Icon::Deck
        } else if part.contains("game.protondb") {
            Icon::ProtonDb
        } else {
            Icon::None
        }
    }

    fn get(self, b: &Binder) -> Option<ChipIcon> {
        match self {
            Icon::None => None,
            Icon::Progress => b.achievements_done().map(ChipIcon::Progress),
            Icon::Gamepad => Some(ChipIcon::Gamepad),
            Icon::Deck => b.game.and_then(|g| g.meta.deck).map(ChipIcon::Deck),
            Icon::ProtonDb => b
                .game
                .and_then(|g| g.meta.protondb.as_deref())
                .and_then(crate::metadata::protondb::tier_rgb)
                .map(ChipIcon::ProtonDb),
        }
    }
}

impl Chips {
    pub(super) fn compile(text: &str) -> Chips {
        let parts = lex::chip_parts(text)
            .map(|p| {
                let p = p.trim();
                (Template::compile(p), Icon::of(p))
            })
            .collect();
        Chips { parts }
    }

    /// The chips to draw: each part's value, split again at `|` (`{game.genrelist}` gives one
    /// pill per genre), empty ones left out.
    pub(in crate::theme::render) fn parts(&self, b: &Binder) -> Vec<(String, Option<ChipIcon>)> {
        let mut out = vec![];
        let mut value = String::new();
        for (t, icon) in &self.parts {
            if b.read_out() {
                break;
            }
            let icon = icon.get(b);
            value.clear();
            t.write(b, Form::Text, &mut value);
            let before = out.len();
            out.extend(value.split('|').map(str::trim).filter(|x| !x.is_empty()).map(|x| (x.to_string(), icon)));
            b.charge((out.len() - before) * reading::PILL);
        }
        out
    }
}
