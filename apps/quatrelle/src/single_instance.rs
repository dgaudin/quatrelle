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

/// Stores `key` in the file `key_file`, made afresh.
fn write_key(key_file: &Path, key: &str) -> std::io::Result<()> {
    // A key from a run that crashed would make the exclusive create below fail.
    let _ = std::fs::remove_file(key_file);
    let mut file = owner_only_file(key_file)?;
    std::io::Write::write_all(&mut file, key.as_bytes())
}

/// Where a launch keeps its key until it listens: a name of its own beside the socket (each
/// launch, threads in tests too, has its own).
fn pending_key(socket: &Path) -> PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    socket.with_extension(format!("key-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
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

/// Creates `path`, failing if something is already there; on Unix with mode 0600, so other
/// users can't read it (on Windows the per-user scratch folder already keeps them out).
fn owner_only_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut how = std::fs::OpenOptions::new();
    how.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.mode(0o600);
    }
    how.open(path)
}

/// The running Quatrelle's key, from beside its socket.
fn read_key(socket: &Path) -> std::io::Result<Zeroizing<String>> {
    use std::io::Read;
    // Room for all of it, so it never grows; wiped when dropped.
    let mut key = Zeroizing::new(String::with_capacity(usize::try_from(MAX_KEY).unwrap_or(256)));
    std::fs::File::open(socket.with_extension("key"))?.take(MAX_KEY).read_to_string(&mut key)?;
    let end = key.trim_end().len();
    key.truncate(end);
    let start = key.len() - key.trim_start().len();
    key.drain(..start);
    Ok(key)
}

/// The socket for `data` in this user's private scratch folder.
fn socket_path(data: &Path) -> Option<PathBuf> {
    let dir = quatrelle_engine::store::scratch_dir("instance")?;
    Some(dir.join(socket_name(data, &screen())))
}

/// The Windows session (`SESSIONNAME`: `Console`, `RDP-Tcp#3`), or the display on Linux and the
/// BSDs (`WAYLAND_DISPLAY`, else `DISPLAY`): a launch reaches only a window on its own screen.
fn screen() -> String {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if cfg!(windows) {
        var("SESSIONNAME").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        String::new()
    } else {
        var("WAYLAND_DISPLAY").or_else(|| var("DISPLAY")).unwrap_or_default()
    }
}

/// The socket's file name: the data folder's hash (its path, case folded on Windows and macOS,
/// whose file systems mostly are) and the screen, letters, digits, `-` and `_` only.
fn socket_name(data: &Path, screen: &str) -> String {
    let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    let mut key = data.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
    if cfg!(any(windows, target_os = "macos")) {
        key = key.to_lowercase();
    }
    let screen: String = screen.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    let screen: String = screen.get(screen.len().saturating_sub(24)..).unwrap_or_default().to_string();
    let hash = quatrelle_engine::store::fnv64(&key);
    if screen.is_empty() { format!("{hash:016x}.sock") } else { format!("{hash:016x}-{screen}.sock") }
}

/// Held while a launch finds out whether it's the first, so launches started together take
/// turns: the first listens before the next looks. Released by the system however the process
/// ends. Best effort: without it the launch goes on.
fn election(socket: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(socket.with_extension("lock")).ok()?;
    let deadline = std::time::Instant::now() + TIMEOUT;
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                log::info!("single instance: no election lock ({e})");
                return None;
            }
        }
    }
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
mod tests {
    use super::*;

    fn sealed(key: &str) -> Sealed {
        Sealed::new(key.as_bytes())
    }

    /// Where a test's socket goes, in a folder of its own, its name kept short: a socket's whole
    /// path must fit its address (103 bytes on macOS, whose temporary folder alone takes about 50).
    fn socket_at(test: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mci-{:x}-{test}", std::process::id())).join(socket_name(Path::new("C:/data"), ""))
    }

    /// That socket's folder, emptied.
    fn socket(test: &str) -> PathBuf {
        let path = socket_at(test);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
        path
    }

    /// Every socket fits a Unix socket's address (`sun_path`: 104 bytes on macOS, 108 elsewhere,
    /// the NUL included). One that doesn't can't be listened at, and every launch opened a window
    /// of its own: the tests' did on the macOS CI runner, with a five-digit process id.
    #[test]
    fn socket_paths_fit_a_socket_address() {
        let app = socket_path(Path::new("/home/zoe/.local/share/quatrelle")).unwrap_or_default();
        for p in [
            app,
            socket_at("together"),
            socket_at("stale"),
            socket_at("silent"),
            socket_at("show"),
            socket_at("keyed"),
            socket_at("handed"),
            socket_at("lost"),
            socket_at("early"),
            socket_at("silent2"),
        ] {
            let len = p.as_os_str().len();
            assert!(len < 104, "{len} bytes: {}", p.display());
        }
    }

    /// One data folder, one name; another folder (`--data`, `--sample`, a portable copy) or
    /// another screen, another name; never a path.
    #[test]
    fn each_data_folder_and_screen_has_its_own_socket() {
        let a = socket_name(Path::new("/home/zoe/.local/share/quatrelle"), "wayland-0");
        assert_eq!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle/"), "wayland-0"));
        assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle/sample"), "wayland-0"));
        assert_ne!(a, socket_name(Path::new("/media/usb/QuatrelleData"), "wayland-0"));
        assert_ne!(a, socket_name(Path::new("/home/zoe/.local/share/quatrelle"), "wayland-1"));
        assert_ne!(socket_name(Path::new("/d"), "RDP-Tcp#3"), socket_name(Path::new("/d"), "Console"));
        for odd in ["../../x/y", "RDP-Tcp#3", &"z".repeat(200), ""] {
            let n = socket_name(Path::new("/d"), odd);
            assert!(n.ends_with(".sock") && n.matches('.').count() == 1 && !n.contains(['/', '\\', '#']), "{n}");
            assert!(n.len() <= 16 + 1 + 24 + 5, "{n}");
        }
        #[cfg(windows)]
        assert_eq!(
            socket_name(Path::new(r"C:\Users\Zoe\AppData\Roaming\Quatrelle"), ""),
            socket_name(Path::new(r"c:\users\zoe\appdata\roaming\quatrelle"), "")
        );
    }

    /// The first launch listens; a second asks it to show its window and exits, and the first
    /// sees the ask once; closing removes the socket, and the next launch is the first again.
    #[test]
    fn a_second_launch_shows_the_first() {
        let path = socket("show");
        let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
        assert!(first.take().is_none());
        assert!(matches!(claim_at(&path, &[]), Claim::Shown));
        assert!(matches!(claim_at(&path, &[]), Claim::Shown));
        assert_eq!(first.take(), Some(Vec::new()), "asked");
        assert!(first.take().is_none(), "once");
        // Woken when the window exists.
        let ctx = egui::Context::default();
        first.connect(&ctx);
        assert!(matches!(claim_at(&path, &[]), Claim::Shown));
        assert!(first.take().is_some());
        first.close();
        assert!(std::fs::symlink_metadata(&path).is_err(), "the socket goes");
        assert!(matches!(claim_at(&path, &[]), Claim::Primary(_)), "no one listens: this one is first");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Found in audit (#242): a launch whose connect failed just before another bound the
    /// socket (without the election lock, which is best effort) wrote its key over the other's,
    /// then found the socket taken. The running Quatrelle's later launches sent that key and
    /// were refused, each opening a window of its own. A key takes its name only once its
    /// launch listens.
    #[test]
    fn a_launch_that_loses_the_socket_leaves_the_key() {
        let path = socket("lost");
        let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
        let key = read_key(&path).unwrap();
        // The other launch's step after its connect failed, while the first listens.
        assert!(matches!(listen(&path), Ok(None)), "the socket is the first's");
        assert_eq!(read_key(&path).unwrap(), key, "the first's key stays");
        assert!(matches!(claim_at(&path, &[]), Claim::Shown), "later launches still reach it");
        assert_eq!(first.take(), Some(Vec::new()));
        // Nothing of the other launch's is left beside the socket: the socket, its lock, its key.
        let dir = path.parent().unwrap();
        let mut left: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let name = |ext: &str| path.with_extension(ext).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(left, [name("key"), name("lock"), name("sock")]);
        first.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A launch that reaches the running Quatrelle before its key is in place (it listens first;
    /// the election lock, when it can't be had, doesn't keep the launch out) asks again once it
    /// is: with no key beside the socket, or the key of the run before, it was refused and opened
    /// a window of its own.
    #[test]
    fn a_launch_before_the_key_is_in_place_asks_again() {
        let path = socket("early");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let open = vec!["mailto:ana@x.example".to_string()];
        for before in [None, Some("the-key-of-the-run-before")] {
            // Listening, its key not yet under its name.
            let listener = UnixListener::bind(&path).unwrap();
            let Claim::Primary(first) = serve(listener, &path, sealed("this-runs-key")) else { panic!("it answers") };
            let _ = std::fs::remove_file(path.with_extension("key"));
            if let Some(old) = before {
                write_key(&path.with_extension("key"), old).unwrap();
            }
            let mut asked = 0;
            let stream = UnixStream::connect(&path).unwrap();
            let handed = hand_over(stream, &path, &open, || {
                asked += 1;
                // The key takes its name after the launch's second ask.
                if asked == 2 {
                    write_key(&path.with_extension("key"), "this-runs-key").unwrap();
                }
            });
            assert!(handed.is_ok(), "{before:?}: {handed:?}");
            assert_eq!((asked, first.take()), (2, Some(open.clone())), "{before:?}");
            // A key that never comes: given up on after a few asks, for a window of its own.
            let _ = std::fs::remove_file(path.with_extension("key"));
            let mut asked = 0;
            let stream = UnixStream::connect(&path).unwrap();
            assert!(hand_over(stream, &path, &open, || asked += 1).is_err());
            assert_eq!((asked, first.take()), (KEY_TRIES - 1, None));
            first.close();
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A connection that says nothing (a launch that stopped, or not Quatrelle) holds up no other:
    /// the launch after it is answered at once. Before, the running Quatrelle answered one
    /// connection after the other, each waited for up to [`TIMEOUT`]; the launch behind a silent
    /// one waited as long, gave up and opened a window of its own (seen on Windows, where a
    /// launch's connection dropped before it was taken wasn't always seen closed).
    #[test]
    fn a_launch_that_says_nothing_holds_up_no_other() {
        let path = socket("silent2");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(&path).unwrap();
        let Claim::Primary(first) = serve(listener, &path, sealed("this-runs-key")) else { panic!("it answers") };
        write_key(&path.with_extension("key"), "this-runs-key").unwrap();
        let silent = UnixStream::connect(&path).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let open = vec!["mailto:ana@x.example".to_string()];
        let started = std::time::Instant::now();
        let handed = hand_over(UnixStream::connect(&path).unwrap(), &path, &open, || {});
        assert!(handed.is_ok(), "{handed:?}");
        assert!(started.elapsed() < TIMEOUT / 2, "answered after {:?}", started.elapsed());
        assert_eq!(first.take(), Some(open));
        drop(silent);
        first.close();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Several launches at once (a double click and then some): one window.
    #[test]
    fn launches_started_together_open_one_window() {
        let path = socket("together");
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let launches: Vec<_> = (0..8)
            .map(|_| {
                let (path, barrier) = (path.clone(), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    barrier.wait();
                    claim_at(&path, &[])
                })
            })
            .collect();
        let claims: Vec<Claim> = launches.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(claims.iter().filter(|c| matches!(c, Claim::Primary(_))).count(), 1, "one window");
        assert_eq!(claims.iter().filter(|c| matches!(c, Claim::Shown)).count(), 7, "the rest show it");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A socket left by a Quatrelle that didn't exit cleanly is replaced; something that isn't
    /// Quatrelle at the other end, or junk sent to it, opens a window of its own.
    #[test]
    fn a_stale_socket_is_replaced_and_junk_is_refused() {
        let path = socket("stale");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        drop(UnixListener::bind(&path).unwrap());
        assert!(std::fs::symlink_metadata(&path).is_ok(), "left behind");
        let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("replaced") };
        {
            use std::io::{Read, Write};
            let mut s = UnixStream::connect(&path).unwrap();
            // Bounded, as a launch's own read is: a close Windows loses can't hang the test.
            s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
            s.write_all(b"open C:/x\n").unwrap();
            let mut reply = Vec::new();
            let _ = s.read_to_end(&mut reply);
            assert!(reply.is_empty(), "no ok for junk");
        }
        assert!(first.take().is_none());
        first.close();

        // A listener that never answers: a window of its own after the wait.
        let silent = socket("silent");
        std::fs::create_dir_all(silent.parent().unwrap()).unwrap();
        let _listener = UnixListener::bind(&silent).unwrap();
        assert!(matches!(claim_at(&silent, &[]), Claim::Alone));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let _ = std::fs::remove_dir_all(silent.parent().unwrap());
    }

    /// `p` (`/u/a.pdf`) as an absolute path on this system: on Windows, on drive C.
    fn abs(p: &str) -> String {
        if cfg!(windows) { format!("C:{p}") } else { p.to_string() }
    }

    /// What a launch hands over reaches the running window, in order, once; the request carries
    /// the run's key, which is in a file beside the socket and new each run.
    #[test]
    fn a_launch_hands_over_its_links_and_files() {
        let path = socket("handed");
        let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
        let key = read_key(&path).unwrap();
        assert_eq!(key, first.key_text());
        assert!(key.len() >= 40, "the key is too short");
        let open = vec!["mailto:ana@x.example?subject=Hi".to_string(), abs("/Users/zoe/Downloads/Invite.ics")];
        assert!(matches!(claim_at(&path, &open), Claim::Shown));
        assert!(matches!(claim_at(&path, &[abs("/home/zoe/x.eml")]), Claim::Shown));
        let mut all = open.clone();
        all.push(abs("/home/zoe/x.eml"));
        assert_eq!(first.take(), Some(all));
        assert!(first.take().is_none());
        first.close();
        assert!(std::fs::symlink_metadata(path.with_extension("key")).is_err(), "the key goes with the socket");
        let Claim::Primary(second) = claim_at(&path, &[]) else { panic!("first again") };
        assert_ne!(second.key_text(), key, "a new key each run");
        second.close();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Another program on the computer can't open anything through the socket: a request without
    /// the key, with another key, or in the old form gets no `ok` and hands nothing over.
    #[test]
    fn requests_without_the_key_are_refused() {
        use std::io::{Read, Write};
        let path = socket("keyed");
        let Claim::Primary(first) = claim_at(&path, &[]) else { panic!("the first launch listens") };
        let guesses = [
            "show\n".to_string(),
            "{\"open\":[\"mailto:a@x.example\"]}\n".into(),
            request("", &["mailto:a@x.example".into()]).to_string(),
            request("not-the-key", &["mailto:a@x.example".into()]).to_string(),
            request(&format!("{}x", *first.key_text()), &["mailto:a@x.example".into()]).to_string(),
            request(first.key_text().get(1..).unwrap(), &["mailto:a@x.example".into()]).to_string(),
            format!("{{\"key\":\"{}\",\"open\":\"mailto:a@x.example\"}}\n", *first.key_text()),
            format!("{{\"key\":\"{}\",\"open\":[1]}}\n", *first.key_text()),
        ];
        for g in &guesses {
            let mut s = UnixStream::connect(&path).unwrap();
            s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
            s.write_all(g.as_bytes()).unwrap();
            let mut reply = Vec::new();
            let _ = s.read_to_end(&mut reply);
            assert!(reply.is_empty(), "no ok for {g:?}");
        }
        assert!(first.take().is_none(), "nothing handed over");
        // The right key: accepted.
        let mut s = UnixStream::connect(&path).unwrap();
        s.set_read_timeout(Some(TIMEOUT * 2)).unwrap();
        s.write_all(request(&first.key_text(), &["mailto:a@x.example".into()]).as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = s.read_to_string(&mut reply);
        assert_eq!(reply, OK);
        assert_eq!(first.take(), Some(vec!["mailto:a@x.example".to_string()]));
        first.close();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The request's parser: the key exactly, a list of strings, empties and extras left out.
    #[test]
    fn requests_are_read_strictly() {
        let open: Vec<String> = (0..100).map(|i| abs(&format!("/m/{i}.eml"))).collect();
        let line = request("k3y", &open);
        assert!(line.ends_with('\n') && !line.trim_end().contains('\n'), "one line");
        assert_eq!(parse_request(&line, &sealed("k3y")).map(|v| v.len()), Some(MAX_OPEN));
        assert_eq!(parse_request(&line, &sealed("k3Y")), None);
        assert_eq!(parse_request(&line, &sealed("")), None, "no key, no requests");
        assert_eq!(parse_request(&request("", &[]), &sealed("")), None);
        assert_eq!(
            parse_request("{\"key\":\"k\",\"open\":[\"\",\" \",\"mailto:a@x.example\"]}", &sealed("k")),
            Some(vec!["mailto:a@x.example".to_string()])
        );
        // A path that isn't absolute (a launch makes them so) would be opened from this
        // Quatrelle's folder: left out.
        let relative = request("k", &["x.eml".to_string(), abs("/m/y.eml")]);
        assert_eq!(parse_request(&relative, &sealed("k")), Some(vec![abs("/m/y.eml")]));
        for junk in ["", "{}", "[]", "null", "{\"key\":\"k\"}", "{\"key\":5,\"open\":[]}", "\u{0}\u{ff}"] {
            assert_eq!(parse_request(junk, &sealed("k")), None, "{junk:?}");
        }
        assert!(keys_match(b"abc", b"abc") && !keys_match(b"abc", b"abd") && !keys_match(b"abc", b"ab"));
    }
}
