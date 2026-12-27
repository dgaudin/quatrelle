// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings portal's values, and the shared connection against portals of the tests' own, on
//! a session bus of their own (`dbus-daemon`; skipped without one): the desktop's portal and
//! session bus are never asked.

use std::io::BufRead;
use std::sync::mpsc;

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
    assert_eq!(contrast(&owned(Variant::U32(1))), Some(Contrast::default()));
    for none in [owned(Variant::U32(0)), owned(Variant::U32(2)), owned(Variant::from("high")), None] {
        assert_eq!(contrast(&none), None);
    }
    let blue = owned(Variant::from((0.208_f64, 0.518_f64, 0.894_f64)));
    assert_eq!(accent(&blue), Some(egui::Color32::from_rgb(53, 132, 228)));
    // Out of range: no accent chosen.
    assert_eq!(accent(&owned(Variant::from((-1.0_f64, 0.5_f64, 0.5_f64)))), None);
    assert_eq!(accent(&owned(Variant::U32(3))), None);
    // `Read`'s extra variant comes off.
    let wrapped = owned(Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::U32(1))))));
    assert_eq!(scheme(&wrapped.map(unwrap)), Some(true));
}

/// A session bus started for a test, ended with it (a panic too: it would outlive the test).
struct Bus {
    daemon: std::process::Child,
    address: String,
    dir: std::path::PathBuf,
    socket: std::path::PathBuf,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// A session bus of the test's own, `name` telling it apart: `None` without `dbus-daemon`.
fn private_bus(name: &str) -> Option<Bus> {
    let dir = std::env::temp_dir().join(format!("quatrelle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The socket where its path needs no escaping in a bus address (zbus doesn't undo it).
    let plain = |p: &std::path::Path| p.to_str().is_some_and(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b)));
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| plain(p) && p.is_dir());
    // Named apart from the folder: without XDG_RUNTIME_DIR (FreeBSD) both are in /tmp, and a
    // bus can't listen on a folder's path.
    let socket = runtime.unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join(format!("quatrelle-{name}-bus-{}", std::process::id()));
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
    let Ok(daemon) = started else {
        eprintln!("no dbus-daemon here: skipped");
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    };
    let mut bus = Bus { daemon, address: String::new(), dir, socket };
    let mut address = String::new();
    let read = bus.daemon.stdout.take().map(|out| std::io::BufReader::new(out).read_line(&mut address));
    assert!(matches!(read, Some(Ok(n)) if n > 0), "dbus-daemon gave no address");
    bus.address = address.trim().to_string();
    Some(bus)
}

/// The connection Quatrelle would have, on `bus`.
fn quatrelle_on(bus: &Bus) -> zbus::Connection {
    zbus::block_on(connect(zbus::connection::Builder::address(bus.address.as_str()))).expect("the bus")
}

/// How the test's portal answers.
#[derive(Clone, Copy)]
struct Portal {
    /// `ReadOne` is answered this long after the first one came (the portal starting meanwhile),
    /// counted from the call's arrival, so a slow machine can't make the wait shorter than meant.
    reads_after: Duration,
    /// `OpenFile` is never answered; `SaveFile` is refused at once.
    open_file_answered: bool,
}

/// A portal of the test's own on `bus`: each call it gets goes to `seen` (its method and path).
/// Ping and `Request.Close` are answered at once, `ReadOne` once [`Portal::reads_after`] has
/// passed since the first one, `SaveFile` refused, and `OpenFile` never answered.
fn portal_on(bus: &Bus, how: Portal, seen: mpsc::Sender<(String, String)>) -> zbus::Connection {
    let portal = zbus::block_on(async {
        let portal = zbus::connection::Builder::address(bus.address.as_str()).build().await.unwrap();
        portal.request_name(DESKTOP).await.unwrap();
        portal
    });
    let serving = portal.clone();
    std::thread::spawn(move || {
        zbus::block_on(async move {
            let mut calls = zbus::MessageStream::from(&serving);
            let mut first_read = None;
            while let Some(Ok(call)) = calls.next().await {
                let header = call.header();
                if header.message_type() != zbus::message::Type::MethodCall {
                    continue;
                }
                let method = header.member().map(|m| m.to_string()).unwrap_or_default();
                let path = header.path().map(|p| p.to_string()).unwrap_or_default();
                let _ = seen.send((method.clone(), path));
                let _ = match method.as_str() {
                    "Ping" | "Close" => serving.reply(&header, &()).await,
                    "ReadOne" => {
                        let first: Instant = *first_read.get_or_insert_with(Instant::now);
                        std::thread::sleep((first + how.reads_after).saturating_duration_since(Instant::now()));
                        serving.reply(&header, &Variant::U32(1)).await
                    }
                    "SaveFile" => serving.reply_error(&header, "org.freedesktop.DBus.Error.AccessDenied", &"refused").await,
                    _ if how.open_file_answered => serving.reply_error(&header, "org.freedesktop.DBus.Error.Failed", &"no").await,
                    _ => Ok(()),
                };
            }
        });
    });
    portal
}

/// A desktop portal that takes the call and never answers (its name owned on the bus, nothing
/// served behind it): a read gives up after the limit with nothing said, where it held
/// Quatrelle's start for good.
#[test]
fn a_portal_that_never_answers_is_given_up() {
    let Some(bus) = private_bus("mute-portal") else { return };
    // The mute portal: the name taken, no object server, so a call is never answered.
    let mute = zbus::block_on(async {
        let mute = zbus::connection::Builder::address(bus.address.as_str()).build().await.unwrap();
        mute.request_name(DESKTOP).await.unwrap();
        mute
    });
    let quatrelle = quatrelle_on(&bus);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let began = Instant::now();
        let style = zbus::block_on(read_from(&quatrelle));
        let _ = tx.send((style, began.elapsed()));
    });
    let got = rx.recv_timeout(Duration::from_secs(15));
    drop(mute);
    let (style, took) = got.expect("the read never came back: Quatrelle's start would wait on it for good");
    assert_eq!(style, None);
    assert!(took < Duration::from_secs(5), "one call waited for, not every one: {took:?}");
}

/// A portal the bus is still starting as Quatrelle starts, slower than a call's limit, is waited
/// for, asked again, up to the first read's own limit; one that never answers is given up then.
#[test]
fn the_first_read_waits_for_a_portal_still_starting() {
    let Some(bus) = private_bus("slow-portal") else { return };
    let (seen, calls) = mpsc::channel();
    let how = Portal { reads_after: CALL_LIMIT + Duration::from_secs(1), open_file_answered: true };
    let _portal = portal_on(&bus, how, seen);
    let quatrelle = quatrelle_on(&bus);
    let began = Instant::now();
    assert!(zbus::block_on(prime_over(&quatrelle, PRIME_LIMIT)), "answered within the first read's limit");
    assert!(began.elapsed() < PRIME_LIMIT);
    assert!(calls.try_iter().filter(|(m, _)| m == "ReadOne").count() >= 2, "asked again once a call was given up");

    let Some(bus) = private_bus("mute-prime") else { return };
    let _mute = zbus::block_on(async {
        let mute = zbus::connection::Builder::address(bus.address.as_str()).build().await.unwrap();
        mute.request_name(DESKTOP).await.unwrap();
        mute
    });
    let quatrelle = quatrelle_on(&bus);
    // Room for two calls, not three.
    let limit = CALL_LIMIT * 5 / 2;
    let began = Instant::now();
    assert!(!zbus::block_on(prime_over(&quatrelle, limit)));
    let took = began.elapsed();
    assert!(took >= CALL_LIMIT * 2 && took <= limit, "asked twice, then given up within its limit: {took:?}");
}

/// A first read that failed (no bus, or no answer) is tried again when a portal is next asked
/// for, a minute after the last try at the earliest, and never again once it's answered.
#[test]
fn a_failed_first_read_is_tried_again_once_a_minute_at_most() {
    let start = Instant::now();
    let at = |s: u64| start + Duration::from_secs(s);
    let (opened, primed) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
    let open = |bus: Option<u32>| {
        opened.set(opened.get() + 1);
        move || bus
    };
    let prime = |answers: bool| {
        primed.set(primed.get() + 1);
        move |_: &u32| answers
    };
    let mut shared = Shared::<u32>::new();
    // No bus yet as Quatrelle starts.
    assert_eq!(shared.get(at(0), open(None), prime(false)), None);
    assert!(!shared.primed);
    // Asked for within the minute: nothing tried.
    let (o, p) = (opened.get(), primed.get());
    assert_eq!(shared.get(at(59), || panic!("opened within the minute"), |_: &u32| panic!("primed within the minute")), None);
    assert_eq!((opened.get(), primed.get()), (o, p));
    // A minute on: opened, and read over; the portal doesn't answer.
    assert_eq!(shared.get(at(60), open(Some(7)), prime(false)), Some(7));
    assert!(!shared.primed);
    // The bus is given meanwhile, unprimed; a minute on, read over again (not opened again).
    assert_eq!(shared.get(at(90), || panic!("opened within the minute"), |_: &u32| panic!("primed within the minute")), Some(7));
    assert_eq!(shared.get(at(120), || panic!("opened again"), prime(true)), Some(7));
    assert!(shared.primed);
    // Answered: never tried again.
    assert_eq!(shared.get(at(600), || panic!("opened again"), |_: &u32| panic!("primed again")), Some(7));
}

/// A call to a portal given up for want of an answer closes its request, at the path its token
/// gives, so the portal shows no window of it beside the fallback's; a call refused doesn't.
#[test]
fn a_call_given_up_closes_its_request() {
    let Some(bus) = private_bus("open-file") else { return };
    let (seen, calls) = mpsc::channel();
    let how = Portal { reads_after: Duration::ZERO, open_file_answered: false };
    let _portal = portal_on(&bus, how, seen);
    let quatrelle = quatrelle_on(&bus);
    let unique = quatrelle.unique_name().map(|n| n.to_string()).expect("a name on the bus");
    let ask = |method: &'static str, token: &str| {
        let options: HashMap<&str, Variant<'_>> = HashMap::from([("handle_token", Variant::from(token))]);
        let body = ("", "Open", options);
        let call = quatrelle.call_method(Some(DESKTOP), PATH, Some("org.freedesktop.portal.FileChooser"), method, &body);
        zbus::block_on(request(&quatrelle, method, token, call))
    };
    let closed = |token: &str| {
        let path = request_path(&unique, token);
        let until = Instant::now() + Duration::from_secs(3);
        std::iter::from_fn(|| calls.recv_timeout(until.saturating_duration_since(Instant::now())).ok()).any(|(m, p)| m == "Close" && p == path)
    };
    assert!(ask("SaveFile", "quatrelle_refused").is_err());
    assert!(!closed("quatrelle_refused"), "a call refused leaves nothing to close");
    assert!(ask("OpenFile", "quatrelle_given_up").is_err());
    assert!(closed("quatrelle_given_up"), "the request given up is closed");
}
