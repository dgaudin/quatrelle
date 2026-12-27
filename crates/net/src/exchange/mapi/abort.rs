// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages an Exchange server holds to send at their time, called off (`RopAbortSubmit`,
//! [MS-OXOMSG] 2.2.4.2) before they're taken out of its Outbox: only that is said to keep one from
//! going. A server may refuse it, and then the message can still be sent.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use super::ids::EntryId;
use super::submit::{Known, SESSION_GONE, STALLS, Session, open_mailbox};
use super::{Fail, rops};
use crate::ews::Client;
use crate::{NetError, Result};

/// What the server said of a message it was asked not to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aborted {
    /// It won't send it: called off, or it wasn't waiting to be sent.
    Off,
    /// It refused, wasn't asked, or its answer can't be read: it may still send it.
    Refused,
}

/// How long after it didn't answer the server isn't asked again: the messages called off one after
/// the other, or the same one at once again, are one try, and wait for its answer once.
const APART: Duration = Duration::from_secs(30);
/// How long a failure counts for the next: later, it's another trouble.
const COUNTS_FOR: Duration = Duration::from_secs(300);

/// The server's MAPI not answering when it's asked to call a message off: when it last didn't,
/// and how many times in a row. The trouble is the server's: the count is every message's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stalled {
    at: Instant,
    times: u8,
}

impl Stalled {
    /// Whether it's worth asking again in a while: the third time in a row, it isn't.
    fn is_worth_asking_again(&self) -> bool {
        self.times < STALLS
    }

    /// It didn't answer at `now` either.
    fn once_more(before: Option<Stalled>, now: Instant) -> Stalled {
        let counts = |s: &Stalled| s.is_worth_asking_again() && now.saturating_duration_since(s.at) < COUNTS_FOR;
        Stalled { at: now, times: before.filter(counts).map_or(1, |s| s.times.saturating_add(1)) }
    }
}

/// Whether `why` says nothing of the message, and may clear by itself: the network, a server busy
/// or starting again. A sign-in refused there isn't, EWS having just taken it.
fn may_clear(why: &Fail) -> bool {
    matches!(
        why,
        Fail::Http(502..=504) | Fail::Code(SESSION_GONE) | Fail::Net(NetError::Io(_) | NetError::Closed(_) | NetError::Tls(_) | NetError::Later(_))
    )
}

/// Kept with a message that waits for the server to be asked again.
const NOT_ANSWERING: &str = "the server can't be asked for now not to send it at its time";

/// Ask the server not to send the messages with these EntryIDs, as EWS gives them: what it said
/// of each. Whatever fails is [`Aborted::Refused`], said in the log; but when `can_wait`, a server
/// that doesn't answer for now is [`NetError::Later`], a few times in a row: nothing was said of
/// the messages yet, and they're to be left where they are and asked about again.
pub(crate) fn abort(c: &Client, known: &mut Known, entries: &[Vec<u8>], can_wait: bool) -> Result<Vec<Aborted>> {
    let mut said = vec![Aborted::Refused; entries.len()];
    if entries.is_empty() {
        return Ok(said);
    }
    if known.is_off() {
        log::info!("mapi: {}: refused before: a message waiting there isn't called off", c.host());
        return Ok(said);
    }
    if can_wait && let Some(just_now) = known.stalled.filter(|s| s.at.elapsed() < APART) {
        return if just_now.is_worth_asking_again() { Err(NetError::Later(NOT_ANSWERING.into())) } else { Ok(said) };
    }
    let done = catch_unwind(AssertUnwindSafe(|| ask(c, known, entries, &mut said, can_wait)));
    match done {
        Ok(Ok(())) => known.stalled = None,
        Ok(Err(why)) => {
            if may_clear(&why) {
                let stalled = Stalled::once_more(known.stalled, Instant::now());
                known.stalled = Some(stalled);
                if can_wait && stalled.is_worth_asking_again() {
                    log::info!("mapi: {}: calling off a message: {why}; asked again in a while", c.host());
                    return Err(NetError::Later(NOT_ANSWERING.into()));
                }
            }
            log::warn!("mapi: {}: calling off a message: {why}", c.host());
        }
        Err(_) => log::warn!("mapi: {}: calling off a message: reading an answer failed unexpectedly", c.host()),
    }
    Ok(said)
}

fn ask(c: &Client, known: &mut Known, entries: &[Vec<u8>], said: &mut [Aborted], can_wait: bool) -> std::result::Result<(), Fail> {
    let end = known.endpoint(c)?;
    let mut s = Session::connect(c, &end, known)?;
    let done = one_by_one(c, &mut s, &end, entries, said, can_wait);
    if !matches!(&done, Err(Fail::Net(_))) {
        s.disconnect();
    }
    done
}

fn one_by_one(
    c: &Client,
    s: &mut Session,
    end: &super::discover::Endpoint,
    entries: &[Vec<u8>],
    said: &mut [Aborted],
    can_wait: bool,
) -> std::result::Result<(), Fail> {
    let too_long = || Fail::Unreadable("ids too long to ask with");
    let mailbox = open_mailbox(s, end)?;
    for (entry, said) in entries.iter().zip(said) {
        let Some(ids) = EntryId::read(entry).filter(|ids| ids.mailbox == mailbox.guid) else {
            log::warn!("mapi: {}: calling off a message: the EntryID EWS gives", c.host());
            continue;
        };
        let asked = s
            .execute(rops::short_ids(&mailbox, &ids.folder, &ids.message).ok_or_else(too_long))
            .and_then(|held| rops::short_ids_read(&held))
            .and_then(|(folder, message)| s.execute(rops::abort(&mailbox, folder, message).ok_or_else(too_long)))
            .and_then(|held| rops::aborted(&held));
        match asked {
            Ok(()) => *said = Aborted::Off,
            // Lost, the session has nothing more to say.
            Err(why @ Fail::Net(_)) => return Err(why),
            // Nor has a server that's to be asked again.
            Err(why) if can_wait && may_clear(&why) => return Err(why),
            Err(why) => log::warn!("mapi: {}: calling off a message: {why}", c.host()),
        }
    }
    Ok(())
}

#[cfg(test)]
impl Known {
    /// Tests: as if the server had last failed to answer a minute earlier than it did.
    #[allow(clippy::expect_used)]
    pub(crate) fn a_minute_later(&mut self) {
        if let Some(s) = &mut self.stalled {
            s.at = s.at.checked_sub(Duration::from_secs(60)).expect("a computer started a minute ago");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three tries, then it starts over; so it does long after.
    #[test]
    fn the_third_failure_in_a_row_is_the_last() {
        let start = Instant::now();
        let mut stalled = None;
        let mut fails = |secs: u64| {
            let s = Stalled::once_more(stalled, start + Duration::from_secs(secs));
            stalled = Some(s);
            s.is_worth_asking_again()
        };
        assert_eq!([0, 60, 120, 180, 240, 300].map(&mut fails), [true, true, false, true, true, false]);
        assert_eq!([400, 460, 4000, 4060, 4120].map(&mut fails), [true, true, true, true, false]);
    }
}
