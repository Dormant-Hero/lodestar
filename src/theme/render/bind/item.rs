//! `item.*`: the item an item template is drawn for.

use super::*;

impl Binder<'_> {
    pub(super) fn item_value(&self, key: &str, out: &mut String) {
        if key == "item.focused" && self.focused {
            out.push_str("true");
        }
    }
}
