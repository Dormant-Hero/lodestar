//! Which kinds of element each kind of view takes. The loader keeps the rest out (as parts it
//! can't use, written back unchanged).

use super::Element;

/// Kinds that controller views don't take yet.
const NOT_IN_CONTROLLER: [&str; 3] = ["box", "scroll", "slot"];

/// Make each element of a controller view (nested ones included) that the view doesn't take an
/// `Unknown` with the reason, so it isn't drawn and is written back as it was.
pub(super) fn keep_out(els: &mut [Element]) {
    for e in els {
        if NOT_IN_CONTROLLER.contains(&e.kind()) {
            let reason = format!("a {} can't be used on a controller screen yet", e.kind());
            if let Ok(raw) = e.to_table() {
                let mut common = e.common().clone();
                common.item_elements.clear();
                *e = Element::Unknown { common, raw, reason };
            }
            continue;
        }
        if let Element::Stack { children, .. } = e {
            keep_out(children);
        }
        keep_out(&mut e.common_mut().item_elements);
    }
}
