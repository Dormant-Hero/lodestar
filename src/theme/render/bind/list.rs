//! `list.*`: the focused list's selection and size.

use super::*;
use std::fmt::Write as _;

impl Binder<'_> {
    pub(super) fn list_value(&self, key: &str, out: &mut String) {
        match key {
            "list.index" => {
                if let Some((i, n)) = self.list
                    && n > 0
                {
                    let _ = write!(out, "{}", i + 1);
                }
            }
            "list.countlabel" => {
                if let Some((_, n)) = self.list {
                    let _ = write!(out, "{n} game{}", if n == 1 { "" } else { "s" });
                }
            }
            "list.count" => {
                if let Some((_, n)) = self.list {
                    let _ = write!(out, "{n}");
                }
            }
            _ => {}
        }
    }
}
