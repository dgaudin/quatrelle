// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! AI agents in the open window (issue #255): while the user lets them in (File › Options › AI
//! agents), Quatrelle serves the Craft apps' control channel on loopback (`craft-control`), behind
//! a token made afresh each time in an owner-only file, and publishes where in its data folder
//! (`agent-connection.json`: the port, its process id and the token file, no secret), where
//! `quatrelle-cli mcp` finds it before each tool call. Turned off, or as Quatrelle closes, it stops
//! listening and the file goes.
//!
//! Each request is answered where it belongs: a read (`agents.read`) goes to a worker thread of
//! its own, so parsing message bodies never blocks the window's thread; a command or the
//! window's state is handed to the window ([`MailApp::agent_request`]), and waits for the user's
//! Allow or Deny, its reply sent once they answered; a picture of the window is taken over the
//! next frames. Quatrelle's own switch decides, not the ArtCraft Launcher's list of Craft apps
//! (Quatrelle isn't one of them).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use craft_control::agents::{
    CONNECTION_FILE, Connection, PROBE_TIMEOUT, TOKEN_FILE, probe, read_connection, remove_connection, remove_stale_connection, write_connection,
};
use craft_control::server::{Hub, Protocol, Stop, Summary, Waits};
use craft_control::{ControlRequest, Effect};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::store::Store;
use quatrelle_shield::{Sealed, Zeroizing};
use quatrelle_ui_egui::{AgentAnswer, MailApp};
use serde_json::{Value, json};

/// Longest request line taken (a command's params).
const MAX_LINE: usize = 4 << 20;
/// The most pictures of the window waiting at once.
const SHOTS_MAX: usize = 4;
/// How long a command waits for the user's answer: then it's refused, nothing run.
const ASK_WAIT: Duration = Duration::from_secs(600);
/// The most reads (`agents.read`) waiting for the worker thread at once.
const READS_MAX: usize = 8;

/// An `agents.read` handed to the worker thread: reading a folder can parse many message bodies,
/// and that never runs on the window's own thread. The window's store is shared (a second store
/// on the same folder would be refused), with the accounts kept from agents as the window has
/// them now, not as they were last saved.
struct ReadJob {
    req: ControlRequest,
    clock: Clock,
    hidden: Vec<String>,
}

/// A read finished on the worker thread, ready to answer.
type ReadDone = (ControlRequest, Result<Value, String>);

/// The worker the reads go to.
struct Reads {
    tx: Sender<ReadJob>,
    rx: Receiver<ReadDone>,
    pending: usize,
}

/// Read for agents off the window's thread: each call gets its own session over the shared
/// store (as `quatrelle-cli mcp` does when the window is closed), so the window keeps drawing
/// while bodies are read and parsed. A session that only reads, over a copy of the store that
/// writes nothing: the window's session alone changes the cache, and a read starts nothing.
fn read_worker(store: Store, jobs: Receiver<ReadJob>, done: Sender<ReadDone>) {
    let store = store.reading();
    for job in jobs {
        let tool = job.req.params.get("tool").and_then(Value::as_str).unwrap_or_default().to_string();
        let args = job.req.params.get("args").cloned().unwrap_or_else(|| json!({}));
        let mut s = Session::open_reading(Some(store.clone()), job.clock);
        s.prefs.agents = true;
        s.prefs.agents_hidden = job.hidden;
        let answer = s.agent_read(&tool, &args);
        let _ = done.send((job.req, answer));
    }
}

/// The worker for `store`, if it could be started.
fn spawn_reads(store: Store) -> Reads {
    let (tx, jobs) = channel::<ReadJob>();
    let (done_tx, rx) = channel::<ReadDone>();
    std::thread::Builder::new()
        .name("quatrelle-agent-reads".into())
        .spawn(move || read_worker(store, jobs, done_tx))
        .map(|_| Reads { tx, rx, pending: 0 })
        .unwrap_or_else(|e| {
            log::warn!("AI agents: no worker thread for reads ({e})");
            let (tx, _jobs) = channel::<ReadJob>();
            let (_done, rx) = channel::<ReadDone>();
            Reads { tx, rx, pending: usize::MAX }
        })
}

/// The data folder the token file goes in, for `craft-control`'s [`craft_control::auth::App`].
static DATA: OnceLock<PathBuf> = OnceLock::new();

fn app() -> craft_control::auth::App {
    craft_control::auth::App {
        name: "Quatrelle",
        data_dir: || DATA.get().cloned(),
        env: |name| std::env::var_os(format!("QUATRELLE_{name}")),
        utc: utc_text,
        default_port: 0,
    }
}

/// A time in seconds since the Unix epoch as UTC (`2026-11-23T09:30:00Z`), as the channel's
/// messages give times.
fn utc_text(secs: u64) -> String {
    let secs = i64::try_from(secs).unwrap_or(i64::MAX);
    let (y, m, d) = quatrelle_engine::model::dates::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t % 3600 / 60, t % 60)
}

/// What Quatrelle's requests mean to the channel.
struct Mail;

impl Protocol for Mail {
    fn summary(&self, method: &str, params: &Value) -> Summary {
        let command = params.get("command").and_then(Value::as_str).unwrap_or_default();
        let what = if method == "engine.execute" { format!("`{method}` ({command})") } else { format!("`{method}`") };
        let effect = if method == "engine.execute" { Effect::Changes } else { Effect::ReadsOnly };
        Summary { what, effect, command: None, steps: None, long: method == "engine.execute" }
    }
    fn document(&self) -> &'static str {
        "mailbox"
    }
    fn change_event(&self) -> &'static str {
        "mailbox.changed"
    }
    fn revision_method(&self) -> &'static str {
        "mailbox.revision"
    }
    fn docs(&self) -> &'static str {
        "docs/mcp.md"
    }
    fn capabilities(&self) -> Value {
        json!({"methods": ["agents.read", "engine.commands", "engine.execute", "ui.inspect", "ui.screenshot"]})
    }
}

/// The channel while it listens.
struct Listening {
    stop: Stop,
    requests: Receiver<ControlRequest>,
    token_file: PathBuf,
    /// Kept sealed in memory; the hub (the `craft-control` library) holds its own copy to check
    /// the requests, a library's buffer that isn't Quatrelle's to wipe.
    token: Sealed,
}

/// The control channel, and the requests waiting for the user or for a picture.
pub(crate) struct Channel {
    dir: Option<PathBuf>,
    listening: Option<Listening>,
    /// Commands waiting for the user's answer, by the window's ticket, and since when.
    asking: Vec<(u64, ControlRequest, Instant)>,
    /// Pictures of the window asked for and not taken yet.
    shots: Arc<AtomicUsize>,
    /// The pictures taken that are being encoded, off the window's thread.
    encoding: Arc<AtomicUsize>,
    /// Where they're encoded (started with the first picture).
    pictures: Option<Sender<Picture>>,
    /// The worker the reads (`agents.read`) go to, so the window's thread stays free.
    reads: Option<Reads>,
    /// It couldn't listen: not tried again until the setting changes.
    failed: bool,
}

impl Channel {
    /// The channel for the data folder `dir` (none: never listens); the files a Quatrelle that
    /// didn't close cleanly left there go: its connection file, and its token with no connection
    /// beside it (a live one, another window's, keeps its own).
    pub(crate) fn new(dir: Option<PathBuf>) -> Channel {
        if let Some(d) = &dir {
            let _ = DATA.set(d.clone());
            remove_stale_connection(d);
            if !d.join(CONNECTION_FILE).exists() {
                let token_file = d.join(TOKEN_FILE);
                let small = std::fs::metadata(&token_file).is_ok_and(|m| m.len() <= 4096);
                if let Some(token) = small.then(|| std::fs::read_to_string(&token_file).ok().map(Zeroizing::new)).flatten() {
                    craft_control::auth::remove_token_file(&token_file, &token);
                }
            }
        }
        Channel {
            dir,
            listening: None,
            asking: Vec::new(),
            shots: Arc::default(),
            encoding: Arc::default(),
            pictures: None,
            reads: None,
            failed: false,
        }
    }

    /// Each frame: listening as the setting says, requests handed to the window, answers sent.
    pub(crate) fn follow(&mut self, app: &mut MailApp, ctx: &egui::Context) {
        let wanted = app.session.prefs.agents;
        match (&self.listening, wanted) {
            (None, true) if !self.failed => self.start(ctx),
            (Some(_), false) => {
                self.stop();
                app.agents_refuse_all(quatrelle_ui_egui::AGENTS_OFF);
            }
            (None, false) => self.failed = false,
            _ => {}
        }
        self.answer_decided(app);
        self.withdraw_stale(app);
        // Reads finished off the window's thread are answered now.
        if let Some(reads) = &mut self.reads {
            while let Ok((req, answer)) = reads.rx.try_recv() {
                reads.pending = reads.pending.saturating_sub(1);
                // Noted as the window notes what it reads: File › Info lists it.
                app.agent_note_read(tool_of(&req), &answer);
                reply(&req, answer);
            }
        }
        let Some(l) = &self.listening else { return };
        // The reads' worker shares the window's store; started once listening does.
        if self.reads.is_none()
            && let Some(store) = app.session.store.clone()
        {
            self.reads = Some(spawn_reads(store));
        }
        let requests: Vec<ControlRequest> = l.requests.try_iter().take(64).collect();
        for req in requests {
            // One the agent cancelled on its way here isn't run (the channel answered it).
            if req.ticket.is_cancelled() {
                continue;
            }
            req.started.store(true, Ordering::Release);
            // A read goes to the worker thread: reading and parsing bodies never blocks the
            // window's own thread.
            if req.method == "agents.read" {
                let store = app.session.store.clone();
                match (&mut self.reads, store) {
                    (Some(reads), Some(_)) if reads.pending < READS_MAX => {
                        reads.pending += 1;
                        let answer = req.reply.clone();
                        let job = ReadJob { req, clock: app.session.clock, hidden: app.session.prefs.agents_hidden.clone() };
                        let tool = tool_of(&job.req).to_string();
                        if reads.tx.send(job).is_err() {
                            reads.pending -= 1;
                            let gone = "the reads' worker is gone";
                            app.agent_note_read(&tool, &Err(gone.into()));
                            let _ = answer.send(json!({"ok": false, "error": gone}));
                        }
                    }
                    (Some(_), _) => refuse_read(app, &req, "too many reads are waiting: try again in a moment"),
                    _ => refuse_read(app, &req, "no data folder to read"),
                }
                continue;
            }
            if req.method == "ui.screenshot" {
                if self.shots.load(Ordering::Acquire).saturating_add(self.encoding.load(Ordering::Acquire)) >= SHOTS_MAX {
                    reply(&req, Err("too many pictures of the window are waiting".into()));
                } else if let Err(e) = app.agent_may_picture() {
                    reply(&req, Err(e));
                } else {
                    if self.pictures.is_none() {
                        self.pictures = spawn_pictures(Arc::clone(&self.encoding));
                    }
                    let Some(pictures) = self.pictures.clone() else {
                        reply(&req, Err("no thread to make pictures of the window on".into()));
                        continue;
                    };
                    // Taken once the next frame is drawn: encoded and sent from the pictures' thread.
                    self.shots.fetch_add(1, Ordering::AcqRel);
                    let (shots, encoding) = (Arc::clone(&self.shots), Arc::clone(&self.encoding));
                    ctx.request_screenshot(move |image| picture_taken(&shots, &encoding, &pictures, req, image));
                    ctx.request_repaint();
                }
                continue;
            }
            match app.agent_request(&req.method, &req.params) {
                AgentAnswer::Now(r) => reply(&req, r),
                // Asked about (the window brings itself forward and says so, `agents_asking_window`),
                // or a server's answer awaited: answered once decided.
                AgentAnswer::Asking(ticket) => self.asking.push((ticket, req, Instant::now())),
            }
        }
        if !self.asking.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        keep_painting(&self.shots, ctx);
    }

    fn answer_decided(&mut self, app: &mut MailApp) {
        for (ticket, answer) in app.agent_decisions() {
            if let Some(i) = self.asking.iter().position(|(t, ..)| *t == ticket) {
                let (_, req, _) = self.asking.remove(i);
                reply(&req, answer);
            }
        }
    }

    /// The commands asked about that may no longer run are taken back from the window: those
    /// the agent cancelled (`control.cancel`), and those unanswered for [`ASK_WAIT`].
    fn withdraw_stale(&mut self, app: &mut MailApp) {
        let mut kept = Vec::with_capacity(self.asking.len());
        for (ticket, req, since) in self.asking.drain(..) {
            if req.ticket.is_cancelled() {
                app.agent_withdraw(ticket);
            } else if since.elapsed() >= ASK_WAIT {
                app.agent_withdraw(ticket);
                reply(&req, Err("the user didn't answer within ten minutes: nothing ran".into()));
            } else {
                kept.push((ticket, req, since));
            }
        }
        self.asking = kept;
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.dir.clone() else {
            self.failed = true;
            return;
        };
        match listen(&dir, ctx) {
            Ok(l) => {
                log::info!("AI agents: listening on 127.0.0.1:{}", l.stop.port());
                self.listening = Some(l);
            }
            Err(e) => {
                log::warn!("AI agents: can't listen ({e})");
                self.failed = true;
            }
        }
    }

    /// Stop listening: the connection file and the token go, and every request still waiting is
    /// refused.
    pub(crate) fn stop(&mut self) {
        // The reads' worker goes with the channel: its queue closes, and what was still reading
        // is answered by the hub's stop like any other open request.
        self.reads = None;
        let Some(l) = self.listening.take() else { return };
        // Answered first: stopping ends the connections they'd be answered on (once the port is
        // closed, which gives the answers time to go out).
        for (_, req, _) in self.asking.drain(..) {
            reply(&req, Err(quatrelle_ui_egui::AGENTS_OFF.into()));
        }
        if let Some(dir) = &self.dir {
            remove_connection(dir, std::process::id());
        }
        l.token.open_str(|token| craft_control::auth::remove_token_file(&l.token_file, token));
        l.stop.stop();
    }
}

/// Listen on a free loopback port with a new token, the token in an owner-only file and the
/// connection file published in `dir`.
fn listen(dir: &Path, ctx: &egui::Context) -> Result<Listening, String> {
    // Another Quatrelle on this data folder that lets agents in already keeps them: its token
    // and connection file aren't written over (a second window, where the single-instance check
    // can't keep one out, may be running without the mail).
    if let Ok(Some(c)) = read_connection(dir)
        && c.pid != std::process::id()
        && probe(c.port, PROBE_TIMEOUT)
    {
        return Err(format!("another Quatrelle (process {}) lets AI agents in on this data folder", c.pid));
    }
    let token = Zeroizing::new(craft_control::server::new_token().ok_or("no token: the system's random source didn't answer")?);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token_file = dir.join(TOKEN_FILE);
    app().write_token_file(&token_file, &token).map_err(|e| e.to_string())?;
    let wake = ctx.clone();
    // Patient: a command waits for the user's answer, which comes within [`ASK_WAIT`] (refused
    // then), so the channel waits a little longer than that rather than its usual hour.
    let waits = Waits { long: ASK_WAIT + Duration::from_secs(60), ..Waits::default() };
    let hub = Arc::new(Hub::new(Mail, move || wake.request_repaint(), MAX_LINE).with_waits(waits));
    let (tx, requests) = channel();
    let stop = hub.listen_stoppable(listener, token.to_string(), tx, true).map_err(|e| e.to_string())?;
    let version = format!("Quatrelle {}", env!("CARGO_PKG_VERSION"));
    if let Err(e) = write_connection(dir, &Connection::new(port, token_file.clone(), version)) {
        stop.stop();
        craft_control::auth::remove_token_file(&token_file, &token);
        return Err(e.to_string());
    }
    Ok(Listening { stop, requests, token_file, token: Sealed::new(token.as_bytes()) })
}

/// The tool an `agents.read` asks for.
fn tool_of(req: &ControlRequest) -> &str {
    req.params.get("tool").and_then(Value::as_str).unwrap_or_default()
}

/// An `agents.read` refused before it was read: noted, and answered with why.
fn refuse_read(app: &mut MailApp, req: &ControlRequest, why: &str) {
    let refused = Err(why.to_string());
    app.agent_note_read(tool_of(req), &refused);
    reply(req, refused);
}

fn reply(req: &ControlRequest, r: Result<Value, String>) {
    let v = match r {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    };
    let _ = req.reply.send(v);
}

/// A picture of the window to encode, and the call it answers.
type Picture = (ControlRequest, Arc<egui::ColorImage>);

/// The thread pictures of the window are encoded on: a 4K window's PNG takes a good part of a
/// second, which the window's thread, where egui-wgpu hands them over, would spend not drawing.
fn spawn_pictures(encoding: Arc<AtomicUsize>) -> Option<Sender<Picture>> {
    let (tx, rx) = channel::<Picture>();
    let worker = move || {
        for (req, image) in rx {
            reply(&req, encoded(&image));
            encoding.fetch_sub(1, Ordering::AcqRel);
        }
    };
    match std::thread::Builder::new().name("quatrelle-agent-pictures".into()).spawn(worker) {
        Ok(_) => Some(tx),
        Err(e) => {
            log::warn!("AI agents: no thread to make pictures of the window on ({e})");
            None
        }
    }
}

/// A picture of the window taken, as egui-wgpu hands it over (on the window's thread): passed
/// on to be encoded, nothing more done here.
fn picture_taken(shots: &AtomicUsize, encoding: &AtomicUsize, pictures: &Sender<Picture>, req: ControlRequest, image: Arc<egui::ColorImage>) {
    encoding.fetch_add(1, Ordering::AcqRel);
    shots.fetch_sub(1, Ordering::AcqRel);
    if let Err(std::sync::mpsc::SendError((req, _))) = pictures.send((req, image)) {
        encoding.fetch_sub(1, Ordering::AcqRel);
        reply(&req, Err("the thread that makes pictures of the window is gone".into()));
    }
}

/// A picture of the window as the agent has it: PNG in base64, and its size.
fn encoded(image: &egui::ColorImage) -> Result<Value, String> {
    png(image).map(|(data, w, h)| json!({"png": base64(&data), "width": w, "height": h}))
}

/// A picture of the window as PNG, and its size.
fn png(image: &egui::ColorImage) -> Result<(Vec<u8>, usize, usize), String> {
    let [w, h] = image.size;
    let rgba: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let buffer = image::RgbaImage::from_raw(u32::try_from(w).map_err(|e| e.to_string())?, u32::try_from(h).map_err(|e| e.to_string())?, rgba)
        .ok_or("the picture's size doesn't match its pixels")?;
    let mut out = std::io::Cursor::new(Vec::new());
    buffer.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((out.into_inner(), w, h))
}

/// Standard base64 with padding (RFC 4648), as MCP's image content carries a picture.
/// Frames go on while a picture of the window is on its way: egui-wgpu reads it back only at a
/// later frame, and an idle window drew none until its next idle frame, twenty seconds on.
fn keep_painting(shots: &AtomicUsize, ctx: &egui::Context) {
    if shots.load(Ordering::Acquire) > 0 {
        ctx.request_repaint_after(Duration::from_millis(30));
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            let c = T.get(((n >> shift) & 63) as usize).copied().unwrap_or(b'=');
            out.push(if i <= chunk.len() { char::from(c) } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_rfc_4648_says() {
        for (data, want) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(data), want);
        }
    }

    /// Turned off, nothing of the channel stays in the data folder: no connection file, no token,
    /// and no process file beside the token. Nor does what a Quatrelle that crashed left.
    #[test]
    fn the_channel_leaves_no_files_behind() {
        let dir = std::env::temp_dir().join(format!("quatrelle-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let left = |dir: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let ctx = egui::Context::default();
        let mut c = Channel::new(Some(dir.clone()));
        c.start(&ctx);
        assert!(c.listening.is_some() && !c.failed);
        assert_eq!(left(&dir), ["agent-connection.json", "agent-control.pid", "agent-control.token"]);
        c.stop();
        assert_eq!(left(&dir), Vec::<String>::new());
        // Crashed while listening: the connection file names a port no one listens on any more.
        c.start(&ctx);
        if let Some(l) = c.listening.take() {
            let port = l.stop.port();
            l.stop.stop();
            // A crashed Quatrelle's port is closed. `stop` waits two seconds at most for that, and
            // on a busy machine the port can still take a connection after it returns: it would
            // then be read as a live Quatrelle's.
            let until = Instant::now() + Duration::from_secs(20);
            while probe(port, PROBE_TIMEOUT) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        assert_eq!(left(&dir).len(), 3);
        let _ = Channel::new(Some(dir.clone()));
        assert_eq!(left(&dir), Vec::<String>::new());

        // Another Quatrelle on the folder lets agents in already (it listens): its files stay as
        // they are, and this one doesn't listen.
        let theirs = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = theirs.local_addr().unwrap().port();
        let mine = Connection::new(port, dir.join(TOKEN_FILE), "Quatrelle");
        write_connection(&dir, &Connection { pid: mine.pid.wrapping_add(1), ..mine }).unwrap();
        std::fs::write(dir.join(TOKEN_FILE), "theirs").unwrap();
        let mut second = Channel::new(Some(dir.clone()));
        second.start(&ctx);
        assert!(second.listening.is_none() && second.failed);
        assert_eq!(std::fs::read_to_string(dir.join(TOKEN_FILE)).unwrap(), "theirs");
        assert_eq!(read_connection(&dir).unwrap().map(|c| c.port), Some(port));
        drop(theirs);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// A picture waiting has the window drawn again soon; none waiting, nothing more is asked.
    #[test]
    fn a_picture_on_its_way_keeps_the_window_drawing() {
        let ctx = egui::Context::default();
        let asked: Arc<std::sync::Mutex<Vec<Duration>>> = Arc::default();
        let noted = asked.clone();
        ctx.set_repaint_observer(move |r| noted.lock().unwrap().push(r.delay));
        let shots = AtomicUsize::new(0);
        keep_painting(&shots, &ctx);
        assert!(asked.lock().unwrap().is_empty(), "nothing waiting");
        shots.store(1, Ordering::Release);
        keep_painting(&shots, &ctx);
        assert_eq!(*asked.lock().unwrap(), [Duration::from_millis(30)], "a picture on its way");
    }

    /// A read handed to the worker comes back answered, off the window's thread: the worker gets
    /// its own session over the shared store, with the accounts kept from agents as they are now.
    #[test]
    fn a_read_goes_to_the_worker_and_comes_back_answered() {
        let mut reads = spawn_reads(Store::memory());
        assert_eq!(reads.pending, 0);
        let (req, _rx) = ControlRequest::new("agents.read", json!({"tool": "list_accounts", "args": {}}));
        reads.tx.send(ReadJob { req, clock: Clock::default(), hidden: vec!["kept".into()] }).unwrap();
        reads.pending += 1;
        let (answered, result) = reads.rx.recv_timeout(Duration::from_secs(30)).expect("the worker answers");
        assert_eq!(answered.method, "agents.read");
        let result = result.expect("an empty store reads as no accounts");
        assert!(result.as_array().is_some_and(|a| a.is_empty()), "{result}");
        drop(reads.tx);
    }

    /// A read the worker answered is noted in File › Info › What AI agents did, as one the
    /// window answers itself is (they were left out once reads left the window's thread).
    #[test]
    fn a_read_by_the_worker_is_noted_in_what_agents_did() {
        let store = Store::memory();
        let s = Session::open(Some(store.clone()), Clock::default());
        let mut app = MailApp::new(s, Box::new(quatrelle_ui_egui::NullBackend), Box::new(quatrelle_ui_egui::NullServices(0)));
        let ctx = egui::Context::default();
        let mut c = Channel::new(None);
        let mut reads = spawn_reads(store);
        let (req, _rx) = ControlRequest::new("agents.read", json!({"tool": "list_accounts", "args": {}}));
        reads.tx.send(ReadJob { req, clock: Clock::default(), hidden: Vec::new() }).unwrap();
        reads.pending += 1;
        c.reads = Some(reads);
        let until = Instant::now() + Duration::from_secs(10);
        while c.reads.as_ref().is_some_and(|r| r.pending > 0) && Instant::now() < until {
            c.follow(&mut app, &ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(c.reads.as_ref().map(|r| r.pending), Some(0), "answered");
        let noted: Vec<(String, quatrelle_ui_egui::AgentOutcome)> = app.agents_log().map(|l| (l.what.clone(), l.outcome.clone())).collect();
        assert_eq!(noted, [("list_accounts".to_string(), quatrelle_ui_egui::AgentOutcome::Read)]);
    }

    /// A read writes nothing in the cache it shares with the window, nor starts anything: no
    /// account started, no Outbox handed over, no folder counted again and its list written over
    /// (a folder the window made meanwhile would be lost from it).
    #[test]
    fn a_read_writes_nothing_in_the_cache() {
        let store = Store::memory();
        assert!(quatrelle_engine::sample::seed_if_empty(&store, 1_791_979_200).unwrap());
        // Counts on the disk that aren't the folders': a session that starts counts them again.
        let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
        let mut folders = store.load_folders(account).unwrap();
        for f in &mut folders {
            f.total = f.total.wrapping_add(7);
            f.unread = f.unread.wrapping_add(3);
        }
        store.save_folders(account, &folders).unwrap();
        let before = store.snapshot(|_| true);
        let reads = spawn_reads(store.clone());
        let read = |tool: &str, args: Value| -> Value {
            let (req, _rx) = ControlRequest::new("agents.read", json!({"tool": tool, "args": args}));
            reads.tx.send(ReadJob { req, clock: Clock::new(1_791_979_200, 0), hidden: Vec::new() }).unwrap();
            let (_, answer) = reads.rx.recv_timeout(Duration::from_secs(30)).expect("the worker answers");
            answer.unwrap_or_else(|e| panic!("{tool}: {e}"))
        };
        read("list_accounts", json!({}));
        let listed = read("list_messages", json!({"account": account}));
        let key = listed["messages"][0]["key"].as_str().expect("a message").to_string();
        read("read_message", json!({"key": key}));
        read("search_mail", json!({"query": "the"}));
        read("list_events", json!({}));
        read("list_tasks", json!({}));
        // The address book read whole, which a session that saves writes out.
        let people = read("find_people", json!({"query": "a"}));
        let email = people[0]["email"].as_str().expect("someone").to_string();
        read("everything_with", json!({"email": email}));
        let after = store.snapshot(|_| true);
        let changed: Vec<&String> = after.iter().filter(|(p, v)| !before.iter().any(|(q, w)| q == p && w == v)).map(|(p, _)| p).collect();
        assert!(changed.is_empty() && before.len() == after.len(), "written by a read: {changed:?}");
    }

    /// A picture of a 4K window leaves the window's thread at once (egui-wgpu hands it over
    /// there): the very picture is passed on, uncopied and unanswered, and its PNG and base64
    /// are made on the pictures' thread, which answers. Shown by what is handed over, not timed:
    /// a shared runner can stall any thread past a time limit.
    #[test]
    fn a_picture_of_the_window_is_encoded_off_its_thread() {
        let image = egui::ColorImage::filled([3840, 2160], egui::Color32::from_rgb(20, 90, 160));
        let image = Arc::new(image);
        let shots = AtomicUsize::new(1);
        let encoding = Arc::new(AtomicUsize::new(0));
        let (handed, held) = channel::<Picture>();
        let (req, rx) = ControlRequest::new("ui.screenshot", json!({}));
        picture_taken(&shots, &encoding, &handed, req, Arc::clone(&image));
        assert_eq!(shots.load(Ordering::Acquire), 0);
        assert_eq!(encoding.load(Ordering::Acquire), 1, "counted as being encoded");
        let (req, passed) = held.try_recv().expect("handed over before it returns");
        assert!(Arc::ptr_eq(&passed, &image), "the very picture, not a copy");
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)), "nothing answered on the window's thread");
        let pictures = spawn_pictures(Arc::clone(&encoding)).expect("a thread");
        pictures.send((req, passed)).expect("the pictures' thread");
        let answer = rx.recv_timeout(Duration::from_secs(120)).expect("answered");
        let size = (answer["result"]["width"].as_u64(), answer["result"]["height"].as_u64());
        assert_eq!(size, (Some(3840), Some(2160)), "{}", answer.to_string().chars().take(200).collect::<String>());
    }
}
