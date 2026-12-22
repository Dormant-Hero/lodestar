//! Where compiled texts are kept, by their text. A view's texts are the same every frame, so
//! each is compiled once; the creator prepares its preview again on every edit, so new texts
//! keep arriving, and the store is cleared when it grows past its bound.

use super::chips::Chips;
use super::cond::Cond;
use super::template::Template;
use super::walk::Use;
use crate::theme::model::limits::{ELEMENTS_PER_VIEW, STATES};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// The store the renderer uses.
pub(super) static STORE: LazyLock<Store> = LazyLock::new(Store::for_views);

pub(super) struct Store {
    max_entries: usize,
    max_bytes: usize,
    maps: RwLock<Maps>,
    clears: AtomicU64,
    /// Texts compiled while drawing rather than when their view was prepared (tests only).
    /// Taken for the whole of each lookup, so lookups and prepares never interleave.
    #[cfg(test)]
    drawn: parking_lot::Mutex<std::collections::HashSet<String>>,
}

#[cfg(test)]
thread_local! {
    static DRAW_TIME_COMPILES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Texts this thread found at draw time that no prepare had compiled (tests only).
#[cfg(test)]
pub(super) fn draw_time_compiles() -> u64 {
    DRAW_TIME_COMPILES.get()
}

#[cfg(test)]
fn mark_key<T>(text: &str) -> String {
    format!("{}\u{0}{text}", std::any::type_name::<T>())
}

#[derive(Default)]
struct Maps {
    templates: HashMap<Box<str>, Arc<Template>>,
    conds: HashMap<Box<str>, Arc<Cond>>,
    chips: HashMap<Box<str>, Arc<Chips>>,
    /// Bytes of text held as keys.
    bytes: usize,
}

impl Maps {
    fn len(&self) -> usize {
        self.templates.len() + self.conds.len() + self.chips.len()
    }
}

/// A kind of compiled text and its map in the store.
trait Kept: Sized {
    fn compile(text: &str) -> Self;
    fn map(maps: &Maps) -> &HashMap<Box<str>, Arc<Self>>;
    fn map_mut(maps: &mut Maps) -> &mut HashMap<Box<str>, Arc<Self>>;
}

impl Kept for Template {
    fn compile(text: &str) -> Self {
        Template::compile(text)
    }
    fn map(maps: &Maps) -> &HashMap<Box<str>, Arc<Self>> {
        &maps.templates
    }
    fn map_mut(maps: &mut Maps) -> &mut HashMap<Box<str>, Arc<Self>> {
        &mut maps.templates
    }
}

impl Kept for Cond {
    fn compile(text: &str) -> Self {
        Cond::compile(text)
    }
    fn map(maps: &Maps) -> &HashMap<Box<str>, Arc<Self>> {
        &maps.conds
    }
    fn map_mut(maps: &mut Maps) -> &mut HashMap<Box<str>, Arc<Self>> {
        &mut maps.conds
    }
}

impl Kept for Chips {
    fn compile(text: &str) -> Self {
        Chips::compile(text)
    }
    fn map(maps: &Maps) -> &HashMap<Box<str>, Arc<Self>> {
        &maps.chips
    }
    fn map_mut(maps: &mut Maps) -> &mut HashMap<Box<str>, Arc<Self>> {
        &mut maps.chips
    }
}

impl Store {
    /// A store with room for every text of a view with as many elements as one may have, each
    /// with all its states: a view that didn't fit would be compiled again each frame.
    fn for_views() -> Store {
        Store::new(ELEMENTS_PER_VIEW * (STATES + 8), 16 << 20)
    }

    pub(super) fn new(max_entries: usize, max_bytes: usize) -> Store {
        Store {
            max_entries,
            max_bytes,
            maps: RwLock::default(),
            clears: AtomicU64::new(0),
            #[cfg(test)]
            drawn: Default::default(),
        }
    }

    pub(super) fn template(&self, text: &str) -> Arc<Template> {
        self.get(text)
    }

    pub(super) fn condition(&self, text: &str) -> Arc<Cond> {
        self.get(text)
    }

    pub(super) fn chips(&self, text: &str) -> Arc<Chips> {
        self.get(text)
    }

    /// The compiled form of `text` for drawing, compiled now if no prepare compiled it. The
    /// lock is never held while compiling or while the caller uses the result.
    fn get<T: Kept>(&self, text: &str) -> Arc<T> {
        #[cfg(test)]
        let mut drawn = self.drawn.lock();
        if let Some(v) = T::map(&self.maps.read()).get(text) {
            #[cfg(test)]
            if drawn.contains(&mark_key::<T>(text)) {
                DRAW_TIME_COMPILES.set(DRAW_TIME_COMPILES.get() + 1);
            }
            return v.clone();
        }
        let v = self.insert(text, Arc::new(T::compile(text)));
        #[cfg(test)]
        {
            drawn.insert(mark_key::<T>(text));
            DRAW_TIME_COMPILES.set(DRAW_TIME_COMPILES.get() + 1);
        }
        v
    }

    /// Compile `text` ahead of drawing, if the store doesn't hold it yet.
    fn prepare<T: Kept>(&self, text: &str) {
        #[cfg(test)]
        let mut drawn = self.drawn.lock();
        #[cfg(test)]
        drawn.remove(&mark_key::<T>(text));
        if !T::map(&self.maps.read()).contains_key(text) {
            self.insert(text, Arc::new(T::compile(text)));
        }
    }

    /// Compile one of a view's texts ahead of drawing.
    pub(super) fn prepare_text(&self, text: &str, how: Use) {
        match how {
            Use::Template => self.prepare::<Template>(text),
            Use::Chips => self.prepare::<Chips>(text),
            Use::Condition => self.prepare::<Cond>(text),
        }
    }

    /// Keep `value` for `text`, unless another thread kept one first: that one is returned and
    /// stays.
    fn insert<T: Kept>(&self, text: &str, value: Arc<T>) -> Arc<T> {
        let mut maps = self.maps.write();
        if let Some(v) = T::map(&maps).get(text) {
            return v.clone();
        }
        if maps.len() > 0 && (maps.len() >= self.max_entries || maps.bytes + text.len() > self.max_bytes) {
            *maps = Maps::default();
            self.clears.fetch_add(1, Ordering::Relaxed);
        }
        maps.bytes += text.len();
        T::map_mut(&mut maps).insert(text.into(), value.clone());
        value
    }

    #[cfg(test)]
    pub(super) fn clears(&self) -> u64 {
        self.clears.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.maps.read().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_stays_within_its_bound() {
        let store = Store::new(4, 1 << 20);
        for i in 0..10 {
            store.template(&format!("{{game.name}} {i}"));
            assert!(store.len() <= 4, "{}", store.len());
        }
        assert_eq!(store.clears(), 2, "cleared at the 5th and the 9th text");
        assert_eq!(store.len(), 2);
        // Bytes count too.
        let store = Store::new(100, 10);
        store.template("{game.name}");
        store.template("{game.name}");
        assert_eq!((store.len(), store.clears()), (1, 0), "one text is kept, whatever its length");
        store.template("{art.cover}");
        assert_eq!((store.len(), store.clears()), (1, 1), "22 bytes is past a 10 byte bound");
    }

    #[test]
    fn the_largest_view_is_compiled_once() {
        let store = Store::for_views();
        for _ in 0..2 {
            for i in 0..ELEMENTS_PER_VIEW * STATES {
                store.prepare::<Cond>(&format!("{{item.index}} == {i}"));
            }
        }
        assert_eq!((store.len(), store.clears()), (ELEMENTS_PER_VIEW * STATES, 0));
    }

    #[test]
    fn an_insert_never_replaces_what_is_there() {
        let store = Store::new(16, 1 << 20);
        let first = store.insert("{game.name}", Arc::new(Template::compile("{game.name}")));
        let second = store.insert("{game.name}", Arc::new(Template::compile("{game.name}")));
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first, &store.template("{game.name}")));
    }
}
