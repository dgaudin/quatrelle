// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room and isn't known to have gone, remembered by its content, so that
//! nothing is shared twice: a voice message (`voice.rs`), a file.
//!
//! * When the answer to a share is lost, the room is looked through for the share's reference; not
//!   found, it is said not to have gone and nothing is shared again by itself. The try is
//!   remembered ([`Try`], by the server and its user, the room and what is in the file): sent again by
//!   the user, the same content is looked for first, and what is on the server already is shared
//!   rather than put a second time.
//! * The account's worker may stop meanwhile (its sign-in lost, a server that no longer says what it
//!   can): the user is told it didn't go, while its thread goes on. So the tries are the pool's
//!   ([`Tries`]), not the worker's: sent again by the next worker, what is still going isn't sent a
//!   second time, and what went after its worker had stopped is said to be there.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use quatrelle_model::NextcloudError;

use super::super::{Nextcloud, talk_reference};

/// The most shares not known to have been made that are remembered.
const TRIES_MAX: usize = 32;

/// What isn't known to have gone, or whose user wasn't told it had, whichever worker sent it.
#[derive(Clone, Default)]
pub(crate) struct Tries(Arc<Mutex<Vec<Try>>>);

/// Something on its way, or that may not have gone.
#[derive(Clone)]
pub(super) struct Try {
    /// The server and its user, as the copy names them.
    who: String,
    pub(super) token: String,
    /// The SHA-256 of what is in the file.
    content: [u8; 32],
    /// It is being sent now.
    going: bool,
    pub(super) reference: String,
    /// The newest message the copy had at the first try: the share's comes after it.
    since: i64,
    /// Where it is on the server, once put there.
    pub(super) at: Option<String>,
    /// A share was asked for: its answer may have been lost.
    pub(super) shared: bool,
    /// It went, its worker stopped by then: the user was told it didn't.
    untold: bool,
}

/// Who sends something, and where.
#[derive(Clone)]
pub(super) struct Sending {
    /// The server and its user, as the copy names them.
    pub(super) who: String,
    pub(super) token: String,
    /// The newest message the copy has of the room.
    pub(super) since: i64,
    /// The worker it is sent for ([`Worker::alive`](super::super::worker::Worker)).
    pub(super) worker: Weak<()>,
}

/// A mutex whose holder panicked keeps what it had.
pub(super) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A try being made: said not to be any more when this goes, whatever ended it, and forgotten
/// once what it sends is known to be there.
pub(super) struct Going {
    tries: Tries,
    pub(super) made: Try,
    pub(super) sent: bool,
    worker: Weak<()>,
}

impl Going {
    /// The try of `content` by `s`: the one before it gone on with, or a new one; refused (`busy`)
    /// while the same is being sent. None when it went already and the user wasn't told: said this
    /// time, so that it goes again if they ask once more.
    pub(super) fn begin(tries: &Tries, s: &Sending, content: [u8; 32], busy: &str) -> Result<Option<Going>, NextcloudError> {
        let mut all = held(&tries.0);
        let going = |made: Try| Going { tries: tries.clone(), made, sent: false, worker: s.worker.clone() };
        if let Some(i) = all.iter().position(|t| t.who == s.who && t.token == s.token && t.content == content) {
            if all.get(i).is_some_and(|t| t.untold) {
                all.remove(i);
                return Ok(None);
            }
            let Some(t) = all.get_mut(i).filter(|t| !t.going) else { return Err(NextcloudError::Failed(busy.into())) };
            t.going = true;
            return Ok(Some(going(t.clone())));
        }
        if all.len() >= TRIES_MAX
            && let Some(oldest) = all.iter().position(|t| !t.going)
        {
            all.remove(oldest);
        }
        let made = Try {
            who: s.who.clone(),
            token: s.token.clone(),
            content,
            going: true,
            reference: talk_reference(),
            since: s.since,
            at: None,
            shared: false,
            untold: false,
        };
        all.push(made.clone());
        Ok(Some(going(made)))
    }

    /// Whether it is in the room, looked for by its reference.
    pub(super) fn is_there(&self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        Ok(n.talk_sent(&self.made.token, &self.made.reference, self.made.since)?.is_some())
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut all = held(&self.tries.0);
        let Some(i) = all.iter().position(|t| t.reference == self.made.reference) else { return };
        let untold = self.sent && self.worker.strong_count() == 0;
        // It went and is told; or nothing of it is on the server: the next try is as the first.
        if (self.sent && !untold) || (self.made.at.is_none() && !self.made.shared) {
            all.remove(i);
        } else if let Some(t) = all.get_mut(i) {
            *t = Try { going: false, untold, ..self.made.clone() };
        }
    }
}
