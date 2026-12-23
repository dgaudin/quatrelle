// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message that goes with a file: read from the disk as it is sent, one at a time. What it came to is
//! the outbox's to judge ([`outbox::uploaded`]).

use super::*;
use crate::webex::chat::outbox;

/// See [`super::upload`].
pub(super) fn start(w: &mut Worker, out: &OutRecord) -> bool {
    if w.files.sending.is_some() || w.offline || w.theirs != Some(true) || w.blocked().is_some() {
        return false;
    }
    let mut line = w.api.line(w.d.clock.clone(), w.files.stop.clone());
    let (seq, out) = (out.seq, out.clone());
    // Whether it went isn't known: it isn't sent again unasked.
    let going = on_a_thread(w, "file-up", News::Sent(seq, Err(ApiError::Unconfirmed)), move || News::Sent(seq, line.send(&out)));
    if going {
        w.files.sending = Some(seq);
    }
    going
}

pub(super) fn sent(w: &mut Worker, seq: u64, result: Result<Value, ApiError>) {
    w.files.sending = None;
    match &result {
        Ok(_) => log::info!("webex: a file sent"),
        // The file's own trouble says nothing of the connection.
        Err(ApiError::FileGone) => log::info!("webex: a file wasn't sent: it changed"),
        Err(e) => w.trouble(e),
    }
    outbox::uploaded(w, seq, result);
}
