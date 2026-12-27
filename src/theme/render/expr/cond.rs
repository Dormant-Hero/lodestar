//! Conditions (`visible_if`, `hidden_if`): terms joined by `&&` and `||`, `&&` binding tighter,
//! grouped in brackets (`(…)`, `!(…)` turns a group around). A term compares two sides
//! (`{game.playcount} > 3`), tests a list (`{game.genres} contains RPG`, `{game.sourcekey} in
//! [steam, gog]`), or is one side that holds when it isn't empty (`{art.logo}`, `!{game.favorite}`).
//! Sides are templates read in machine form.
//!
//! Reading rules, which keep every condition written before brackets existed reading as it did:
//! - `&&` and `||` split wherever they stand, inside braces too; only a quoted side protects them.
//! - Operators, `contains`, `in`, `)`, `,` and `]` count only outside braces, with braces counted
//!   as they come (an unclosed `{` hides everything after it).
//! - A side is quoted when it starts with `"` or `'` and a later same quote is followed only by
//!   spaces up to where the side ends; the quotes are dropped and bindings inside still resolve.
//!   Any other quote is text (`Baldur's Gate`).
//! - `contains` and `in` (lower case, whole words) are operators only right after a single
//!   binding; `in` also needs a bracketed list. Otherwise the term reads as it did before.
//! - `)` outside a group is text. A condition with a bracket problem can't be read: it is false.

use std::ops::Range;

use super::template::Template;
use crate::theme::render::bind::{Binder, Form};

/// Brackets nest at most this deep.
pub(crate) const MAX_DEPTH: usize = 32;

pub(crate) struct Cond(Result<Node, Problem>);

/// Why a condition can't be read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Problem {
    TooDeep,
    Unclosed,
    AfterBracket,
}

impl Problem {
    fn reason(self) -> &'static str {
        match self {
            Problem::TooDeep => "brackets nest more than 32 deep",
            Problem::Unclosed => "a bracket isn't closed",
            Problem::AfterBracket => "something other than && or || follows a closing bracket",
        }
    }
}

enum Node {
    Any(Vec<Node>),
    All(Vec<Node>),
    Not(Box<Node>),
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
    /// An item of a list equals the right side; for a value that isn't a list, the text holds it.
    Contains {
        left: Template,
        right: Template,
    },
    In {
        left: Template,
        items: Vec<Template>,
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
        let cond = Cond(Parser::new(text, None).any(false));
        if let Err(p) = cond.0 {
            let shown: String = text.chars().take(80).collect();
            log::warn!("a theme condition can't be read, so it is false ({}): {shown}", p.reason());
        }
        cond
    }

    #[cfg(test)]
    pub(super) fn problem(&self) -> Option<Problem> {
        self.0.as_ref().err().copied()
    }

    pub(crate) fn eval(&self, b: &Binder) -> bool {
        self.0.as_ref().is_ok_and(|n| n.eval(b))
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// Groups open around the term being read.
    depth: usize,
    /// It uses what conditions gained later than comparisons, `!`, `&&` and `||` (`newer_form`).
    newer: bool,
    /// When checking: the terms whose `!` doesn't turn their test around, and how to write what
    /// was meant.
    bangs: Option<Vec<Check>>,
}

/// What may be wrong with a condition, for the creator's Check page.
pub(crate) enum Check {
    /// It can't be read (so it is false); the reason in words.
    Unreadable(&'static str),
    /// A term starts with `!` before a comparison, where it is read as text, not as "not": the
    /// term, the way to write what was meant and how many `!` lead the term (an even number, as
    /// "not", would leave the test as it is).
    TextBang { term: String, fix: String, marks: usize },
    /// A term `!{a} contains b` or `!{a} in [...]`: the `!` turns around the whole term read as
    /// text (`word` included), which is never empty, so the term never holds.
    BangList { term: String, word: &'static str, fix: String, marks: usize },
    /// A term with several `!` before a value or a group (`!!{a}`, `!!(…)`): only the first is
    /// read as "not", and it turns around the rest read as text, which is never empty, so the
    /// term never holds.
    NeverHolds { term: String, fix: String, marks: usize },
}

/// Reads `text` as a condition (without keeping it) and says what is wrong with it.
pub(crate) fn check(text: &str) -> Vec<Check> {
    let mut p = Parser::new(text, Some(vec![]));
    match p.any(false) {
        Err(problem) => vec![Check::Unreadable(problem.reason())],
        Ok(_) => p.bangs.unwrap_or_default(),
    }
}

/// `text` groups its parts in brackets, tests a list with `contains` or `in`, or quotes an
/// `&&` or `||`: what conditions gained in 0.18.11.
pub(super) fn newer_form(text: &str) -> bool {
    let mut p = Parser::new(text, None);
    // One that can't be read has a bracket.
    p.any(false).is_err() || p.newer
}

#[cfg(test)]
thread_local! {
    /// Terms this thread read again for what their `!` was meant to do.
    pub(super) static BANG_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// For a term `!…` whose rest is a comparison, `contains` or `in`, or after several `!` a value
/// or a group (where the `!` doesn't turn that test around): the way to write the test turned
/// around, the word of a list test, and how many `!` lead the term. `==` and `!=` swap; anything
/// else goes in `!(…)`. Each `!` turns the test around once, so `!!{a} == b` is written `{a} == b`.
fn bang_fix(term: &str, in_group: bool) -> Option<(String, Option<&'static str>, usize)> {
    #[cfg(test)]
    BANG_READS.set(BANG_READS.get() + 1);
    let mut rest = term.trim();
    let mut marks = 0;
    while let Some(after) = rest.strip_prefix('!').filter(|a| !a.starts_with('=')) {
        rest = after.trim_start();
        marks += 1;
    }
    let (node, _, op_at) = simple(rest, in_group);
    // `! != x` and `!!` leave nothing for the marks to turn around: the `!` is the value.
    if rest.is_empty() || op_at.as_ref().is_some_and(|at| rest[..at.start].trim().is_empty()) {
        return None;
    }
    if rest.starts_with('(') || matches!(node, Node::Bare { .. }) {
        // A single `!` turns a value or a group around; a fix that can't be read helps no one.
        if marks == 1 || (rest.starts_with('(') && Parser::new(rest, None).any(false).is_err()) {
            return None;
        }
        let fix = if marks % 2 == 0 { rest.to_string() } else { format!("!{rest}") };
        return Some((fix, None, marks));
    }
    let word = match node {
        Node::Compare { .. } => None,
        Node::Contains { .. } => Some("contains"),
        Node::In { .. } => Some("in"),
        _ => return None,
    };
    let fix = match (node, op_at) {
        _ if marks % 2 == 0 => rest.to_string(),
        (Node::Compare { op: op @ (Op::Eq | Op::Ne), .. }, Some(at)) => {
            // A `!` or `=` right before a new `==` would read as `!=` or `==` one character early.
            let (left, right) = (&rest[..at.start], &rest[at.end..]);
            let swapped = match op {
                Op::Eq => "!=",
                _ if left.ends_with(['!', '=']) => " ==",
                _ => "==",
            };
            format!("{left}{swapped}{right}")
        }
        _ => format!("!({rest})"),
    };
    Some((fix, word, marks))
}

/// Where a side ends: what may follow it (after spaces), with the brace depth there.
type Ends<'e> = &'e dyn Fn(&str, i32) -> bool;

impl<'a> Parser<'a> {
    fn new(text: &'a str, bangs: Option<Vec<Check>>) -> Parser<'a> {
        Parser { text, at: 0, depth: 0, newer: false, bangs }
    }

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

    fn skip_spaces(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    fn any(&mut self, in_group: bool) -> Result<Node, Problem> {
        let mut terms = vec![self.all(in_group)?];
        while self.eat("||") {
            terms.push(self.all(in_group)?);
        }
        Ok(if terms.len() == 1 { terms.remove(0) } else { Node::Any(terms) })
    }

    fn all(&mut self, in_group: bool) -> Result<Node, Problem> {
        let mut terms = vec![self.term(in_group)?];
        while self.eat("&&") {
            terms.push(self.term(in_group)?);
        }
        Ok(if terms.len() == 1 { terms.remove(0) } else { Node::All(terms) })
    }

    fn term(&mut self, in_group: bool) -> Result<Node, Problem> {
        self.skip_spaces();
        let rest = self.rest();
        if rest.starts_with('(') {
            return self.group(1, in_group);
        }
        if let Some(after) = rest.strip_prefix('!')
            && after.trim_start().starts_with('(')
        {
            let bang = rest.len() - after.trim_start().len();
            return Ok(Node::Not(Box::new(self.group(bang + 1, in_group)?)));
        }
        let (node, len, _) = simple(rest, in_group);
        // Only quotes keep an `&&` or `||` inside a term.
        self.newer |= matches!(node, Node::Contains { .. } | Node::In { .. })
            || rest[..len].contains("&&")
            || rest[..len].contains("||");
        if let Some(bangs) = &mut self.bangs
            && rest.starts_with('!')
            && let Some((fix, word, marks)) = bang_fix(&rest[..len], in_group)
        {
            let term = rest[..len].trim().to_string();
            // Read as text, the whole term is turned around (`!` before text that is never
            // empty) unless an operator later on still makes it a comparison.
            bangs.push(match (word, &node) {
                (Some(word), Node::Bare { .. }) => Check::BangList { term, word, fix, marks },
                (None, Node::Bare { .. }) => Check::NeverHolds { term, fix, marks },
                _ => Check::TextBang { term, fix, marks },
            });
        }
        self.at += len;
        Ok(node)
    }

    /// A group whose `(` ends `open` bytes from here.
    fn group(&mut self, open: usize, in_group: bool) -> Result<Node, Problem> {
        if self.depth == MAX_DEPTH {
            return Err(Problem::TooDeep);
        }
        self.newer = true;
        self.depth += 1;
        self.at += open;
        let inner = self.any(true)?;
        if !self.eat(")") {
            return Err(Problem::Unclosed);
        }
        self.depth -= 1;
        self.skip_spaces();
        let rest = self.rest();
        if rest.is_empty() || rest.starts_with("&&") || rest.starts_with("||") || (in_group && rest.starts_with(')')) {
            Ok(inner)
        } else {
            Err(Problem::AfterBracket)
        }
    }
}

/// The term `text` starts with (not a group), how many bytes of `text` it takes, and where a
/// comparison's operator is.
fn simple(text: &str, in_group: bool) -> (Node, usize, Option<Range<usize>>) {
    let term_end = |r: &str, depth: i32| {
        r.is_empty() || r.starts_with("&&") || r.starts_with("||") || (in_group && depth <= 0 && r.starts_with(')'))
    };
    // A quoted side, then an operator or the end of the term.
    if let Some((inner, len)) = quoted(text, 0, &|r, d| term_end(r, d) || (d <= 0 && Op::at(r).is_some())) {
        let after = &text[len..];
        let gap = after.len() - after.trim_start().len();
        match Op::at(after.trim_start()) {
            Some((op, op_len)) => {
                let at = len + gap..len + gap + op_len;
                let (right, end) = right_side(text, at.end, in_group);
                return (Node::Compare { left: Template::compile(inner), op, right }, end, Some(at));
            }
            None => return (Node::Bare { not: false, side: Template::compile(inner) }, len + gap, None),
        }
    }
    if let Some(after) = text.strip_prefix('!') {
        let lead = after.len() - after.trim_start().len();
        if let Some((inner, len)) = quoted(&after[lead..], 0, &term_end) {
            let taken = 1 + lead + len;
            let gap = text[taken..].len() - text[taken..].trim_start().len();
            return (Node::Bare { not: true, side: Template::compile(inner) }, taken + gap, None);
        }
    }
    if let Some((node, len)) = list_test(text, in_group) {
        return (node, len, None);
    }
    // The first operator outside braces before the end of the term makes a comparison.
    let mut depth = 0i32;
    let mut end = text.len();
    let mut op = None;
    for (i, c) in text.char_indices() {
        let here = &text[i..];
        if here.starts_with("&&") || here.starts_with("||") || (in_group && depth <= 0 && c == ')') {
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
    match op {
        Some((i, op, len)) => {
            let (right, end) = right_side(text, i + len, in_group);
            (Node::Compare { left: side(&text[..i]), op, right }, end, Some(i..i + len))
        }
        None => {
            let t = text[..end].trim();
            let (not, t) = match t.strip_prefix('!') {
                Some(t) => (true, t),
                None => (false, t),
            };
            (Node::Bare { not, side: Template::compile(t.trim()) }, end, None)
        }
    }
}

/// A comparison's right side, from `start` in the term `text`, and where the term ends.
fn right_side(text: &str, start: usize, in_group: bool) -> (Template, usize) {
    let depth = brace_depth(&text[..start]);
    let term_end = |r: &str, d: i32| {
        r.is_empty() || r.starts_with("&&") || r.starts_with("||") || (in_group && d <= 0 && r.starts_with(')'))
    };
    let after = &text[start..];
    let lead = after.len() - after.trim_start().len();
    if let Some((inner, len)) = quoted(&after[lead..], depth, &term_end) {
        let taken = start + lead + len;
        let gap = text[taken..].len() - text[taken..].trim_start().len();
        return (Template::compile(inner), taken + gap);
    }
    let mut d = depth;
    let mut end = text.len();
    for (i, c) in after.char_indices() {
        if term_end(&after[i..], d) {
            end = start + i;
            break;
        }
        match c {
            '{' => d += 1,
            '}' => d -= 1,
            _ => {}
        }
    }
    (side(&text[start..end]), end)
}

/// `{x} contains y` or `{x} in [a, b]` at the start of `text`, and the bytes it takes; None
/// when the term isn't one (it then reads as a comparison or a bare term).
fn list_test(text: &str, in_group: bool) -> Option<(Node, usize)> {
    let close = text.strip_prefix('{')?.find('}')? + 1;
    // One binding, and `&&` / `||` end the term even inside braces.
    let inner = &text[1..close];
    if inner.contains('{') || inner.contains("&&") || inner.contains("||") {
        return None;
    }
    let left = Template::compile(&text[..=close]);
    let after = &text[close + 1..];
    let word = after.trim_start();
    if word.len() == after.len() {
        return None;
    }
    // Where the text after `w` and its space starts.
    let past =
        |w: &str| word.strip_prefix(w).filter(|r| r.starts_with(char::is_whitespace)).map(|r| text.len() - r.len());
    if let Some(start) = past("contains") {
        let (right, end) = right_side(text, start, in_group);
        return (!text[start..end].trim().is_empty()).then_some((Node::Contains { left, right }, end));
    }
    let list = text[past("in")?..].trim_start().strip_prefix('[')?;
    let open = text.len() - list.len();
    let mut at = open;
    let mut depth = 0;
    let mut items = vec![];
    loop {
        let (item, next) = list_item(text, at, &mut depth, in_group)?;
        items.push(Template::compile(item));
        at = next + 1;
        if text[next..].starts_with(']') {
            break;
        }
    }
    if text[open..at - 1].trim().is_empty() {
        return None;
    }
    let tail = &text[at..];
    let r = tail.trim_start();
    let ends = r.is_empty() || r.starts_with("&&") || r.starts_with("||") || (in_group && r.starts_with(')'));
    ends.then(|| (Node::In { left, items }, text.len() - r.len()))
}

/// One item of an `in` list starting at `at`: its text and where the `,` or `]` after it is.
/// None when the list ends first (the term then isn't a list test).
fn list_item<'t>(text: &'t str, at: usize, depth: &mut i32, in_group: bool) -> Option<(&'t str, usize)> {
    let item_end = |r: &str, d: i32| d <= 0 && (r.starts_with(',') || r.starts_with(']'));
    let rest = &text[at..];
    let lead = rest.len() - rest.trim_start().len();
    if let Some((inner, len)) = quoted(&rest[lead..], *depth, &item_end) {
        let tail = &rest[lead + len..];
        return Some((inner, text.len() - tail.trim_start().len()));
    }
    for (i, c) in rest.char_indices() {
        let here = &rest[i..];
        if here.starts_with("&&") || here.starts_with("||") || (in_group && *depth <= 0 && c == ')') {
            return None;
        }
        if item_end(here, *depth) {
            return Some((rest[..i].trim(), at + i));
        }
        match c {
            '{' => *depth += 1,
            '}' => *depth -= 1,
            _ => {}
        }
    }
    None
}

/// A side quoted at the start of `text`: the text inside the quotes and the bytes up to and
/// including the closing quote. The closing quote is the first later same quote after which
/// `ends` holds (given the rest after spaces and the brace depth, counted from `depth`).
fn quoted<'t>(text: &'t str, depth: i32, ends: Ends) -> Option<(&'t str, usize)> {
    let q = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let mut d = depth;
    for (i, c) in text.char_indices().skip(1) {
        match c {
            '{' => d += 1,
            '}' => d -= 1,
            _ if c == q && ends(text[i + 1..].trim_start(), d) => return Some((&text[1..i], i + 1)),
            _ => {}
        }
    }
    None
}

fn brace_depth(text: &str) -> i32 {
    text.chars().map(|c| i32::from(c == '{') - i32::from(c == '}')).sum()
}

/// A comparison's side that isn't quoted (`quoted` reads those), trimmed.
fn side(text: &str) -> Template {
    Template::compile(text.trim())
}

impl Node {
    fn eval(&self, b: &Binder) -> bool {
        match self {
            Node::Any(terms) => terms.iter().any(|t| t.eval(b)),
            Node::All(terms) => terms.iter().all(|t| t.eval(b)),
            Node::Not(n) => !n.eval(b),
            Node::Bare { not, side } => !value(side, b).is_empty() != *not,
            Node::Compare { left, op, right } => compare(&value(left, b), *op, &value(right, b)),
            Node::Contains { left, right } => {
                let r = value(right, b);
                let mut found = false;
                let mut test = |x: &str| {
                    b.charge(r.len());
                    found |= compare(x.trim(), Op::Eq, &r);
                };
                match left.each_item(b, &mut test) {
                    Some(()) => found,
                    None => value(left, b).to_ascii_lowercase().contains(&r.to_ascii_lowercase()),
                }
            }
            Node::In { left, items } => {
                let l = value(left, b);
                items.iter().any(|x| compare(&l, Op::Eq, &value(x, b)))
            }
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
