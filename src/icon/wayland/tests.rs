use super::*;
use std::collections::HashMap;
use std::io::Read;
use std::os::unix::net::UnixStream;
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_surface::WlSurface};
use wayland_protocols::xdg::shell::client::{xdg_surface::XdgSurface, xdg_wm_base::XdgWmBase};

delegate_noop!(Quiet: ignore WlCompositor);
delegate_noop!(Quiet: ignore WlSurface);
delegate_noop!(Quiet: ignore XdgWmBase);
delegate_noop!(Quiet: ignore XdgSurface);
delegate_noop!(Quiet: ignore XdgToplevel);

const MANAGER: &str = "xdg_toplevel_icon_manager_v1";
const SHELL: [&str; 3] = ["wl_compositor", "xdg_wm_base", "wl_shm"];

/// What the stand-in desktop saw.
#[derive(Default)]
struct Seen {
    /// What each id is.
    what: HashMap<u32, String>,
    /// Each pool: how big it is, and how much of it pictures have taken.
    pools: HashMap<u32, (i32, i32)>,
    /// Living pictures: their size.
    buffers: HashMap<u32, i32>,
    /// Living icons: their pictures, and whether they were given to a window.
    icons: HashMap<u32, (Vec<u32>, bool)>,
    /// Each icon given: the window's id and the sizes in it.
    given: Vec<(u32, Vec<i32>)>,
    bound: Vec<String>,
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(b[at * 4..at * 4 + 4].try_into().unwrap())
}

fn send(s: &mut UnixStream, id: u32, event: u32, args: &[u8]) {
    let mut m = Vec::new();
    m.extend(id.to_ne_bytes());
    m.extend((((8 + args.len()) as u32) << 16 | event).to_ne_bytes());
    m.extend(args);
    s.write_all(&m).unwrap();
}

/// A desktop with `offers`, as strict as the protocol lets it be: it panics where a real one
/// closes the connection. Ends when Lodestar's side hangs up.
fn desktop(mut s: UnixStream, offers: &[&str]) -> Seen {
    let mut seen = Seen::default();
    seen.what.insert(1, "wl_display".into());
    let mut head = [0; 8];
    while s.read_exact(&mut head).is_ok() {
        let (id, op, len) = (word(&head, 0), word(&head, 1) & 0xffff, word(&head, 1) >> 16);
        let mut a = vec![0; len as usize - 8];
        s.read_exact(&mut a).unwrap();
        let what = seen.what.get(&id).unwrap_or_else(|| panic!("request to an unknown object {id}")).clone();
        let mut new = |id: u32, what: &str| assert!(seen.what.insert(id, what.into()).is_none(), "id used twice");
        match (what.as_str(), op) {
            ("wl_display", 0) => send(&mut s, word(&a, 0), 0, &0u32.to_ne_bytes()),
            ("wl_display", 1) => {
                new(word(&a, 0), "wl_registry");
                for (n, o) in offers.iter().enumerate() {
                    let mut g = (n as u32).to_ne_bytes().to_vec();
                    g.extend((o.len() as u32 + 1).to_ne_bytes());
                    g.extend(o.as_bytes());
                    g.resize(g.len() + 4 - o.len() % 4, 0);
                    g.extend(1u32.to_ne_bytes());
                    send(&mut s, word(&a, 0), 0, &g);
                }
            }
            ("wl_registry", 0) => {
                let kind = offers[word(&a, 0) as usize];
                new(word(&a, a.len() / 4 - 1), kind);
                seen.bound.push(kind.into());
            }
            ("wl_compositor", 0) => new(word(&a, 0), "wl_surface"),
            ("xdg_wm_base", 2) => new(word(&a, 0), "xdg_surface"),
            ("xdg_surface", 1) => new(word(&a, 0), "xdg_toplevel"),
            ("wl_shm", 0) => {
                new(word(&a, 0), "wl_shm_pool");
                seen.pools.insert(word(&a, 0), (word(&a, 1) as i32, 0));
            }
            ("wl_shm_pool", 0) => {
                new(word(&a, 0), "wl_buffer");
                let [at, w, h, stride, format] = [1, 2, 3, 4, 5].map(|i| word(&a, i) as i32);
                assert_eq!((w, stride, format), (h, w * 4, 0), "square, whole rows, Argb8888");
                let (size, taken) = seen.pools.get_mut(&id).expect("a living pool");
                assert_eq!(at, *taken, "after the picture before it");
                *taken += stride * h;
                assert!(taken <= size, "inside the pool");
                seen.buffers.insert(word(&a, 0), w);
            }
            ("wl_shm_pool", 1) => {
                let (size, taken) = seen.pools.remove(&id).expect("a living pool");
                assert_eq!(size, taken, "all of it used");
            }
            (MANAGER, 1) => {
                new(word(&a, 0), "xdg_toplevel_icon_v1");
                seen.icons.insert(word(&a, 0), Default::default());
            }
            ("xdg_toplevel_icon_v1", 2) => {
                let icon = seen.icons.get_mut(&id).expect("a living icon");
                assert!(!icon.1, "changed after it was given to a window");
                assert!(seen.buffers.contains_key(&word(&a, 0)), "a living picture");
                assert_eq!(word(&a, 1), 1, "scale");
                icon.0.push(word(&a, 0));
            }
            (MANAGER, 2) => {
                assert_eq!(seen.what[&word(&a, 0)], "xdg_toplevel");
                let icon = seen.icons.get_mut(&word(&a, 1)).expect("a living icon");
                icon.1 = true;
                seen.given.push((word(&a, 0), icon.0.iter().map(|b| seen.buffers[b]).collect()));
            }
            ("xdg_toplevel_icon_v1", 0) => assert!(seen.icons.remove(&id).is_some()),
            ("wl_buffer", 0) => {
                assert!(seen.icons.values().all(|i| !i.0.contains(&id)), "its icon still lives");
                assert!(seen.buffers.remove(&id).is_some());
            }
            other => panic!("unexpected request: {other:?}"),
        }
    }
    seen
}

/// Run `client` against a desktop with `offers`; None without libwayland on this computer.
fn with_desktop(offers: &'static [&'static str], client: impl FnOnce(Connection)) -> Option<Seen> {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let conn = match Connection::from_socket(ours) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    let desk = std::thread::spawn(move || desktop(theirs, offers));
    client(conn);
    Some(desk.join().expect("no protocol mistake"))
}

/// A window as winit makes one.
fn window(conn: &Connection) -> XdgToplevel {
    let (globals, queue) = registry_queue_init::<Quiet>(conn).unwrap();
    let q = queue.handle();
    let surface = globals.bind::<WlCompositor, _, _>(&q, 1..=1, ()).unwrap().create_surface(&q, ());
    globals.bind::<XdgWmBase, _, _>(&q, 1..=1, ()).unwrap().get_xdg_surface(&surface, &q, ()).get_toplevel(&q, ())
}

fn art(id: &str) -> Art {
    Art::Builtin(super::super::builtin(id).unwrap())
}

/// The window gets the icon in every size; a later choice replaces it, and the one before goes
/// away in the order the protocol asks for. Over a connection and a window that are someone
/// else's, as winit's are.
#[test]
fn a_window_is_given_its_icon_and_the_next_one() {
    let seen = with_desktop(&["wl_compositor", "xdg_wm_base", "wl_shm", MANAGER], |conn| {
        let theirs = window(&conn);
        let display = NonNull::new(conn.backend().display_ptr()).unwrap();
        // SAFETY: `conn` and `theirs` live to the end of this closure, after `icons` and `window`.
        let (mut icons, window) = unsafe {
            let icons = Icons::ask(guest(display.cast())).expect("offered");
            let window = toplevel(&icons.conn, NonNull::new(theirs.id().as_ptr()).unwrap().cast()).expect("a window");
            assert!(
                toplevel(&icons.conn, NonNull::new(icons.shm.id().as_ptr()).unwrap().cast()).is_none(),
                "not a window"
            );
            (icons, window)
        };
        for id in ["aurora", "papercut", "dusk"] {
            icons.show(&window, &art(id)).unwrap();
        }
        conn.roundtrip().unwrap();
    });
    let Some(seen) = seen else { return };
    assert_eq!(seen.given.len(), 3);
    for (window, sizes) in &seen.given {
        assert_eq!(seen.what[window], "xdg_toplevel");
        assert_eq!(*sizes, SIZES.map(|s| s as i32));
    }
    assert_eq!((seen.icons.len(), seen.buffers.len()), (1, SIZES.len()), "only the last one is kept");
    assert!(seen.pools.is_empty());
}

/// A desktop without the protocol (GNOME) hears nothing about icons.
#[test]
fn a_desktop_without_window_icons_is_sent_nothing() {
    let seen = with_desktop(&SHELL, |conn| {
        assert!(Icons::ask(conn.clone()).is_none());
        conn.roundtrip().unwrap();
    });
    let Some(seen) = seen else { return };
    assert!(seen.bound.is_empty(), "{:?}", seen.bound);
}

/// Pictures go out as the desktop reads them: blue first, colours scaled by how solid they are.
#[test]
fn pictures_are_premultiplied_and_blue_first() {
    let half = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 100, 0, 128]));
    let px = pixels(&Art::Image(half.into()), 16).unwrap();
    assert_eq!(px.len(), 16 * 16 * 4);
    assert_eq!(px[..4], [0, 50, 128, 128]);
}

/// Without a window (tests, headless runs) there is nothing to do, and it is asked only once.
#[test]
fn no_window_no_icon() {
    let mut w = WindowIcon::default();
    w.update(None);
    assert!(matches!(w.desk, Desk::No));
    assert!(w.shown.is_some());
}
