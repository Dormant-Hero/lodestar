//! Reads a picked picture in a process of its own: Lodestar run again as `lodestar
//! --read-app-icon`, the file's bytes on its stdin and the icon on its stdout. A small SVG or
//! packed picture can take hours or all the memory to draw, or run out of stack, and none of
//! that can be told from the file. So the process gets limits, and only it ends when the picture
//! goes past them.

use super::custom::{self, Problem};
use std::io::{Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ARG: &str = "--read-app-icon";
/// The most memory and processor time it may take. An 8192 × 8192 picture takes 0.3 s and 300 MB.
const MEMORY: u64 = 2 * 1024 * 1024 * 1024;
const CPU_SECS: u64 = 10;
/// It is ended after this long whatever it does (a busy computer).
const DEADLINE: Duration = Duration::from_secs(30);
/// What the answer starts with, and the most it may be.
const MARK: &[u8] = b"lodestar-app-icon\n";
const MAX_ANSWER: u64 = 4 * 1024 * 1024;
/// Its exit status when the answer is a [`Problem`] instead of a picture.
const PROBLEM: i32 = 3;

/// The icon the picture in `bytes` becomes, read in another process.
pub(super) fn read(bytes: &[u8]) -> Result<Arc<image::RgbaImage>, Problem> {
    let ended = run(command(), bytes, DEADLINE).map_err(|e| {
        log::warn!("app icon: starting its reader: {e}");
        Problem::Unreadable
    })?;
    let Some((status, out)) = ended else {
        log::info!("app icon: the picture took over {} s", DEADLINE.as_secs());
        return Err(Problem::TooComplex);
    };
    let answer = out.windows(MARK.len()).position(|w| w == MARK).map(|at| &out[at + MARK.len()..]);
    let read = match (status.code(), answer) {
        (Some(0), Some(png)) => custom::kept(png).map(Ok),
        (Some(PROBLEM), Some(why)) => serde_json::from_slice(why).ok().map(Err),
        _ => None,
    };
    read.unwrap_or_else(|| {
        log::info!("app icon: the picture's reader ended with {status}");
        Err(Problem::TooComplex)
    })
}

/// Lodestar again. By `/proc`, so an update that replaced the program meanwhile doesn't matter.
#[cfg(not(test))]
fn command() -> Command {
    let mut cmd = Command::new("/proc/self/exe");
    cmd.arg(ARG);
    cmd
}

/// In the tests, the one that is this process's `main`.
#[cfg(test)]
fn command() -> Command {
    let mut cmd = Command::new("/proc/self/exe");
    cmd.args(["--exact", "icon::child::tests::the_reader", "--ignored", "--nocapture"])
        .env("LODESTAR_TEST_READER", ARG);
    cmd
}

/// Run `cmd` with `input` on its stdin: how it ended and what it wrote (at most [`MAX_ANSWER`]);
/// None when it was still running after `deadline`, and was ended.
fn run(mut cmd: Command, input: &[u8], deadline: Duration) -> std::io::Result<Option<(ExitStatus, Vec<u8>)>> {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    std::thread::scope(|s| {
        // On threads, so neither side can wait for the other for ever.
        s.spawn(move || stdin.map(|mut i| i.write_all(input)));
        let answer = s.spawn(move || {
            let mut out = vec![];
            let _ = stdout.map(|o| o.take(MAX_ANSWER).read_to_end(&mut out));
            out
        });
        let end = Instant::now() + deadline;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        Ok(status.zip(answer.join().ok()))
    })
}

/// When this process was started by [`read`], be the reader: never returns then. Called first
/// thing in `main`, before anything of Lodestar's is opened.
pub fn serve_if_asked() {
    if std::env::args_os().nth(1).is_some_and(|a| a == ARG) {
        serve();
    }
}

fn serve() -> ! {
    limit_this_process();
    let mut bytes = vec![];
    let _ = std::io::stdin().take(custom::MAX_BYTES).read_to_end(&mut bytes);
    let (answer, status) = match custom::decode(&bytes).and_then(|img| custom::to_png(&Arc::new(img))) {
        Ok(png) => (png, 0),
        Err(why) => (serde_json::to_vec(&why).unwrap_or_default(), PROBLEM),
    };
    let mut out = std::io::stdout().lock();
    let sent = out.write_all(MARK).and_then(|_| out.write_all(&answer)).and_then(|_| out.flush());
    std::process::exit(if sent.is_ok() { status } else { 1 })
}

/// Bound this process's memory and time, let it write no file, end it with Lodestar, and have
/// the desktop not report it as a crash when it goes past a limit.
fn limit_this_process() {
    let set = |what, most: u64| {
        let l = libc::rlimit { rlim_cur: most, rlim_max: most };
        // SAFETY: setrlimit reads the struct it is given.
        unsafe { libc::setrlimit(what, &l) };
    };
    set(libc::RLIMIT_AS, MEMORY);
    set(libc::RLIMIT_CPU, CPU_SECS);
    set(libc::RLIMIT_FSIZE, 0);
    set(libc::RLIMIT_CORE, 0);
    // SAFETY: prctl with these options only sets flags of this process.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "run by read() in a process of its own"]
    fn the_reader() {
        if std::env::var("LODESTAR_TEST_READER").is_ok_and(|v| v == ARG) {
            serve();
        }
    }

    fn svg(body: &str) -> Vec<u8> {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">{body}</svg>"#).into_bytes()
    }

    /// A picture comes back as the icon it is, and a problem as that problem.
    #[test]
    fn a_picture_is_read_in_another_process() {
        let img = read(&svg(r#"<rect width="64" height="64" fill="red"/>"#)).unwrap();
        assert_eq!((img.width(), img.get_pixel(256, 256).0), (custom::STORED_MAX, [255, 0, 0, 255]));
        assert_eq!(read(&svg("")), Err(Problem::Empty));
        assert_eq!(read(b"just some words"), Err(Problem::NotAnImage));
        let mut small = std::io::Cursor::new(vec![]);
        image::RgbaImage::new(16, 9).write_to(&mut small, image::ImageFormat::Png).unwrap();
        assert_eq!(read(small.get_ref()), Err(Problem::TooSmall { width: 16, height: 9 }));
    }

    /// SVGs that would end Lodestar itself, or take all the memory, only end the reader: a
    /// pattern of 230 GB, style rules that come to 32 GB, patterns that inherit each other until
    /// the stack is full.
    #[test]
    fn a_picture_past_the_limits_is_refused() {
        let tile = r##"<pattern id="p" width="30000" height="30000" patternUnits="userSpaceOnUse">
            <rect width="9" height="9"/></pattern><rect width="64" height="64" fill="url(#p)"/>"##;
        let rules = format!("<style>{}a{{{}}}</style>", "a,".repeat(40_000), "a:b;".repeat(20_000));
        let steps: String = (0..5_000)
            .map(|i| format!(r##"<g fill="url(#p{})"><pattern id="p{i}" width="1" height="1"><rect width="1" height="1"/></pattern></g>"##, i + 1))
            .collect();
        for body in [tile, &rules, &format!(r##"{steps}<rect width="9" height="9" fill="url(#p0)"/>"##)] {
            assert_eq!(read(&svg(body)), Err(Problem::TooComplex), "{}", &body[..60]);
        }
    }

    /// One that never ends is ended, one that answers without end is cut off, and one that
    /// doesn't read its input isn't waited for.
    #[test]
    fn a_process_is_ended_at_the_deadline() {
        let sh = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            c
        };
        let start = Instant::now();
        assert!(run(sh("exec sleep 60"), &[0; 1 << 20], Duration::from_millis(200)).unwrap().is_none());
        let (_, out) = run(sh("exec cat /dev/zero"), b"", Duration::from_secs(20)).unwrap().unwrap();
        assert_eq!(out.len() as u64, MAX_ANSWER);
        let (st, out) = run(sh("cat; exit 4"), b"in", Duration::from_secs(20)).unwrap().unwrap();
        assert_eq!((st.code(), out.as_slice()), (Some(4), &b"in"[..]));
        assert!(start.elapsed() < Duration::from_secs(20));
    }
}
