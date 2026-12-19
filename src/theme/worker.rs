//! The theme worker: one thread that reads and parses themes, so the window goes on drawing
//! while a big theme loads. It knows nothing of the app: a request carries a copy of the
//! theme's listing, and what was loaded waits in a queue the UI thread takes from.
//!
//! Each mode has a slot. Only the newest load asked for a mode runs, and only its
//! result is handed over: one asked for earlier, or cancelled, is dropped. Looks (a theme
//! without its colour scheme, for previews) run after the loads, the newest first.

use super::parts::Part;
use super::{Theme, ThemeInfo};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

fn index(part: Part) -> usize {
    match part {
        Part::Desktop => 0,
        Part::Controller => 1,
    }
}

/// Reads one theme with a colour scheme (`super::load_info`).
pub type Loader = Box<dyn Fn(&ThemeInfo, Option<&str>) -> Result<Arc<Theme>, String> + Send + Sync>;

/// Called once after each finished job (the app asks for a frame).
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// How long a test waits on the worker: long enough that only a fault reaches it.
#[cfg(test)]
pub(crate) const BACKSTOP: std::time::Duration = std::time::Duration::from_secs(10);

/// What a request gives when its loader panicked or the worker is gone, as for a theme whose
/// files can't be read.
const FAILED: &str = "the theme couldn't be read";

/// A finished job.
#[derive(Debug)]
pub enum Landed {
    /// The newest load asked for `part`.
    Load { part: Part, key: String, result: Result<Arc<Theme>, String> },
    /// A look asked for as `generation` (`Worker::look`).
    Look { key: String, generation: u64, result: Result<Arc<Theme>, String> },
}

enum Job {
    Load { part: Part, info: ThemeInfo, scheme: Option<String>, generation: u64 },
    Look { info: ThemeInfo, generation: u64 },
}

#[derive(Default)]
struct Queue {
    loads: [Option<Job>; 2],
    /// Oldest first; served from the end.
    looks: Vec<Job>,
    /// The generation each mode's result must carry to be handed over.
    wanted: [u64; 2],
    /// Looks asked for before this generation were cancelled.
    looks_from: u64,
    /// Generations of every finished job are compared against these when taken, not when
    /// they land, so a request made meanwhile still drops an older result.
    landed: Vec<(u64, Landed)>,
    running: bool,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    loader: Loader,
    waker: Waker,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(&self, job: Job) {
        let landed = match job {
            Job::Load { part, info, scheme, generation } => {
                let result = self.load(&info, scheme.as_deref());
                (generation, Landed::Load { part, key: info.key, result })
            }
            Job::Look { info, generation } => {
                let result = self.load(&info, None);
                (generation, Landed::Look { key: info.key, generation, result })
            }
        };
        let mut q = self.lock();
        q.landed.push(landed);
        q.running = false;
        drop(q);
        (self.waker)();
    }

    fn load(&self, info: &ThemeInfo, scheme: Option<&str>) -> Result<Arc<Theme>, String> {
        catch_unwind(AssertUnwindSafe(|| (self.loader)(info, scheme))).unwrap_or_else(|_| {
            log::warn!("loading theme {}: the loader stopped", info.key);
            Err(FAILED.into())
        })
    }

    /// No job waits to run.
    fn resting(&self) -> bool {
        let q = self.lock();
        q.loads.iter().all(Option::is_none) && q.looks.is_empty()
    }

    /// The next job, oldest load first, then the newest look; None once the worker is closed.
    fn next(&self) -> Option<Job> {
        let mut q = self.lock();
        loop {
            if q.closed {
                return None;
            }
            let oldest = (0..2).filter(|&i| q.loads[i].is_some()).min_by_key(|&i| q.wanted[i]);
            let job = match oldest {
                Some(i) => q.loads[i].take(),
                None => q.looks.pop(),
            };
            if let Some(job) = job {
                q.running = true;
                return Some(job);
            }
            q = self.wake.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// The theme worker (`thread`), or the same jobs run at once on the caller's thread (`inline`,
/// for tests that check what a request does without waiting for it).
pub struct Worker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    inline: bool,
    last_generation: u64,
}

impl Worker {
    /// The worker thread `theme-load`, which ends when this is dropped.
    pub fn thread(loader: Loader, waker: Waker) -> Worker {
        let shared = Arc::new(Shared { queue: Mutex::default(), wake: Condvar::new(), loader, waker });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("theme-load".into())
            .spawn(move || {
                while let Some(job) = s.next() {
                    s.run(job);
                    if s.resting() {
                        // A read leaves its scratch memory in this thread's own heap, which
                        // nothing else reuses: give it back while nothing more waits. This
                        // goes through every thread's heap, the UI thread's too, so it runs
                        // only at rest, not between jobs.
                        // SAFETY: malloc_trim only returns free memory to the system.
                        unsafe { libc::malloc_trim(0) };
                    }
                }
            })
            .map_err(|e| log::warn!("theme worker: {e}"))
            .ok();
        Worker { shared, thread, inline: false, last_generation: 0 }
    }

    /// Every request runs before it returns, and lands in the same queue.
    #[cfg(test)]
    pub fn inline(loader: Loader, waker: Waker) -> Worker {
        let shared = Arc::new(Shared { queue: Mutex::default(), wake: Condvar::new(), loader, waker });
        Worker { shared, thread: None, inline: true, last_generation: 0 }
    }

    fn next_generation(&mut self) -> u64 {
        self.last_generation += 1;
        self.last_generation
    }

    /// Load `info` with colour scheme `scheme` for `part`, in place of any load asked for it
    /// before.
    pub fn load(&mut self, part: Part, info: ThemeInfo, scheme: Option<String>) {
        let generation = self.next_generation();
        self.shared.lock().wanted[index(part)] = generation;
        self.send(Job::Load { part, info, scheme, generation });
    }

    /// Drop the load asked for `part`, also when it is running.
    pub fn cancel_load(&mut self, part: Part) {
        let generation = self.next_generation();
        let mut q = self.shared.lock();
        q.wanted[index(part)] = generation;
        q.loads[index(part)] = None;
    }

    /// Load `info` without its colour scheme. Its generation, which the result carries.
    pub fn look(&mut self, info: ThemeInfo) -> u64 {
        let generation = self.next_generation();
        self.send(Job::Look { info, generation });
        generation
    }

    /// Drop every look asked for so far, also one running.
    pub fn cancel_looks(&mut self) {
        let generation = self.next_generation();
        let mut q = self.shared.lock();
        q.looks.clear();
        q.looks_from = generation;
    }

    fn send(&mut self, job: Job) {
        if self.inline {
            return self.shared.run(job);
        }
        if self.thread.as_ref().is_none_or(|t| t.is_finished()) {
            let gone = match job {
                Job::Load { part, info, generation, .. } => {
                    (generation, Landed::Load { part, key: info.key, result: Err(FAILED.into()) })
                }
                Job::Look { info, generation } => {
                    (generation, Landed::Look { key: info.key, generation, result: Err(FAILED.into()) })
                }
            };
            self.shared.lock().landed.push(gone);
            return (self.shared.waker)();
        }
        let mut q = self.shared.lock();
        match job {
            Job::Load { part, .. } => q.loads[index(part)] = Some(job),
            Job::Look { ref info, .. } => {
                let key = info.key.clone();
                q.looks.retain(|j| !matches!(j, Job::Look { info, .. } if info.key == key));
                q.looks.push(job);
            }
        }
        self.shared.wake.notify_one();
    }

    /// The finished jobs still wanted, in the order they finished.
    pub fn take_landed(&mut self) -> Vec<Landed> {
        let mut q = self.shared.lock();
        let (wanted, looks_from) = (q.wanted, q.looks_from);
        std::mem::take(&mut q.landed)
            .into_iter()
            .filter(|(generation, l)| match l {
                Landed::Load { part, .. } => *generation == wanted[index(*part)],
                Landed::Look { .. } => *generation > looks_from,
            })
            .map(|(_, l)| l)
            .collect()
    }

    /// A job is queued or running, or its result waits to be taken.
    pub fn pending(&self) -> bool {
        let q = self.shared.lock();
        q.running || q.loads.iter().any(Option::is_some) || !q.looks.is_empty() || !q.landed.is_empty()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ThemeFile, ThemeMeta};
    use crossbeam_channel::{Receiver, Sender, unbounded};
    use std::time::Duration;

    fn info(key: &str) -> ThemeInfo {
        ThemeInfo {
            key: key.into(),
            meta: ThemeMeta::default(),
            dir: Some(format!("/nonexistent/{key}").into()),
            identity: format!("dir.{key}"),
            imported: false,
            identity_note: None,
        }
    }

    /// A loader that says which theme it started and then waits until the test lets it go
    /// (each `go` lets one load finish); a theme named "panic" panics.
    struct Held {
        started: Receiver<String>,
        go: Sender<()>,
        woken: Receiver<()>,
    }

    fn held(inline: bool) -> (Worker, Held) {
        let (started_tx, started) = unbounded();
        let (go, go_rx) = unbounded::<()>();
        let (woken_tx, woken) = unbounded();
        let loader: Loader = Box::new(move |info, scheme| {
            let _ = started_tx.send(info.key.clone());
            if !inline {
                go_rx.recv_timeout(BACKSTOP).map_err(|_| "held past the backstop".to_string())?;
            }
            if info.key == "panic" {
                panic!("a broken loader");
            }
            let mut file = ThemeFile::default();
            file.theme.name = scheme.unwrap_or_default().to_string();
            Ok(Arc::new(Theme::new(info.key.clone(), file, None)))
        });
        let waker: Waker = Box::new(move || {
            let _ = woken_tx.send(());
        });
        let w = if inline { Worker::inline(loader, waker) } else { Worker::thread(loader, waker) };
        (w, Held { started, go, woken })
    }

    impl Held {
        fn started(&self) -> String {
            self.started.recv_timeout(BACKSTOP).expect("a load started")
        }

        /// Let one load finish and wait for its wake-up.
        fn finish_one(&self) {
            self.go.send(()).unwrap();
            self.woken.recv_timeout(BACKSTOP).expect("the waker was called");
        }
    }

    fn loads(landed: &[Landed]) -> Vec<(Part, String, Result<String, String>)> {
        landed
            .iter()
            .filter_map(|l| match l {
                Landed::Load { part, key, result } => {
                    Some((*part, key.clone(), result.as_ref().map(|t| t.file.theme.name.clone()).map_err(Clone::clone)))
                }
                Landed::Look { .. } => None,
            })
            .collect()
    }

    fn looks(landed: &[Landed]) -> Vec<String> {
        landed
            .iter()
            .filter_map(|l| match l {
                Landed::Look { key, result: Ok(_), .. } => Some(key.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_load_returns_at_once_and_lands_when_the_loader_is_done() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("big"), Some("dark".into()));
        assert_eq!(h.started(), "big");
        assert!(w.take_landed().is_empty() && w.pending(), "still loading");
        h.finish_one();
        assert_eq!(loads(&w.take_landed()), [(Part::Desktop, "big".to_string(), Ok("dark".to_string()))]);
        assert!(!w.pending());
    }

    #[test]
    fn only_the_newest_load_for_a_slot_runs_and_lands() {
        let (mut w, h) = held(false);
        w.load(Part::Controller, info("a"), None);
        assert_eq!(h.started(), "a");
        // Asked while "a" runs: "b" is replaced by "c" before it starts, and "a" is dropped.
        w.load(Part::Controller, info("b"), None);
        w.load(Part::Controller, info("c"), None);
        w.load(Part::Desktop, info("d"), None);
        h.finish_one();
        assert_eq!(h.started(), "c", "the newest for its mode, asked before the other mode's");
        h.finish_one();
        assert_eq!(h.started(), "d");
        h.finish_one();
        let landed = loads(&w.take_landed());
        let keys: Vec<&str> = landed.iter().map(|(_, k, _)| k.as_str()).collect();
        assert_eq!(keys, ["c", "d"]);
        assert!(h.started.try_recv().is_err(), "b never ran");
    }

    #[test]
    fn a_result_taken_after_a_newer_request_is_dropped() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("a"), None);
        assert_eq!(h.started(), "a");
        h.finish_one();
        w.load(Part::Desktop, info("b"), None);
        assert!(loads(&w.take_landed()).is_empty(), "a landed, but b is wanted now");
        assert_eq!(h.started(), "b");
        h.finish_one();
        assert_eq!(loads(&w.take_landed()).len(), 1);
    }

    #[test]
    fn a_cancelled_load_never_lands() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("a"), None);
        assert_eq!(h.started(), "a");
        w.cancel_load(Part::Desktop);
        h.finish_one();
        assert!(w.take_landed().is_empty());
        assert!(!w.pending());
    }

    #[test]
    fn a_load_cancelled_before_it_runs_is_never_read() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("a"), None);
        assert_eq!(h.started(), "a");
        w.load(Part::Controller, info("b"), None);
        w.cancel_load(Part::Controller);
        w.look(info("after"));
        h.finish_one();
        assert_eq!(h.started(), "after", "b was taken off the queue");
        h.finish_one();
        assert_eq!(loads(&w.take_landed()), [(Part::Desktop, "a".to_string(), Ok(String::new()))]);
    }

    #[test]
    fn looks_run_after_loads_newest_first_and_once_per_theme() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("load"), None);
        assert_eq!(h.started(), "load");
        let first = w.look(info("k1"));
        w.look(info("k2"));
        w.look(info("k3"));
        let again = w.look(info("k2"));
        assert!(again > first);
        w.load(Part::Controller, info("load 2"), None);
        let mut order = vec![];
        for _ in 0..5 {
            h.finish_one();
            if order.len() < 4 {
                order.push(h.started());
            }
        }
        assert_eq!(order, ["load 2", "k2", "k3", "k1"]);
        let landed = w.take_landed();
        assert_eq!(looks(&landed), ["k2", "k3", "k1"]);
        let generation_k2 = landed.iter().find_map(|l| match l {
            Landed::Look { key, generation, .. } if key == "k2" => Some(*generation),
            _ => None,
        });
        assert_eq!(generation_k2, Some(again), "a look carries the generation it was asked as");
    }

    #[test]
    fn cancelled_looks_neither_run_nor_land() {
        let (mut w, h) = held(false);
        w.look(info("k1"));
        assert_eq!(h.started(), "k1");
        w.look(info("k2"));
        w.look(info("k3"));
        w.cancel_looks();
        h.finish_one();
        assert!(w.take_landed().is_empty(), "k1 was running when they were cancelled");
        assert!(!w.pending());
        w.look(info("k4"));
        assert_eq!(h.started(), "k4", "k2 and k3 never started");
        h.finish_one();
        assert_eq!(looks(&w.take_landed()), ["k4"]);
    }

    #[test]
    fn a_loader_that_panics_gives_an_error_and_the_worker_goes_on() {
        let (mut w, h) = held(false);
        w.load(Part::Controller, info("panic"), None);
        assert_eq!(h.started(), "panic");
        h.finish_one();
        assert_eq!(loads(&w.take_landed()), [(Part::Controller, "panic".to_string(), Err(FAILED.to_string()))]);
        w.load(Part::Controller, info("next"), None);
        assert_eq!(h.started(), "next");
        h.finish_one();
        assert!(loads(&w.take_landed())[0].2.is_ok());
    }

    #[test]
    fn a_worker_that_is_gone_answers_every_request_with_an_error() {
        let (woken_tx, woken) = unbounded();
        let loader: Loader = Box::new(|info, _| Ok(Arc::new(Theme::new(info.key.clone(), ThemeFile::default(), None))));
        // A waker that panics the first time takes the thread down after its first job.
        let first = std::sync::atomic::AtomicBool::new(true);
        let waker: Waker = Box::new(move || {
            let _ = woken_tx.send(());
            if first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                panic!("the waker stopped");
            }
        });
        let mut w = Worker::thread(loader, waker);
        w.load(Part::Desktop, info("a"), None);
        woken.recv_timeout(BACKSTOP).unwrap();
        let t = std::time::Instant::now();
        while !w.thread.as_ref().unwrap().is_finished() {
            assert!(t.elapsed() < BACKSTOP, "the thread ended");
            std::thread::yield_now();
        }
        assert!(loads(&w.take_landed())[0].2.is_ok());
        w.load(Part::Desktop, info("b"), None);
        w.look(info("c"));
        let landed = w.take_landed();
        assert_eq!(loads(&landed), [(Part::Desktop, "b".to_string(), Err(FAILED.to_string()))]);
        assert!(matches!(&landed[1], Landed::Look { key, result: Err(_), .. } if key == "c"));
    }

    #[test]
    fn dropping_the_worker_ends_its_thread() {
        let token = Arc::new(());
        let held = token.clone();
        let loader: Loader = Box::new(move |_, _| {
            let _ = &held;
            Err("unused".into())
        });
        let w = Worker::thread(loader, Box::new(|| {}));
        assert_eq!(Arc::strong_count(&token), 2);
        drop(w);
        assert_eq!(Arc::strong_count(&token), 1, "the thread was joined and its loader dropped");
    }

    #[test]
    fn the_waker_is_called_once_per_finished_job_and_never_at_rest() {
        let (mut w, h) = held(false);
        w.load(Part::Desktop, info("a"), None);
        w.look(info("b"));
        h.finish_one();
        h.finish_one();
        assert_eq!(w.take_landed().len(), 2);
        assert!(h.woken.try_recv().is_err(), "two jobs, two calls");
        assert!(h.woken.recv_timeout(Duration::from_millis(200)).is_err(), "nothing more at rest");
    }

    #[test]
    fn inline_requests_land_in_the_same_queue_before_they_return() {
        let (mut w, h) = held(true);
        w.load(Part::Desktop, info("a"), Some("warm".into()));
        assert!(w.thread.is_none());
        assert_eq!(h.woken.try_recv(), Ok(()));
        assert_eq!(loads(&w.take_landed()), [(Part::Desktop, "a".to_string(), Ok("warm".to_string()))]);
        w.look(info("b"));
        assert_eq!(looks(&w.take_landed()), ["b"]);
        assert!(!w.pending());
    }
}
