// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's window named to another program under native Wayland, so that a portal's dialog
//! (the file chooser) belongs to it: above it, following it. The compositor exports the window's
//! surface by the xdg-foreign protocol (`zxdg_exporter_v2`, else v1) and gives a handle, which the
//! portal is sent as `wayland:<handle>`. Under X11 the window's id names it; nothing to do here.
//!
//! * [`Exporter::of`] takes over winit's connection and the window's surface by their raw handles
//!   (this module's two `unsafe` blocks), with an event queue of its own: winit's is never
//!   dispatched from here, and what is read for it on the way waits in its own queue.
//! * [`Exporter::export`] exports the window for one dialog. The [`Exported`] keeps the handle
//!   valid, and dropping it revokes the handle (the protocol's `destroy`): once the dialog is
//!   closed, no program can attach a window of its own to Quatrelle's with it. The compositor
//!   answers within [`LIMIT`], or nothing is exported.
//!
//! Nothing here is fatal: without a native Wayland window, with a compositor that has no
//! xdg-foreign or doesn't answer, there's no handle (and a line in the log), and the dialog opens
//! on its own, as before.
//!
//! **The caller's one rule** (the types can't hold it): the window's Wayland connection must
//! outlive the [`Exporter`] and every [`Exported`]. Keep them in the application's state, which
//! the event loop holding the connection outlives (eframe drops the app before it), and drop an
//! [`Exported`] there, never on a thread that may outlive the app. The window itself may go first:
//! its surface's proxy then knows it's dead, and nothing more is exported.

use std::ffi::c_void;
use std::os::fd::BorrowedFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use rustix::event::{PollFd, PollFlags, Timespec};
use wayland_backend::sys::client::{Backend, ObjectId};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::xdg::foreign::zv1::client::zxdg_exported_v1::{self, ZxdgExportedV1};
use wayland_protocols::xdg::foreign::zv1::client::zxdg_exporter_v1::{self, ZxdgExporterV1};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::{self, ZxdgExportedV2};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exporter_v2::{self, ZxdgExporterV2};

/// How long the compositor has to answer one export, in all (its globals the first time, then
/// the handle).
pub const LIMIT: Duration = Duration::from_secs(1);
/// The longest handle taken. The compositors' are UUIDs (36 characters).
const LONGEST_HANDLE: usize = 256;

/// Quatrelle's window, taken over from winit, exported again for each dialog.
pub struct Exporter {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    surface: WlSurface,
    /// The compositor's exporter: `None` until the first export looks for it; then the one bound,
    /// or none (it has neither version, it didn't answer, or something failed).
    exporter: Option<Option<Exporting>>,
    /// The exports asked so far: each handle names the export it answers.
    asked: u64,
}

/// The compositor's exporter, by version.
enum Exporting {
    V2(ZxdgExporterV2),
    V1(ZxdgExporterV1),
}

/// Quatrelle's window exported for one dialog: [`Exported::handle`] names it until this is
/// dropped, which revokes it.
pub struct Exported {
    handle: String,
    object: Object,
    conn: Connection,
}

/// The exported surface, by version.
enum Object {
    V2(ZxdgExportedV2),
    V1(ZxdgExportedV1),
}

/// What this module's event queue hears.
#[derive(Default)]
struct State {
    /// The globals that export (their names), each from version 1.
    v2: Option<u32>,
    v1: Option<u32>,
    /// The compositor has listed its globals.
    synced: bool,
    /// The last handle given, and the export it answers.
    handle: Option<(u64, String)>,
}

impl Exporter {
    /// Quatrelle's window, when it's a native Wayland one; `None` otherwise (X11, XWayland, no
    /// window). Nothing is asked of the compositor yet.
    pub fn of(window: &impl HasWindowHandle, display: &impl HasDisplayHandle) -> Option<Exporter> {
        let window = window.window_handle().ok()?;
        let display = display.display_handle().ok()?;
        let (surface, display) = wayland_pointers(window.as_raw(), display.as_raw())?;
        catch_unwind(AssertUnwindSafe(|| take_over(surface, display))).unwrap_or_else(|_| {
            log::warn!("wayland export: taking the window over panicked; file dialogs open on their own");
            None
        })
    }

    /// The window exported for one dialog, its handle valid until the [`Exported`] is dropped;
    /// `None`, and a line in the log, when the compositor can't export it or doesn't answer
    /// within [`LIMIT`].
    pub fn export(&mut self) -> Option<Exported> {
        match catch_unwind(AssertUnwindSafe(|| self.export_now())) {
            Ok(exported) => exported,
            Err(_) => {
                log::warn!("wayland export: exporting panicked; file dialogs open on their own");
                self.exporter = Some(None);
                None
            }
        }
    }

    fn export_now(&mut self) -> Option<Exported> {
        let deadline = Instant::now().checked_add(LIMIT)?;
        if self.exporter.is_none() {
            let bound = self.bind(deadline);
            self.exporter = Some(bound);
        }
        let qh = self.queue.handle();
        self.asked = self.asked.wrapping_add(1);
        let asked = self.asked;
        let object = match self.exporter.as_ref()?.as_ref()? {
            Exporting::V2(exporter) => Object::V2(exporter.export_toplevel(&self.surface, &qh, asked)),
            Exporting::V1(exporter) => Object::V1(exporter.export(&self.surface, &qh, asked)),
        };
        let answered = wait(&mut self.queue, &mut self.state, deadline, |s| s.handle.as_ref().is_some_and(|(n, _)| *n == asked));
        let handle = self.state.handle.take().filter(|(n, h)| *n == asked && usable(h)).map(|(_, h)| h);
        match handle {
            Some(handle) => Some(Exported { handle, object, conn: self.conn.clone() }),
            None => {
                object.destroy();
                let _ = self.conn.flush();
                if answered {
                    log::warn!("wayland export: the compositor's handle can't be sent; this dialog opens on its own");
                } else {
                    log::warn!("wayland export: no handle within {} s; this dialog opens on its own", LIMIT.as_secs());
                }
                None
            }
        }
    }

    /// The compositor's exporter, v2 rather than v1, once it has listed its globals (by
    /// `deadline`).
    fn bind(&mut self, deadline: Instant) -> Option<Exporting> {
        let qh = self.queue.handle();
        let display = self.conn.display();
        let registry = display.get_registry(&qh, ());
        let _listed = display.sync(&qh, ());
        if !wait(&mut self.queue, &mut self.state, deadline, |s| s.synced) {
            log::warn!("wayland export: the compositor didn't list its globals within {} s; file dialogs open on their own", LIMIT.as_secs());
            return None;
        }
        if let Some(name) = self.state.v2 {
            return Some(Exporting::V2(registry.bind(name, 1, &qh, ())));
        }
        if let Some(name) = self.state.v1 {
            return Some(Exporting::V1(registry.bind(name, 1, &qh, ())));
        }
        log::warn!("wayland export: the compositor has no xdg-foreign (zxdg_exporter_v2 or v1); file dialogs open on their own");
        None
    }
}

/// Quatrelle's window exported for one dialog, in one go ([`Exporter::of`], then
/// [`Exporter::export`]); `None` without a native Wayland window, or when the compositor can't
/// export it.
pub fn export(window: &impl HasWindowHandle, display: &impl HasDisplayHandle) -> Option<Exported> {
    Exporter::of(window, display)?.export()
}

impl Exported {
    /// The handle the compositor gave: the window's name for the portal is `wayland:` and it.
    pub fn handle(&self) -> &str {
        &self.handle
    }
}

impl Drop for Exported {
    fn drop(&mut self) {
        // Revoked: the handle no longer names the window, whoever has it.
        self.object.destroy();
        let _ = self.conn.flush();
    }
}

impl Object {
    fn destroy(&self) {
        match self {
            Object::V2(object) => object.destroy(),
            Object::V1(object) => object.destroy(),
        }
    }
}

/// The window's surface and its display, when both are native Wayland's.
pub(crate) fn wayland_pointers(window: RawWindowHandle, display: RawDisplayHandle) -> Option<(NonNull<c_void>, NonNull<c_void>)> {
    match (window, display) {
        (RawWindowHandle::Wayland(window), RawDisplayHandle::Wayland(display)) => Some((window.surface, display.display)),
        _ => None,
    }
}

/// winit's connection and the window's surface, taken over with an event queue of our own.
/// `surface` and `display` come from window and display handles borrowed for this call.
pub(crate) fn take_over(surface: NonNull<c_void>, display: NonNull<c_void>) -> Option<Exporter> {
    // SAFETY: `display` is the `wl_display` of a display handle borrowed by the caller for this
    // call, so it's live now: winit's, which it closes only when its event loop ends. This keeps
    // the pointer without owning it (the connection is never closed from here) and makes an event
    // queue of its own on it. The pointer must stay valid while the `Backend` or a clone of it
    // lives: the module's rule, which its caller keeps (the `Exporter` and the `Exported` live in
    // the app's state, which eframe drops before the event loop).
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    // SAFETY: `surface` is the `wl_surface` proxy of a window handle borrowed by the caller for
    // this call, so it's live while `from_ptr` reads it. `from_ptr` checks the proxy's class is
    // `wl_surface`, and since winit's surfaces are made by the same wayland-backend (one version
    // in the build), it takes the proxy's liveness flag along: once winit destroys the surface the
    // id is dead, every request naming it fails before it's sent, and the pointer isn't read again.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) };
    let surface = match id.and_then(|id| WlSurface::from_id(&conn, id)) {
        Ok(surface) => surface,
        Err(e) => {
            log::warn!("wayland export: the window's surface can't be named ({e}); file dialogs open on their own");
            return None;
        }
    };
    Some(Exporter { queue: conn.new_event_queue(), conn, state: State::default(), surface, exporter: None, asked: 0 })
}

/// Dispatches `queue` until `done` holds, reading the connection when nothing is pending: `false`
/// at `deadline`, or when the connection fails.
fn wait(queue: &mut EventQueue<State>, state: &mut State, deadline: Instant, done: impl Fn(&State) -> bool) -> bool {
    loop {
        if queue.dispatch_pending(state).is_err() {
            return false;
        }
        if done(state) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        if let Err(e) = queue.flush()
            && !would_block(&e)
        {
            return false;
        }
        // `None`: events came in meanwhile, dispatched first.
        let Some(guard) = queue.prepare_read() else { continue };
        if !readable(guard.connection_fd(), left) {
            // The guard dropped: the read is called off.
            return false;
        }
        if let Err(e) = guard.read()
            && !would_block(&e)
        {
            return false;
        }
    }
}

fn would_block(e: &WaylandError) -> bool {
    matches!(e, WaylandError::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock)
}

/// Whether `fd` has something to read (or an error to tell) before `left` has passed. A signal
/// says yes: the read then finds nothing, and the wait goes on with what's left.
fn readable(fd: BorrowedFd<'_>, left: Duration) -> bool {
    let Ok(timeout) = Timespec::try_from(left) else { return false };
    let mut fds = [PollFd::new(&fd, PollFlags::IN | PollFlags::ERR)];
    match rustix::event::poll(&mut fds, Some(&timeout)) {
        Ok(n) => n > 0,
        Err(rustix::io::Errno::INTR) => true,
        Err(_) => false,
    }
}

/// Whether the compositor's `handle` can be sent as it is: 1 to [`LONGEST_HANDLE`] printable
/// ASCII characters (a NUL would make the bus drop the connection every portal shares).
pub(crate) fn usable(handle: &str) -> bool {
    (1..=LONGEST_HANDLE).contains(&handle.len()) && handle.bytes().all(|b| b.is_ascii_graphic())
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, _: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if version >= 1 => match interface.as_str() {
                "zxdg_exporter_v2" => state.v2 = Some(name),
                "zxdg_exporter_v1" => state.v1 = Some(name),
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if state.v2 == Some(name) {
                    state.v2 = None;
                }
                if state.v1 == Some(name) {
                    state.v1 = None;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(state: &mut Self, _: &WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            state.synced = true;
        }
    }
}

impl Dispatch<ZxdgExporterV2, ()> for State {
    fn event(_: &mut Self, _: &ZxdgExporterV2, _: zxdg_exporter_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZxdgExporterV1, ()> for State {
    fn event(_: &mut Self, _: &ZxdgExporterV1, _: zxdg_exporter_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZxdgExportedV2, u64> for State {
    fn event(state: &mut Self, _: &ZxdgExportedV2, event: zxdg_exported_v2::Event, asked: &u64, _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            state.handle = Some((*asked, handle));
        }
    }
}

impl Dispatch<ZxdgExportedV1, u64> for State {
    fn event(state: &mut Self, _: &ZxdgExportedV1, event: zxdg_exported_v1::Event, asked: &u64, _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v1::Event::Handle { handle } = event {
            state.handle = Some((*asked, handle));
        }
    }
}
