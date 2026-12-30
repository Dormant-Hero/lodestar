//! The AppState side of the store apps (`stores.rs`): after each scan the Windows store apps are
//! watched, and a game installed or removed in one is picked up by a scan of the libraries on this
//! computer. Never while a game runs: then once it ends.

use crate::app::AppState;
use crate::stores::watch::Watch;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct StoresState {
    watch: Option<Watch>,
    /// A store app has other games than before.
    changed: Arc<AtomicBool>,
}

impl AppState {
    /// A scan finished: watch the store apps that are here now.
    pub(crate) fn stores_after_scan(&mut self) {
        if self.no_launch {
            return;
        }
        let mut sctx = crate::scan::ScanContext::from_config(&self.config);
        sctx.home = self.paths.home.clone();
        if self.stores.watch.as_ref().is_some_and(|w| w.scanned(sctx.clone())) {
            return;
        }
        let (changed, ctx) = (self.stores.changed.clone(), self.ctx().clone());
        let watch = Watch::start(sctx, move || {
            changed.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
        self.stores.watch = watch.inspect_err(|e| log::warn!("the store apps aren't watched: {e}")).ok();
    }

    /// Call once per frame: a store app's games changed.
    pub(crate) fn poll_stores(&mut self) {
        if self.stores_changed() {
            log::info!("scanning: the games of a store app changed");
            self.rescan_local_libraries();
        }
    }

    /// A store app's games changed and now is the time to scan (true once per change).
    fn stores_changed(&mut self) -> bool {
        !self.scan.running && self.running_game().is_none() && self.stores.changed.swap(false, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_in_a_store_app_waits_for_the_scan_under_way() {
        let t = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(t.path());
        assert!(!st.stores_changed());
        st.stores.changed.store(true, Ordering::Relaxed);
        st.scan.running = true;
        assert!(!st.stores_changed());
        st.scan.running = false;
        assert!(st.stores_changed(), "kept for later");
        assert!(!st.stores_changed(), "one scan for it");
    }
}
