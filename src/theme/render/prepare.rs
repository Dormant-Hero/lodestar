//! Preparing a view for drawing: focus information, and merging a theme variant's / the
//! user's override tables into the view's elements.

use super::*;

impl Prepared {
    pub fn from_view(view: View, display_name: Option<String>) -> Prepared {
        super::expr::prepare_view(&view);
        let mut order: Vec<usize> = (0..view.elements.len()).collect();
        order.sort_by(|&a, &b| {
            view.elements[a].common().z.partial_cmp(&view.elements[b].common().z).unwrap_or(std::cmp::Ordering::Equal)
        });
        let focus = view.elements.iter().position(|e| e.is_focusable() && e.common().visible);
        Prepared { view, order, focus, display_name }
    }

    pub fn focus_info(&self, screen: Rect) -> FocusInfo {
        let screen = view_frame(&self.view, screen);
        let Some(el) = self.focus.and_then(|i| self.view.elements.get(i)) else {
            return FocusInfo { kind: FocusKind::None, page: 10 };
        };
        let c = el.common();
        match el {
            Element::Carousel { orientation, visible_items, .. } => {
                let vertical = match orientation {
                    Orientation::Vertical | Orientation::VerticalWheel => true,
                    Orientation::Horizontal | Orientation::HorizontalWheel => false,
                    Orientation::Wheel => c.size[1] * screen.height() > c.size[0] * screen.width(),
                };
                FocusInfo { kind: FocusKind::Carousel { vertical }, page: (visible_items.floor() as usize).max(1) }
            }
            Element::Grid { columns, item_aspect, spacing, show_labels, item_text_style, .. } => {
                let cols = columns.count();
                let (sw, sh) = (screen.width(), screen.height());
                let g = spacing.get() * sh;
                let iw = ((c.size[0] * sw - (cols as f32 - 1.0) * g) / cols as f32).max(1.0);
                let label = if *show_labels { item_text_style.font_size.get() * sh * 1.7 } else { 0.0 };
                let row_h = iw * item_aspect.max(0.05) + label + g;
                let rows = ((c.size[1] * sh + g) / row_h).floor().max(1.0) as usize;
                FocusInfo { kind: FocusKind::Grid { columns: cols }, page: cols * rows }
            }
            Element::TextList { style, row_height, .. } => {
                let rh = (style.font_size.get() * row_height).max(0.001);
                FocusInfo { kind: FocusKind::List, page: ((c.size[1] / rh).floor() as usize).max(1) }
            }
            _ => FocusInfo { kind: FocusKind::None, page: 10 },
        }
    }
}

/// Apply a partial table to an element (serialize → merge → deserialize). A patch value that
/// can't be read is left out, so the element keeps its own value for that key, also inside a
/// table read key by key (`tiles.background_scale`). A list is laid over whole, so a value
/// that can't be read in one leaves the patch's whole list out.
pub fn merge_element(el: &Element, patch: &toml::Table) -> anyhow::Result<Element> {
    let own = el.to_table()?;
    let mut merged = own.clone();
    merge_table(&mut merged, patch);
    let mut out = Element::from_table(merged.clone());
    let mut bad: Vec<Vec<String>> = out.unread_values().filter_map(|(k, _)| patched(patch, k.steps())).collect();
    bad.dedup();
    if !bad.is_empty() {
        let names: Vec<String> = bad.iter().map(|path| path.join(".")).collect();
        log::warn!("theme patch values that can't be read were left out: {}", names.join(", "));
        for path in &bad {
            put_back(&mut merged, &own, path);
        }
        out = Element::from_table(merged);
    }
    if let Element::Unknown { reason, .. } = &out {
        anyhow::bail!("{reason}");
    }
    Ok(out)
}

/// The part of `steps`, the place of a value the element couldn't read, that `patch` sets:
/// all of it, or the list it is in. None when the value is the element's own.
fn patched(patch: &toml::Table, steps: Vec<String>) -> Option<Vec<String>> {
    let mut t = patch;
    for (i, step) in steps.iter().enumerate() {
        match t.get(step)? {
            toml::Value::Table(inner) if i + 1 < steps.len() => t = inner,
            _ => return Some(steps[..=i].to_vec()),
        }
    }
    None
}

/// Put the element's own value at `path` back into `merged`, or take the key out where it has
/// none.
fn put_back(merged: &mut toml::Table, own: &toml::Table, path: &[String]) {
    let Some((last, on_the_way)) = path.split_last() else { return };
    let (mut merged, mut own) = (merged, Some(own));
    for step in on_the_way {
        let Some(toml::Value::Table(next)) = merged.get_mut(step) else { return };
        merged = next;
        own = own.and_then(|t| t.get(step)).and_then(toml::Value::as_table);
    }
    match own.and_then(|t| t.get(last)) {
        Some(v) => merged.insert(last.clone(), v.clone()),
        None => merged.remove(last),
    };
}

pub(super) fn apply_tables(view: &mut View, tables: &std::collections::BTreeMap<String, toml::Table>) {
    if tables.is_empty() {
        return;
    }
    for el in view.elements.iter_mut() {
        let id = &el.common().id;
        if id.is_empty() {
            continue;
        }
        if let Some(t) = tables.get(id) {
            match merge_element(el, t) {
                Ok(e) => *el = e,
                Err(err) => log::warn!("theme patch for element {id:?} ignored: {err:#}"),
            }
        }
    }
}

pub(super) fn override_tables(
    o: &CollectionOverride,
    kind: ViewKind,
) -> &std::collections::BTreeMap<String, toml::Table> {
    match kind {
        ViewKind::Collections => &o.collections,
        ViewKind::Games => &o.games,
        ViewKind::Details => &o.details,
        ViewKind::Home => &o.home,
    }
}

/// Build the view for (kind, collection): base → variant → first matching collection override.
#[cfg(test)]
pub fn prepare_view(
    file: &ThemeFile,
    kind: ViewKind,
    coll: Option<&Collection>,
    variant: Option<&str>,
) -> Option<Prepared> {
    prepare_view_for(file, kind.into(), coll, variant, None)
}

/// `prepare_view` with the layout for a screen shape (`ThemeFile::aspects` key) applied after
/// the variant.
pub fn prepare_view_for(
    file: &ThemeFile,
    view: ViewRef,
    coll: Option<&Collection>,
    variant: Option<&str>,
    aspect: Option<&str>,
) -> Option<Prepared> {
    // Variants, screen shapes and console looks patch the controller screens only, for now.
    let ViewRef::Controller(kind) = view else {
        return Some(Prepared::from_view(file.view_ref(view)?.clone(), None));
    };
    let mut view = file.view(kind)?.clone();
    let mut patched = false;
    if let Some(v) = variant.and_then(|v| file.variants.get(v)) {
        apply_tables(&mut view, override_tables(v, kind));
        patched = true;
    }
    if let Some(a) = aspect.and_then(|a| file.aspects.get(a)) {
        apply_tables(&mut view, override_tables(a, kind));
        patched = true;
    }
    let mut display_name = None;
    if let Some(c) = coll {
        let key = c.key();
        if let Some(o) = file.overrides.get(&key) {
            apply_tables(&mut view, override_tables(o, kind));
            display_name.clone_from(&o.display_name);
            patched = true;
        }
    }
    // A patch may name a palette entry, and laying one on an element takes its element through
    // a table and back, which leaves every name in it unfilled: so a patched view is filled.
    if patched {
        crate::theme::fill::fill_view(&mut view, &file.palette);
    }
    Some(Prepared::from_view(view, display_name))
}
