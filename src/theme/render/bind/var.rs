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
    let value = value.trim();
    let new = match vars.get(name) {
        Some(VarValue::Bool(_)) => value.parse().ok().map(VarValue::Bool),
        Some(VarValue::Integer(_)) => value.parse().ok().map(VarValue::Integer),
        Some(VarValue::Float(_)) => value.parse().ok().filter(|x: &f64| x.is_finite()).map(VarValue::Float),
        Some(VarValue::Text(_)) => Some(VarValue::Text(value.to_string())),
        Some(VarValue::Other(_)) => None,
        None => Some(read(value)),
    };
    if let Some(v) = new {
        vars.insert(name.to_string(), v);
    }
}

/// `toggle:var.<name>`: true becomes false and anything else true.
pub(crate) fn toggle(vars: &mut Vars, name: &str) {
    let on = matches!(vars.get(name), Some(VarValue::Bool(true)));
    vars.insert(name.to_string(), VarValue::Bool(!on));
}

fn read(value: &str) -> VarValue {
    if let Ok(b) = value.parse() {
        VarValue::Bool(b)
    } else if let Ok(i) = value.parse() {
        VarValue::Integer(i)
    } else if let Some(x) = value.parse().ok().filter(|x: &f64| x.is_finite()) {
        VarValue::Float(x)
    } else {
        VarValue::Text(value.to_string())
    }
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
