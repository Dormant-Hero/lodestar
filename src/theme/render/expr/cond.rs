//! Conditions (`visible_if`, `hidden_if`): terms joined by `&&` and `||`, `&&` binding tighter.
//! A term is a comparison of two sides (`{game.playcount} > 3`) or one side that holds when it
//! isn't empty (`{art.logo}`, `!{game.favorite}`). Sides are templates read in machine form.

use super::template::Template;
use crate::theme::render::bind::{Binder, Form};

pub(crate) struct Cond(Node);

enum Node {
    Any(Vec<Node>),
    All(Vec<Node>),
    /// Holds when the side isn't empty; `not` turns it around.
    Bare {
        not: bool,
        side: Template,
    },
    Compare {
        left: Template,
        op: Op,
        right: Template,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

impl Op {
    /// The operator `text` starts with. `>=` and `<=` are tried before `>` and `<`.
    fn at(text: &str) -> Option<(Op, usize)> {
        const OPS: [(&str, Op); 6] =
            [("==", Op::Eq), ("!=", Op::Ne), (">=", Op::Ge), ("<=", Op::Le), (">", Op::Gt), ("<", Op::Lt)];
        OPS.iter().find(|(s, _)| text.starts_with(s)).map(|&(s, op)| (op, s.len()))
    }
}

impl Cond {
    pub(super) fn compile(text: &str) -> Cond {
        Cond(Parser { text, at: 0 }.any())
    }

    pub(crate) fn eval(&self, b: &Binder) -> bool {
        self.0.eval(b)
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn eat(&mut self, token: &str) -> bool {
        let found = self.rest().starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn any(&mut self) -> Node {
        let mut terms = vec![self.all()];
        while self.eat("||") {
            terms.push(self.all());
        }
        if terms.len() == 1 { terms.remove(0) } else { Node::Any(terms) }
    }

    fn all(&mut self) -> Node {
        let mut terms = vec![self.term()];
        while self.eat("&&") {
            terms.push(self.term());
        }
        if terms.len() == 1 { terms.remove(0) } else { Node::All(terms) }
    }

    /// One term: the text up to the next `&&` or `||` (wherever it stands, inside braces too).
    /// Its first operator outside braces makes it a comparison; braces are counted as they
    /// come, so an unclosed `{` hides every operator after it.
    fn term(&mut self) -> Node {
        let rest = self.rest();
        let mut end = rest.len();
        let mut op = None;
        let mut depth = 0i32;
        for (i, c) in rest.char_indices() {
            let here = &rest[i..];
            if here.starts_with("&&") || here.starts_with("||") {
                end = i;
                break;
            }
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ if depth <= 0 && op.is_none() => op = Op::at(here).map(|(op, len)| (i, op, len)),
                _ => {}
            }
        }
        self.at += end;
        match op {
            Some((i, op, len)) => Node::Compare { left: side(&rest[..i]), op, right: side(&rest[i + len..end]) },
            None => {
                let t = rest[..end].trim();
                let (not, t) = match t.strip_prefix('!') {
                    Some(t) => (true, t),
                    None => (false, t),
                };
                let t = t.trim();
                Node::Bare { not, side: Template::compile(unquote(t).unwrap_or(t)) }
            }
        }
    }
}

/// A comparison's side: trimmed, one pair of outer quotes dropped.
fn side(text: &str) -> Template {
    let t = text.trim();
    Template::compile(unquote(t).unwrap_or(t))
}

/// The text inside one pair of matching outer quotes (`"…"` or `'…'`).
fn unquote(t: &str) -> Option<&str> {
    t.strip_prefix('"').and_then(|x| x.strip_suffix('"')).or_else(|| t.strip_prefix('\'')?.strip_suffix('\''))
}

impl Node {
    fn eval(&self, b: &Binder) -> bool {
        match self {
            Node::Any(terms) => terms.iter().any(|t| t.eval(b)),
            Node::All(terms) => terms.iter().all(|t| t.eval(b)),
            Node::Bare { not, side } => !value(side, b).is_empty() != *not,
            Node::Compare { left, op, right } => compare(&value(left, b), *op, &value(right, b)),
        }
    }
}

/// A side's value: in machine form, trimmed.
fn value(side: &Template, b: &Binder) -> String {
    let mut s = String::new();
    side.write(b, Form::Raw, &mut s);
    let t = s.trim();
    if t.len() == s.len() { s } else { t.to_string() }
}

/// `==` / `!=` against `true` / `false` compare truth values (flags read "true" or nothing);
/// otherwise two numbers compare as numbers and anything else as text ignoring case. `<`,
/// `<=`, `>`, `>=` hold only between numbers.
fn compare(l: &str, op: Op, r: &str) -> bool {
    let is_bool = |s: &str| s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false");
    if matches!(op, Op::Eq | Op::Ne) && (is_bool(l) || is_bool(r)) {
        let truth = |s: &str| !s.is_empty() && !s.eq_ignore_ascii_case("false");
        return (truth(l) == truth(r)) == (op == Op::Eq);
    }
    match (op, l.parse::<f64>().ok(), r.parse::<f64>().ok()) {
        (Op::Eq, Some(a), Some(b)) => a == b,
        (Op::Ne, Some(a), Some(b)) => a != b,
        (Op::Eq, ..) => l.eq_ignore_ascii_case(r),
        (Op::Ne, ..) => !l.eq_ignore_ascii_case(r),
        (Op::Ge, Some(a), Some(b)) => a >= b,
        (Op::Le, Some(a), Some(b)) => a <= b,
        (Op::Gt, Some(a), Some(b)) => a > b,
        (Op::Lt, Some(a), Some(b)) => a < b,
        _ => false,
    }
}
