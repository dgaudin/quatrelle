// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room and isn't known to have gone, remembered by its content, so that
//! nothing is shared twice: a voice message (`voice.rs`), the files of a parcel (`parcel.rs`).
//!
//! * When the answer to a share is lost, the room is looked through for the share's reference; not
//!   found, it is said not to have gone and nothing is shared again by itself. The try is
//!   remembered ([`Try`], by the server and its user, the room and what is in the file): sent again by
//!   the user, the same content is looked for first, and what is on the server already is shared
//!   rather than put a second time.
//! * The words that go with several files go with the last of them. The try keeps the words it
//!   carried: found in the room later, it says whether they are there too.
//! * The account's worker may stop meanwhile (its sign-in lost, a server that no longer says what it
//!   can): the user is told it didn't go, while its thread goes on. So the tries are the pool's
//!   ([`Tries`]), not the worker's: sent again by the next worker, what is still going isn't sent a
//!   second time, and what went after its worker had stopped is said to be there.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use quatrelle_model::NextcloudError;

use super::super::{Nextcloud, WITHIN, chat_path, int, ocs_data, talk_reference, text};

/// The most shares not known to have been made that are remembered: a few parcels.
const TRIES_MAX: usize = 128;
/// The messages asked for at once to find a share again, and how many times: a room where a
/// thousand were written since is taken not to have it.
const LOOK_BACK: usize = 100;
const LOOKS: usize = 10;

/// What isn't known to have gone, or whose user wasn't told it had, whichever worker sent it.
#[derive(Clone, Default)]
pub(crate) struct Tries(Arc<Mutex<Vec<Try>>>);

/// Something on its way, or that may not have gone.
#[derive(Clone)]
pub(super) struct Try {
    /// The server and its user, as the copy names them.
    who: String,
    pub(super) token: String,
    /// The SHA-256 of what is in the file (and of its name, for a file of a parcel).
    content: [u8; 32],
    /// It is being sent now.
    going: bool,
    /// What its message is found by. Another can be given until a share is asked for.
    pub(super) reference: String,
    /// The newest message the copy had at the first try: the share's comes after it.
    since: i64,
    /// Where it is on the server, once put there.
    pub(super) at: Option<Put>,
    /// A share was asked for: its answer may have been lost.
    pub(super) shared: bool,
    /// The words the share asked for carries, and the answer it is, when it is the one of its
    /// parcel that does (`""`: it is, and there are none).
    pub(super) carried: Option<String>,
    /// It went, its worker stopped by then: the user was told it didn't.
    untold: bool,
}

/// Where something is on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Put {
    /// A path from the root of the user's files.
    pub(super) path: String,
    /// In the folder a room's files wait in, unseen, under a name made at random here: ours to
    /// take away.
    pub(super) draft: bool,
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
    /// It is in the room.
    pub(super) sent: bool,
    worker: Weak<()>,
}

impl Try {
    /// Whether it is that of `content` by who sends `s`, in its room.
    fn is(&self, s: &Sending, content: &[u8; 32]) -> bool {
        self.who == s.who && self.token == s.token && self.content == *content
    }
}

impl Going {
    /// The try of `content` by `s`: the one before it gone on with, or a new one; refused (`busy`)
    /// while the same is being sent. One that went already and whose user wasn't told is `sent`:
    /// said this time, so that it goes again if they ask once more.
    pub(super) fn begin(tries: &Tries, s: &Sending, content: [u8; 32], busy: &str) -> Result<Going, NextcloudError> {
        let mut all = held(&tries.0);
        let going = |made: Try| Going { tries: tries.clone(), sent: made.untold, made, worker: s.worker.clone() };
        if let Some(t) = all.iter_mut().find(|t| t.is(s, &content)) {
            if t.going {
                return Err(NextcloudError::Failed(busy.into()));
            }
            t.going = true;
            return Ok(going(t.clone()));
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
            carried: None,
            untold: false,
        };
        all.push(made.clone());
        Ok(going(made))
    }

    /// Whether a try before this one put it in the room, known already or looked for now when its
    /// answer was lost. An error: it can't be known, and nothing is to be shared before it is.
    pub(super) fn went_before(&mut self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        if !self.sent && self.made.shared {
            self.sent = self.is_there(n)?;
        }
        Ok(self.sent)
    }

    /// Whether it is in the room, looked for by its reference among what was written since its
    /// first try. A room that can't be read (its waiting room) is an error: it isn't known.
    pub(super) fn is_there(&self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        let (path, limit) = (chat_path(&self.made.token)?, LOOK_BACK.to_string());
        let mut before: Option<i64> = None;
        for _ in 0..LOOKS {
            let mut fields = vec![
                ("lookIntoFuture", "0"),
                ("limit", limit.as_str()),
                ("setReadMarker", "0"),
                ("markNotificationsAsRead", "0"),
                ("noStatusUpdate", "1"),
            ];
            let last = before.map(|id| id.to_string());
            fields.extend(last.as_deref().map(|id| ("lastKnownMessageId", id)));
            let r = match n.ocs("GET", &path, &fields, WITHIN) {
                Err(NextcloudError::Refused { status: 404, .. }) => return Err(NextcloudError::Gone),
                r => r?,
            };
            match r.status {
                304 => return Ok(false),
                412 => return Err(NextcloudError::Refused { status: 412, message: "412".into() }),
                _ => {}
            }
            let data = ocs_data(&r.body)?;
            let given = data.as_array().map(Vec::as_slice).unwrap_or_default();
            let ids = || given.iter().map(|m| int(m.get("id"))).filter(|id| *id > 0);
            if given.iter().any(|m| int(m.get("id")) > self.made.since && text(m.get("referenceId")) == self.made.reference) {
                return Ok(true);
            }
            // Up to what was there before the first try, or to the start of the room.
            match ids().min() {
                Some(oldest) if given.len() >= LOOK_BACK && oldest > self.made.since && before.is_none_or(|b| oldest < b) => before = Some(oldest),
                _ => return Ok(false),
            }
        }
        Ok(false)
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut all = held(&self.tries.0);
        let made = &self.made;
        let Some(i) = all.iter().position(|t| t.who == made.who && t.token == made.token && t.content == made.content) else { return };
        let untold = self.sent && self.worker.strong_count() == 0;
        // It went and is told; or nothing of it is on the server: the next try is as the first.
        if (self.sent && !untold) || (!self.sent && made.at.is_none() && !made.shared) {
            all.remove(i);
        } else if let Some(t) = all.get_mut(i) {
            *t = Try { going: false, untold, ..made.clone() };
        }
    }
}
