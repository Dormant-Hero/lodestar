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
