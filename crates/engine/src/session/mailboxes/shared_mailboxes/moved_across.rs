// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail moved between two mailboxes of one account (its own and another opened here, or two
//! opened here): the server, or Quatrelle when the server won't (a copy filed there, then the
//! original removed), puts a new message in the folder it went to. That one isn't new mail:
//! not announced, and the rules, the blocked senders and the scam check leave it alone, as they
//! leave alone mail moved within one mailbox.
//!
//! Microsoft 365 (Graph) is the exception: it moves mail within one mailbox only, and no copy
//! it files in another is the message (a draft, or the message rebuilt from a few fields), so
//! such a move is refused before anything changes, in Quatrelle's words
//! ([`GRAPH_MOVE_BETWEEN_REFUSED`]): a command fails with it, and any other move (a rule, the
//! blocked senders, an undo) leaves out what would cross and says it once.

use super::*;
use quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED;

/// The moves remembered at most, the oldest let go first.
const MOVED_KEPT: usize = 1000;
/// How long a move is waited for in the folder it went to (seconds).
const MOVED_FOR: i64 = 3600;

impl Session {
    /// Whether moving mail of this account from the folder `from` into `to` would take it from
    /// one mailbox into another on Microsoft 365, which can't move it there as it is.
    pub(crate) fn graph_crosses(&self, account: &str, from: &str, to: &str) -> bool {
        let Some(a) = self.account(account).filter(|a| a.config.graph.is_some() && !a.is_local()) else { return false };
        let owner = |path: &str| a.folder_mailbox(path).map(|m| m.to_ascii_lowercase());
        owner(from) != owner(to)
    }

    /// Whether this message is in another mailbox than its Microsoft 365 account's own, from
    /// which only a move within that mailbox is possible.
    pub(crate) fn graph_elsewhere(&self, key: &MessageKey) -> bool {
        self.account(&key.account).is_some_and(|a| a.config.graph.is_some() && !a.is_local() && a.folder_mailbox(&key.folder).is_some())
    }

    /// Refuse a move of these messages into `to` when any would cross from one Microsoft 365
    /// mailbox into another: nothing moves, and the command says why.
    pub(crate) fn refuse_graph_crossing<'a>(&self, keys: impl IntoIterator<Item = &'a MessageKey>, to: &str) -> Result<(), CmdError> {
        if keys.into_iter().any(|k| self.graph_crosses(&k.account, &k.folder, to)) {
            Err(CmdError::Failed(GRAPH_MOVE_BETWEEN_REFUSED.into()))
        } else {
            Ok(())
        }
    }

    /// `op` without the messages it would move from one Microsoft 365 mailbox into another (they
    /// stay where they are), said once while it's the last thing said.
    pub(crate) fn without_graph_crossings(&mut self, account: &str, op: Op) -> Op {
        let Op::Move { keys, to } = op else { return op };
        let (stay, go): (Vec<MessageKey>, Vec<MessageKey>) = keys.into_iter().partition(|k| self.graph_crosses(account, &k.folder, &to));
        if !stay.is_empty() && self.notices.last().is_none_or(|n| n.text != GRAPH_MOVE_BETWEEN_REFUSED) {
            self.notice(GRAPH_MOVE_BETWEEN_REFUSED, true);
        }
        Op::Move { keys: go, to }
    }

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
