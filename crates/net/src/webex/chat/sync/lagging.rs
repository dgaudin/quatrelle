// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's listings may be behind what was just done, and one behind another, for [`LAG_MS`] at most:
//!
//! * the list says that a space moved, and the page of its messages read at once has nothing so recent:
//!   the space isn't taken for read so far. It is read again [`AGAIN`] later, then once that minute is
//!   over ([`Behind`]), and what comes by then is new. After that, what moved it wasn't a message
//!   (someone joined, one was deleted): it waits for its turn, as the others do;
//! * a space the list didn't have may have been there: what was written in it since a minute before the
//!   list was last read is new ([`new_since`]);
//! * a space just made, or just heard of, may not be in the whole list yet ([`may_be_unlisted`]).

use quatrelle_model::pim::webex::assumed::LAG_MS;

use super::*;

/// How long after its first reading a space whose messages are behind is read again.
const AGAIN: Duration = Duration::from_secs(10);
const LAG: Duration = Duration::from_millis(LAG_MS.unsigned_abs());

/// A space whose last page had nothing so recent as its activity.
#[derive(Clone, Copy)]
pub(super) struct Behind {
    activity: i64,
    /// When it was first read so.
    since: Duration,
    due: Duration,
}

/// Whether `page`, the newest messages of `r` read at `server` (Webex's time, in milliseconds), says all
/// that its activity does, or never will: else when it is read again is noted.
pub(super) fn caught_up(w: &mut Worker, r: &SpaceRecord, page: &[ChatMessage], server: i64) -> bool {
    let (chat, activity, now) = (&r.space.id, r.space.activity, w.now());
    let shown = page.iter().any(|m| m.created.max(m.modified) >= activity);
    let before = w.sync.behind.get(chat).copied().filter(|b| b.activity == activity);
    let since = before.map_or(now, |b| b.since);
    // By Webex's clock, and by this one whatever that one says.
    let left = LAG_MS.saturating_sub(server.saturating_sub(activity)).clamp(0, LAG_MS);
    let left = Duration::from_millis(left.unsigned_abs()).min(since.saturating_add(LAG).saturating_sub(now));
    if shown || left.is_zero() {
        w.sync.behind.remove(chat);
        return true;
    }
    let wait = if before.is_none() { left.min(w.slowed(AGAIN)) } else { left };
    w.sync.behind.insert(chat.clone(), Behind { activity, since, due: now.saturating_add(wait) });
    false
}

/// How far `r` is read, for the next one to be chosen at `now`: one that is behind isn't read before it is
/// due, unless it moved again; and whether it was read since it moved.
pub(super) fn held(w: &Worker, r: &SpaceRecord, now: Duration) -> (i64, bool) {
    match w.sync.behind.get(&r.space.id).filter(|b| b.activity == r.space.activity) {
        Some(b) if b.due > now => (r.space.activity, true),
        Some(_) => (r.seen, true),
        None => (r.seen, false),
    }
}

/// How long until one that is behind is due.
pub(super) fn next(w: &Worker, now: Duration) -> Option<Duration> {
    w.sync.behind.values().map(|b| b.due.saturating_sub(now)).filter(|wait| !wait.is_zero()).min()
}

/// Since when what is in a space new to the copy is new, the list last read at `list`.
pub(super) fn new_since(list: i64) -> i64 {
    list.saturating_sub(LAG_MS)
}

/// The space `chat` is new to the copy, at `server`.
pub(super) fn met(w: &mut Worker, chat: &str, server: i64) {
    w.sync.met.retain(|_, at| server.saturating_sub(*at) < LAG_MS);
    w.sync.met.insert(chat.to_string(), server);
}

/// Whether a list begun at `started` may be too old to have `r`.
pub(super) fn may_be_unlisted(w: &Worker, r: &SpaceRecord, started: i64) -> bool {
    let known = w.sync.met.get(&r.space.id).copied().unwrap_or(0).max(r.space.created);
    known > started.saturating_sub(LAG_MS)
}
