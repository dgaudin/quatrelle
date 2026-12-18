// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window exported under native Wayland, against a fake compositor: a thread speaking the
//! Wayland wire protocol on one end of a socket pair, libwayland's own client on the other, as
//! winit's connection is. The session's compositor is never reached.

use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
    WindowHandle, XlibDisplayHandle, XlibWindowHandle,
};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::{self, WlCompositor};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};

use crate::wayland_export::{Exported, Exporter, LIMIT, export, take_over, usable, wayland_pointers};

/// No window at all, as in a test or on the CI.
struct NoWindow;

impl HasWindowHandle for NoWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

impl HasDisplayHandle for NoWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

/// Without a native Wayland window and display, nothing is exported, and no pointer is touched.
#[test]
fn no_wayland_window_exports_nothing() {
    assert!(Exporter::of(&NoWindow, &NoWindow).is_none());
    assert!(export(&NoWindow, &NoWindow).is_none());
    let surface = RawWindowHandle::Wayland(WaylandWindowHandle::new(NonNull::dangling()));
    let display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(NonNull::dangling()));
    let x11_window = RawWindowHandle::Xlib(XlibWindowHandle::new(0x4a0_0003));
    let x11_display = RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0));
    assert!(wayland_pointers(x11_window, x11_display).is_none(), "X11");
    assert!(wayland_pointers(surface, x11_display).is_none(), "a Wayland window on an X11 display");
    assert!(wayland_pointers(x11_window, display).is_none(), "XWayland");
    assert_eq!(wayland_pointers(surface, display), Some((NonNull::dangling(), NonNull::dangling())));
}

/// Only a handle that can be sent as it is: printable ASCII, 1 to 256 characters.
#[test]
fn only_a_printable_handle_is_sent() {
    assert!(usable("4c0ffee0-1f2e-4d3c-9b8a-7f6e5d4c3b2a"));
    for wrong in ["", "a b", "a\0b", "a\nb", "é", &"x".repeat(257)] {
        assert!(!usable(wrong), "{wrong:?}");
    }
    assert!(usable(&"x".repeat(256)));
}

/// An export can go with a dialog's answer to come, which is `Send`.
#[test]
fn an_export_is_send() {
    fn send<T: Send>() {}
    send::<Exported>();
}

/// What the fake compositor saw.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Bound(String),
    Exported(u32),
    Revoked(u32),
}

/// A compositor that lists `wl_compositor`, then (when `foreign`) both exporters, v1 first, and
/// answers each export with the next of `answers` (`None`: never).
struct Fake {
    stream: UnixStream,
    foreign: bool,
    answers: std::vec::IntoIter<Option<&'static str>>,
    objects: HashMap<u32, String>,
    seen: mpsc::Sender<Seen>,
}

impl Fake {
    /// Until the client hangs up.
    fn run(mut self) {
        self.objects.insert(1, "wl_display".into());
        let mut header = [0u8; 8];
        while self.stream.read_exact(&mut header).is_ok() {
            let id = u32::from_ne_bytes(header[..4].try_into().unwrap());
            let word = u32::from_ne_bytes(header[4..].try_into().unwrap());
            let (size, opcode) = ((word >> 16) as usize, word & 0xffff);
            let mut body = vec![0u8; size - 8];
            self.stream.read_exact(&mut body).unwrap();
            self.request(id, opcode, &mut Args(&body));
        }
    }

    fn request(&mut self, id: u32, opcode: u32, args: &mut Args<'_>) {
        let interface = self.objects.get(&id).cloned().unwrap_or_default();
        match (interface.as_str(), opcode) {
            ("wl_display", 0) => {
                let callback = args.uint();
                self.event(callback, 0, &[Arg::Uint(7)]);
                self.event(1, 1, &[Arg::Uint(callback)]);
            }
            ("wl_display", 1) => {
                let registry = args.uint();
                self.objects.insert(registry, "wl_registry".into());
                self.event(registry, 0, &[Arg::Uint(1), Arg::Str("wl_compositor"), Arg::Uint(4)]);
                if self.foreign {
                    self.event(registry, 0, &[Arg::Uint(2), Arg::Str("zxdg_exporter_v1"), Arg::Uint(1)]);
                    self.event(registry, 0, &[Arg::Uint(3), Arg::Str("zxdg_exporter_v2"), Arg::Uint(1)]);
                }
            }
            ("wl_registry", 0) => {
                let (_name, interface, _version, new) = (args.uint(), args.string(), args.uint(), args.uint());
                self.objects.insert(new, interface.clone());
                self.seen.send(Seen::Bound(interface)).unwrap();
            }
            ("wl_compositor", 0) => {
                self.objects.insert(args.uint(), "wl_surface".into());
            }
            ("zxdg_exporter_v2", 1) | ("zxdg_exporter_v1", 1) => {
                let exported = args.uint();
                self.objects.insert(exported, interface.replace("exporter", "exported"));
                self.seen.send(Seen::Exported(exported)).unwrap();
                if let Some(Some(handle)) = self.answers.next() {
                    self.event(exported, 0, &[Arg::Str(handle)]);
                }
            }
            ("zxdg_exported_v2", 0) | ("zxdg_exported_v1", 0) => {
                self.objects.remove(&id);
                self.seen.send(Seen::Revoked(id)).unwrap();
                self.event(1, 1, &[Arg::Uint(id)]);
            }
            _ => {}
        }
    }

    fn event(&mut self, id: u32, opcode: u32, args: &[Arg<'_>]) {
        let mut body = Vec::new();
        for arg in args {
            match arg {
                Arg::Uint(n) => body.extend_from_slice(&n.to_ne_bytes()),
                Arg::Str(s) => {
                    let len = u32::try_from(s.len() + 1).unwrap();
                    body.extend_from_slice(&len.to_ne_bytes());
                    body.extend_from_slice(s.as_bytes());
                    body.push(0);
                    body.resize(body.len().next_multiple_of(4), 0);
                }
            }
        }
        let size = u32::try_from(body.len() + 8).unwrap();
        let mut message = id.to_ne_bytes().to_vec();
        message.extend_from_slice(&((size << 16) | opcode).to_ne_bytes());
        message.extend_from_slice(&body);
        // The client may have hung up meanwhile.
        let _ = self.stream.write_all(&message);
    }
}

enum Arg<'a> {
    Uint(u32),
    Str(&'a str),
}

/// A request's arguments, read in order.
struct Args<'a>(&'a [u8]);

impl Args<'_> {
    fn uint(&mut self) -> u32 {
        let (n, rest) = self.0.split_at(4);
        self.0 = rest;
        u32::from_ne_bytes(n.try_into().unwrap())
    }

    fn string(&mut self) -> String {
        let len = self.uint() as usize;
        let (s, rest) = self.0.split_at(len.next_multiple_of(4));
        self.0 = rest;
        String::from_utf8(s[..len - 1].to_vec()).unwrap()
    }
}

/// The test's own client objects (the window's, as winit's are).
struct Client;

impl Dispatch<WlRegistry, GlobalListContents> for Client {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlCompositor, ()> for Client {
    fn event(_: &mut Self, _: &WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSurface, ()> for Client {
    fn event(_: &mut Self, _: &WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

/// A window on the fake compositor, and the exporter that took it over.
struct OnFake {
    conn: Connection,
    surface: WlSurface,
    exporter: Exporter,
    saw: mpsc::Receiver<Seen>,
    compositor: std::thread::JoinHandle<()>,
}

/// A window on the fake compositor, made as winit makes its own, and the exporter taking it over
/// by its raw pointers; `None` where libwayland's client can't be loaded.
fn window_on_fake(foreign: bool, answers: Vec<Option<&'static str>>) -> Option<OnFake> {
    let (client, server) = UnixStream::pair().unwrap();
    let (seen, saw) = mpsc::channel();
    let fake = Fake { stream: server, foreign, answers: answers.into_iter(), objects: HashMap::new(), seen };
    let compositor = std::thread::spawn(move || fake.run());
    let conn = match Connection::from_socket(client) {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("libwayland-client can't be loaded here ({e}): the fake compositor isn't tried");
            return None;
        }
    };
    let (globals, mut queue) = registry_queue_init::<Client>(&conn).unwrap();
    let qh = queue.handle();
    let compositor_global: WlCompositor = globals.bind(&qh, 1..=4, ()).unwrap();
    let surface = compositor_global.create_surface(&qh, ());
    queue.roundtrip(&mut Client).unwrap();
    assert_eq!(saw.recv_timeout(Duration::from_secs(5)).unwrap(), Seen::Bound("wl_compositor".into()));
    let display = NonNull::new(conn.backend().display_ptr().cast::<c_void>()).unwrap();
    let surface_ptr = NonNull::new(surface.id().as_ptr().cast::<c_void>()).unwrap();
    let exporter = take_over(surface_ptr, display).expect("the window is taken over");
    Some(OnFake { conn, surface, exporter, saw, compositor })
}

/// The window is exported by v2 rather than v1, its handle kept until the export is dropped,
/// which revokes it; a compositor that doesn't answer is given up after [`LIMIT`], one whose
/// handle can't be sent at once, and the export is revoked each time; the next works again.
#[test]
fn the_export_lives_until_dropped_and_a_silent_compositor_is_given_up() {
    let answers = vec![Some("4c0ffee0-aaaa"), None, Some("not sendable"), Some("4c0ffee0-bbbb")];
    let Some(OnFake { conn, surface, mut exporter, saw, compositor }) = window_on_fake(true, answers) else { return };
    let next = || saw.recv_timeout(Duration::from_secs(5)).unwrap();

    let first = exporter.export().expect("the compositor answers");
    assert_eq!(first.handle(), "4c0ffee0-aaaa");
    assert_eq!(next(), Seen::Bound("zxdg_exporter_v2".into()), "v2 rather than v1");
    let Seen::Exported(first_id) = next() else { panic!("no export") };
    assert!(saw.try_recv().is_err(), "nothing revoked while the export is kept");
    drop(first);
    assert_eq!(next(), Seen::Revoked(first_id), "dropping the export revokes it");

    let asked = Instant::now();
    assert!(exporter.export().is_none(), "a compositor that doesn't answer");
    let waited = asked.elapsed();
    assert!(waited >= LIMIT.mul_f32(0.9) && waited < LIMIT * 3, "given up after {waited:?}");
    let Seen::Exported(silent) = next() else { panic!("no export") };
    assert_eq!(next(), Seen::Revoked(silent), "an export given up is revoked");

    assert!(exporter.export().is_none(), "a handle that can't be sent");
    let Seen::Exported(unsendable) = next() else { panic!("no export") };
    assert_eq!(next(), Seen::Revoked(unsendable));

    let again = exporter.export().expect("the next export works");
    assert_eq!(again.handle(), "4c0ffee0-bbbb");
    let Seen::Exported(again_id) = next() else { panic!("no export") };
    drop(again);
    assert_eq!(next(), Seen::Revoked(again_id));

    // The exporter goes before the connection it took over (the module's rule).
    drop(exporter);
    drop(surface);
    drop(conn);
    compositor.join().unwrap();
}

/// A compositor without xdg-foreign: nothing exported, at once, and it isn't asked again.
#[test]
fn without_xdg_foreign_nothing_is_exported() {
    let Some(OnFake { conn, surface, mut exporter, saw, compositor }) = window_on_fake(false, Vec::new()) else { return };
    let asked = Instant::now();
    assert!(exporter.export().is_none());
    assert!(exporter.export().is_none());
    assert!(asked.elapsed() < LIMIT, "no wait for what isn't offered");
    drop(exporter);
    drop(surface);
    drop(conn);
    compositor.join().unwrap();
    assert!(saw.try_iter().next().is_none(), "nothing bound, nothing exported");
}
