//! Which kinds of element each kind of view takes. The creator's ＋ Add offers these, and the
//! loader keeps the rest out (as parts it can't use, written back unchanged).

use super::{Element, ViewKind, ViewRef};

/// Kinds a desktop view takes. Lists, rails and help bars follow the controller's focus, and a
/// desktop view lays out with boxes, never stacks, so the creator offers one way to do it.
const DESKTOP: [&str; 9] = ["text", "image", "rect", "rating", "datetime", "badges", "box", "scroll", "slot"];
/// Kinds that controller views don't take yet.
const NOT_IN_CONTROLLER: [&str; 3] = ["box", "scroll", "slot"];

pub fn allowed(view: ViewRef, kind: &str) -> bool {
    match view {
        ViewRef::Desktop(_) => DESKTOP.contains(&kind),
        ViewRef::Controller(_) => !NOT_IN_CONTROLLER.contains(&kind),
    }
}

/// Make each element of a controller view (nested ones included) that the view doesn't take an
/// `Unknown` with the reason, so it isn't drawn and is written back as it was.
pub(super) fn keep_out(view: ViewKind, els: &mut [Element]) {
    for e in els {
        if !allowed(ViewRef::Controller(view), e.kind()) {
            let reason = format!("a {} can't be used on a controller screen yet", e.kind());
            if let Ok(raw) = e.to_table() {
                let mut common = e.common().clone();
                common.item_elements.clear();
                *e = Element::Unknown { common, raw, reason };
            }
            continue;
        }
        if let Element::Stack { children, .. } = e {
            keep_out(view, children);
        }
        keep_out(view, &mut e.common_mut().item_elements);
    }
}
