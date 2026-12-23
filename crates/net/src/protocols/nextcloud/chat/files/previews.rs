// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The previews of images shared in a conversation ([`Job::Preview`]): the engine asks for the
//! preview of an image on the user's own server for what the window shows, and the worker fetches
//! it with `GET <base>/index.php/core/preview?fileId=<number>&x=<side>&y=<side>&a=1`.
//!
//! This is the one thing in Talk fetched without a click for what a message names. It is allowed
//! because the server is the one Quatrelle already reads the conversation from, with the same
//! sign-in, and it is held to that:
//! * The request goes to the account's own origin only, with the account's own sign-in, and no
//!   redirect is followed (a redirect, even to the same origin, is a refusal). The number is made
//!   of digits only (one to nineteen); anything else is refused without a request.
//! * The answer is read for at most [`PREVIEW_MAX`] bytes (counted as they come), within
//!   [`WITHIN`] for the whole of it, and kept only if its first bytes are a PNG, a JPEG, a GIF or
//!   a WebP ([`preview_kind`]), whatever its headers say. The worker never decodes it: the window
//!   does, off its own thread, within its limits.
//! * At most [`PREVIEWS_AT_ONCE`] run at a time, each on a thread of its own that tells the worker
//!   (`Msg::Previewed`) when it ends; the rest wait in a queue of [`QUEUE_MAX`] at most. One
//!   refused (not found, too big, not an image, sent elsewhere) is remembered for the run and not
//!   asked again; one that wasn't asked for want of a connection, or whose connection failed, is
//!   [`PreviewAnswer::Later`].
//! * The log says "talk preview" and a status, never a number, an address or a name.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, PREVIEW_MAX, PREVIEW_SIDE, PREVIEWS_AT_ONCE, PreviewAnswer, file_number_ok};

use super::super::worker::{Msg, Worker, token_of};
use super::super::{Nextcloud, failed};
use crate::NetError;
use crate::http::{self, Request, Url};
use crate::stream::{self, Stream};
use crate::worker::connect::fenced;

/// How long a whole preview may take.
const WITHIN: Duration = Duration::from_secs(20);
/// The most previews waiting for a place: past it, one asked for is answered "later".
const QUEUE_MAX: usize = 64;
/// The most files remembered as refused.
const REFUSED_MAX: usize = 2_000;
/// What the log calls the request.
const WHAT: &str = "talk preview";

/// What the worker holds of the previews, in memory only.
#[derive(Default)]
pub(in crate::protocols::nextcloud::chat) struct Previews {
    /// Waiting for a place, oldest first: (room, file).
    pub(in crate::protocols::nextcloud::chat) queue: VecDeque<(String, String)>,
    /// Being fetched.
    pub(in crate::protocols::nextcloud::chat) running: Vec<(String, String)>,
    /// The files that can't be had in this run.
    refused: HashSet<String>,
}

/// What an image's first bytes say it is: `png`, `jpeg`, `gif` or `webp`; none for anything else
/// (and for bytes too few to tell). A fuzz target.
pub fn preview_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        Some("jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

impl Nextcloud {
    /// The preview of the image `file` (its number on the server) as bytes: a PNG, JPEG, GIF or
    /// WebP of at most [`PREVIEW_MAX`] bytes, from this server only. A redirect is not followed, a
    /// body of another kind or past the cap is refused ([`NextcloudError::TooBig`], or
    /// [`NextcloudError::Failed`]), and the log names neither the number nor the address.
    pub fn talk_preview(&self, file: &str) -> Result<Vec<u8>, NextcloudError> {
        if !file_number_ok(file) {
            return Err(NextcloudError::Failed("This file can't be previewed".into()));
        }
        let address = format!("{}/index.php/core/preview?fileId={file}&x={PREVIEW_SIDE}&y={PREVIEW_SIDE}&a=1", self.base);
        let images = [("Accept", "image/png, image/jpeg, image/gif, image/webp")];
        let bytes = self.picture_at(&address, &images, PREVIEW_MAX, WHAT)?;
        if preview_kind(&bytes).is_none() {
            return Err(NextcloudError::Failed("This file's preview isn't an image".into()));
        }
        Ok(bytes)
    }

    /// The bytes at `address`, one of this server's own ([`Nextcloud::base`]), with this account's
    /// sign-in and `headers` more: at most `max` of them ([`NextcloudError::TooBig`]), within
    /// [`WITHIN`] for the whole of it, no redirect followed. What they are is the caller's to look at.
    /// The log calls it `what`, and names neither the address nor what is in it.
    pub(super) fn picture_at(&self, address: &str, headers: &[(&str, &str)], max: usize, what: &str) -> Result<Vec<u8>, NextcloudError> {
        let authorization = self.authorization().ok_or(NextcloudError::SignIn)?;
        let url = Url::parse(address).map_err(failed)?;
        let until = Instant::now().checked_add(WITHIN).ok_or_else(|| NextcloudError::Failed("No time for a picture".into()))?;
        let sock = stream::tcp_within(&url.host, url.port, until).map_err(failed)?;
        let mut s = if url.https {
            stream::tls_within(sock, &url.host, until).map_err(failed)?
        } else {
            Stream::PlainWithin(stream::Timed::new(sock, until))
        };
        let req = headers.iter().fold(Request::get(address, max).header("Authorization", &authorization), |req, (k, v)| req.header(k, v));
        let mut bytes: Vec<u8> = Vec::new();
        let got = http::exchange_into(&mut s, &req, &url, |head| Ok((head.status == 200).then_some(&mut bytes)));
        match got {
            Ok(head) if head.status == 200 => {
                log::info!("nextcloud: {what}: HTTP 200, {} bytes", bytes.len());
                Ok(bytes)
            }
            Ok(head) => {
                log::info!("nextcloud: {what}: HTTP {}", head.status);
                Err(match head.status {
                    401 => NextcloudError::SignIn,
                    429 | 503 => NextcloudError::Busy {
                        retry_after: head.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).map(|n| n.min(3600)),
                    },
                    301 | 302 | 303 | 307 | 308 => NextcloudError::Failed("Nextcloud sent the picture elsewhere; it wasn't followed".into()),
                    status => NextcloudError::Refused { status, message: status.to_string() },
                })
            }
            Err(e) => {
                log::info!("nextcloud: {what} failed");
                Err(match &e {
                    NetError::Protocol(m) if m.starts_with("the download is larger") => NextcloudError::TooBig,
                    NetError::Io(_) | NetError::Closed(_) | NetError::Tls(_) => NextcloudError::Network(e.to_string()),
                    e => NextcloudError::Failed(e.to_string()),
                })
            }
        }
    }
}

impl Worker {
    /// [`Job::Preview`]: asked of the server when a place is free, else after those before it. A
    /// number that isn't one, or a room that isn't a token, is refused without a request; one
    /// refused before is refused again at once; with the server out of reach nothing is asked.
    pub(in crate::protocols::nextcloud::chat) fn preview_job(&mut self, room: &str, file: &str) {
        let (account, asked) = (self.account.clone(), (room.to_string(), file.to_string()));
        let answer = |w: &Worker, answer: PreviewAnswer| {
            w.emit(Event::Preview { account: account.clone(), room: asked.0.clone(), file: asked.1.clone(), answer });
        };
        if token_of(room).is_none() || !file_number_ok(file) || self.previews.refused.contains(file) {
            return answer(self, PreviewAnswer::Refused);
        }
        let p = &self.previews;
        if p.queue.contains(&asked) || p.running.contains(&asked) {
            return;
        }
        if self.offline || self.blocked() || p.queue.len() >= QUEUE_MAX {
            return answer(self, PreviewAnswer::Later);
        }
        self.previews.queue.push_back(asked);
        self.pump_previews();
    }

    /// Previews started while a place is free.
    fn pump_previews(&mut self) {
        while self.previews.running.len() < PREVIEWS_AT_ONCE {
            let Some((room, file)) = self.previews.queue.pop_front() else { return };
            let n = match self.asking() {
                Ok(n) => n,
                Err(_) => {
                    // Nothing is asked of a server out of reach: the whole queue is told so.
                    self.preview_later(room, file);
                    let waiting: Vec<(String, String)> = self.previews.queue.drain(..).collect();
                    for (room, file) in waiting {
                        self.preview_later(room, file);
                    }
                    return;
                }
            };
            self.previews.running.push((room.clone(), file.clone()));
            let tx = self.tx.clone();
            let (sent_room, sent_file) = (room.clone(), file.clone());
            let started = std::thread::Builder::new().name("talk-preview".into()).spawn(move || {
                // A panic of a parser is the preview's failure, never the worker's.
                let result =
                    fenced(|| n.talk_preview(&sent_file)).unwrap_or_else(|| Err(NextcloudError::Failed("a preview stopped unexpectedly".into())));
                let _ = tx.send(Msg::Previewed { room: sent_room, file: sent_file, result });
            });
            if let Err(e) = started {
                log::warn!("{}: talk: no thread for a preview: {e}", self.account);
                self.previews.running.retain(|r| *r != (room.clone(), file.clone()));
                self.preview_later(room, file);
            }
        }
    }

    /// A preview that wasn't asked for, to be asked again.
    fn preview_later(&self, room: String, file: String) {
        self.emit(Event::Preview { account: self.account.clone(), room, file, answer: PreviewAnswer::Later });
    }

    /// What a preview's thread found: told to the engine, remembered when it is a refusal, and the
    /// next one started.
    pub(in crate::protocols::nextcloud::chat) fn previewed(&mut self, room: String, file: String, result: Result<Vec<u8>, NextcloudError>) {
        self.previews.running.retain(|r| r.0 != room || r.1 != file);
        let answer = match result {
            Ok(bytes) if bytes.len() <= PREVIEW_MAX => PreviewAnswer::Bytes { bytes },
            Ok(_) | Err(NextcloudError::TooBig | NextcloudError::Failed(_) | NextcloudError::Gone) => self.preview_refused(&file),
            // Whatever else the server refuses for this file (not found, not allowed, a failure of
            // its own while making it) is this file's.
            Err(NextcloudError::Refused { status, .. }) if status != 401 => self.preview_refused(&file),
            // The connection, the sign-in or the server's load: slows the worker down like any
            // request, and the preview is asked again later.
            Err(e) => {
                self.trouble_unless_refused(&e);
                PreviewAnswer::Later
            }
        };
        self.emit(Event::Preview { account: self.account.clone(), room, file, answer });
        self.pump_previews();
    }

    /// `file` remembered as one that can't be had.
    fn preview_refused(&mut self, file: &str) -> PreviewAnswer {
        if self.previews.refused.len() >= REFUSED_MAX {
            self.previews.refused.clear();
        }
        self.previews.refused.insert(file.to_string());
        PreviewAnswer::Refused
    }
}

#[cfg(test)]
mod tests;
