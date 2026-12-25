//! Lodestar run again as a helper process with limits, for work a file from outside could make
//! endless or bigger than the memory: only the helper ends when it goes past them. What it works
//! on goes to its stdin and its answer comes from its stdout, so its command line names no file
//! (a game's folder there would look like the game running).

use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Lodestar again, with the hidden argument `arg`. By `/proc`, so an update that replaced the
/// program meanwhile doesn't matter. In the tests the program is the test binary, and `test` is
/// the (ignored) test that serves `arg`; it tells by [`TEST_VAR`].
pub fn command(arg: &str, test: &str) -> Command {
    let mut cmd = Command::new("/proc/self/exe");
    if cfg!(test) {
        cmd.args(["--exact", test, "--ignored", "--nocapture"]).env(TEST_VAR, arg);
    } else {
        cmd.arg(arg);
    }
    cmd
}

/// Names the argument to the test that serves it (see [`command`]).
pub const TEST_VAR: &str = "LODESTAR_TEST_HELPER";

/// Run `cmd` with `input` (its parts one after the other) on its stdin: how it ended and what it
/// wrote, cut off after `max_answer` bytes. None when it was still running after `deadline`, and
/// was ended.
pub fn run(
    mut cmd: Command,
    input: &[&[u8]],
    max_answer: u64,
    deadline: Duration,
) -> std::io::Result<Option<(ExitStatus, Vec<u8>)>> {
    let end = Instant::now() + deadline;
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    std::thread::scope(|s| {
        // On threads, so neither side can wait for the other for ever.
        s.spawn(move || {
            if let Some(mut i) = stdin {
                // A helper that ended early doesn't read the rest.
                let _ = input.iter().try_for_each(|part| i.write_all(part));
            }
        });
        let (tx, rx) = crossbeam_channel::bounded(1);
        s.spawn(move || {
            let mut out = vec![];
            let _ = stdout.map(|o| o.take(max_answer).read_to_end(&mut out));
            let _ = tx.send(out);
        });
        // Its answer is whole when it closes its stdout, which it does by ending.
        let out = rx.recv_deadline(end).ok();
        let status = ended_by(&mut child, end);
        Ok(status.zip(out))
    })
}

/// How `child` ended, waiting until `end` at most; None when it had to be ended.
fn ended_by(child: &mut Child, end: Instant) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Bound this process's memory (bytes) and processor time, let it write no file, end it with
/// Lodestar, and have the desktop not report it as a crash when it goes past a limit.
pub fn limit_this_process(memory: u64, cpu_secs: u64) {
    let set = |what, soft: u64, hard: u64| {
        let l = libc::rlimit { rlim_cur: soft, rlim_max: hard };
        // SAFETY: setrlimit reads the struct it is given.
        unsafe { libc::setrlimit(what, &l) };
    };
    set(libc::RLIMIT_AS, memory, memory);
    // The soft limit ends it with SIGXCPU, which tells it from being killed by something else.
    set(libc::RLIMIT_CPU, cpu_secs, cpu_secs + 1);
    set(libc::RLIMIT_FSIZE, 0, 0);
    set(libc::RLIMIT_CORE, 0, 0);
    // SAFETY: prctl with these options only sets flags of this process.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]);
        c
    }

    /// One that never ends is ended, also after it closed its stdout; one that answers without
    /// end is cut off, and one that doesn't read its input isn't waited for.
    #[test]
    fn a_helper_is_ended_at_the_deadline() {
        let start = Instant::now();
        let short = Duration::from_millis(200);
        let long = Duration::from_secs(20);
        assert!(run(sh("exec sleep 60"), &[&[0; 1 << 20]], 100, short).unwrap().is_none());
        assert!(run(sh("exec >&-; exec sleep 60"), &[], 100, short).unwrap().is_none());
        let (_, out) = run(sh("exec cat /dev/zero"), &[], 1 << 20, long).unwrap().unwrap();
        assert_eq!(out.len(), 1 << 20);
        let (st, out) = run(sh("cat; exit 4"), &[b"in", b"put"], 100, long).unwrap().unwrap();
        assert_eq!((st.code(), out.as_slice()), (Some(4), &b"input"[..]));
        assert!(start.elapsed() < long);
    }
}
