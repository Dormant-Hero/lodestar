//! `var.*`: a desktop part's variables (`vars`), with the values its actions gave them while
//! its theme shows. True reads `true`, false reads empty.

use super::*;
use crate::theme::VarValue;
use crate::theme::model::ident::is_element_id;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A part's variables by name.
pub(crate) type Vars = BTreeMap<String, VarValue>;

pub(super) fn field(name: &str) -> Option<(Field, &str)> {
    if !is_element_id(name) {
        return None;
    }
    let write: Write = |b, name, _, out| {
        if let Some(v) = b.desk.and_then(|d| d.vars?.get(name)) {
            write_value(v, out);
        }
    };
    Some((Field::new(write), name))
}

fn write_value(v: &VarValue, out: &mut String) {
    match v {
        VarValue::Bool(true) => out.push_str("true"),
        VarValue::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        VarValue::Float(x) => {
            let _ = write!(out, "{x}");
        }
        VarValue::Text(t) => out.push_str(t),
        VarValue::Bool(false) | VarValue::Other(_) => {}
    }
}

/// `set:var.<name>=<value>`: the value read as the variable's kind (a value that isn't one
/// changes nothing); a variable the view doesn't declare takes whatever kind the value reads as.
pub(crate) fn set(vars: &mut Vars, name: &str, value: &str) {
    let new = match vars.get(name) {
        Some(was) => read_as(was, value),
        None => Some(read(value.trim())),
    };
    if let Some(v) = new {
        vars.insert(name.to_string(), v);
    }
}

/// `value` as a value of the kind `was` is: true or false (false reads empty, so an empty one
/// is false), a number or a text. None when it isn't one.
pub(crate) fn read_as(was: &VarValue, value: &str) -> Option<VarValue> {
    let value = value.trim();
    match was {
        VarValue::Bool(_) if value.is_empty() => Some(VarValue::Bool(false)),
        VarValue::Bool(_) => value.parse().ok().map(VarValue::Bool),
        VarValue::Integer(_) | VarValue::Float(_) => number(value),
        VarValue::Text(_) => Some(VarValue::Text(value.to_string())),
        VarValue::Other(_) => None,
    }
}

fn number(value: &str) -> Option<VarValue> {
    let whole = value.parse().ok().map(VarValue::Integer);
    whole.or_else(|| value.parse().ok().filter(|x: &f64| x.is_finite()).map(VarValue::Float))
}

/// `toggle:var.<name>`: true becomes false and anything else true.
pub(crate) fn toggle(vars: &mut Vars, name: &str) {
    let on = matches!(vars.get(name), Some(VarValue::Bool(true)));
    vars.insert(name.to_string(), VarValue::Bool(!on));
}

fn read(value: &str) -> VarValue {
    let bool = value.parse().ok().map(VarValue::Bool);
    bool.or_else(|| number(value)).unwrap_or_else(|| VarValue::Text(value.to_string()))
}

impl<'a> Binder<'a> {
    /// This binder for a part whose variables are `vars`.
    pub(crate) fn with_vars<'c>(&self, vars: &'c Vars) -> Binder<'c>
    where
        'a: 'c,
    {
        let desk = DeskValues { vars: Some(vars), ..self.desk.unwrap_or_default() };
        Binder { desk: Some(desk), ..*self }
    }
}
