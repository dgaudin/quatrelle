// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written of threads.
//!
//! * A thread's title, for everyone ([`Job::RenameThread`]), and how it tells the user of its replies
//!   ([`Job::ThreadLevel`]). Asked now or never: a title that would go hours later would take everyone
//!   by surprise, so nothing of it waits in the outbox beside. Asked once: one whose answer was lost is
//!   said to need the network, and the threads read again say what became of it.
//! * What is written in a thread goes by the outbox as any message ([`Place`]), with two rules more.
//!   **A thread is begun once**: what begins one and got no answer is looked for as far as it can be
//!   ([`sent_before`]), and isn't sent again while that can't be known. **What is for a thread goes
//!   nowhere else**: refused with it, it stays there ([`unplaced`], [`Nextcloud::talk_thread_there`]).
//!
//! The server's words are never shown: only what its refusals mean.
//!
//! [`Job::RenameThread`]: quatrelle_model::pim::talk::Job::RenameThread
//! [`Job::ThreadLevel`]: quatrelle_model::pim::talk::Job::ThreadLevel

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{
    Event, POLL_CLOSED_ROOM, Place, THREAD_GONE, THREAD_NO_RENAME, THREAD_NOT_YOURS, THREAD_OFFLINE, THREAD_UNTITLED, thread_title,
};
use quatrelle_model::pim::teams::NotifyLevel;

use super::super::files::Look;
use super::super::worker::{Worker, token_of};
use super::super::{Nextcloud, WITHIN, chat_path};
use super::OutRecord;

/// Why nothing can be sent at `place`: a thread that can't be one, a title that says nothing. Let go,
/// as [`Place::kept`] does, they would send to the conversation what isn't for it.
pub(in super::super) fn unplaced(place: &Place) -> Option<&'static str> {
    if place.thread.is_some_and(|t| t <= 0) {
        return Some(THREAD_GONE);
    }
    let title = place.title.as_deref()?;
    (thread_title(title) == Err(THREAD_UNTITLED)).then_some(THREAD_UNTITLED)
}

/// Whether `r`, a message whose answer may have been lost, is in its room. One of the conversation is
/// looked for among the last messages; one of a thread, or that begins one, as far back as when it was
/// written, and a room that keeps its messages is no answer.
pub(super) fn sent_before(n: &Nextcloud, r: &OutRecord) -> Result<Look, NextcloudError> {
    if r.place.thread.is_none() && r.place.title_sent().is_none() {
        return Ok(n.talk_sent(&r.token, &r.reference, r.since)?.map_or(Look::NotThere, Look::There));
    }
    match n.talk_look(&r.token, &r.reference, r.since, None) {
        Err(NextcloudError::Refused { status: 400..=499, .. }) => Ok(Look::Unsure),
        looked => looked,
    }
}

/// What is asked of a thread.
enum Wish {
    Title(String),
    Level(NotifyLevel),
}

impl Wish {
    fn ask(&self, n: &Nextcloud, token: &str, thread: i64) -> Result<(), NextcloudError> {
        match self {
            Wish::Title(title) => n.talk_thread_rename(token, thread, title),
            Wish::Level(level) => match n.talk_thread_level(token, thread, *level) {
                // It is asked of the first message, which may have expired: its thread is there still.
                Err(NextcloudError::ThreadGone) if n.talk_thread_there(token, thread).is_ok() => Err(refused(404)),
                asked => asked,
            },
        }
    }
}

/// A refusal without the server's words.
fn refused(status: u16) -> NextcloudError {
    NextcloudError::Refused { status, message: status.to_string() }
}

/// The path of thread `thread` of room `token`.
fn thread_path(token: &str, thread: i64) -> Result<String, NextcloudError> {
    if thread <= 0 {
        return Err(NextcloudError::ThreadGone);
    }
    Ok(format!("{}/threads/{thread}", chat_path(token)?))
}

impl Nextcloud {
    /// Whether thread `thread` of room `token` is there: [`NextcloudError::ThreadGone`] when it isn't.
    /// Asked before what the server would put in the conversation without a word.
    pub fn talk_thread_there(&self, token: &str, thread: i64) -> Result<(), NextcloudError> {
        self.thread_call("GET", &thread_path(token, thread)?, &[])
    }

    /// Thread `thread` of room `token` called `title`, for everyone.
    pub fn talk_thread_rename(&self, token: &str, thread: i64, title: &str) -> Result<(), NextcloudError> {
        self.thread_call("PUT", &thread_path(token, thread)?, &[("threadTitle", title)])
    }

    /// How thread `thread` of room `token` tells the user of its replies.
    pub fn talk_thread_level(&self, token: &str, thread: i64, level: NotifyLevel) -> Result<(), NextcloudError> {
        self.thread_call("POST", &format!("{}/notify", thread_path(token, thread)?), &[("level", &level.talk().to_string())])
    }

    /// A call about one thread, of which only whether it was taken is read. A 404 is the thread's, not
    /// the room's; the room's lobby (412), an answer to a read of its messages, is a refusal here.
    fn thread_call(&self, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<(), NextcloudError> {
        match self.ocs(method, path, fields, WITHIN) {
            Ok(a) if a.status == 412 => Err(refused(412)),
            Err(NextcloudError::Refused { status: 404, .. }) => Err(NextcloudError::ThreadGone),
            asked => asked.map(|_| ()),
        }
    }
}

impl Worker {
    /// `thread` of `room` (a token or a row's id) renamed `title`, for everyone.
    pub(in super::super) fn rename_thread_job(&mut self, room: &str, ask: u64, thread: i64, title: &str) {
        match thread_title(title) {
            Ok(title) => self.thread_wish(room, ask, thread, &Wish::Title(title)),
            Err(why) => self.thread_done(room, ask, Some(why.into())),
        }
    }

    /// How `thread` of `room` tells of its replies.
    pub(in super::super) fn thread_level_job(&mut self, room: &str, ask: u64, thread: i64, level: NotifyLevel) {
        self.thread_wish(room, ask, thread, &Wish::Level(level));
    }

    /// `wish` asked once, how it went told, then the threads as they are now: whatever was answered, or
    /// not, what is shown of this one may no longer be so.
    fn thread_wish(&mut self, room: &str, ask: u64, thread: i64, wish: &Wish) {
        let asking = match token_of(room) {
            None => Err(NextcloudError::Gone.to_string()),
            Some(_) if thread <= 0 => Err(THREAD_GONE.to_string()),
            Some(token) => self.thread_client().map(|n| (token, n)),
        };
        let (token, n) = match asking {
            Ok(asking) => asking,
            Err(why) => return self.thread_done(room, ask, Some(why)),
        };
        let went = wish.ask(&n, &token, thread);
        match &went {
            Ok(()) => {
                self.succeeded();
                // Told of its replies, a thread is followed, or no longer is: as the server says.
                if matches!(wish, Wish::Level(_)) {
                    self.followed_moved();
                }
            }
            Err(e) => self.trouble_unless_refused(e),
        }
        self.thread_done(room, ask, went.err().map(|e| self.why_not_changed(&token, wish, &e)));
        if !self.blocked() {
            self.threads_job(&token);
        }
    }

    /// The client for what is asked of a thread, now or never.
    fn thread_client(&mut self) -> Result<Nextcloud, String> {
        if self.offline || self.blocked() {
            return Err(THREAD_OFFLINE.into());
        }
        self.client().ok_or_else(|| NextcloudError::SignIn.to_string())
    }

    fn why_not_changed(&self, token: &str, wish: &Wish, e: &NextcloudError) -> String {
        let read_only = self.rooms.get(token).is_some_and(|r| r.room.read_only);
        match (e, wish) {
            (NextcloudError::ThreadGone, _) => THREAD_GONE.into(),
            (NextcloudError::Refused { status: 412, .. }, _) => POLL_CLOSED_ROOM.into(),
            (NextcloudError::Refused { status: 403, .. }, _) if read_only => POLL_CLOSED_ROOM.into(),
            (NextcloudError::Refused { status: 403, .. }, Wish::Title(_)) => THREAD_NOT_YOURS.into(),
            (NextcloudError::Refused { status: 406, .. }, Wish::Title(_)) => THREAD_NO_RENAME.into(),
            (NextcloudError::Refused { status, .. }, _) if *status < 500 => refused(*status).to_string(),
            (NextcloudError::SignIn | NextcloudError::Busy { .. }, _) => e.to_string(),
            // No answer, or none that says.
            _ => THREAD_OFFLINE.into(),
        }
    }

    fn thread_done(&self, room: &str, ask: u64, error: Option<String>) {
        let room = token_of(room).unwrap_or_else(|| room.to_string());
        self.emit(Event::ThreadDone { account: self.account.clone(), room, ask, error });
    }
}
