// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! One Quatrelle per data folder: a second launch brings the running one forward and exits.
//!
//! Started again (a second click on the taskbar or Start, a `mailto:` handler, a desktop
//! shortcut), Quatrelle opened a second window on the same data. Its account data files were
//! open in the first ("open in another copy of Quatrelle"), so it showed errors or nothing, and
//! its log replaced the running one's. The first Quatrelle now listens on a Unix domain socket;
//! a later launch on the same data folder asks it to show its window and leaves. Another data
//! folder (`--data`, `--sample`, a portable copy) is another Quatrelle and opens its own window.
//!
//! As PdfCraft does (`apps/pdfcraft/src/single_instance.rs`): the socket is in a folder only the
//! user can reach (`store::scratch_dir`: the user's temporary folder on Windows and macOS,
//! `$XDG_RUNTIME_DIR` on Linux and the BSDs), so other accounts can't listen in Quatrelle's
//! place; its name has the data folder's hash and the Windows session or the display, so a
//! launch never reaches a window on another screen. Launches started together take turns through
//! a lock file beside it, a socket left by a Quatrelle that didn't exit cleanly is replaced, and
//! any failure falls back to the old behaviour: a window of its own. On Windows the socket comes
//! from `uds_windows` (std has no Unix sockets there, and Winsock directly would need `unsafe`).
//!
//! A launch also hands over what it was started with: `mailto:` links and mail files, from
//! Quatrelle being the system's mail app or Open with (`args.rs`), which the running window
//! opens. The exchange is one line each way: a JSON request, `{"key": …, "open": […]}`, and `ok`.
//! The key is drawn afresh by each first Quatrelle from the system's secure random source and
//! kept beside the socket in a file only the user can read (`.key`); a request without it is
//! refused, so another program can't start messages or add events through the socket (one that
//! can read the user's private files can already do far more).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use quatrelle_shield::{Sealed, Zeroizing};

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

mod socket;
use socket::{election, pending_key, read_key, socket_path, write_key};

/// What the running Quatrelle answers.
const OK: &str = "ok\n";
/// Longest request read: links and paths, far more than a launch hands over.
const MAX_REQUEST: u64 = 1 << 20;
/// Most links and files one request hands over; more are left out.
const MAX_OPEN: usize = 64;
/// Most links and files waiting for the window.
const MAX_WAITING: usize = 256;
/// Longest key file read.
const MAX_KEY: u64 = 256;
/// How long either side waits for the other.
const TIMEOUT: Duration = Duration::from_secs(5);
/// How often a launch asks again when the running Quatrelle's key isn't in place, and how long
/// it waits before each.
const KEY_TRIES: usize = 5;
const KEY_WAIT: Duration = Duration::from_millis(40);
/// Most launches answered at once, each on a thread of its own: one that says nothing holds only
/// its own until [`TIMEOUT`].
const MAX_ANSWERING: usize = 8;

/// What this launch does.
pub enum Claim {
    /// The running Quatrelle is showing its window: exit without one.
    Shown,
    /// The first Quatrelle on this data: open the window and answer later launches.
    Primary(Server),
    /// A window of its own, answering nothing (as before).
    Alone,
}

/// Later launches' asks, and how to wake the window for them.
#[derive(Default)]
struct Asks {
    show: AtomicBool,
    open: Mutex<Vec<String>>,
    wake: Mutex<Option<egui::Context>>,
}

/// The first Quatrelle's end of the socket: a thread answers launches as long as it runs.
pub struct Server {
    asks: Arc<Asks>,
    path: PathBuf,
    /// What every request must carry, kept sealed in memory.
    key: Sealed,
}

impl Server {
    /// Wake this window when a launch asks (one that asked before the window existed is shown
    /// on its first frames).
    pub fn connect(&self, ctx: &egui::Context) {
        *self.asks.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(ctx.clone());
    }

    /// What launches handed over since the last call (links and files, in order), or `None`
    /// when no launch asked: the window comes forward either way.
    pub fn take(&self) -> Option<Vec<String>> {
        let open = std::mem::take(&mut *self.asks.open.lock().unwrap_or_else(PoisonError::into_inner));
        let show = self.asks.show.swap(false, Ordering::AcqRel);
        (show || !open.is_empty()).then_some(open)
    }

    fn ask(&self, open: Vec<String>) {
        {
            let mut waiting = self.asks.open.lock().unwrap_or_else(PoisonError::into_inner);
            let room = MAX_WAITING.saturating_sub(waiting.len());
            waiting.extend(open.into_iter().take(room));
        }
        self.asks.show.store(true, Ordering::Release);
        if let Some(ctx) = self.asks.wake.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            ctx.request_repaint();
        }
    }

    /// Stop answering as Quatrelle closes: the socket goes (a portable copy leaves no trace).
    pub fn close(&self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("lock"));
        let _ = std::fs::remove_file(self.path.with_extension("key"));
    }
}

/// Bring the window forward: out of the taskbar, in front. A Wayland window can't put itself in
/// front (winit ignores focus there), so it asks for the user's attention instead.
pub fn show(ctx: &egui::Context, native_wayland: bool) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    if native_wayland {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
    }
}

/// Decide what a launch on the data folder `data` does; `open` is what it hands over to a
/// running Quatrelle (links, and files with absolute paths).
pub fn claim(data: &Path, open: &[String]) -> Claim {
    match socket_path(data) {
        Some(path) => claim_at(&path, open),
        None => Claim::Alone,
    }
}

/// The request a launch sends: the key, what it hands over, and a newline. It's written straight
/// into a buffer wiped when dropped, sized for the worst case (a character escaped takes six
/// bytes) so it never grows and leaves no copy of the key behind.
fn request(key: &str, open: &[String]) -> Zeroizing<String> {
    #[derive(serde::Serialize)]
    struct Ask<'a> {
        key: &'a str,
        open: Vec<&'a String>,
    }
    let open: Vec<&String> = open.iter().take(MAX_OPEN).collect();
    let room = open.iter().fold(key.len().saturating_mul(6).saturating_add(64), |n, o| n.saturating_add(o.len().saturating_mul(6)).saturating_add(8));
    let mut line = Zeroizing::new(Vec::with_capacity(room));
    if serde_json::to_writer(&mut *line, &Ask { key, open }).is_err() {
        return Zeroizing::default();
    }
    line.push(b'\n');
    // The bytes move into the text, no copy.
    Zeroizing::new(String::from_utf8(std::mem::take(&mut *line)).unwrap_or_default())
}

/// What a request hands over, or `None` when it isn't one with `key`: anything but one JSON
/// object with that key and a list of strings (empty ones and those past [`MAX_OPEN`] left out).
/// A launch hands on links as they are and paths made absolute (`args::handed`): a path that
/// isn't one would be opened from this Quatrelle's own folder instead, so it's left out too.
fn parse_request(line: &str, key: &Sealed) -> Option<Vec<String>> {
    // The key is read into a buffer wiped when dropped, not into a generic JSON value.
    #[derive(serde::Deserialize)]
    struct Ask {
        #[serde(deserialize_with = "wiped")]
        key: Zeroizing<String>,
        open: Vec<String>,
    }
    fn wiped<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Zeroizing<String>, D::Error> {
        serde::Deserialize::deserialize(d).map(Zeroizing::new)
    }
    let Ask { key: sent, open } = serde_json::from_str(line.trim_end()).ok()?;
    // A seal that can't be opened lends nothing: no request matches it.
    if !key.open(|ours| !ours.is_empty() && keys_match(sent.as_bytes(), ours)) {
        return None;
    }
    let absolute = |s: &String| quatrelle_engine::model::mailto::is_mailto(s) || Path::new(s).is_absolute();
    Some(open.into_iter().filter(|s| !s.trim().is_empty()).filter(absolute).take(MAX_OPEN).collect())
}

/// Compares a sent key with ours without stopping at the first wrong byte, so a caller timing
/// the answer learns nothing about how long a correct prefix it guessed.
fn keys_match(sent: &[u8], ours: &[u8]) -> bool {
    if sent.len() != ours.len() {
        return false;
    }
    let mut differing = 0u8;
    for (s, o) in sent.iter().zip(ours) {
        differing |= s ^ o;
    }
    differing == 0
}

/// Listen at `socket` with a new key: `Ok(None)` when another launch listens there first. The
/// key is written under a name of this launch's own, and takes the `.key` name only once this
/// launch listens: written there first, a launch that lost the socket to another replaced the
/// key that one's later launches are checked against, and each of them opened a window of its
/// own. (A launch that connects between the bind and the rename, which the election lock keeps
/// out when it's had, finds no key or the one of before: it asks again, [`hand_over`].)
fn listen(socket: &Path) -> Result<Option<(UnixListener, Sealed)>, String> {
    let pending = pending_key(socket);
    let key = new_key(&pending).map_err(|e| format!("no key ({e})"))?;
    let listener = match UnixListener::bind(socket) {
        Ok(listener) => listener,
        Err(e) => {
            let _ = std::fs::remove_file(&pending);
            return match e.kind() {
                std::io::ErrorKind::AddrInUse => Ok(None),
                // Older Windows, a path too long for a socket, a file system without sockets.
                _ => Err(format!("can't listen at {} ({e})", socket.display())),
            };
        }
    };
    let key_file = socket.with_extension("key");
    // Windows replaces a file by renaming only when nothing has it open (a launch reading it).
    let placed = std::fs::rename(&pending, &key_file).or_else(|_| {
        let _ = std::fs::remove_file(&key_file);
        std::fs::rename(&pending, &key_file)
    });
    if let Err(e) = placed {
        drop(listener);
        let _ = std::fs::remove_file(socket);
        let _ = std::fs::remove_file(&pending);
        return Err(format!("the key wasn't put in place ({e})"));
    }
    Ok(Some((listener, key)))
}

/// [`claim`] with the socket at `path`.
fn claim_at(path: &Path, open: &[String]) -> Claim {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Released as this returns: by then this launch listens, or has been answered.
    let _election = election(path);
    // A third round for a socket that goes in between.
    for _ in 0..3 {
        match UnixStream::connect(path) {
            Ok(stream) => {
                return match hand_over(stream, path, open, || std::thread::sleep(KEY_WAIT)) {
                    Ok(()) => Claim::Shown,
                    Err(e) => {
                        log::warn!("the running Quatrelle didn't answer ({e}); opening a window");
                        Claim::Alone
                    }
                };
            }
            // Only a refused or missing socket is one nobody listens on: another failure (no
            // right to it, too many waiting) may come from a Quatrelle that's running, whose
            // socket isn't taken from it.
            Err(e) if !matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound) => {
                log::info!("single instance off: can't reach {} ({e})", path.display());
                return Claim::Alone;
            }
            // Nobody listens: no socket yet, or one left by a Quatrelle that didn't exit cleanly.
            // Removed without asking `exists()` first: on Windows that follows the socket's
            // reparse point, which can fail.
            Err(_) => match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                // Another launch bound it and is about to listen: try it again.
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                Err(e) => {
                    log::info!("single instance off: can't clear {} ({e})", path.display());
                    return Claim::Alone;
                }
            },
        }
        match listen(path) {
            Ok(Some((listener, key))) => return serve(listener, path, key),
            // Another launch listens there now: asked in the next round.
            Ok(None) => continue,
            Err(e) => {
                log::info!("single instance off: {e}");
                return Claim::Alone;
            }
        }
    }
    Claim::Alone
}

/// A new key for this run, written to `key_file`.
fn new_key(key_file: &Path) -> std::io::Result<Sealed> {
    let key = Zeroizing::new(quatrelle_net::oauth::secret_token().map_err(|e| std::io::Error::other(e.to_string()))?);
    write_key(key_file, &key)?;
    Ok(Sealed::new(key.as_bytes()))
}

/// Ask the Quatrelle at the other end of `stream` to show its window and open `open`, again
/// (after `wait`, a few times) while its key isn't in place: it listens before its key has its
/// name ([`listen`]), so a launch that reaches it in between, without the election lock, finds
/// no key or the one of the run before, was refused and opened a second window. One that doesn't
/// answer in time isn't asked again.
fn hand_over(stream: UnixStream, socket: &Path, open: &[String], mut wait: impl FnMut()) -> std::io::Result<()> {
    let mut stream = stream;
    for _ in 1..KEY_TRIES {
        match hand_over_once(&stream, socket, open) {
            Err(e) if !matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                log::info!("single instance: not answered ({e}); asking again");
                drop(stream);
                wait();
                stream = UnixStream::connect(socket)?;
            }
            done => return done,
        }
    }
    hand_over_once(&stream, socket, open)
}

/// Ask once, with the key beside the socket, and wait for the `ok`.
fn hand_over_once(stream: &UnixStream, socket: &Path, open: &[String]) -> std::io::Result<()> {
    use std::io::{BufRead, Read, Write};
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let key = read_key(socket)?;
    let mut writer = stream;
    writer.write_all(request(&key, open).as_bytes())?;
    let mut reply = String::new();
    std::io::BufReader::new(stream.take(16)).read_line(&mut reply)?;
    if reply == OK { Ok(()) } else { Err(std::io::Error::other("no ok")) }
}

/// Answer launches on a thread of its own for as long as the process runs: each launch on a
/// thread of its own, [`MAX_ANSWERING`] at most, so one that connects and says nothing (it
/// stopped, or isn't Quatrelle) holds up no other. Answered one after the other, the launch
/// behind a silent one waited as long as its ask may ([`TIMEOUT`]), gave up and opened a window
/// of its own.
fn serve(listener: UnixListener, path: &Path, key: Sealed) -> Claim {
    let server = Server { asks: Arc::default(), path: path.to_path_buf(), key: key.clone() };
    let answering = Arc::new(Server { asks: Arc::clone(&server.asks), path: path.to_path_buf(), key });
    let busy = Arc::new(AtomicUsize::new(0));
    let started = std::thread::Builder::new().name("single-instance".into()).spawn(move || {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("single instance: a launch couldn't be taken ({e})");
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            if busy.fetch_add(1, Ordering::AcqRel) >= MAX_ANSWERING {
                busy.fetch_sub(1, Ordering::AcqRel);
                log::warn!("single instance: too many launches at once; one is left unanswered");
                continue;
            }
            let (server, done) = (Arc::clone(&answering), Arc::clone(&busy));
            let spawned = std::thread::Builder::new().name("single-instance-ask".into()).spawn(move || {
                if let Err(e) = answer(&stream, &server) {
                    log::warn!("single instance: a launch's ask failed ({e})");
                }
                done.fetch_sub(1, Ordering::AcqRel);
            });
            if let Err(e) = spawned {
                busy.fetch_sub(1, Ordering::AcqRel);
                log::warn!("single instance: no thread to answer a launch ({e})");
            }
        }
    });
    match started {
        Ok(_) => Claim::Primary(server),
        Err(e) => {
            log::warn!("single instance off: no thread to answer ({e})");
            Claim::Alone
        }
    }
}

/// Read one launch's request (anything without the key is refused), note it and confirm.
fn answer(stream: &UnixStream, server: &Server) -> std::io::Result<()> {
    use std::io::{BufRead, Read, Write};
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    // The request carries the key: wiped when dropped, with room for a usual one (std's own
    // buffer in `BufReader` is outside what can be wiped).
    let mut line = Zeroizing::new(String::with_capacity(4096));
    std::io::BufReader::new(stream.take(MAX_REQUEST)).read_line(&mut line)?;
    let open = parse_request(&line, &server.key).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not a request with the key"))?;
    server.ask(open);
    let mut writer = stream;
    writer.write_all(OK.as_bytes())
}

#[cfg(test)]
impl Server {
    /// The key in clear, for the tests.
    fn key_text(&self) -> Zeroizing<String> {
        Zeroizing::new(self.key.open_str(str::to_string).unwrap_or_default())
    }
}
#[cfg(test)]
mod tests;
