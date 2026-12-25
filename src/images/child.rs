//! Draws an SVG from outside in a process of its own (`crate::limited`): `lodestar --draw-svg`,
//! the drawing on its stdin and its pixels on its stdout. A few hundred bytes of SVG can take
//! hours, all the memory or all the stack to draw, and nothing in the text tells which. So only
//! that process ends, and the picture fails to load like any other broken one.

use super::decode::{self, DecodeError, Pixels};
use crate::limited;
use crate::theme::model::limits::RASTER_BYTES;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

const ARG: &str = "--draw-svg";
/// The most memory and processor time a drawing may take.
const MEMORY: u64 = 2 * 1024 * 1024 * 1024;
const CPU_SECS: u64 = if cfg!(test) { 3 } else { 10 };
/// The process is ended after this long whatever it does (a busy computer).
const DEADLINE: Duration = Duration::from_secs(30);
/// The stack it is drawn on, as big as a decode thread's.
const STACK: usize = 2 * 1024 * 1024;
/// What the answer starts with; then the width and height (u32, little-endian) and the pixels,
/// or for [`BROKEN`] the reason.
const MARK: &[u8] = b"lodestar-svg\n";
/// The exit status for a drawing that can't be read.
const BROKEN: i32 = 3;

/// The SVG in `bytes`, its longer side `target_px`. Pictures it links to are read from `dir`
/// (None: it links to none).
pub(super) fn draw(bytes: &[u8], dir: Option<&Path>, target_px: u32) -> Result<Pixels, DecodeError> {
    #[cfg(test)]
    DRAWN.with(|n| n.set(n.get() + 1));
    let cmd = limited::command(ARG, "images::child::tests::the_helper");
    // The question: the size, the folder (its length, u32::MAX for none), the drawing.
    let name = dir.map(|d| d.as_os_str().as_bytes());
    let len = name.map_or(u32::MAX, |n| n.len() as u32);
    let head = [target_px.to_le_bytes(), len.to_le_bytes()].concat();
    let input = [&head[..], name.unwrap_or_default(), bytes];
    let most = (RASTER_BYTES + 64 * 1024) as u64;
    let ended = limited::run(cmd, &input, most, DEADLINE)
        .map_err(|e| DecodeError::Decode(format!("can't start the process that draws SVGs: {e}")))?;
    let Some((status, out)) = ended else {
        return Err(DecodeError::Decode(format!("not drawn after {} s", DEADLINE.as_secs())));
    };
    let answer = out.windows(MARK.len()).position(|w| w == MARK).map(|at| &out[at + MARK.len()..]);
    match (status.code(), answer) {
        (Some(0), Some(a)) => pixels(a).ok_or_else(|| DecodeError::Decode("half a drawing".into())),
        (Some(BROKEN), Some(why)) => Err(DecodeError::Decode(String::from_utf8_lossy(why).into_owned())),
        _ if past_a_limit(status) => Err(DecodeError::TooComplex),
        _ => Err(DecodeError::Decode(format!("the process that draws SVGs ended with {status}"))),
    }
}

#[cfg(test)]
thread_local! {
    /// How many drawings this thread has given to a process of their own (tests only).
    pub(super) static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// It ended by itself or at its limits (stack, memory, time), as it will every time; not killed
/// from outside.
fn past_a_limit(status: ExitStatus) -> bool {
    const PANIC: i32 = 101;
    status.code() == Some(PANIC)
        || matches!(status.signal(), Some(libc::SIGABRT | libc::SIGSEGV | libc::SIGBUS | libc::SIGXCPU))
}

fn pixels(answer: &[u8]) -> Option<Pixels> {
    let (w, rest) = answer.split_first_chunk()?;
    let (h, data) = rest.split_first_chunk()?;
    let (w, h) = (u32::from_le_bytes(*w), u32::from_le_bytes(*h));
    let whole = w > 0 && h > 0 && data.len() as u64 == u64::from(w) * u64::from(h) * 4;
    whole.then(|| Pixels { w, h, channels: 4, data: data.to_vec() })
}

/// When this process was started by [`draw`], be the one that draws: never returns then. Called
/// first thing in `main`, before anything of Lodestar's is opened.
pub fn serve_if_asked() {
    if std::env::args_os().nth(1).is_some_and(|a| a == ARG) {
        serve();
    }
}

fn serve() -> ! {
    limited::limit_this_process(MEMORY, CPU_SECS);
    let drawing = std::thread::Builder::new().stack_size(STACK).spawn(|| {
        let mut input = vec![];
        let _ = std::io::stdin().read_to_end(&mut input);
        asked(&input)
    });
    let Some(Ok(drawn)) = drawing.ok().map(|t| t.join()) else { std::process::exit(101) };
    let mut out = std::io::stdout().lock();
    let sent = out.write_all(MARK).and_then(|()| match &drawn {
        Ok(p) => {
            out.write_all(&p.w.to_le_bytes())?;
            out.write_all(&p.h.to_le_bytes())?;
            out.write_all(&p.data)
        }
        Err(DecodeError::Decode(why)) => out.write_all(why.as_bytes()),
        Err(e) => out.write_all(e.to_string().as_bytes()),
    });
    let sent = sent.and_then(|()| out.flush());
    std::process::exit(if sent.is_err() {
        1
    } else if drawn.is_ok() {
        0
    } else {
        BROKEN
    })
}

/// The answer to [`draw`]'s question.
fn asked(input: &[u8]) -> Result<Pixels, DecodeError> {
    let parts = || {
        let (px, rest) = input.split_first_chunk()?;
        let (len, rest) = rest.split_first_chunk()?;
        let (dir, bytes) = match u32::from_le_bytes(*len) {
            u32::MAX => (None, rest),
            n => rest.split_at_checked(n as usize).map(|(d, b)| (Some(d), b))?,
        };
        Some((u32::from_le_bytes(*px), dir.map(|d| Path::new(std::ffi::OsStr::from_bytes(d))), bytes))
    };
    let (px, dir, bytes) = parts().ok_or_else(|| DecodeError::Decode("half a question".into()))?;
    decode::render_svg(bytes, dir, px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "run by draw() in a process of its own"]
    fn the_helper() {
        if std::env::var(limited::TEST_VAR).is_ok_and(|v| v == ARG) {
            serve();
        }
    }

    fn svg(body: &str) -> Vec<u8> {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 32">{body}</svg>"#).into_bytes()
    }

    /// A drawing comes back exactly as it is drawn in this process, and a broken one with the
    /// same reason.
    #[test]
    fn a_drawing_is_the_same_from_another_process() {
        let good = svg(r##"<defs><linearGradient id="g"><stop stop-color="red"/><stop offset="1" stop-color="#00f8"/>
            </linearGradient></defs><rect width="60" height="30" rx="7" fill="url(#g)"/>"##);
        let (here, there) = (decode::render_svg(&good, None, 512).unwrap(), draw(&good, None, 512).unwrap());
        assert_eq!((there.w, there.h, there.channels), (512, 256, 4));
        assert!(here.data == there.data && (here.w, here.h) == (there.w, there.h));
        for bad in [&b"<svg nonsense"[..], b"", br#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="5"/>"#] {
            let (here, there) = (decode::render_svg(bad, None, 64).err(), draw(bad, None, 64).err());
            assert!(here.is_some() && here == there, "{here:?} {there:?}");
        }
    }

    /// SVGs that would end Lodestar itself or never finish only end the process that draws them:
    /// a pattern of 230 GB, groups nested until the stack is full, and patterns within patterns
    /// that come to 4^23 shapes.
    #[test]
    fn a_drawing_past_the_limits_is_refused() {
        let tile = r##"<pattern id="p" width="30000" height="30000" patternUnits="userSpaceOnUse">
            <rect width="9" height="9"/></pattern><rect width="64" height="32" fill="url(#p)"/>"##;
        let nested = format!("{}<rect width='9' height='9'/>{}", "<g>".repeat(1_000), "</g>".repeat(1_000));
        let steps: String = (0..24)
            .map(|i| {
                let shapes = r#"<rect width="1" height="1"/>"#.repeat(4);
                format!(
                    r##"<g fill="url(#p{})"><pattern id="p{i}" width="1" height="1">{shapes}</pattern></g>"##,
                    i + 1
                )
            })
            .collect();
        let endless = format!(r##"{steps}<rect width="9" height="9" fill="url(#p0)"/>"##);
        for (what, body) in [("tile", tile), ("nested", &nested), ("endless", &endless)] {
            let start = Instant::now();
            assert_eq!(draw(&svg(body), None, 512).err(), Some(DecodeError::TooComplex), "{what}");
            assert!(start.elapsed() < DEADLINE, "{what}");
        }
    }
}
