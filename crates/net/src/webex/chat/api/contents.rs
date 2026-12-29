// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file's name, type and size (`HEAD`), its bytes, and a message sent with one.
//!
//! The token goes to the API's own `contents/<id>` and nowhere else: an address a message gives is asked
//! only when it is one of those, and a redirect to anywhere else, the API's other pages included, is
//! followed without it, for good. What an answer says of a name is made safe before anyone sees it, and
//! what it says of a length is never believed: the bytes are counted.
//!
//! The bytes go by a [`Line`], on a thread of its own: nothing of the worker waits for them.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_mime::rich::webex::webex_write;
use quatrelle_mime::{mime_from_name, part_name};
use quatrelle_model::WebexError;
use quatrelle_model::pim::teams::FileWhy;
use quatrelle_model::pim::webex::assumed::{CONTENTS, FILE_FIELD, FILE_INFECTED, FILE_NAMED_BY, FILE_SCANNING, FILE_UNSCANNABLE, UNSCANNED};
use quatrelle_model::pim::webex::{WEBEX_FILE_MAX, WEBEX_PICTURE_MAX, webex_id_ok};
use serde_json::Value;

use super::super::outbox::{OutFile, OutRecord, changed_at};
use super::super::worker::Clock;
use super::{Api, ApiError};
use crate::NetError;
use crate::http::{self, Request, Response, Url, multipart};
use crate::nextcloud::temp_beside;
use crate::teams::files::{Out, Partial, create, mark_from_internet, saved_name, transfer};
use crate::webex::access::{Shared, SharedAccess, locked};
use crate::webex::{CallError, Client, signed};

/// The most redirects followed.
const HOPS: usize = 5;
/// The longest answer read to a message sent.
const MAX_ANSWER: usize = 4 << 20;
/// The most parameters of a header looked at.
const PARAMETERS: usize = 32;

/// What Webex says of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::webex::chat) struct Said {
    /// Its name made safe, none when it isn't said.
    pub(in crate::webex::chat) name: Option<String>,
    pub(in crate::webex::chat) size: Option<u64>,
    pub(in crate::webex::chat) mime: Option<String>,
}

/// What asking what a file is came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::webex::chat) enum Head {
    Said(Said),
    /// The antivirus is at it: how many seconds to wait, when Webex says.
    Later(Option<u64>),
    /// Nothing, about this file alone.
    Nothing,
}

/// Why a file wasn't fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::webex::chat) enum NotFetched {
    /// Something that says how the connection stands.
    Api(ApiError),
    /// The antivirus is at it: how many seconds to wait, when Webex says.
    Scanning(Option<u64>),
    /// About this file alone, with the status Webex refused it by.
    Why(FileWhy, Option<String>),
}

impl From<WebexError> for NotFetched {
    fn from(e: WebexError) -> NotFetched {
        NotFetched::Api(CallError::from(e).into())
    }
}

/// Where a file goes.
#[derive(Clone, Debug)]
pub(in crate::webex::chat) enum Place {
    /// Where the user chose, in the place of what is there once it is whole.
    At(PathBuf),
    /// In this folder, under this name, or the one Webex says when it is empty; never over a file.
    In(PathBuf, String),
}

/// What a thread that carries a file is given.
pub(in crate::webex::chat) struct Line {
    base: String,
    /// Says which addresses are the API's.
    own: Client<Shared>,
    sign_in: Shared,
    access: SharedAccess,
    clock: Arc<dyn Clock>,
    /// The worker ended: nothing more goes nor comes.
    stop: Arc<AtomicBool>,
}

/// A header's parameters (`attachment; filename="a \"b\".pdf"; size=3`), what comes before them left out.
fn parameters(value: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let (mut quoted, mut escaped) = (false, false);
    for c in value.chars() {
        let Some(last) = parts.last_mut() else { break };
        match c {
            c if escaped => {
                last.push(c);
                escaped = false;
            }
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                if parts.len() > PARAMETERS {
                    break;
                }
                parts.push(String::new());
            }
            c => last.push(c),
        }
    }
    let pair = |p: &String| p.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()));
    parts.iter().skip(1).filter_map(pair).collect()
}

/// The name of a file by the header that says it, made safe to show and to save under.
pub(in crate::webex::chat) fn named_by(header: &str) -> Option<String> {
    let params = parameters(header);
    // The one that says how it is written first (RFC 6266 §4.3).
    let (extended, plain): (Vec<_>, Vec<_>) = params.into_iter().partition(|(k, _)| k.contains('*'));
    let name = part_name(&extended, &[]).or_else(|| part_name(&plain, &[]))?;
    // Nothing left of it but what stands for a name.
    name.chars().any(char::is_alphanumeric).then(|| saved_name(&name, 1))
}

/// What the headers of an answer say of its file.
fn said(headers: &[(String, String)]) -> Said {
    let value = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
    let plain = |m: &&str| m.len() < 128 && m.matches('/').count() == 1 && m.bytes().all(|b| b.is_ascii_graphic());
    Said {
        name: value(FILE_NAMED_BY).and_then(named_by),
        size: value("Content-Length").and_then(|v| v.parse().ok()),
        mime: value("Content-Type").and_then(|v| v.split(';').next()).map(str::trim).filter(plain).map(str::to_ascii_lowercase),
    }
}

/// How many seconds an answer says to wait.
fn wait_of(r: &[(String, String)]) -> Option<u64> {
    r.iter().find(|(k, _)| k.eq_ignore_ascii_case("Retry-After")).and_then(|(_, v)| v.trim().parse().ok())
}

/// Whether `address` is a file's: the API's `contents/`, an id, and no more. No other gets the token.
fn is_file(own: &Client<Shared>, address: &str) -> bool {
    own.is_file(address) && address.rsplit_once(&format!("/{CONTENTS}")).is_some_and(|(_, id)| webex_id_ok(id))
}

impl Api {
    /// What Webex says of the file at `address`, as a message gives it, without its bytes. An address
    /// that isn't a file's of the API is never asked.
    pub(in crate::webex::chat) fn file_said(&mut self, address: &str) -> Result<Head, ApiError> {
        if !is_file(&self.client, address) {
            return Err(ApiError::Damaged);
        }
        let head = self.client.file_head(address)?;
        Ok(match head.status {
            200..=299 | FILE_INFECTED | FILE_UNSCANNABLE => Head::Said(said(&head.headers)),
            FILE_SCANNING => Head::Later(wait_of(&head.headers)),
            _ => Head::Nothing,
        })
    }

    /// Whether the file at `address` may be asked for.
    pub(in crate::webex::chat) fn has_file(&self, address: &str) -> bool {
        is_file(&self.client, address)
    }

    /// For a thread that carries a file, until `stop`.
    pub(in crate::webex::chat) fn line(&self, clock: Arc<dyn Clock>, stop: Arc<AtomicBool>) -> Line {
        let own = Client::new(&self.base, self.sign_in());
        Line { base: self.base.clone(), own, sign_in: self.sign_in(), access: self.access.clone(), clock, stop }
    }
}

/// How a fetch goes, for what an error alone doesn't say.
#[derive(Default)]
struct Went {
    disk: Cell<bool>,
    written: Cell<u64>,
    /// Webex answered, and sent to another place.
    sent_on: Cell<bool>,
}

impl Went {
    /// What stopped it. A connection lost once Webex answered says nothing of Webex's own.
    fn why(&self, e: &NetError) -> NotFetched {
        let alone = |why| NotFetched::Why(why, None);
        match e {
            NetError::Protocol(m) if m.starts_with("the download is larger") => alone(FileWhy::TooBig),
            _ if self.disk.get() => alone(FileWhy::NoRoom),
            NetError::Io(io) if io.kind() == io::ErrorKind::TimedOut => alone(FileWhy::Stalled),
            NetError::Io(_) | NetError::Tls(_) | NetError::Closed(_) if self.sent_on.get() || self.written.get() > 0 => alone(FileWhy::Offline),
            NetError::Io(_) | NetError::Tls(_) | NetError::Closed(_) => NotFetched::Api(ApiError::Network),
            _ => alone(FileWhy::Refused),
        }
    }
}

/// Where a redirect goes, if `r` is one.
fn redirected(r: &Response) -> Option<&str> {
    r.header("Location").filter(|_| matches!(r.status, 301 | 302 | 303 | 307 | 308))
}

impl Line {
    /// Webex said to ask nothing for a while, whichever thread heard it.
    fn paused(&self) -> Result<(), ApiError> {
        match locked(&self.access).paused(self.clock.unix()) {
            Some(left) => Err(ApiError::Busy { retry_after: Some(left) }),
            None => Ok(()),
        }
    }

    /// The file at `address`, [`WEBEX_FILE_MAX`] bytes at most, saved in `place`, readable by the user
    /// alone: where. `unscanned`: though the antivirus couldn't look into it. Whatever goes wrong leaves
    /// no file, and one that was there as it was.
    pub(in crate::webex::chat) fn fetch(&mut self, address: &str, unscanned: bool, place: &Place) -> Result<PathBuf, NotFetched> {
        let (went, mut partial) = (Went::default(), Partial(None));
        self.follow(address, unscanned, WEBEX_FILE_MAX, &went, |head| {
            let said = said(&head.headers);
            let made = match place {
                Place::At(to) => temp_beside(to),
                Place::In(dir, name) => create(dir, if name.is_empty() { said.name.as_deref().unwrap_or_default() } else { name }),
            };
            let (file, path) = made.inspect_err(|_| went.disk.set(true))?;
            mark_from_internet(&path);
            partial.0 = Some(path);
            Ok(Out { file, disk: &went.disk, written: &went.written })
        })?;
        kept(partial, place)
    }

    /// The bytes of the image at `address`, [`WEBEX_PICTURE_MAX`] at most: nothing is written to the
    /// disk. One the antivirus stopped, or couldn't look into, isn't had.
    pub(in crate::webex::chat) fn picture(&mut self, address: &str) -> Result<Vec<u8>, NotFetched> {
        let (went, bytes) = (Went::default(), Cell::new(Vec::new()));
        self.follow(address, false, WEBEX_PICTURE_MAX, &went, |_| {
            bytes.set(Vec::new());
            Ok(InMemory { bytes: &bytes, written: &went.written })
        })?;
        Ok(bytes.into_inner())
    }

    /// The file at `address`, `max` bytes at most, written to what `open` gives for the answer that has
    /// it. A redirect is followed, without the token but to another file's address of the API.
    fn follow<W: Write>(
        &mut self,
        address: &str,
        unscanned: bool,
        max: u64,
        went: &Went,
        mut open: impl FnMut(&Response) -> crate::Result<W>,
    ) -> Result<(), NotFetched> {
        self.paused().map_err(NotFetched::Api)?;
        let refused = || NotFetched::Why(FileWhy::Refused, None);
        if !is_file(&self.own, address) {
            return Err(refused());
        }
        let first = if unscanned { format!("{address}?{UNSCANNED}") } else { address.to_string() };
        let mut url = Url::parse(&first).map_err(|_| refused())?;
        let mut with_token = true;
        for _ in 0..=HOPS {
            let (base, stop) = (&self.base, &self.stop);
            let mut ask = |bearer: Option<&str>| asked(base, stop, &url, bearer, max, &mut open).map_err(|e| went.why(&e));
            let r = if with_token { signed(&mut self.sign_in, |bearer| ask(Some(bearer)))? } else { ask(None)? };
            if let Some(location) = redirected(&r) {
                let next = url.join(location).map_err(|_| refused())?;
                if url.https && !next.https {
                    return Err(refused());
                }
                with_token = with_token && is_file(&self.own, &format!("{}{}", next.origin(), next.path));
                url = next;
                went.sent_on.set(true);
                continue;
            }
            return match r.status {
                200 => Ok(()),
                // Another host's word isn't Webex's.
                status if !with_token => Err(NotFetched::Why(FileWhy::Refused, Some(format!("HTTP {status}")))),
                FILE_SCANNING => Err(NotFetched::Scanning(wait_of(&r.headers))),
                FILE_INFECTED => Err(NotFetched::Why(FileWhy::Infected, None)),
                FILE_UNSCANNABLE => Err(NotFetched::Why(FileWhy::Unscanned, None)),
                404 => Err(NotFetched::Why(FileWhy::Gone, None)),
                429 => Err(NotFetched::Api(ApiError::Busy { retry_after: wait_of(&r.headers) })),
                status => Err(NotFetched::Why(FileWhy::Refused, Some(format!("HTTP {status}")))),
            };
        }
        Err(refused())
    }

    /// `out` posted with its file: Webex's answer. Sent once: [`ApiError::Unconfirmed`] when all of it went
    /// and no answer came, [`ApiError::Network`] when it never went whole, so that Webex has nothing of
    /// it. The file is sent only as it was when it was added.
    pub(in crate::webex::chat) fn send(&mut self, out: &OutRecord) -> Result<Value, ApiError> {
        self.paused()?;
        let file = out.file.as_ref().ok_or(ApiError::FileGone)?;
        if file.size > WEBEX_FILE_MAX {
            return Err(ApiError::TooLong);
        }
        let text = webex_write(&out.text.body, &out.text.mentions).map_err(|_| ApiError::TooLong)?;
        if !webex_id_ok(&out.chat) || out.reply_to.as_deref().is_some_and(|id| !webex_id_ok(id)) {
            return Err(ApiError::Damaged);
        }
        let mut fields = vec![("roomId", out.chat.as_str())];
        fields.extend(out.reply_to.as_deref().map(|id| ("parentId", id)));
        if !text.words.trim().is_empty() {
            fields.push((if text.markdown { "markdown" } else { "text" }, &text.words));
        }
        let mime = mime_from_name(&file.name);
        let form = multipart::body(&fields, (FILE_FIELD, &file.name, mime), file.size).map_err(|_| ApiError::Network)?;
        let (base, stop) = (&self.base, &self.stop);
        let r = signed(&mut self.sign_in, |bearer| posted(base, stop, bearer, file, &form).map_err(Posted)).map_err(|Posted(e)| e)?;
        if r.ok() {
            // It is there, whatever is said of it.
            return serde_json::from_slice(&r.body).map_err(|_| ApiError::Unconfirmed);
        }
        Err(match r.status {
            429 => ApiError::Busy { retry_after: wait_of(&r.headers) },
            status if http::gateway_lost(status) => ApiError::Unconfirmed,
            status => CallError::Status(status).into(),
        })
    }
}

/// [`ApiError`], as [`signed`] takes one.
struct Posted(ApiError);

impl From<WebexError> for Posted {
    fn from(e: WebexError) -> Posted {
        Posted(CallError::from(e).into())
    }
}

/// An image's bytes as they come, kept in memory and counted.
struct InMemory<'a> {
    bytes: &'a Cell<Vec<u8>>,
    written: &'a Cell<u64>,
}

impl Write for InMemory<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut bytes = self.bytes.take();
        bytes.extend_from_slice(buf);
        self.written.set(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        self.bytes.set(bytes);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One request for a file, `max` bytes at most, on a connection of its own; its bytes go to what `open`
/// gives for the answer that has it.
fn asked<W: Write>(
    base: &str,
    stop: &Arc<AtomicBool>,
    url: &Url,
    bearer: Option<&str>,
    max: u64,
    open: &mut impl FnMut(&Response) -> crate::Result<W>,
) -> crate::Result<Response> {
    #[cfg(test)]
    http::not_the_real_webex(url)?;
    let mut req = Request::get(&format!("{}{}", url.origin(), url.path), usize::try_from(max).unwrap_or(usize::MAX));
    if let Some(bearer) = bearer {
        req = req.header("Authorization", bearer);
    }
    let mut s = transfer(base, url, stop)?;
    http::exchange_into(&mut s, &req, url, |head| if head.status == 200 { open(head).map(Some) } else { Ok(None) })
}

/// A file fetched whole, put where it goes.
fn kept(mut partial: Partial, place: &Place) -> Result<PathBuf, NotFetched> {
    let path = partial.0.clone().ok_or(NotFetched::Why(FileWhy::Refused, None))?;
    let at = match place {
        Place::At(to) => {
            quatrelle_store::put_in_place(&path, to).map_err(|_| NotFetched::Why(FileWhy::NoRoom, None))?;
            to.clone()
        }
        Place::In(..) => path,
    };
    partial.0 = None;
    Ok(at)
}

/// The form, posted on a connection of its own.
fn posted(
    base: &str,
    stop: &Arc<AtomicBool>,
    bearer: &str,
    file: &OutFile,
    (kind, head, foot, total): &(String, Vec<u8>, Vec<u8>, u64),
) -> Result<Response, ApiError> {
    let url = Url::parse(&format!("{}/messages", base.trim_end_matches('/'))).map_err(|_| ApiError::Damaged)?;
    #[cfg(test)]
    http::not_the_real_webex(&url).map_err(|_| ApiError::Damaged)?;
    let (changed, read) = (Cell::new(false), Cell::new(0u64));
    let bytes = Unchanged { from: opened(file)?, file, read: 0, changed: &changed, stop };
    let whole = Counted { inner: head.as_slice().chain(bytes).chain(foot.as_slice()), read: &read };
    let mut req = Request::post(&format!("{}{}", url.origin(), url.path), kind, Vec::new(), MAX_ANSWER).header("Authorization", bearer);
    req.method = "POST".into();
    let mut s = transfer(base, &url, stop).map_err(|_| ApiError::Network)?;
    http::exchange_from(&mut s, &req, &url, whole, *total).map_err(|e| {
        // The last piece is written only once all of it was read.
        let all = read.get() >= *total && !matches!(&e, NetError::Protocol(m) if m.starts_with("the body "));
        match () {
            () if changed.get() => ApiError::FileGone,
            () if all => ApiError::Unconfirmed,
            () => ApiError::Network,
        }
    })
}

/// The file to send, opened, when it is as it was when it was added.
fn opened(file: &OutFile) -> Result<File, ApiError> {
    let path = Path::new(&file.path);
    // Looked at before it is opened: a pipe or a device would hold the open.
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(ApiError::FileGone);
    }
    File::open(path).ok().filter(|f| as_added(f, file)).ok_or(ApiError::FileGone)
}

fn as_added(from: &File, file: &OutFile) -> bool {
    from.metadata().is_ok_and(|m| m.is_file() && m.len() == file.size && changed_at(&m) == file.modified)
}

/// A file's bytes, which end with an error when it isn't as it was when it was added: what comes after
/// them is then never sent, and Webex has no message of it.
struct Unchanged<'a> {
    from: File,
    file: &'a OutFile,
    read: u64,
    changed: &'a Cell<bool>,
    stop: &'a AtomicBool,
}

impl Read for Unchanged<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(io::Error::other("no longer wanted"));
        }
        let n = self.from.read(buf).inspect_err(|e| self.changed.set(e.kind() != io::ErrorKind::Interrupted))?;
        self.read = self.read.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if self.read > self.file.size || (n == 0 && !buf.is_empty() && (self.read < self.file.size || !as_added(&self.from, self.file))) {
            self.changed.set(true);
            return Err(io::Error::other("the file changed"));
        }
        Ok(n)
    }
}

/// How much of a form was read.
struct Counted<'a, R> {
    inner: R,
    read: &'a Cell<u64>,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.set(self.read.get().saturating_add(u64::try_from(n).unwrap_or(u64::MAX)));
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_from_its_header_and_made_safe() {
        for (header, name) in [
            ("attachment; filename=\"plan.pdf\"", Some("plan.pdf")),
            ("attachment; filename=plan.pdf; size=3", Some("plan.pdf")),
            ("attachment; filename=\"a \\\"b\\\"; c.pdf\"", Some("a _b_; c.pdf")),
            ("attachment; filename=\"plan.pdf\"; filename*=UTF-8''toiture%20%C3%A9t%C3%A9.pdf", Some("toiture été.pdf")),
            ("attachment; filename*=UTF-8''%2e%2e%2f%2e%2e%2fx.desktop", Some("x.desktop")),
            ("attachment; filename=\"été.pdf\"", Some("été.pdf")),
            ("attachment; filename=\"../../x.desktop\"", Some("x.desktop")),
            ("attachment; filename=\"..\\\\..\\\\x.exe\"", Some("x.exe")),
            ("attachment; filename=\"plan\u{202e}fdp.exe\"", Some("planfdp.exe")),
            ("attachment; filename=\"x. .\"", Some("x")),
            ("attachment; filename=\"\"", None),
            ("attachment; filename=\"..\"", None),
            ("attachment", None),
            ("\"", None),
            ("", None),
        ] {
            assert_eq!(named_by(header).as_deref(), name, "{header}");
        }
        assert!(named_by(&format!("attachment; filename=\"{}.pdf\"", "x".repeat(5_000))).unwrap().chars().count() <= 180);
        assert_eq!(parameters(&";a=b".repeat(10_000)).len(), PARAMETERS);
    }

    #[test]
    fn what_a_head_says_is_taken_only_when_it_is_plain() {
        let h = |k: &str, v: &str| (k.to_string(), v.to_string());
        let all = said(&[h("content-type", "Image/PNG; charset=x"), h("CONTENT-LENGTH", " 12 "), h("Content-Disposition", "inline; filename=a.png")]);
        assert_eq!(all, Said { name: Some("a.png".into()), size: Some(12), mime: Some("image/png".into()) });
        assert_eq!(said(&[h("Content-Type", "a\u{7}/b"), h("Content-Length", "-3")]), Said::default());
    }
}
