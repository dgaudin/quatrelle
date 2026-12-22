// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: messages an Exchange server holds to send at their time (Delay Delivery),
//! deleted or moved out of its Outbox by the user, from Quatrelle's copy of that folder. Only
//! taken out of there, Exchange may send one all the same: it's called off first
//! ([`crate::exchange::mapi::abort`]), then taken out as any message. One the server may still
//! send is said.

use super::*;
use crate::worker::send::held::MAY_STILL_GO;

/// The most of them looked for again once they're out.
const LOOKED_FOR_AGAIN: usize = 10;

/// Messages the server was to send, called off before a change takes them out of its Outbox.
#[derive(Default)]
pub(super) struct CalledOff {
    message_ids: Vec<String>,
    /// The server didn't say it won't send them all.
    unsure: bool,
}

impl Worker {
    /// Call off what `op` is about to take out of the account's own Outbox on an Exchange server.
    /// An error the change itself would meet (offline, busy, the sign-in) keeps it waiting;
    /// anything else lets it go on, and is told once it's done.
    pub(super) fn call_off_first(&mut self, op: &Op) -> Result<CalledOff> {
        let Some(Conn::Ews(c)) = &self.conn else { return Ok(CalledOff::default()) };
        let Some(outbox) = self.folders.iter().find(|f| f.role == FolderRole::Outbox && f.mailbox.is_none()) else {
            return Ok(CalledOff::default());
        };
        let looked = match op {
            Op::Move { keys, .. } | Op::Expunge { keys, .. } | Op::MoveToDeletedItems { keys } => {
                let ids: Vec<String> = keys.iter().filter(|k| k.folder == outbox.path).filter_map(|k| self.jstate.id(k.uid)).collect();
                crate::ews::looked_at(c, &ids)
            }
            Op::EmptyFolder { path } if *path == outbox.path => crate::ews::outbox_ids(c).and_then(|ids| crate::ews::looked_at(c, &ids)),
            _ => return Ok(CalledOff::default()),
        };
        let there = match looked {
            Ok(there) => there,
            Err(e) if e.is_retryable() || e.is_refused_sign_in() => return Err(e),
            Err(e) => {
                log::warn!("{}: messages leaving the server's Outbox couldn't be looked at: {e}", self.acc.id);
                return Ok(CalledOff { message_ids: Vec::new(), unsure: true });
            }
        };
        let ours = |mid: &str| !mid.is_empty() && self.held_there.iter().any(|h| h.message_id == mid);
        let waiting: Vec<_> = there.into_iter().filter(|w| w.is_submitted() || ours(&w.message_id)).collect();
        if waiting.is_empty() {
            return Ok(CalledOff::default());
        }
        let off = crate::ews::call_off(c, &mut self.mapi, &waiting);
        Ok(CalledOff { message_ids: waiting.into_iter().map(|w| w.message_id).filter(|m| !m.is_empty()).collect(), unsure: !off })
    }

    /// Once they're out: said, when the server may still send one, or has it in its Outbox still.
    pub(super) fn told_of_called_off(&mut self, was: &CalledOff) {
        let still = |c: &crate::ews::Client| {
            was.message_ids.iter().take(LOOKED_FOR_AGAIN).any(|mid| match crate::ews::waits_there(c, mid) {
                Ok(there) => there,
                Err(e) => {
                    log::warn!("{}: a message taken out of the server's Outbox couldn't be looked for again: {e}", self.acc.id);
                    true
                }
            })
        };
        if was.unsure || matches!(&self.conn, Some(Conn::Ews(c)) if still(c)) {
            self.notice(MAY_STILL_GO);
        }
    }
}
