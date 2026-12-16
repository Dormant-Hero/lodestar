//! The long-lived KWin script (`kwin::session_script`) is loaded, replaced and unloaded on a
//! thread of its own, so the UI never waits for D-Bus. Only the latest wish counts; a new script
//! is loaded before the one it replaces is unloaded, so the rules never lapse in between.
//! Dropping the worker, or `finish`, unloads whatever is loaded.

use crossbeam_channel::{Receiver, Sender};
use std::time::Duration;

pub struct Worker {
    tx: Option<Sender<Option<String>>>,
    done: Receiver<()>,
}

impl Worker {
    /// The real worker: KWin over D-Bus; `wake` is called after each change.
    pub fn start(wake: impl Fn() + Send + 'static) -> Option<Worker> {
        use crate::launch::winhide_wayland::{load_kwin_script, unload_kwin_script};
        Worker::start_with(move |s| load_kwin_script("screens", s), unload_kwin_script, wake)
    }

    /// With the given load / unload calls (tests).
    pub fn start_with(
        load: impl Fn(&str) -> Option<String> + Send + 'static,
        unload: impl Fn(&str) + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Worker> {
        let (tx, rx) = crossbeam_channel::unbounded::<Option<String>>();
        let (done_tx, done) = crossbeam_channel::bounded(1);
        std::thread::Builder::new()
            .name("kwin-session".into())
            .spawn(move || {
                let mut current: Option<String> = None;
                while let Ok(mut want) = rx.recv() {
                    while let Ok(next) = rx.try_recv() {
                        want = next;
                    }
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
                    current = next;
                    wake();
                }
                if let Some(old) = current {
                    unload(&old);
                }
                let _ = done_tx.send(());
            })
            .ok()?;
        Some(Worker { tx: Some(tx), done })
    }

    /// Load `script` in place of the current one (None: unload it).
    pub fn set(&self, script: Option<String>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(script);
        }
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
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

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
        let (log, w) = recorder();
        w.set(Some("a".into()));
        wait_for(&log, 1);
        w.set(Some("b".into()));
        wait_for(&log, 3);
        assert_eq!(*log.lock(), ["load s0 a", "load s1 b", "unload s0"]);
        w.finish(Duration::from_secs(10));
        assert_eq!(log.lock().last().map(String::as_str), Some("unload s1"));
    }

    #[test]
    fn none_or_a_refused_script_leaves_nothing_loaded() {
        let (log, w) = recorder();
        w.set(Some("a".into()));
        wait_for(&log, 1);
        w.set(None);
        wait_for(&log, 2);
        assert_eq!(*log.lock(), ["load s0 a", "unload s0"]);
        w.set(Some("refused".into()));
        w.set(Some("refused".into()));
        w.finish(Duration::from_secs(10));
        assert_eq!(log.lock().len(), 2, "nothing more was loaded or unloaded: {:?}", log.lock());
    }

    #[test]
    fn dropping_the_worker_unloads_too() {
        let (log, w) = recorder();
        w.set(Some("a".into()));
        wait_for(&log, 1);
        drop(w);
        wait_for(&log, 2);
        assert_eq!(*log.lock(), ["load s0 a", "unload s0"]);
    }
}
