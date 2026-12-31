//! What two paired PCs say of their libraries, to keep them in step ([`in_step`](super::super::in_step)).
//!
//! Only between PCs where the player switched it on at both: the one that is asked looks at its own switch each time
//! (`Service::set_in_step`), and one that has it off asks nothing.

use super::super::in_step::Part;
use super::super::link::Link;
use super::super::wire;
use super::games::tag_of;
use super::links::{Answer, Request};
use super::saves::{Answered, Answering, Asked, Asker, some, whole};
use crate::saves::received::No;
use std::cell::RefCell;
use std::sync::atomic::Ordering;

/// All a PC says, and which list it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub parts: Vec<Part>,
    pub tag: String,
}

impl Said {
    pub fn new(parts: Vec<Part>) -> Said {
        Said { tag: tag_of(&parts), parts }
    }
}

impl Asker {
    /// What the other PC says of its library. None: it is the list `known` ([`Said::tag`]).
    pub fn in_step(&self, known: Option<String>) -> Answered<Option<Said>> {
        self.ask(move |link| {
            let of = RefCell::new((None, false));
            let parts = whole(
                link,
                |from| Request::Step { from, known: known.clone() },
                |a| match a {
                    Answer::Step { parts, more, tag, same } => {
                        // (The first message says which list it is.)
                        let mut of = of.borrow_mut();
                        *of = (of.0.take().or(tag), same);
                        Ok((parts, more))
                    }
                    other => Err(Box::new(other)),
                },
            )?;
            let (tag, same) = of.into_inner();
            Ok(parts.map(|parts| (!same).then(|| Said { parts, tag: tag.unwrap_or_default() })))
        })
    }
}

impl Answering<'_> {
    fn is_in_step(&self) -> bool {
        self.inner.in_step.lock().contains(&self.from)
    }

    pub fn step(&mut self, link: &mut Link, from: usize, known: Option<String>) -> Result<Answer, wire::Error> {
        if from == 0 {
            self.said = None;
            // (Never beside a game: the app would read the whole library for it.)
            if self.is_in_step() && self.inner.playing.load(Ordering::Relaxed) {
                return Ok(Answer::No(No::Running));
            }
            // (Asked also when it is off here: the page says that the other PC waits.)
            match self.app(link, |reply| Asked::InStep { reply })?.unwrap_or(Err(No::Failed)) {
                Ok(said) => self.said = Some(said),
                Err(no) => return Ok(Answer::No(no)),
            }
        }
        if !self.is_in_step() {
            self.said = None;
            return Ok(Answer::No(No::Off));
        }
        let Some(said) = self.said.clone() else { return Ok(Answer::No(No::Failed)) };
        let tag = (from == 0).then(|| said.tag.clone());
        let same = tag.is_some() && tag == known;
        let (parts, more) = if same { (vec![], false) } else { some(&said.parts, from) };
        if same || !more {
            self.said = None;
        }
        Ok(Answer::Step { parts, more, tag, same })
    }
}

#[cfg(test)]
mod tests;
