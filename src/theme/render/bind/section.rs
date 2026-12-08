//! `section.*`: the navigation rail's open section.

use super::*;

impl Binder<'_> {
    pub(super) fn section_value(&self, key: &str, out: &mut String) {
        if key == "section.name" {
            out.push_str(self.section.unwrap_or(""));
        }
    }
}
