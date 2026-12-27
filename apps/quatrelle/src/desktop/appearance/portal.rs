// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The XDG settings portal (`org.freedesktop.portal.Settings`), and the one session bus connection
//! every desktop portal Quatrelle asks goes through (the settings, the file chooser, printing).
//!
//! One connection, opened before the process is closed to other programs (a process that can't
//! be debugged has a `/proc/<pid>` only root can read, where the portal looks to tell which
//! application asks): a first read over it ([`prime`]) has the portal know Quatrelle, and it
//! keeps that for the connection. A first read that failed (no bus yet, a portal still starting)
//! is tried again when a portal is next asked for, once a minute at most ([`bus`]).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures_lite::StreamExt as _;
use quatrelle_ui_egui::theme::{Contrast, SystemStyle};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

/// The portals' bus name and object.
pub(crate) const DESKTOP: &str = "org.freedesktop.portal.Desktop";
pub(crate) const PATH: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";

const NS: &str = "org.freedesktop.appearance";
/// GNOME's own settings, which the portal of GNOME and of its relatives has too.
const GNOME_NS: &str = "org.gnome.desktop.interface";

/// How long a call to the portal is waited for. The first read is on the window's thread
/// as Quatrelle starts: a portal that took the call and never answered held the start for
/// good. Every method call on the shared connection has it, the file chooser's and the print
/// portal's too: a portal answers a call at once, the window it shows answering later in a
/// `Response` signal, which [`request`] waits for without a limit.
const CALL_LIMIT: Duration = Duration::from_secs(2);
/// How long the first read ([`prime`]) is waited for in all, each call given [`CALL_LIMIT`]:
/// the window isn't open yet, and a portal the bus starts as the session opens can take seconds.
const PRIME_LIMIT: Duration = Duration::from_secs(10);
/// A first read that failed is tried again at most this often, when a portal is asked for.
const PRIME_AGAIN: Duration = Duration::from_secs(60);

/// The session bus every portal is asked over.
static SHARED: Mutex<Shared<zbus::Connection>> = Mutex::new(Shared::new());

/// The shared connection (`None` without a session bus: no desktop settings to follow, and the
/// file dialogs are rfd's), and whether the portal answered a first read over it.
struct Shared<C> {
    bus: Option<C>,
    primed: bool,
    /// When the first read was last tried.
    tried: Option<Instant>,
}

impl<C: Clone> Shared<C> {
    const fn new() -> Self {
        Shared { bus: None, primed: false, tried: None }
    }

    /// The bus, as of `now`. Until the portal has answered, and no more than once a minute, it
    /// is first `open`ed (when there's none) and `prime`d (read over once).
    fn get(&mut self, now: Instant, open: impl FnOnce() -> Option<C>, prime: impl FnOnce(&C) -> bool) -> Option<C> {
        let due = self.tried.is_none_or(|t| now.saturating_duration_since(t) >= PRIME_AGAIN);
        if !self.primed && due {
            self.tried = Some(now);
            if self.bus.is_none() {
                self.bus = open();
            }
            self.primed = self.bus.as_ref().is_some_and(prime);
        }
        self.bus.clone()
    }
}

fn shared() -> MutexGuard<'static, Shared<zbus::Connection>> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open_session() -> Option<zbus::Connection> {
    zbus::block_on(connect(zbus::connection::Builder::session()))
}

/// zbus 6 has no blocking calls: each read runs in `zbus::block_on`, on the thread that
/// reads (the window's for the first, then the watcher's). The connection's own work in
/// between is run by zbus's runtime, on a thread of its own while no read is under way.
/// The style; `None` without a bus, or when the portal didn't answer in time.
pub fn read() -> Option<SystemStyle> {
    zbus::block_on(read_from(&bus()?))
}

/// The session bus every portal is asked over (`None` without one). When the first read failed,
/// it is tried again first, given [`CALL_LIMIT`], once a minute at most: called off the window's
/// thread (the file dialogs', the printing's and the watcher's), but at the start.
pub(crate) fn bus() -> Option<zbus::Connection> {
    shared().get(Instant::now(), open_session, |bus| zbus::block_on(prime_over(bus, CALL_LIMIT)))
}

/// Open the session bus and read one setting over it (`color-scheme`), before the process is
/// closed: the portal learns which application the connection is while it can still look.
/// Waited for [`PRIME_LIMIT`]. True when the portal answered.
pub(crate) fn prime() -> bool {
    let mut shared = shared();
    shared.get(Instant::now(), open_session, |bus| zbus::block_on(prime_over(bus, PRIME_LIMIT)));
    shared.primed
}

/// Read `color-scheme` over `bus` until the portal answers, asked again each time a call is
/// given up, for `limit` in all: whether it answered with a value. A portal started by the bus
/// is still starting; asked again, it answers once it's there.
async fn prime_over(bus: &zbus::Connection, limit: Duration) -> bool {
    let began = Instant::now();
    loop {
        match setting(bus, NS, "color-scheme").await {
            Ok(value) => return value.is_some(),
            Err(_) if began.elapsed().saturating_add(CALL_LIMIT) <= limit => {}
            Err(e) => {
                log::debug!("the desktop's portal didn't answer: {e}");
                return false;
            }
        }
    }
}

/// Call a portal's `method` (`call`, not started until it's awaited), its request named
/// `token`, and wait for the request's `Response`: its code and results. The signal is
/// listened for before the call, at the request's path worked out ahead, so an answer can't
/// come before it's listened for. The call is given up after [`CALL_LIMIT`], its request then
/// closed (the portal may still take it, and show its window beside the fallback's); the
/// answer, the user's in the window the portal shows, is waited for as long as it takes.
pub(crate) async fn request(
    bus: &zbus::Connection,
    method: &str,
    token: &str,
    call: impl Future<Output = zbus::Result<zbus::Message>>,
) -> Result<(u32, HashMap<String, OwnedVariant>), String> {
    let unique = bus.unique_name().map(|n| n.to_string()).ok_or("no name on the session bus")?;
    // The portal started if it's only started when asked for: its Response is listened for
    // from its owner, which must be there first.
    let _ = bus.call_method(Some(DESKTOP), PATH, Some("org.freedesktop.DBus.Peer"), "Ping", &()).await;
    let listen = async |path: String| -> Result<zbus::proxy::SignalStream<'static>, String> {
        let proxy = zbus::Proxy::new(bus, DESKTOP, path, REQUEST).await.map_err(|e| e.to_string())?;
        proxy.receive_signal("Response").await.map_err(|e| e.to_string())
    };
    let expected = request_path(&unique, token);
    let mut responses = listen(expected.clone()).await?;
    let reply = match call.await {
        Ok(reply) => reply,
        Err(e) => {
            if timed_out(&e) {
                close(bus, &expected).await;
            }
            return Err(format!("{method}: {e}"));
        }
    };
    let handle: OwnedObjectPath = reply.body().deserialize().map_err(|e| format!("{method}: {e}"))?;
    // An older portal names the request its own way.
    if handle.as_str() != expected {
        responses = listen(handle.to_string()).await?;
    }
    let response = responses.next().await.ok_or_else(|| format!("{method}: the portal went away"))?;
    response.body().deserialize::<(u32, HashMap<String, OwnedVariant>)>().map_err(|e| format!("{method}: {e}"))
}

/// Close the request at `path` (`Request.Close`), its answer not waited for.
async fn close(bus: &zbus::Connection, path: &str) {
    let closed = match zbus::Proxy::new(bus, DESKTOP, path.to_string(), REQUEST).await {
        Ok(proxy) => proxy.call_noreply("Close", &()).await,
        Err(e) => Err(e),
    };
    if let Err(e) = closed {
        log::debug!("closing the portal's request: {e}");
    }
}

/// The path of the request a call with `handle_token` makes (the portal's documented
/// scheme): the caller's unique bus name without its colon, dots made underscores.
fn request_path(unique: &str, token: &str) -> String {
    let sender = unique.trim_start_matches(':').replace('.', "_");
    format!("{PATH}/request/{sender}/{token}")
}

/// GNOME's interface font and text scaling factor, where the portal has them: `None` where
/// it hasn't their font (or didn't answer).
pub fn gnome_text() -> Option<super::GnomeSaid> {
    let bus = bus()?;
    zbus::block_on(async {
        let font = setting(&bus, GNOME_NS, "font-name").await.ok()??;
        let font = String::try_from(font).ok().map(|f| f.trim().to_string()).filter(|f| !f.is_empty())?;
        let factor = setting(&bus, GNOME_NS, "text-scaling-factor").await.ok().flatten().and_then(|v| f64::try_from(&v).ok());
        Some((Some(font), factor))
    })
}

/// The bus `builder` opens, each call on it given up after [`CALL_LIMIT`].
pub(super) async fn connect(builder: zbus::connection::Builder<'_>) -> Option<zbus::Connection> {
    builder.method_timeout(CALL_LIMIT).build().await.ok()
}

/// The style `bus`'s portal says. One that doesn't answer in time isn't asked the rest:
/// a read costs [`CALL_LIMIT`] once at most, and gives `None`.
pub(super) async fn read_from(bus: &zbus::Connection) -> Option<SystemStyle> {
    let dark = match setting(bus, NS, "color-scheme").await {
        Ok(v) => scheme(&v),
        Err(e) => {
            log::debug!("colour scheme: the desktop's portal didn't answer: {e}");
            return None;
        }
    };
    let accent = setting(bus, NS, "accent-color").await.ok().and_then(|v| accent(&v));
    Some(SystemStyle { dark, accent, contrast: setting(bus, NS, "contrast").await.ok().and_then(|v| contrast(&v)) })
}

/// One setting: `ReadOne` (portal version 2), else the older `Read`, which wraps the value
/// in one more variant. An error only when the portal didn't answer in time.
async fn setting(bus: &zbus::Connection, ns: &str, key: &str) -> zbus::Result<Option<OwnedVariant>> {
    let call = async |method: &str| -> zbus::Result<Option<OwnedVariant>> {
        let reply = bus.call_method(Some(DESKTOP), PATH, Some("org.freedesktop.portal.Settings"), method, &(ns, key)).await;
        match reply {
            Ok(m) => Ok(m.body().deserialize::<OwnedVariant>().ok()),
            Err(e) if timed_out(&e) => Err(e),
            Err(_) => Ok(None),
        }
    };
    let value = match call("ReadOne").await? {
        Some(v) => Some(v),
        None => call("Read").await?,
    };
    Ok(value.map(unwrap))
}

/// Whether a call was given up for want of an answer.
fn timed_out(e: &zbus::Error) -> bool {
    matches!(e, zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut)
}

/// The value inside any variants around it (at most a few: the reply is the desktop's).
fn unwrap(v: OwnedVariant) -> OwnedVariant {
    let mut v = v;
    for _ in 0..4 {
        let inner = match &*v {
            Variant::Variant(inner) => inner.try_to_owned().ok(),
            _ => None,
        };
        match inner {
            Some(i) => v = i,
            None => break,
        }
    }
    v
}

/// `color-scheme`: 1 prefers dark, 2 prefers light, 0 says nothing.
pub(super) fn scheme(v: &Option<OwnedVariant>) -> Option<bool> {
    match v.as_ref().and_then(|v| u32::try_from(v).ok()) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    }
}

/// `contrast`: 1 asks for more of it, 0 says nothing. The portal gives no colours for it.
pub(super) fn contrast(v: &Option<OwnedVariant>) -> Option<Contrast> {
    (v.as_ref().and_then(|v| u32::try_from(v).ok()) == Some(1)).then(Contrast::default)
}

/// `accent-color`: red, green and blue from 0 to 1; outside that range, none was chosen.
pub(super) fn accent(v: &Option<OwnedVariant>) -> Option<egui::Color32> {
    let (r, g, b) = v.as_ref().and_then(|v| <(f64, f64, f64)>::try_from(v.try_clone().ok()?).ok())?;
    let ch = |c: f64| (0.0..=1.0).contains(&c).then(|| (c * 255.0).round() as u8);
    Some(egui::Color32::from_rgb(ch(r)?, ch(g)?, ch(b)?))
}

#[cfg(test)]
mod tests;
