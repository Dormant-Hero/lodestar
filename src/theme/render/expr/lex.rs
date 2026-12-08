//! The tokenizer of theme text. It moves by whole characters, so no text can make it cut inside
//! one.

/// A piece of a template: literal text, or the text between a binding's braces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Piece<'a> {
    Text(&'a str),
    Bind(&'a str),
}

/// The pieces of a template. A binding runs from `{` to the first `}` after it; a `{` with no
/// `}` after it starts literal text that runs to the end.
pub(super) fn pieces(text: &str) -> Pieces<'_> {
    Pieces { rest: text }
}

pub(super) struct Pieces<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        if self.rest.is_empty() {
            return None;
        }
        let rest = self.rest;
        match rest.find('{') {
            Some(0) => match rest[1..].find('}') {
                Some(close) => {
                    self.rest = &rest[close + 2..];
                    Some(Piece::Bind(&rest[1..close + 1]))
                }
                None => {
                    self.rest = "";
                    Some(Piece::Text(rest))
                }
            },
            Some(open) => {
                self.rest = &rest[open..];
                Some(Piece::Text(&rest[..open]))
            }
            None => {
                self.rest = "";
                Some(Piece::Text(rest))
            }
        }
    }
}
