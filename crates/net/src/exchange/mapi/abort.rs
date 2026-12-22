// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages an Exchange server holds to send at their time, called off (`RopAbortSubmit`,
//! [MS-OXOMSG] 2.2.4.2) before they're taken out of its Outbox: only that is said to keep one from
//! going. A server may refuse it, and then the message can still be sent.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::ids::EntryId;
use super::submit::{Known, Session, open_mailbox};
use super::{Fail, rops};
use crate::ews::Client;

/// What the server said of a message it was asked not to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aborted {
    /// It won't send it: called off, or it wasn't waiting to be sent.
    Off,
    /// It refused, wasn't asked, or its answer can't be read: it may still send it.
    Refused,
}

/// Ask the server not to send the messages with these EntryIDs, as EWS gives them: what it said
/// of each. Never an error: whatever fails is [`Aborted::Refused`], said in the log.
pub(crate) fn abort(c: &Client, known: &mut Known, entries: &[Vec<u8>]) -> Vec<Aborted> {
    let mut said = vec![Aborted::Refused; entries.len()];
    if entries.is_empty() {
        return said;
    }
    if known.is_off() {
        log::info!("mapi: {}: refused before: a message waiting there isn't called off", c.host());
        return said;
    }
    let done = catch_unwind(AssertUnwindSafe(|| ask(c, known, entries, &mut said)));
    match done {
        Ok(Ok(())) => {}
        Ok(Err(why)) => log::warn!("mapi: {}: calling off a message: {why}", c.host()),
        Err(_) => log::warn!("mapi: {}: calling off a message: reading an answer failed unexpectedly", c.host()),
    }
    said
}

fn ask(c: &Client, known: &mut Known, entries: &[Vec<u8>], said: &mut [Aborted]) -> Result<(), Fail> {
    let end = known.endpoint(c)?;
    let mut s = Session::connect(c, &end, known)?;
    let done = one_by_one(c, &mut s, &end, entries, said);
    if !matches!(&done, Err(Fail::Net(_))) {
        s.disconnect();
    }
    done
}

fn one_by_one(c: &Client, s: &mut Session, end: &super::discover::Endpoint, entries: &[Vec<u8>], said: &mut [Aborted]) -> Result<(), Fail> {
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
            Err(why) => log::warn!("mapi: {}: calling off a message: {why}", c.host()),
        }
    }
    Ok(())
}
