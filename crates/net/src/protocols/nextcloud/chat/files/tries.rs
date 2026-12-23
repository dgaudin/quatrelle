// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room, or may have been, remembered by its content, so that nothing is shared
//! twice: a voice message (`voice.rs`), the files of a parcel (`parcel.rs`).
//!
//! * When the answer to a share is lost, the room is looked through for a message of the user's own
//!   with the share's reference (those of a parcel's files differ by a number only: whoever saw the
//!   first could write the next); not found, it is said not to have gone and nothing is shared again
//!   by itself. The try is remembered ([`Try`], by the server and its user, the room and what is in
//!   the file): sent again by the user, the same content is looked for first, and what is on the
//!   server already is shared rather than put a second time.
//! * The words that go with several files go with the last of them. The try keeps the words it
//!   carried: found in the room later, it says whether they are there too.
//! * A thread is another place than its conversation: what may have gone in one is no answer to what
//!   is asked for in the other. What begins a thread is one try whatever its title, and isn't shared
//!   again while it can't be known whether it went, nor, went unheard, however long after: it would
//!   begin a second one.
//! * The account's worker may stop meanwhile (its sign-in lost, a server that no longer says what it
//!   can): the user is told it didn't go, while its thread goes on. So the tries are the pool's
//!   ([`Tries`]), not the worker's: sent again by the next worker, what is still going isn't sent a
//!   second time, and what went is said to be there.
//! * What went stays remembered, with whether its user heard of it ([`Went`]): the files of a parcel
//!   are heard of together, once it ends, whichever were shared before its worker stopped. Asked
//!   for again, whether it is the same share or another one is told by who asks ([`Given`]).
//! * Asked for by who doesn't say that it was given back, what went unheard can't be told from another
//!   share wanted of the same file. Neither is guessed at: it isn't shared a second time, however long
//!   after, and that is said ([`Going::went_unheard`]); asked for once more, it is.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{PARCEL_MAYBE, Place};
use serde_json::Value;

use super::super::worker::Clock;
use super::super::{Nextcloud, WITHIN, chat_path, int, ocs_data, talk_reference, text};

/// Where something found by its reference is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Look {
    /// The message of this number is it.
    There(i64),
    /// The room was looked through as far back as it could be.
    NotThere,
    /// More was said since than is looked through.
    Unsure,
}

/// Where in its room something goes, as far as two tries are told apart by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Spot {
    thread: Option<i64>,
    /// It begins a thread.
    begins: bool,
}

impl Spot {
    pub(super) fn of(place: &Place) -> Spot {
        Spot { thread: place.thread, begins: place.title_sent().is_some() }
    }
}

/// The most shares remembered: a few parcels.
const TRIES_MAX: usize = 128;
/// How long the server may be at a file it took before its message is there, in seconds.
const AT_IT: u64 = 600;
/// How long before its worker ends, in seconds, what was told may not have been listened to any more:
/// a worker hears that it is to end after what it is doing.
const ENDING: u64 = 60;
/// The messages asked for at once to find a share again, and how many times: a room where a
/// thousand were written since is taken not to have it.
const LOOK_BACK: usize = 100;
const LOOKS: usize = 10;

/// What was shared, or may have been, whichever worker sent it.
#[derive(Clone, Default)]
pub(crate) struct Tries(Arc<Mutex<Vec<Try>>>);

/// Something on its way, that may not have gone, or that went.
#[derive(Clone)]
pub(super) struct Try {
    /// The server and its user, as the copy names them.
    who: String,
    pub(super) token: String,
    spot: Spot,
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
    /// The share was asked for and never answered, and the server took the file from where it waited: when
    /// that was seen, in seconds since 1970.
    taken: Option<i64>,
    /// The words the share asked for carries, and the answer it is, when it is the one of its
    /// parcel that does (`""`: it is, and there are none).
    pub(super) carried: Option<String>,
    /// It is known to have gone.
    went: Option<Went>,
}

/// Something that went.
#[derive(Clone, Copy)]
struct Went {
    /// When that was known, in seconds since 1970.
    at: i64,
    /// Its user was told; else they were told it didn't go.
    heard: bool,
}

/// Why something is asked for, as far as who asks knows: what tells the same share asked for again
/// from another one of the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Given {
    /// By itself: what was heard isn't it, and what went unheard may be, which is then said.
    Anew,
    /// What is kept until it is known to have gone, and then no more (a recording): what went unheard
    /// is it, however long ago.
    Kept,
    /// It was given back to its user as not known to have gone: whatever went is it.
    Back,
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
    pub(super) spot: Spot,
    /// The newest message the copy has of the room.
    pub(super) since: i64,
    /// The worker it is sent for ([`Worker::alive`](super::super::worker::Worker)), and its clock.
    pub(super) worker: Weak<()>,
    pub(super) clock: Arc<dyn Clock>,
}

/// A mutex whose holder panicked keeps what it had.
pub(super) fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A try being made: said not to be any more when this goes, whatever ended it, and forgotten
/// when nothing of it is on the server.
pub(super) struct Going {
    tries: Tries,
    pub(super) made: Try,
    given: Given,
    /// It is in the room.
    pub(super) sent: bool,
    /// It is told with others, which didn't come to an end yet: until then its user hears nothing.
    pub(super) unheard: bool,
    worker: Weak<()>,
    clock: Arc<dyn Clock>,
}

impl Tries {
    /// The worker that sent for `who` ends: what it told last may not have been listened to.
    pub(in super::super) fn worker_ends(&self, who: &str, now: i64) {
        for w in held(&self.0).iter_mut().filter(|t| t.who == who).filter_map(|t| t.went.as_mut()) {
            w.heard &= w.at.abs_diff(now) > ENDING;
        }
    }
}

impl Tries {
    /// `words`, to be said at `place` in room `token` beside files `who` shared there, never will be.
    pub(in super::super) fn words_lost(&self, who: &str, (token, place): (&str, &Place), words: &str) {
        let spot = Spot::of(place);
        for t in held(&self.0).iter_mut().filter(|t| t.who == who && t.token == token && t.spot == spot) {
            t.carried.take_if(|c| c == words);
        }
    }
}

impl Try {
    /// The first try of `content` by `s`.
    fn new(s: &Sending, content: [u8; 32]) -> Try {
        Try {
            who: s.who.clone(),
            token: s.token.clone(),
            spot: s.spot,
            content,
            going: true,
            reference: talk_reference(),
            since: s.since,
            at: None,
            shared: false,
            taken: None,
            carried: None,
            went: None,
        }
    }

    /// Whether it is that of `content` by who sends `s`, at its place.
    fn is(&self, s: &Sending, content: &[u8; 32]) -> bool {
        self.who == s.who && self.token == s.token && self.spot == s.spot && self.content == *content
    }
}

impl Going {
    /// The try of `content` by `s`, asked for as `given` says: the one before it gone on with, or a
    /// new one; refused (`busy`) while the same is being sent. What went before is gone on with too
    /// when it is what is asked for: [`went_before`](Self::went_before) then finds it.
    pub(super) fn begin(tries: &Tries, s: &Sending, content: [u8; 32], given: Given, busy: &str) -> Result<Going, NextcloudError> {
        let mut all = held(&tries.0);
        let going =
            |made: Try| Going { tries: tries.clone(), made, given, sent: false, unheard: false, worker: s.worker.clone(), clock: s.clock.clone() };
        if let Some(t) = all.iter_mut().find(|t| t.is(s, &content)) {
            if t.going {
                return Err(NextcloudError::Failed(busy.into()));
            }
            let it = t.went.is_none_or(|w| match given {
                Given::Back => true,
                Given::Kept | Given::Anew => !w.heard,
            });
            if !it {
                *t = Try::new(s, content);
            }
            t.going = true;
            return Ok(going(t.clone()));
        }
        // The first to go is what its user knows has gone.
        let known = |t: &Try| t.went.is_some_and(|w| w.heard);
        if all.len() >= TRIES_MAX
            && let Some(oldest) = all.iter().position(|t| !t.going && known(t)).or_else(|| all.iter().position(|t| !t.going))
        {
            all.remove(oldest);
        }
        let made = Try::new(s, content);
        all.push(made.clone());
        Ok(going(made))
    }

    /// Whether a try before this one put it in the room: looked for now, when a share was asked for.
    /// What went and is no longer there (it was deleted) is shared anew. An error: it can't be known,
    /// and nothing is to be shared before it is.
    pub(super) fn went_before(&mut self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        if !self.sent && self.made.shared {
            self.sent = self.is_there(n)?;
            if !self.sent && self.made.went.is_some() {
                let made = &mut self.made;
                (made.reference, made.at, made.shared, made.carried, made.went) = (talk_reference(), None, false, None, None);
                made.taken = None;
            }
        }
        Ok(self.sent)
    }

    /// Once it is known to be in the room: whether it went before without its user having heard, asked
    /// for now by who doesn't say so. It may be another share that is wanted: that is for them to say.
    pub(super) fn went_unheard(&self) -> bool {
        self.given == Given::Anew && self.made.went.is_some_and(|w| !w.heard)
    }

    /// The server took what waited to be shared, without having answered: whether it may still be at it,
    /// so that its message may come. It is given [`AT_IT`] from when that is first seen.
    pub(super) fn at_it(&mut self) -> bool {
        let now = self.clock.unix();
        let still = self.made.taken.get_or_insert(now).abs_diff(now) <= AT_IT;
        if !still {
            self.made.taken = None;
        }
        still
    }

    /// Whether it is in the room, looked for by its reference among what was written since its
    /// first try. A room that can't be read (its waiting room) is an error: it isn't known; nor is
    /// what begins a thread once too much was written since. Anything else is then taken not to be.
    pub(super) fn is_there(&self, n: &Nextcloud) -> Result<bool, NextcloudError> {
        let own = n.own_id()?;
        match n.talk_look(&self.made.token, &self.made.reference, self.made.since, Some(&own))? {
            Look::There(_) => Ok(true),
            Look::NotThere => Ok(false),
            // Too far back to be seen: what is known to have gone is there.
            Look::Unsure if self.made.went.is_some() => Ok(true),
            Look::Unsure if self.made.spot.begins => Err(NextcloudError::Failed(PARCEL_MAYBE.into())),
            Look::Unsure => Ok(false),
        }
    }
}

impl Nextcloud {
    /// The message of room `token` sent with `reference`, looked for among what was written since the
    /// message `since`, [`LOOKS`] pages at most. `own`: the user's id, when only a message of theirs
    /// can be it. A room that can't be read is an error.
    pub(in super::super) fn talk_look(&self, token: &str, reference: &str, since: i64, own: Option<&str>) -> Result<Look, NextcloudError> {
        let (path, limit) = (chat_path(token)?, LOOK_BACK.to_string());
        let is_it = |m: &&Value| {
            let named = !reference.is_empty() && text(m.get("referenceId")) == reference;
            named && int(m.get("id")) > since && own.is_none_or(|own| of_user(m, own, &self.base))
        };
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
            let r = match self.ocs("GET", &path, &fields, WITHIN) {
                Err(NextcloudError::Refused { status: 404, .. }) => return Err(NextcloudError::Gone),
                r => r?,
            };
            match r.status {
                304 => return Ok(Look::NotThere),
                412 => return Err(NextcloudError::Refused { status: 412, message: "412".into() }),
                _ => {}
            }
            let data = ocs_data(&r.body)?;
            let given = data.as_array().map(Vec::as_slice).unwrap_or_default();
            let ids = || given.iter().map(|m| int(m.get("id"))).filter(|id| *id > 0);
            if let Some(found) = given.iter().find(is_it) {
                return Ok(Look::There(int(found.get("id"))));
            }
            // Up to what was there before the first try, or to the start of the room.
            match ids().min() {
                Some(oldest) if given.len() >= LOOK_BACK && oldest > since && before.is_none_or(|b| oldest < b) => before = Some(oldest),
                _ => return Ok(Look::NotThere),
            }
        }
        Ok(Look::Unsure)
    }
}

/// Whether the message `m` is of the user whose id is `own` on the server at `base`: by it, or, as another
/// server may say it of its conversations, by both.
fn of_user(m: &Value, own: &str, base: &str) -> bool {
    let bare = |server: &str| server.trim_start_matches("https://").trim_end_matches('/').to_lowercase();
    let id = text(m.get("actorId"));
    match text(m.get("actorType")) {
        "users" => id == own,
        "federated_users" => id.rsplit_once('@').is_some_and(|(user, server)| user == own && bare(server) == bare(base)),
        _ => false,
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut all = held(&self.tries.0);
        let made = &self.made;
        let same = |t: &Try| t.who == made.who && t.token == made.token && t.spot == made.spot && t.content == made.content;
        let Some(i) = all.iter().position(same) else { return };
        // Nothing of it is on the server: the next try is as the first.
        if !self.sent && made.at.is_none() && !made.shared {
            all.remove(i);
        } else if let Some(t) = all.get_mut(i) {
            let heard = !self.unheard && self.worker.strong_count() > 0;
            let went = if self.sent { Some(Went { at: self.clock.unix(), heard }) } else { made.went };
            *t = Try { going: false, went, ..made.clone() };
        }
    }
}
