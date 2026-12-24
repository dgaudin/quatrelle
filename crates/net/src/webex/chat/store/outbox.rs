// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is going out, kept until it went or its writer let it go: `outbox/<n>.json`, `n` its place in 20
//! digits.
//!
//! It is read back as hostile as the rest of the copy, and more is at stake: what is in it is sent. A
//! record goes only for whom it says it is by ([`OutRecord::by`]), under its own name and within the
//! bounds of what can be written ([`sound`]); any other is passed over, counted in the log, and left where
//! it is.

use std::path::Path;

use quatrelle_mime::rich::webex::webex_write;
use quatrelle_model::pim::teams::{LOCAL_MAX, MAX_MENTIONS, OUTBOX_MAX, OutKind, OutState, Unsent, one_line};
use quatrelle_model::pim::webex::{DirectTo, NewText, webex_address_ok, webex_id_ok};
use quatrelle_store::{Result, StoreError};

use super::{Copy, json};
use crate::webex::chat::outbox::{KNOWN, OutRecord};

const OUTBOX: &str = "outbox";
/// The most bytes of a record.
const MAX_OUT: usize = 1 << 20;
/// The most runs of a text: those that write nothing would cost memory alone.
const MAX_RUNS: usize = 10_000;
/// The longest path of a file, in bytes.
const MAX_PATH: usize = 4 << 10;
/// The longest code of an answer.
const MAX_CODE: usize = 64;
/// The last place there is.
const LAST: u64 = 1 << 62;
/// Places are given one after the other: nobody comes to this one. A record from here on was put there by
/// something else, and those that follow aren't given places after it, which would run out.
const FAR: u64 = LAST / 2;
/// The last millisecond of the year 9999.
pub(in crate::webex::chat) const LAST_TIME: i64 = 253_402_300_799_999;

fn key(seq: u64) -> String {
    format!("{OUTBOX}/{seq:020}.json")
}

/// The place a record's name says.
fn seq_of(name: &str) -> Option<u64> {
    let digits = name.strip_suffix(".json").filter(|d| d.len() == 20 && d.bytes().all(|b| b.is_ascii_digit()))?;
    digits.parse().ok().filter(|seq| (1..=LAST).contains(seq))
}

/// Whether the engine could have given this id.
pub(in crate::webex::chat) fn local_ok(local: &str) -> bool {
    (1..=LOCAL_MAX).contains(&local.len()) && local.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether `text` can be sent: words Webex takes, of a size to keep.
pub(in crate::webex::chat) fn text_ok(text: &NewText) -> bool {
    text.mentions.len() <= MAX_MENTIONS
        && text.body.blocks.iter().map(|b| b.runs.len().saturating_add(1)).sum::<usize>() <= MAX_RUNS
        && webex_write(&text.body, &text.mentions).is_ok()
}

pub(in crate::webex::chat) fn to_ok(to: &DirectTo) -> bool {
    match to {
        DirectTo::Person(id) => webex_id_ok(id),
        DirectTo::Address(address) => webex_address_ok(address),
    }
}

/// Whether `r` is one the outbox of the user `me` keeps.
fn sound(r: &OutRecord, me: &str) -> bool {
    let time = |at: i64| (0..=LAST_TIME).contains(&at);
    let place = match &r.to {
        Some(to) => r.chat.is_empty() && to_ok(to) && r.what == OutKind::Send && r.file.is_none() && r.reply_to.is_none(),
        None => webex_id_ok(&r.chat),
    };
    let what = match &r.what {
        OutKind::Send => true,
        OutKind::Edit { message, created } | OutKind::Delete { message, created } => {
            webex_id_ok(message) && time(*created) && r.file.is_none() && r.reply_to.is_none()
        }
        OutKind::React { .. } | OutKind::Undelete { .. } => false,
    };
    let file = r.file.as_ref().is_none_or(|f| f.path.len() <= MAX_PATH && time(f.modified));
    let state = match &r.state {
        OutState::NotSent { reason, code } => {
            let dated = !matches!(reason, Unsent::Old { made } if !time(*made));
            dated && code.as_ref().is_none_or(|code| code.len() <= MAX_CODE && one_line(code) == *code)
        }
        _ => true,
    };
    r.by == me
        && place
        && what
        && file
        && state
        && local_ok(&r.local)
        && r.reply_to.as_deref().is_none_or(webex_id_ok)
        && [r.made, r.since, r.posted].into_iter().all(time)
        && r.known.len() <= KNOWN
        && r.known.iter().all(|id| webex_id_ok(id))
        && text_ok(&r.text)
}

/// What a file is called, by where it is.
pub(in crate::webex::chat) fn name_of(path: &str) -> String {
    Path::new(path).file_name().map(|n| one_line(&n.to_string_lossy())).unwrap_or_default()
}

impl Copy {
    /// What is going out for the user `me`, in order; and the place of the next one, which nothing has.
    pub(in crate::webex::chat) fn outbox(&self, me: &str) -> (Vec<OutRecord>, u64) {
        let names = self.names(OUTBOX);
        let mut seqs: Vec<u64> = names.iter().filter_map(|n| seq_of(n)).collect();
        seqs.sort_unstable();
        let mut next = seqs.iter().rfind(|seq| **seq < FAR).map_or(1, |last| last.saturating_add(1));
        while seqs.binary_search(&next).is_ok() {
            next = next.saturating_add(1);
        }
        let all: Vec<OutRecord> = seqs.iter().take(OUTBOX_MAX.saturating_mul(2)).filter_map(|seq| self.out_at(*seq, me)).take(OUTBOX_MAX).collect();
        let passed = names.len().saturating_sub(all.len());
        if passed > 0 {
            log::warn!("webex copy: {passed} records of what is going out can't be read, or aren't this person's: they aren't sent");
        }
        (all, next)
    }

    fn out_at(&self, seq: u64, me: &str) -> Option<OutRecord> {
        let bytes = self.read(&key(seq)).filter(|b| b.len() <= MAX_OUT)?;
        let mut r: OutRecord = serde_json::from_slice(&bytes).ok().filter(|r: &OutRecord| r.seq == seq && sound(r, me))?;
        if let Some(file) = &mut r.file {
            // What the person is shown of it is what would go.
            file.name = name_of(&file.path);
        }
        Some(r)
    }

    /// One kept as it is now. One that wouldn't be read back isn't written: an error.
    pub(in crate::webex::chat) fn put_out(&self, r: &OutRecord) -> Result<()> {
        let bytes = json(OUTBOX, r)?;
        if !(1..=LAST).contains(&r.seq) || !sound(r, &r.by) || bytes.len() > MAX_OUT {
            let source = std::io::Error::new(std::io::ErrorKind::InvalidInput, "it can't be kept");
            return Err(StoreError::Io { path: OUTBOX.into(), source });
        }
        self.write(&[(key(r.seq), bytes)])
    }

    pub(in crate::webex::chat) fn remove_out(&self, seq: u64) -> Result<()> {
        self.remove(&key(seq))
    }
}

/// What is read of a hostile outbox (the `webex_store` fuzz target): the user's own alone, in order, each
/// kept again as it is.
pub(super) fn holds(copy: &Copy, me: &str) -> std::result::Result<(), String> {
    let (all, next) = copy.outbox(me);
    if all.len() > OUTBOX_MAX || !all.is_sorted_by(|a, b| a.seq < b.seq) || all.iter().any(|r| r.seq == next) || next > LAST {
        return Err("too much going out, or out of its order".into());
    }
    for r in all.iter().take(20) {
        if r.by != me {
            return Err("what someone else wrote would go".into());
        }
        copy.put_out(r).map_err(|_| "one that was read isn't kept".to_string())?;
    }
    if copy.outbox(me).0 != all { Err("read again, it is otherwise".into()) } else { Ok(()) }
}
