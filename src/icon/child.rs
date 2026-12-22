//! Reads a picked picture in a process of its own (`crate::limited`): `lodestar --read-app-icon`,
//! the file's bytes on its stdin and the icon on its stdout. A small SVG or
//! packed picture can take hours or all the memory to draw, or run out of stack, and none of
//! that can be told from the file. So the process gets limits, and only it ends when the picture
//! goes past them.

use super::custom::{self, Problem};
use crate::limited;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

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
    let cmd = limited::command(ARG, "icon::child::tests::the_reader");
    let ended = limited::run(cmd, &[bytes], MAX_ANSWER, DEADLINE).map_err(|e| {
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

/// When this process was started by [`read`], be the reader: never returns then. Called first
/// thing in `main`, before anything of Lodestar's is opened.
pub fn serve_if_asked() {
    if std::env::args_os().nth(1).is_some_and(|a| a == ARG) {
        serve();
    }
}

fn serve() -> ! {
    limited::limit_this_process(MEMORY, CPU_SECS);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "run by read() in a process of its own"]
    fn the_reader() {
        if std::env::var(limited::TEST_VAR).is_ok_and(|v| v == ARG) {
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
}
