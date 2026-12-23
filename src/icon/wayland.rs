//! The window's own icon on Wayland (the xdg_toplevel_icon_v1 protocol; KDE Plasma has it).
//! winit has no window icons there, so the desktop looks for the app menu's entry by the window's
//! app id, and KDE shows a yellow W when there is none. Here the icon in use is handed over as
//! pictures, over winit's own connection. A desktop without the protocol is only asked what it offers.
//!
//! A mistake in the protocol makes the desktop close the connection, and Lodestar ends with it:
//! the tests check what is sent against the protocol's rules.

use super::Art;
use std::ffi::c_void;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_registry, wl_shm, wl_shm::WlShm, wl_shm_pool::WlShmPool};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::{
    xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1, xdg_toplevel_icon_v1::XdgToplevelIconV1,
};
use winit::platform::wayland::WindowExtWayland;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

/// The sizes handed over: title bars and taskbars, up to window switchers on dense screens.
const SIZES: [u32; 9] = [16, 22, 24, 32, 48, 64, 96, 128, 256];

/// The desktop takes the window's icon from Lodestar.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// The desktop takes the window's icon from Lodestar itself, not from the app menu.
pub(crate) fn taken() -> bool {
    TAKEN.load(Ordering::Relaxed)
}

/// Keeps the main window's icon the one in use.
#[derive(Default)]
pub struct WindowIcon {
    desk: Desk,
    /// The icon in use when it was last handed over ([`super::generation`]).
    shown: Option<u64>,
}

#[derive(Default)]
enum Desk {
    #[default]
    Unasked,
    /// Not Wayland, or a desktop that takes no icons.
    No,
    /// Never dropped: winit closes the connection, and nothing here may touch it after that.
    Takes(&'static mut Icons),
}

impl WindowIcon {
    /// Hand `window` the icon in use if it has another one. Called while a frame is made: the
    /// desktop changes the icon when that frame is shown.
    pub fn update(&mut self, window: Option<&Window>) {
        let now = super::generation();
        if self.shown == Some(now) {
            return;
        }
        self.shown = Some(now);
        if matches!(self.desk, Desk::Unasked) {
            self.desk = window.and_then(ask).map_or(Desk::No, |i| Desk::Takes(Box::leak(Box::new(i))));
            TAKEN.store(matches!(self.desk, Desk::Takes(_)), Ordering::Relaxed);
        }
        if let Desk::Takes(icons) = &mut self.desk
            && let Some(ptr) = window.and_then(|w| w.xdg_toplevel())
            // SAFETY: winit's live proxy, used only while `window` is borrowed.
            && let Some(toplevel) = unsafe { toplevel(&icons.conn, ptr) }
            && let Err(e) = icons.show(&toplevel, &super::current())
        {
            log::warn!("window icon: {e}");
        }
    }
}

/// The desktop's icon protocol over `window`'s connection, when there is one.
fn ask(window: &Window) -> Option<Icons> {
    window.xdg_toplevel()?;
    let RawDisplayHandle::Wayland(d) = window.display_handle().ok()?.as_raw() else { return None };
    // SAFETY: winit's live wl_display. It is used only through `Icons`, only while a frame of
    // `window` is made, and never dropped (`Desk::Takes`), so never after winit closed it.
    let icons = Icons::ask(unsafe { guest(d.display) });
    log::info!("window icon: {}", if icons.is_some() { "given to the desktop" } else { "the desktop takes none" });
    icons
}

/// Someone else's connection, used too: it stays theirs to close.
///
/// # Safety
/// `display` is a live wl_display, and stays one as long as what is returned.
unsafe fn guest(display: NonNull<c_void>) -> Connection {
    // SAFETY: the caller's.
    Connection::from_backend(unsafe { Backend::from_foreign_display(display.as_ptr().cast()) })
}

/// Someone else's window; None when it isn't an xdg_toplevel.
///
/// # Safety
/// `ptr` is a live proxy of `conn`'s display, and stays one as long as what is returned.
unsafe fn toplevel(conn: &Connection, ptr: NonNull<c_void>) -> Option<XdgToplevel> {
    // SAFETY: the caller's.
    let id = unsafe { ObjectId::from_ptr(XdgToplevel::interface(), ptr.as_ptr().cast()) }.ok()?;
    XdgToplevel::from_id(conn, id).ok()
}

/// The desktop's side of window icons.
struct Icons {
    conn: Connection,
    queue: QueueHandle<Quiet>,
    shm: WlShm,
    manager: XdgToplevelIconManagerV1,
    /// The icon handed over last. Kept until the next one: some desktops read it only when they
    /// draw it.
    last: Option<(XdgToplevelIconV1, Vec<WlBuffer>)>,
}

impl Icons {
    /// None: the desktop has no such protocol.
    fn ask(conn: Connection) -> Option<Icons> {
        let (globals, queue) = registry_queue_init::<Quiet>(&conn).ok()?;
        let queue = queue.handle();
        let manager = globals.bind(&queue, 1..=1, ()).ok()?;
        let shm = globals.bind(&queue, 1..=1, ()).ok()?;
        Some(Icons { conn, queue, shm, manager, last: None })
    }

    /// Give `toplevel` the icon `art`, shown with its next frame.
    fn show(&mut self, toplevel: &XdgToplevel, art: &Art) -> std::io::Result<()> {
        let pictures: Vec<(u32, Vec<u8>)> = SIZES.iter().filter_map(|&s| Some((s, pixels(art, s)?))).collect();
        // An icon without a picture would take the window's icon away.
        if pictures.is_empty() {
            return Err(std::io::Error::other("it can't be drawn"));
        }
        let mut file = std::fs::File::from(memory()?);
        for (_, px) in &pictures {
            file.write_all(px)?;
        }
        let bytes: usize = pictures.iter().map(|(_, px)| px.len()).sum();
        let pool = self.shm.create_pool(file.as_fd(), bytes as i32, &self.queue, ());
        let icon = self.manager.create_icon(&self.queue, ());
        let mut at = 0;
        let mut buffers = Vec::new();
        for (size, px) in &pictures {
            let s = *size as i32;
            let b = pool.create_buffer(at, s, s, s * 4, wl_shm::Format::Argb8888, &self.queue, ());
            icon.add_buffer(&b, 1);
            buffers.push(b);
            at += px.len() as i32;
        }
        pool.destroy();
        self.manager.set_icon(toplevel, Some(&icon));
        if let Some((icon, buffers)) = self.last.replace((icon, buffers)) {
            // In this order: an icon outliving its pictures is an error.
            icon.destroy();
            buffers.iter().for_each(WlBuffer::destroy);
        }
        Ok(())
    }
}

/// `art` at `size` as wl_shm's Argb8888: premultiplied, blue first in memory.
fn pixels(art: &Art, size: u32) -> Option<Vec<u8>> {
    let mut px = super::premultiply(art.render(size)?);
    px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Some(px)
}

/// Memory the desktop can read too.
fn memory() -> std::io::Result<OwnedFd> {
    // SAFETY: a plain system call with a constant name; the new descriptor is only ours.
    unsafe {
        match libc::memfd_create(c"lodestar-icon".as_ptr(), libc::MFD_CLOEXEC) {
            -1 => Err(std::io::Error::last_os_error()),
            fd => Ok(OwnedFd::from_raw_fd(fd)),
        }
    }
}

/// Nothing the desktop says about these is needed.
struct Quiet;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Quiet {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Quiet: ignore WlShm);
delegate_noop!(Quiet: ignore WlShmPool);
delegate_noop!(Quiet: ignore WlBuffer);
delegate_noop!(Quiet: ignore XdgToplevelIconManagerV1);
delegate_noop!(Quiet: ignore XdgToplevelIconV1);

#[cfg(test)]
mod tests;
