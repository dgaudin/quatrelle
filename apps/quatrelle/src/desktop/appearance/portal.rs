// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The XDG settings portal (`org.freedesktop.portal.Settings`), and the one session bus connection
//! every desktop portal Quatrelle asks goes through (the settings, the file chooser, printing).
//!
//! One connection, opened before the process is closed to other programs (a process that can't
//! be debugged has a `/proc/<pid>` only root can read, where the portal looks to tell which
//! application asks): a first read over it ([`prime`]) has the portal know Quatrelle, and it
//! keeps that for the connection.

use std::collections::HashMap;

use futures_lite::StreamExt as _;
use quatrelle_ui_egui::theme::SystemStyle;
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
const CALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The session bus, opened once (`None` without one: no desktop settings to follow, and the
/// file dialogs are rfd's).
static BUS: std::sync::OnceLock<Option<zbus::Connection>> = std::sync::OnceLock::new();

/// zbus 6 has no blocking calls: each read runs in `zbus::block_on`, on the thread that
/// reads (the window's for the first, then the watcher's). The connection's own work in
/// between is run by zbus's runtime, on a thread of its own while no read is under way.
/// The style; `None` without a bus, or when the portal didn't answer in time.
pub fn read() -> Option<SystemStyle> {
    zbus::block_on(read_from(bus()?))
}

/// The session bus every portal is asked over, opened at the first call (`None` without one).
pub(crate) fn bus() -> Option<&'static zbus::Connection> {
    BUS.get_or_init(|| zbus::block_on(connect(zbus::connection::Builder::session()))).as_ref()
}

/// Open the session bus and read one setting over it (`color-scheme`), before the process is
/// closed: the portal learns which application the connection is while it can still look.
/// True when the portal answered.
#[expect(dead_code, reason = "called as Quatrelle starts, before its process is closed")]
pub(crate) fn prime() -> bool {
    bus().is_some_and(|bus| zbus::block_on(setting(bus, NS, "color-scheme")).is_ok_and(|v| v.is_some()))
}

/// Call a portal's `method` (`call`, not started until it's awaited), its request named
/// `token`, and wait for the request's `Response`: its code and results. The signal is
/// listened for before the call, at the request's path worked out ahead, so an answer can't
/// come before it's listened for. The call is given up after [`CALL_LIMIT`]; the answer, the
/// user's in the window the portal shows, is waited for as long as it takes.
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
    let reply = call.await.map_err(|e| format!("{method}: {e}"))?;
    let handle: OwnedObjectPath = reply.body().deserialize().map_err(|e| format!("{method}: {e}"))?;
    // An older portal names the request its own way.
    if handle.as_str() != expected {
        responses = listen(handle.to_string()).await?;
    }
    let response = responses.next().await.ok_or_else(|| format!("{method}: the portal went away"))?;
    response.body().deserialize::<(u32, HashMap<String, OwnedVariant>)>().map_err(|e| format!("{method}: {e}"))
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
        let font = setting(bus, GNOME_NS, "font-name").await.ok()??;
        let font = String::try_from(font).ok().map(|f| f.trim().to_string()).filter(|f| !f.is_empty())?;
        let factor = setting(bus, GNOME_NS, "text-scaling-factor").await.ok().flatten().and_then(|v| f64::try_from(&v).ok());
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
    Some(SystemStyle { dark, accent: setting(bus, NS, "accent-color").await.ok().and_then(|v| accent(&v)) })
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

/// `accent-color`: red, green and blue from 0 to 1; outside that range, none was chosen.
pub(super) fn accent(v: &Option<OwnedVariant>) -> Option<egui::Color32> {
    let (r, g, b) = v.as_ref().and_then(|v| <(f64, f64, f64)>::try_from(v.try_clone().ok()?).ok())?;
    let ch = |c: f64| (0.0..=1.0).contains(&c).then(|| (c * 255.0).round() as u8);
    Some(egui::Color32::from_rgb(ch(r)?, ch(g)?, ch(b)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(v: Variant<'_>) -> Option<OwnedVariant> {
        v.try_to_owned().ok()
    }

    #[test]
    fn the_request_path_follows_the_portals_scheme() {
        assert_eq!(request_path(":1.42", "quatrelle_print_7"), "/org/freedesktop/portal/desktop/request/1_42/quatrelle_print_7");
    }

    #[test]
    fn reads_the_portal_values() {
        assert_eq!(scheme(&owned(Variant::U32(1))), Some(true));
        assert_eq!(scheme(&owned(Variant::U32(2))), Some(false));
        assert_eq!(scheme(&owned(Variant::U32(0))), None);
        assert_eq!(scheme(&owned(Variant::from("dark"))), None);
        assert_eq!(scheme(&None), None);
        let blue = owned(Variant::from((0.208_f64, 0.518_f64, 0.894_f64)));
        assert_eq!(accent(&blue), Some(egui::Color32::from_rgb(53, 132, 228)));
        // Out of range: no accent chosen.
        assert_eq!(accent(&owned(Variant::from((-1.0_f64, 0.5_f64, 0.5_f64)))), None);
        assert_eq!(accent(&owned(Variant::U32(3))), None);
        // `Read`'s extra variant comes off.
        let wrapped = owned(Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::U32(1))))));
        assert_eq!(scheme(&wrapped.map(unwrap)), Some(true));
    }

    /// The bus started for a test, ended with it (a panic too: it would outlive the test).
    struct Daemon(std::process::Child);

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A desktop portal that takes the call and never answers (its name owned on the bus,
    /// nothing served behind it): a read gives up after the limit with nothing said, where
    /// it held Quatrelle's start for good. On a session bus of its own (`dbus-daemon`; skipped
    /// without one), so the desktop's own portal is never asked.
    #[test]
    fn a_portal_that_never_answers_is_given_up() {
        use std::io::BufRead;
        let dir = std::env::temp_dir().join(format!("quatrelle-mute-portal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The socket where its path needs no escaping in a bus address (zbus doesn't undo it).
        let plain = |p: &std::path::Path| p.to_str().is_some_and(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b)));
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| plain(p) && p.is_dir());
        // Named apart from the folder: without XDG_RUNTIME_DIR (FreeBSD) both are in /tmp, and
        // a bus can't listen on a folder's path.
        let socket = runtime.unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join(format!("quatrelle-mute-bus-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let config = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
             <busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
             <allow own=\"*\"/></policy></busconfig>\n",
            socket.display()
        );
        std::fs::write(dir.join("bus.conf"), config).unwrap();
        let started = std::process::Command::new("dbus-daemon")
            .arg(format!("--config-file={}", dir.join("bus.conf").display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn();
        let Ok(mut daemon) = started.map(Daemon) else {
            eprintln!("no dbus-daemon here: skipped");
            return;
        };
        let mut address = String::new();
        let read = daemon.0.stdout.take().map(|out| std::io::BufReader::new(out).read_line(&mut address));
        assert!(matches!(read, Some(Ok(n)) if n > 0), "dbus-daemon gave no address");
        let address = address.trim().to_string();
        // The mute portal: the name taken, no object server, so a call is never answered.
        let mute = zbus::block_on(async {
            let mute = zbus::connection::Builder::address(address.as_str()).build().await.unwrap();
            mute.request_name("org.freedesktop.portal.Desktop").await.unwrap();
            mute
        });
        let bus = zbus::block_on(connect(zbus::connection::Builder::address(address.as_str()))).expect("the bus");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let began = std::time::Instant::now();
            let style = zbus::block_on(read_from(&bus));
            let _ = tx.send((style, began.elapsed()));
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(15));
        drop(daemon);
        drop(mute);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&socket);
        let (style, took) = got.expect("the read never came back: Quatrelle's start would wait on it for good");
        assert_eq!(style, None);
        assert!(took < std::time::Duration::from_secs(5), "one call waited for, not every one: {took:?}");
    }
}
