// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail moved between two mailboxes of one account (its own and another opened here, or two
//! opened here): the server, or Quatrelle when the server won't (a copy filed there, then the
//! original removed), puts a new message in the folder it went to. That one isn't new mail:
//! not announced, and the rules, the blocked senders and the scam check leave it alone, as they
//! leave alone mail moved within one mailbox.

use super::*;

/// The moves remembered at most, the oldest let go first.
const MOVED_KEPT: usize = 1000;
/// How long a move is waited for in the folder it went to (seconds).
const MOVED_FOR: i64 = 3600;

impl Session {
    /// The messages `op` moves into another mailbox than theirs, remembered by their Message-ID
    /// (the copy that arrives has a new key).
    pub(crate) fn note_moved_across(&mut self, account: &str, op: &Op) {
        let Op::Move { keys, to } = op else { return };
        let Some(a) = self.account(account) else { return };
        if a.is_local() {
            return;
        }
        let into = a.folder_mailbox(to).map(|m| m.to_ascii_lowercase());
        let across: Vec<MessageKey> =
            keys.iter().filter(|k| k.account == account && a.folder_mailbox(&k.folder).map(|m| m.to_ascii_lowercase()) != into).cloned().collect();
        let now = self.clock.now;
        for k in across {
            let Some(mid) = self.folder_state(account, &k.folder).find(k.uid).map(|m| m.message_id.clone()).filter(|m| !m.trim().is_empty()) else {
                continue;
            };
            if self.moved_across.len() >= MOVED_KEPT {
                self.moved_across.pop_front();
            }
            self.moved_across.push_back((now, account.to_string(), mid));
        }
    }

    /// `arrived` without the messages that came by a move between mailboxes (each move
    /// accounted for once).
    pub(crate) fn not_moved_across(&mut self, account: &str, arrived: Vec<Summary>) -> Vec<Summary> {
        let now = self.clock.now;
        self.moved_across.retain(|(at, _, _)| now.saturating_sub(*at) <= MOVED_FOR);
        if self.moved_across.is_empty() {
            return arrived;
        }
        arrived
            .into_iter()
            .filter(|m| {
                let at = self.moved_across.iter().position(|(_, a, mid)| a == account && *mid == m.message_id);
                match at {
                    Some(at) => {
                        self.moved_across.remove(at);
                        false
                    }
                    None => true,
                }
            })
            .collect()
    }
}
