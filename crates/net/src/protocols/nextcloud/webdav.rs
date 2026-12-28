// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's files on their Nextcloud, over WebDAV (`<base>/remote.php/dav/files/<user>/<path>`),
//! and a file shared in a Talk conversation ([`Nextcloud::talk_share`]).
//!
//! What is hostile here: a path, a name and a size come from the server or from a message.
//! * A path is refused unless it is made of plain segments (no `..`, no `.`, no empty one, no
//!   control character, no backslash), at most [`MAX_PATH`] bytes; each segment is encoded.
//! * A download is at most [`MAX_DOWNLOAD`] bytes: its `Content-Length` is looked at before a byte
//!   is read, and the bytes are counted as they come whatever it said (a body with no length, or a
//!   longer one, is cut at the cap). A file that went wrong, or past the cap, is removed.
//! * What is written is the user's alone (0600), under a name made safe with `sanitize_filename`,
//!   never over a file that was there (a numbered name instead, ` (2)` up to ` (99)`).
//! * Nothing follows a redirect with the app password: a redirected download is refused.
//! * An upload is at most [`MAX_UPLOAD`] bytes, sent as it is read (never held whole), and never
//!   replaces a file (`If-None-Match: *`). When its answer is lost, the file is looked for once.
//! * Nothing is deleted but a file put here under a name made at random, before it was shared
//!   (`webdav/folders.rs`).
//! * Every transfer has a time limit for the whole of it, so a server that trickles can't hold a
//!   thread. The log names the request and the status, never a path or a name.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use quatrelle_mime::sanitize_filename;
use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Place, valid_token};

use super::*;
use crate::dav::multistatus;
use crate::stream::{self, Stream};

mod folders;

pub use folders::FEDERATED_FILES;
pub(super) use folders::draft_name;

/// The most a download takes: 512 MiB.
pub const MAX_DOWNLOAD: u64 = quatrelle_model::pim::talk::FILE_MAX_DOWNLOAD;
/// The most an upload takes: 100 MiB.
pub const MAX_UPLOAD: u64 = quatrelle_model::pim::talk::FILE_MAX_UPLOAD;
/// How long a whole transfer may take.
const TRANSFER_WITHIN: Duration = Duration::from_secs(30 * 60);
/// How long a file fetched to be used at once (a sound listened to) may take.
const FETCH_WITHIN: Duration = Duration::from_secs(10 * 60);
/// The longest answer read to a request that carries no file (a listing of one name).
const MAX_DAV_ANSWER: usize = 1 << 20;
/// The longest path taken, in bytes.
const MAX_PATH: usize = 4096;
/// The longest segment of a path taken, in bytes (what file systems take).
const MAX_SEGMENT: usize = 255;
/// A name taken is tried again with ` (2)` up to ` (99)`.
pub const NUMBERED_MAX: u32 = 99;

/// The segments of `path` (the user's, from their root, a leading `/` allowed), when each is plain.
pub(crate) fn dav_segments(path: &str) -> Result<Vec<&str>, NextcloudError> {
    let refused = || NextcloudError::Failed("This file's place on the server can't be used".into());
    let rel = path.strip_prefix('/').unwrap_or(path);
    if rel.is_empty() || path.len() > MAX_PATH || path.chars().any(char::is_control) {
        return Err(refused());
    }
    let segments: Vec<&str> = rel.split('/').collect();
    if segments.iter().any(|s| s.is_empty() || *s == "." || *s == ".." || s.len() > MAX_SEGMENT || s.contains('\\')) {
        return Err(refused());
    }
    Ok(segments)
}

impl Nextcloud {
    /// The address of the user's files (`<base>/remote.php/dav/files/<user>`, no trailing slash).
    pub(super) fn dav_root(&self) -> Result<String, NextcloudError> {
        Ok(format!("{}/remote.php/dav/files/{}", self.base, pct(self.dav_user()?)))
    }

    /// Who the user's files are named by: their own id; the login does only until it is known (a
    /// token's client always has it).
    pub(super) fn dav_user(&self) -> Result<&str, NextcloudError> {
        match (self.user_id.as_deref(), self.auth.as_ref().ok_or(NextcloudError::SignIn)?) {
            (Some(id), _) => Ok(id),
            (None, Sign::App { login, .. }) => Ok(login),
            (None, Sign::Token { .. }) => Err(NextcloudError::SignIn),
        }
    }

    /// The address of `path` among the user's files.
    pub(super) fn dav_url(&self, path: &str) -> Result<String, NextcloudError> {
        let mut url = self.dav_root()?;
        for segment in dav_segments(path)? {
            url.push('/');
            url.push_str(&pct(segment));
        }
        Ok(url)
    }

    /// A request to the user's files, signed in; `within` is the time it may take.
    pub(super) fn dav_request(&self, method: &str, url: &str, max: usize) -> Result<Request, NextcloudError> {
        let authorization = self.authorization().ok_or(NextcloudError::SignIn)?;
        let mut req = Request::get(url, max).header("Authorization", &authorization);
        req.method = method.into();
        Ok(req)
    }

    /// Whether `path` is there (`PROPFIND` of itself alone).
    pub fn dav_exists(&self, path: &str) -> Result<bool, NextcloudError> {
        let req = self.dav_request("PROPFIND", &self.dav_url(path)?, MAX_DAV_ANSWER)?.header("Depth", "0");
        let r = self.send(&req, "webdav look")?;
        match r.status {
            200 | 207 => Ok(true),
            404 => Ok(false),
            _ => Err(dav_error(&r)),
        }
    }

    /// Whether the file `path` is there with `len` bytes; false when it can't be known.
    pub(super) fn dav_holds(&self, path: &str, len: u64) -> bool {
        let look = || {
            let req = self.dav_request("PROPFIND", &self.dav_url(path)?, MAX_DAV_ANSWER)?.header("Depth", "0");
            self.send(&req, "webdav look")
        };
        let Some(r) = look().ok().filter(|r| matches!(r.status, 200 | 207)) else { return false };
        let items = multistatus(&String::from_utf8_lossy(&r.body));
        let said = |i: &crate::dav::Item| i.props.get("getcontentlength").and_then(|v| v.trim().parse::<u64>().ok());
        matches!(items.as_slice(), [only] if said(only) == Some(len))
    }

    /// The folder `path` made (`MKCOL`); one that is there already is as good.
    pub fn dav_mkcol(&self, path: &str) -> Result<(), NextcloudError> {
        let req = self.dav_request("MKCOL", &self.dav_url(path)?, MAX_DAV_ANSWER)?;
        let r = self.send(&req, "webdav folder")?;
        match r.status {
            200..=299 | 405 => Ok(()),
            _ => Err(dav_error(&r)),
        }
    }

    /// The file `from` put at `path`, at most `max` bytes (and [`MAX_UPLOAD`] at the most), never
    /// over a file that is there. [`NextcloudError::TooBig`] past the cap, before it is read whole.
    pub fn dav_put(&self, path: &str, from: &Path, max: u64) -> Result<(), NextcloudError> {
        let max = max.min(MAX_UPLOAD);
        let file = File::open(from).map_err(unreadable)?;
        let meta = file.metadata().map_err(unreadable)?;
        if !meta.is_file() {
            return Err(NextcloudError::Failed("This isn't a file".into()));
        }
        if meta.len() > max {
            return Err(NextcloudError::TooBig);
        }
        self.dav_put_from(path, file, meta.len(), max)
    }

    /// [`dav_put`](Self::dav_put) of the `len` bytes `from` reads (at most `max`): sent as they
    /// are read, a piece at a time, never held whole. A file that ends sooner or goes on longer
    /// than `len` (changed while it was sent) is stopped before its last piece.
    pub(crate) fn dav_put_from(&self, path: &str, from: impl Read, len: u64, max: u64) -> Result<(), NextcloudError> {
        if len > max {
            return Err(NextcloudError::TooBig);
        }
        let url_text = self.dav_url(path)?;
        let url = Url::parse(&url_text).map_err(failed)?;
        let req = self.dav_request("PUT", &url_text, MAX_DAV_ANSWER)?.header("Content-Type", "application/octet-stream").header("If-None-Match", "*");
        let until = Instant::now().checked_add(TRANSFER_WITHIN).ok_or_else(|| NextcloudError::Failed("No time for an upload".into()))?;
        let (read, broke) = (Cell::new(0u64), Cell::new(None));
        let watched = Watched { inner: from, read: &read, broke: &broke };
        let sent = stream::tcp_within(&url.host, url.port, until)
            .and_then(
                |sock| if url.https { stream::tls_within(sock, &url.host, until) } else { Ok(Stream::PlainWithin(stream::Timed::new(sock, until))) },
            )
            .and_then(|mut s| http::exchange_from(&mut s, &req, &url, watched, len));
        // The file's own failures are said as the file's, never as the network's.
        if let Some(kind) = broke.get() {
            return Err(unreadable(io::Error::from(kind)));
        }
        if matches!(&sent, Err(NetError::Protocol(_))) && read.get() != len {
            return Err(NextcloudError::Failed("The file changed while it was sent".into()));
        }
        let r = match self.answered(&req, "webdav upload", sent) {
            // The whole of it went and the answer was lost. No file was there before (the server
            // refuses to replace one): one of its length is this one, not to be put again.
            Err(NextcloudError::Network(_)) if read.get() == len && self.dav_holds(path, len) => {
                log::info!("nextcloud: webdav upload: its answer was lost, the file is there");
                return Ok(());
            }
            r => r?,
        };
        match r.status {
            200..=299 => Ok(()),
            412 => Err(NextcloudError::Failed("A file of that name is on the server already".into())),
            _ => Err(dav_error(&r)),
        }
    }

    /// The file at `path` saved as `to`, readable by the user alone: its size. At most `max`
    /// bytes ([`MAX_DOWNLOAD`] at the most), else [`NextcloudError::TooBig`]. The body goes to a
    /// new file beside `to`, put in its place once whole: a download that fails (refused, past
    /// its cap, cut) leaves a file the user had at `to` as it was, and nothing beside it.
    pub fn dav_get(&self, path: &str, to: &Path, max: u64) -> Result<u64, NextcloudError> {
        let (file, temp) = temp_beside(to).map_err(unwritable)?;
        mark_from_internet(&temp);
        let mut partial = Partial(Some(temp.clone()));
        // `file` is closed when the transfer is over, before it is moved.
        let got = self.stream_to(path, file, max.min(MAX_DOWNLOAD), TRANSFER_WITHIN)?;
        // `rename` replaces the file there (MoveFileExW with MOVEFILE_REPLACE_EXISTING on
        // Windows); when it can't (a file held open), `partial` takes the new one away.
        std::fs::rename(&temp, to).map_err(unwritable)?;
        partial.0 = None;
        Ok(got)
    }

    /// The file at `path` saved in `dir` under `name` made safe, with a number when that is taken
    /// ([`NUMBERED_MAX`]), never over a file there: where it was saved.
    pub fn dav_get_in(&self, path: &str, dir: &Path, name: &str, max: u64) -> Result<PathBuf, NextcloudError> {
        let (file, at) = create_beside(dir, name).map_err(unwritable)?;
        mark_from_internet(&at);
        self.fetch(path, file, &at, max)?;
        Ok(at)
    }

    /// The body of the file at `path` into `file` (at `at`, removed if the transfer fails).
    fn fetch(&self, path: &str, file: File, at: &Path, max: u64) -> Result<u64, NextcloudError> {
        let mut partial = Partial(Some(at.to_path_buf()));
        let got = self.stream_to(path, file, max.min(MAX_DOWNLOAD), TRANSFER_WITHIN)?;
        partial.0 = None;
        Ok(got)
    }

    /// The file at `path` in memory, at most `max` bytes ([`MAX_DOWNLOAD`] at the most) counted as
    /// they come, else [`NextcloudError::TooBig`]: nothing is written on the disk.
    pub fn dav_get_bytes(&self, path: &str, max: u64) -> Result<Vec<u8>, NextcloudError> {
        let mut bytes = Vec::new();
        self.stream_to(path, &mut bytes, max.min(MAX_DOWNLOAD), TRANSFER_WITHIN)?;
        Ok(bytes)
    }

    /// [`dav_get_bytes`](Self::dav_get_bytes), given up at the next bytes that come once `stop`
    /// is set, and after [`FETCH_WITHIN`] whatever comes.
    pub(crate) fn dav_get_bytes_until(&self, path: &str, max: u64, stop: &AtomicBool) -> Result<Vec<u8>, NextcloudError> {
        let mut bytes = Vec::new();
        self.stream_to(path, Stoppable { out: &mut bytes, stop }, max.min(MAX_DOWNLOAD), FETCH_WITHIN)?;
        Ok(bytes)
    }

    /// The body of the file at `path` into `out`, at most `max` bytes and for `within` at the
    /// most: how many were written.
    fn stream_to(&self, path: &str, out: impl Write, max: u64, within: Duration) -> Result<u64, NextcloudError> {
        let url_text = self.dav_url(path)?;
        let url = Url::parse(&url_text).map_err(failed)?;
        let origin = url.origin();
        let until = Instant::now().checked_add(within).ok_or_else(|| NextcloudError::Failed("No time for a download".into()))?;
        let sock = stream::tcp_within(&url.host, url.port, until).map_err(failed)?;
        let mut s = if url.https {
            stream::tls_within(sock, &url.host, until).map_err(failed)?
        } else {
            Stream::PlainWithin(stream::Timed::new(sock, until))
        };
        let req = self.dav_request("GET", &url_text, usize::try_from(max).unwrap_or(usize::MAX))?;
        let (too_big, written) = (Cell::new(false), Cell::new(0u64));
        let got = http::exchange_into(&mut s, &req, &url, |head: &Response| {
            if head.status != 200 {
                return Ok(None);
            }
            let said = head.header("Content-Length").and_then(|l| l.trim().parse::<u64>().ok());
            if said.is_some_and(|n| n > max) {
                too_big.set(true);
                return Err(NetError::Protocol("a file past its cap".into()));
            }
            Ok(Some(Counted { out, max, written: &written, too_big: &too_big }))
        });
        match got {
            Ok(head) if head.status == 200 => {
                log::info!("nextcloud: webdav download at {origin}, app password: HTTP 200, {} bytes", written.get());
                Ok(written.get())
            }
            Ok(head) => {
                log::info!("nextcloud: webdav download at {origin}, app password: HTTP {}", head.status);
                let answer = Response { status: head.status, headers: head.headers, body: Vec::new(), head_at: None, url: None };
                Err(match answer.status {
                    301 | 302 | 303 | 307 | 308 => NextcloudError::Failed("Nextcloud sent the download elsewhere; it wasn't followed".into()),
                    _ => dav_error(&answer),
                })
            }
            Err(e) => {
                log::info!("nextcloud: webdav download at {origin} failed: {e}");
                Err(match &e {
                    _ if too_big.get() => NextcloudError::TooBig,
                    NetError::Protocol(m) if m.starts_with("the download is larger") => NextcloudError::TooBig,
                    e => failed_download(e),
                })
            }
        }
    }

    /// The file at `path` shared in the conversation `token` (`shareType=10`), saying
    /// `reference` so that its message can be found again, and what `meta` says of it.
    pub fn talk_share(&self, token: &str, path: &str, reference: &str, meta: &ShareMeta) -> Result<(), NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let place = format!("/{}", dav_segments(path)?.join("/"));
        let mut fields = vec![("shareType", "10"), ("shareWith", token), ("path", place.as_str()), ("referenceId", reference)];
        let meta = meta.written();
        if let Some(meta) = &meta {
            fields.push(("talkMetaData", meta));
        }
        match self.ocs("POST", "apps/files_sharing/api/v1/shares", &fields, WITHIN) {
            // The waiting room of a conversation: an answer to other calls, a refusal of this one.
            Ok(Answer { status: 412, .. }) => Err(NextcloudError::Refused { status: 412, message: "412".into() }),
            Ok(_) => Ok(()),
            Err(NextcloudError::Refused { status: 413, .. }) => Err(NextcloudError::TooBig),
            Err(e) => Err(e),
        }
    }
}

/// What a share in a conversation says of the message it makes (Talk's `talkMetaData`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShareMeta {
    /// A voice message. The server keeps it one only for a file named `.mp3` or `.wav`.
    pub voice: bool,
    /// The words that go with the file.
    pub caption: Option<String>,
    /// What it answers, the thread it is in or begins, and whether anyone is notified.
    pub place: Place,
}

impl ShareMeta {
    /// As Talk reads it, in JSON; none when there's nothing to say.
    fn written(&self) -> Option<String> {
        let mut meta = serde_json::Map::new();
        if self.voice {
            meta.insert("messageType".into(), "voice-message".into());
        }
        let place = self.place.clone().kept();
        if let Some(id) = place.reply_to {
            meta.insert("replyTo".into(), id.into());
        }
        if let Some(id) = place.thread_sent() {
            meta.insert("threadId".into(), id.into());
        }
        if let Some(title) = place.title_sent() {
            meta.insert("threadTitle".into(), title.into());
        }
        if let Some(caption) = self.caption.as_deref().filter(|c| !c.trim().is_empty()) {
            meta.insert("caption".into(), caption.into());
        }
        if place.silent {
            meta.insert("silent".into(), true.into());
        }
        (!meta.is_empty()).then(|| serde_json::Value::Object(meta).to_string())
    }
}

/// Where a body goes until `stop` is set: the next bytes are then refused, which ends the transfer.
struct Stoppable<'a, W: Write> {
    out: W,
    stop: &'a AtomicBool,
}

impl<W: Write> Write for Stoppable<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::SeqCst) { Err(io::Error::other("no longer wanted")) } else { self.out.write(buf) }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A file being sent: the bytes read from it counted, and the kind of a failure to read it
/// noted (said as the file's, not the network's).
struct Watched<'a, R: Read> {
    inner: R,
    read: &'a Cell<u64>,
    broke: &'a Cell<Option<io::ErrorKind>>,
}

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.inner.read(buf) {
            Ok(n) => {
                self.read.set(self.read.get().saturating_add(u64::try_from(n).unwrap_or(u64::MAX)));
                Ok(n)
            }
            Err(e) => {
                if e.kind() != io::ErrorKind::Interrupted {
                    self.broke.set(Some(e.kind()));
                }
                Err(e)
            }
        }
    }
}

/// Where a body goes: a file or memory, its bytes counted, and not one past `max` written.
struct Counted<'a, W: Write> {
    out: W,
    max: u64,
    written: &'a Cell<u64>,
    too_big: &'a Cell<bool>,
}

impl<W: Write> Write for Counted<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let after = self.written.get().saturating_add(u64::try_from(buf.len()).unwrap_or(u64::MAX));
        if after > self.max {
            self.too_big.set(true);
            return Err(io::Error::other("a file past its cap"));
        }
        let n = self.out.write(buf)?;
        self.written.set(self.written.get().saturating_add(u64::try_from(n).unwrap_or(u64::MAX)));
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The file being written: removed unless it is kept (a failure, the cap, a panic).
struct Partial(Option<PathBuf>);

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Readable by the user alone, where that means something.
fn private(options: &mut OpenOptions) {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    #[cfg(not(unix))]
    let _ = options;
}

/// A new file in `dir` for `name` (made safe), numbered when taken, never over what is there
/// (`create_new`), readable by the user alone.
fn create_beside(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let safe = sanitize_filename(name);
    for n in 1..=NUMBERED_MAX {
        let path = dir.join(numbered(&safe, n));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        private(&mut options);
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "every numbered name is taken"))
}

/// A new file beside `to` for its download (`to`'s name, cut, then `.part`, numbered when
/// taken), readable by the user alone: never a file that is there already.
pub(crate) fn temp_beside(to: &Path) -> io::Result<(File, PathBuf)> {
    let name = to.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let stem: String = name.to_string_lossy().chars().take(180).collect();
    for n in 1..=NUMBERED_MAX {
        let path = to.with_file_name(if n < 2 { format!("{stem}.part") } else { format!("{stem}.{n}.part") });
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        private(&mut options);
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "every numbered name is taken"))
}

/// `name` with ` (n)` before its extension, from 2 on; the cut keeps it a safe name.
pub(crate) fn numbered(name: &str, n: u32) -> String {
    if n < 2 {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 16 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let tail = format!(" ({n}){ext}");
    let room = 180usize.saturating_sub(tail.chars().count());
    let stem: String = stem.chars().take(room).collect();
    sanitize_filename(&format!("{stem}{tail}"))
}

/// Windows' mark that a file came from the internet, set before a byte is written (Office opens it
/// in Protected View). Best effort; nothing elsewhere.
fn mark_from_internet(path: &Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\nZoneId=3\n");
    }
}

fn unwritable(e: io::Error) -> NextcloudError {
    let why = if e.kind() == io::ErrorKind::AlreadyExists { "every numbered name is taken" } else { "it can't be written there" };
    NextcloudError::Failed(format!("The file couldn't be saved: {why}"))
}

/// A download that stopped: the network, or what is wrong with the file.
fn failed_download(e: &NetError) -> NextcloudError {
    match e {
        NetError::Io(io) if io.kind() == io::ErrorKind::Other => NextcloudError::Failed("The file couldn't be saved".into()),
        NetError::Io(_) | NetError::Closed(_) | NetError::Tls(_) => NextcloudError::Network(e.to_string()),
        e => NextcloudError::Failed(e.to_string()),
    }
}

/// Why the user's files said no: 401 a sign-in to make again, 404 a file that isn't there, 413 too
/// big, 507 no room, 429 and 503 busy; the rest by status (a WebDAV answer is XML: none of its
/// words are kept).
pub(super) fn dav_error(r: &Response) -> NextcloudError {
    match r.status {
        401 => NextcloudError::SignIn,
        413 => NextcloudError::TooBig,
        429 | 503 => NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).map(|n| n.min(3600)) },
        404 => NextcloudError::Refused { status: 404, message: "This file isn't on the server".into() },
        409 => NextcloudError::Refused { status: 409, message: "A folder is missing on the server".into() },
        423 => NextcloudError::Refused { status: 423, message: "The file is locked on the server".into() },
        507 => NextcloudError::Refused { status: 507, message: "There isn't enough room on the server".into() },
        status => NextcloudError::Refused { status, message: status.to_string() },
    }
}

#[cfg(test)]
mod tests;

/// A file of the computer that couldn't be read, in words.
fn unreadable(e: io::Error) -> NextcloudError {
    NextcloudError::Failed(format!("The file couldn't be read: {}", e.kind()))
}
