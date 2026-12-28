// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A program Quatrelle hands a file or a link to comes to the front with it, on Linux and the BSDs.
//!
//! The desktop decides which window comes forward, and one that isn't told whose doing it is stays
//! where it is: a PDF opened in a browser already running was a tab in a window behind Quatrelle's,
//! and nothing seemed to happen. The click is made known as freedesktop.org's startup notification
//! has it (<https://specifications.freedesktop.org/startup-notification-spec/>): an id with the
//! time of the click in it, said to the X server's root window, and given to the program, which
//! gives it back to the desktop with its window (`DESKTOP_STARTUP_ID`, and `XDG_ACTIVATION_TOKEN`
//! for a Wayland one). Seen with Chrome under GNOME's compositor.
//!
//! Nothing of the file or the link is in what is said. Without an X server, or one that doesn't
//! answer at once, the program is started as before.

use std::ffi::OsStr;
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Window, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// How long the X server is waited for in all.
const ASKED_WITHIN: Duration = Duration::from_millis(300);
/// How long the X server is given to say the time.
const TIME_WITHIN: Duration = Duration::from_millis(200);
/// When the start is said to be over: a desktop shows that a program is starting until then, and
/// not every program says itself that it has.
const OVER_AFTER: Duration = Duration::from_secs(8);
/// How long the program that opens files is given to say it can't.
const FAILS_WITHIN: Duration = Duration::from_millis(250);

/// `cmd` may bring its window forward. The X server is asked from a thread of its own, and waited for
/// a moment only: one that hangs holds nothing else up.
pub(crate) fn allow(cmd: &mut Command) {
    if let Some(id) = asked(None, ASKED_WITHIN) {
        cmd.env("DESKTOP_STARTUP_ID", &id).env("XDG_ACTIVATION_TOKEN", &id);
    }
}

/// The id of a start the desktop was told of, `within` that long; its end is told it later.
fn asked(display: Option<String>, within: Duration) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let asking = std::thread::Builder::new().name("start-said".into()).spawn(move || match Start::said(display.as_deref()) {
        Ok(start) => {
            let _ = tx.send(start.id.clone());
            std::thread::sleep(OVER_AFTER);
            start.over();
        }
        Err(e) => log::info!("a program is started without the right to come forward: {e}"),
    });
    asking.ok().and_then(|_| rx.recv_timeout(within).ok())
}

/// Open a file, a folder or an address in the program the system has for it: `open::that_detached`,
/// with the right to come forward.
pub(crate) fn open_default(target: &OsStr) -> Result<(), String> {
    first_that_can(open::commands(target), allow)
}

/// The first of these programs that starts and doesn't fail at once, each `ready` first.
fn first_that_can(programs: Vec<Command>, ready: impl Fn(&mut Command)) -> Result<(), String> {
    let mut said = "no program to open it with".to_string();
    for mut cmd in programs {
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // A group of its own: Ctrl-C on the terminal Quatrelle was started from leaves it be.
        cmd.process_group(0);
        ready(&mut cmd);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    said = e.to_string();
                }
                continue;
            }
        };
        let until = Instant::now() + FAILS_WITHIN;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    said = status.to_string();
                    break;
                }
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
                // At work: it's handed over. Reaped once it ends, not left a zombie.
                _ => {
                    let _ = std::thread::Builder::new().name("opener-reaper".into()).spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
            }
        }
    }
    Err(said)
}

/// A program's start, as the desktop was told of it.
struct Start {
    conn: RustConnection,
    root: Window,
    own: Window,
    id: String,
}

impl Start {
    fn said(display: Option<&str>) -> Result<Start, String> {
        fn err(e: impl std::fmt::Display) -> String {
            e.to_string()
        }
        let (conn, screen) = x11rb::connect(display).map_err(err)?;
        let root = conn.setup().roots.get(screen).ok_or("no screen")?.root;
        let own = conn.generate_id().map_err(err)?;
        let aux = CreateWindowAux::new().override_redirect(1).event_mask(EventMask::PROPERTY_CHANGE);
        conn.create_window(0, own, root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, x11rb::COPY_FROM_PARENT, &aux).map_err(err)?;
        // The server's time, now: on the notice of a property changed.
        conn.change_property8(PropMode::APPEND, own, AtomEnum::WM_NAME, AtomEnum::STRING, b"").map_err(err)?;
        conn.flush().map_err(err)?;
        let until = Instant::now() + TIME_WITHIN;
        let time = loop {
            match conn.poll_for_event().map_err(err)? {
                Some(Event::PropertyNotify(e)) if e.window == own => break e.time,
                Some(_) => {}
                None if Instant::now() >= until => return Err("the X server didn't say the time".into()),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        let id = format!("quatrelle-{}-{time}_TIME{time}", std::process::id());
        let start = Start { conn, root, own, id };
        start.say(&format!("new: ID=\"{}\" NAME=\"Quatrelle\" SCREEN={screen} TIMESTAMP={time}", start.id)).map_err(err)?;
        Ok(start)
    }

    fn over(&self) {
        let _ = self.say(&format!("remove: ID=\"{}\"", self.id));
    }

    /// A message to the root window, twenty bytes an event, a NUL at its end.
    fn say(&self, text: &str) -> Result<(), x11rb::errors::ReplyError> {
        let atom = |name: &[u8]| -> Result<Atom, x11rb::errors::ReplyError> { Ok(self.conn.intern_atom(false, name)?.reply()?.atom) };
        let (mut kind, more) = (atom(b"_NET_STARTUP_INFO_BEGIN")?, atom(b"_NET_STARTUP_INFO")?);
        for part in parts(text) {
            self.conn.send_event(false, self.root, EventMask::PROPERTY_CHANGE, ClientMessageEvent::new(8, self.own, kind, part))?;
            kind = more;
        }
        self.conn.sync()
    }
}

/// `text` and the NUL that ends it, twenty bytes at a time.
fn parts(text: &str) -> Vec<[u8; 20]> {
    let bytes: Vec<u8> = text.bytes().chain(std::iter::once(0)).collect();
    let part = |some: &[u8]| std::array::from_fn(|i| some.get(i).copied().unwrap_or(0));
    bytes.chunks(20).map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_message_goes_twenty_bytes_at_a_time_and_ends_with_a_nul() {
        for n in [0, 1, 19, 20, 21, 40, 95] {
            let text = "x".repeat(n);
            let parts = parts(&text);
            assert_eq!(parts.len(), n / 20 + 1, "{n}: room for the NUL");
            let all: Vec<u8> = parts.concat();
            assert_eq!(all.iter().position(|b| *b == 0), Some(n));
            assert!(all.starts_with(text.as_bytes()));
        }
    }

    /// What isn't there is said, and nothing is started for it.
    #[test]
    fn no_server_is_an_error() {
        assert!(Start::said(Some(":987")).is_err());
        let began = Instant::now();
        assert_eq!(asked(Some(":987".into()), Duration::from_secs(20)), None);
        assert!(began.elapsed() < Duration::from_secs(10), "told at once, not waited for");
    }

    /// On a real X server (Xvfb, when it's installed): the start, then its end, as a desktop hears
    /// them on the root window, with one id that has the server's time.
    #[test]
    fn a_desktop_hears_the_start_and_its_end() {
        let Some(xvfb) = ["/usr/bin/Xvfb", "/usr/local/bin/Xvfb"].iter().find(|p| Path::new(p).exists()) else { return };
        let display = format!(":{}", 91 + std::process::id() % 8);
        let Ok(mut server) = Command::new(xvfb).args([display.as_str(), "-screen", "0", "320x200x24", "-nolisten", "tcp"]).spawn() else { return };
        let conn = (0..50).find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            x11rb::connect(Some(&display)).ok()
        });
        let Some((conn, screen)) = conn else {
            let _ = server.kill();
            return;
        };
        let root = conn.setup().roots[screen].root;
        let mask = x11rb::protocol::xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        conn.change_window_attributes(root, &mask).unwrap().check().unwrap();
        let start = Start::said(Some(&display)).unwrap();
        start.over();
        let (mut heard, end) = (Vec::new(), Instant::now() + Duration::from_secs(5));
        while Instant::now() < end && heard.iter().filter(|b| **b == b'|').count() < 2 {
            match conn.poll_for_event().unwrap() {
                Some(Event::ClientMessage(m)) => {
                    let part = m.data.as_data8();
                    heard.extend(part.iter().take_while(|b| **b != 0));
                    if part.contains(&0) {
                        heard.push(b'|');
                    }
                }
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        let _ = server.kill();
        let _ = server.wait();
        let heard = String::from_utf8(heard).unwrap();
        let (new, remove) = heard.split_once('|').unwrap();
        assert!(new.starts_with(&format!("new: ID=\"{}\" ", start.id)) && new.contains("TIMESTAMP="), "{heard}");
        assert!(start.id.contains("_TIME"));
        assert_eq!(remove, format!("remove: ID=\"{}\"|", start.id));
    }

    /// The next is tried when one isn't there or fails at once, and only then; what makes one ready
    /// is its own; none, why.
    #[test]
    fn the_first_program_that_can_opens_it() {
        let dir = std::env::temp_dir().join(format!("quatrelle-forward-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |script: &str| {
            let mut c = Command::new("/bin/sh");
            c.arg("-c").arg(script).current_dir(&dir);
            c
        };
        let ready = |c: &mut Command| {
            c.env("XDG_ACTIVATION_TOKEN", "t_TIME1");
        };
        let missing = || Command::new("/nowhere/quatrelle-opens-nothing");
        let programs = vec![missing(), sh("exit 3"), sh("printf %s \"$XDG_ACTIVATION_TOKEN\" > second"), sh("touch third")];
        assert_eq!(first_that_can(programs, ready), Ok(()));
        assert_eq!(std::fs::read_to_string(dir.join("second")).unwrap(), "t_TIME1");
        assert!(!dir.join("third").exists(), "opened once");
        assert!(std::env::var_os("XDG_ACTIVATION_TOKEN").is_none_or(|t| t != "t_TIME1"), "the program's alone");
        // One still at work is left to it.
        let asked = Instant::now();
        assert_eq!(first_that_can(vec![sh("sleep 2")], |_| ()), Ok(()));
        assert!(asked.elapsed() < Duration::from_millis(1_500));
        assert!(first_that_can(vec![missing(), sh("exit 3")], |_| ()).unwrap_err().contains('3'));
        assert!(first_that_can(Vec::new(), |_| ()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
