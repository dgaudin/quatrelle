// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What would go out to a stranger's chat, not accepted yet: nothing of it is taken, whoever asked. The
//! engine refuses it first; this is the second lock (`sync/strangers.rs`).

use super::*;

/// `op` answered "Not sent", nothing of it kept. A chat to mark read isn't one: it is read here alone.
pub(crate) fn withheld(w: &mut Worker, op: Op) {
    let (chat, local, what, body, mentions) = match op {
        Op::Send { chat, local, body, mentions, .. } => (chat, local, OutKind::Send, body, mentions),
        Op::Edit { chat, local, message, created, body, mentions } => (chat, local, OutKind::Edit { message, created }, body, mentions),
        Op::Delete { chat, local, message, created } => (chat, local, OutKind::Delete { message, created }, ChatText::default(), Vec::new()),
        Op::React { chat, local, message, created, emoji, on } => {
            (chat, local, OutKind::React { message, created, emoji, on }, ChatText::default(), Vec::new())
        }
        Op::Undelete { chat, local, message, created } => (chat, local, OutKind::Undelete { message, created }, ChatText::default(), Vec::new()),
        Op::MarkRead { .. } => return,
    };
    if !local_ok(&local) {
        return log::warn!("teams: what would go to a conversation not accepted yet, without a usable id, was dropped");
    }
    let op = OpRecord { seq: 0, local, chat, body, mentions, what, state: OpState::Waiting, tries: 0, after: None, parts: Vec::new() };
    let ops = w.copy.as_ref().map(Copy::ops).unwrap_or_default();
    refuse(w, &ops, op, Unsent::Refused);
}
