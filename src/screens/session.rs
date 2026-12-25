//! The long-lived KWin script (`kwin::session_script`) is loaded, replaced and unloaded on a
//! thread of its own, so the UI never waits for D-Bus. Only the latest wish counts; a new script
//! is loaded before the one it replaces is unloaded, so the rules never lapse in between.
//! Dropping the worker, or `finish`, unloads whatever is loaded. The real worker's thread also
//! serves Lodestar's answers to the script (`feed.rs`), from before the first script is loaded.

use crossbeam_channel::{Receiver, Sender};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub struct Worker {
    tx: Option<Sender<(u64, Option<String>)>>,
    /// The number of the last `set`, and of the script loaded now (0: none).
    asked: u64,
    loaded: Arc<AtomicU64>,
    done: Receiver<()>,
}

impl Worker {
    /// The real worker: KWin over D-Bus, answering the script from `feed`; `wake` is called
    /// after each change.
    pub fn start(feed: super::feed::Handle, wake: impl Fn() + Send + 'static) -> Option<Worker> {
        use crate::launch::winhide_wayland::{load_kwin_script, unload_kwin_script};
        let served = std::cell::OnceCell::new();
        let load = move |s: &str| {
            // On the worker's thread, before the first script that may ask.
            served.get_or_init(|| super::feed::Feed::start(feed.clone()));
            load_kwin_script("screens", |_| s.to_string())
        };
        Worker::start_with(load, unload_kwin_script, wake)
    }

    /// With the given load / unload calls (tests).
    pub fn start_with(
        load: impl Fn(&str) -> Option<String> + Send + 'static,
        unload: impl Fn(&str) + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Worker> {
        let (tx, rx) = crossbeam_channel::unbounded::<(u64, Option<String>)>();
        let (done_tx, done) = crossbeam_channel::bounded(1);
        let loaded = Arc::new(AtomicU64::new(0));
        let flag = loaded.clone();
        std::thread::Builder::new()
            .name("kwin-session".into())
            .spawn(move || {
                let mut current: Option<String> = None;
                while let Ok(mut want) = rx.recv() {
                    while let Ok(next) = rx.try_recv() {
                        want = next;
                    }
                    let (n, want) = want;
                    let next = want.and_then(|script| {
                        let name = load(&script);
                        if name.is_none() {
                            log::warn!("KWin refused Lodestar's screen script");
                        }
                        name
                    });
                    if let Some(old) = current.take() {
                        unload(&old);
                    }
                    flag.store(if next.is_some() { n } else { 0 }, Ordering::SeqCst);
                    current = next;
                    wake();
                }
                flag.store(0, Ordering::SeqCst);
                if let Some(old) = current {
                    unload(&old);
                }
                let _ = done_tx.send(());
            })
            .ok()?;
        Some(Worker { tx: Some(tx), asked: 0, loaded, done })
    }

    /// Load `script` in place of the current one (None: unload it). Its number, for
    /// [`Worker::loaded`].
    pub fn set(&mut self, script: Option<String>) -> u64 {
        self.asked += 1;
        if let Some(tx) = &self.tx {
            let _ = tx.send((self.asked, script));
        }
        self.asked
    }

    /// The number of the last `set`.
    #[cfg(test)]
    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// The number of the script loaded now (0: none: not yet, refused, or unloaded). A script
    /// asked for later replaces it only once loaded, so its rules never lapse in between.
    pub fn loaded(&self) -> u64 {
        self.loaded.load(Ordering::SeqCst)
    }

    /// Unload what is loaded and wait for it, at most `wait` (quitting).
    pub fn finish(mut self, wait: Duration) {
        self.tx = None;
        let _ = self.done.recv_timeout(wait);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The thread unloads what is loaded once the channel closes.
        self.tx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    fn recorder() -> (Arc<Mutex<Vec<String>>>, Worker) {
        let log = Arc::new(Mutex::new(vec![]));
        let (l, u) = (log.clone(), log.clone());
        let n = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let w = Worker::start_with(
            move |s| {
                if s == "refused" {
                    return None;
                }
                let name = format!("s{}", n.fetch_add(1, Ordering::SeqCst));
                l.lock().push(format!("load {name} {s}"));
                Some(name)
            },
            move |name| u.lock().push(format!("unload {name}")),
            || {},
        )
        .unwrap();
        (log, w)
    }

    fn wait_for(log: &Arc<Mutex<Vec<String>>>, n: usize) {
        let t = std::time::Instant::now();
        while log.lock().len() < n && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_new_script_loads_before_the_old_one_goes_and_quitting_unloads() {
        let (log, mut w) = recorder();
        assert_eq!(w.loaded(), 0);
        w.set(Some("a".into()));
        wait_for(&log, 1);
        let b = w.set(Some("b".into()));
        wait_for(&log, 3);
        assert_eq!(*log.lock(), ["load s0 a", "load s1 b", "unload s0"]);
        assert_eq!(w.loaded(), b);
        w.finish(Duration::from_secs(10));
        assert_eq!(log.lock().last().map(String::as_str), Some("unload s1"));
    }

    #[test]
    fn none_or_a_refused_script_leaves_nothing_loaded() {
        let (log, mut w) = recorder();
        w.set(Some("a".into()));
        wait_for(&log, 1);
        w.set(None);
        wait_for(&log, 2);
        assert_eq!(*log.lock(), ["load s0 a", "unload s0"]);
        assert_eq!(w.loaded(), 0);
        w.set(Some("refused".into()));
        w.set(Some("refused".into()));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(w.loaded(), 0, "refused");
        w.finish(Duration::from_secs(10));
        assert_eq!(log.lock().len(), 2, "nothing more was loaded or unloaded: {:?}", log.lock());
    }

    #[test]
    fn dropping_the_worker_unloads_too() {
        let (log, mut w) = recorder();
        w.set(Some("a".into()));
        wait_for(&log, 1);
        drop(w);
        wait_for(&log, 2);
        assert_eq!(*log.lock(), ["load s0 a", "unload s0"]);
    }
}
