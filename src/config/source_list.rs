//! A list of sources the user reorders and switches on or off in Settings → Metadata: the
//! artwork sources of a kind of game (`art::ArtList`), the metadata sources
//! (`metadata::MetaList`). The saved order names the sources it knows and the rest follow in the
//! built-in order; the saved "off" list names the ones switched off. Both are kept as names in
//! `MetadataConfig`, so a source that is added later or removed never breaks a saved settings
//! file.

use super::MetadataConfig;

/// A source with a stable name (its key in the saved lists).
pub trait Named: Copy + PartialEq {
    fn name(self) -> &'static str;
}

pub trait SourceList: Copy {
    type Source: Named + 'static;
    /// The built-in priority order (every source of the list).
    fn default_order(self) -> &'static [Self::Source];
    /// The saved order (names).
    fn order(self, cfg: &MetadataConfig) -> &[String];
    fn order_mut(self, cfg: &mut MetadataConfig) -> &mut Vec<String>;
    /// The names switched off (the built-in choice when the user never changed it).
    fn off(self, cfg: &MetadataConfig) -> Vec<String>;
    fn set_off(self, cfg: &mut MetadataConfig, off: Vec<String>);

    /// The source called `name` (case doesn't matter).
    fn named(self, name: &str) -> Option<Self::Source> {
        self.default_order().iter().copied().find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Every source in the user's priority order, with whether it is switched on.
    fn ordered(self, cfg: &MetadataConfig) -> Vec<(Self::Source, bool)> {
        let mut out: Vec<Self::Source> = vec![];
        for n in self.order(cfg) {
            if let Some(k) = self.named(n)
                && !out.contains(&k)
            {
                out.push(k);
            }
        }
        // Sources the list doesn't name (new ones, hand edits) follow in their built-in order.
        for k in self.default_order() {
            if !out.contains(k) {
                out.push(*k);
            }
        }
        let off = self.off(cfg);
        out.into_iter().map(|k| (k, !off.iter().any(|n| n.eq_ignore_ascii_case(k.name())))).collect()
    }

    /// Is `k` switched on?
    fn is_on(self, cfg: &MetadataConfig, k: Self::Source) -> bool {
        !self.off(cfg).iter().any(|n| n.eq_ignore_ascii_case(k.name()))
    }

    /// Move `k` one place up (or down) in the priority order.
    fn move_source(self, cfg: &mut MetadataConfig, k: Self::Source, up: bool) {
        let mut order: Vec<Self::Source> = self.ordered(cfg).into_iter().map(|(k, _)| k).collect();
        let Some(i) = order.iter().position(|o| *o == k) else {
            return;
        };
        let j = if up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < order.len()) };
        if let Some(j) = j {
            order.swap(i, j);
            *self.order_mut(cfg) = order.iter().map(|k| k.name().to_string()).collect();
        }
    }

    /// Switch `k` on or off.
    fn set_enabled(self, cfg: &mut MetadataConfig, k: Self::Source, on: bool) {
        let mut off = self.off(cfg);
        off.retain(|n| !n.eq_ignore_ascii_case(k.name()));
        if !on {
            off.push(k.name().to_string());
        }
        self.set_off(cfg, off);
    }
}
