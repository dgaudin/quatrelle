// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: the connections kept open from one request to the next. Each request opened its own, a
//! TCP and a TLS handshake for every message downloaded.

use std::sync::{Mutex, PoisonError};

use super::*;
use crate::http::Conn;

/// Connections kept at most: as many requests as Exchange Online takes at once from an app in a
/// mailbox ([`BATCH`]).
const KEPT: usize = BATCH;

/// The connections open and not at work, the last used last. A request takes one out and puts it
/// back once its answer is whole, so those made at once go each on its own.
#[derive(Default)]
pub(super) struct Kept(Mutex<Vec<Conn>>);

impl Kept {
    /// One that reaches `url`'s server and is still open there; those that aren't any more go.
    fn take(&self, url: &str) -> Option<Conn> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(mut c) = kept.pop() {
            if c.reaches(url) && c.still_open() {
                return Some(c);
            }
        }
        None
    }

    fn put(&self, c: Conn) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if c.usable() && kept.len() < KEPT {
            kept.push(c);
        }
    }
}

impl Client {
    /// `r` sent on a connection kept open, or a new one, kept after. One the server closes just
    /// then may have taken the request first: only a request that changes nothing (`GET`) is sent
    /// again, on a new one. A `GET` redirected is followed as any is, by [`http::send`] and its
    /// rule on where the token may go.
    pub(super) fn sent(&self, r: &Request) -> Result<Response> {
        let reads = matches!(r.method.as_str(), "GET" | "HEAD");
        let on_kept = match self.kept.take(&r.url) {
            Some(mut c) => match c.send(r) {
                Ok(resp) => Some((c, resp)),
                Err(_) if reads && c.failed_unanswered() => None,
                Err(e) => return Err(e),
            },
            None => None,
        };
        let (c, resp) = match on_kept {
            Some(done) => done,
            None => {
                let mut c = Conn::open(&r.url)?;
                let resp = c.send(r)?;
                (c, resp)
            }
        };
        self.kept.put(c);
        if reads && matches!(resp.status, 301 | 302 | 303 | 307 | 308) && resp.header("Location").is_some() {
            return http::send(r);
        }
        Ok(resp)
    }
}
