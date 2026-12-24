// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What would go out to a stranger's chat, not accepted yet: none of it goes, whoever asked. The
//! engine refuses it first; this is the second lock (`sync/strangers.rs`). A message is kept, not sent, with its
//! files: once they are accepted, Retry sends it. A change of one isn't kept.
//!
//! Nor does what was taken while nobody from outside was there, and waited: working offline, Quatrelle stopped, a
//! file on its way up. As its turn comes ([`may_go`]), who is in the chat is read from Graph, the copy being as old as
//! the last list read; [`FRESH`] holds for the steps that follow. A chat the user wrote in, or accepted, is theirs
//! whoever comes: nothing is asked of it. Graph not saying who is there (it refuses, or fails), those the copy has are
//! no answer: it waits, and holds no other chat's; asked [`ASKED_MAX`] times while Graph answers the rest, none of it
//! goes, and the user is told.
//!
//! What is hostile here: whoever has someone of the organisation put them in a group its user is about to write
//! to. What it protects: what was written for those who were there.

use super::*;
use crate::teams::store::ChatRecord;
use crate::teams::sync::{is_strangers, who_is_there};

/// How long what Graph said of who is in a chat holds: as the list, which says when it changes, is read as often.
const FRESH: Duration = Duration::from_secs(10);

/// How many times Graph may not say who is in a chat, answering the rest, before what waits there is "Not sent": some
/// five minutes ([`Held`]).
const ASKED_MAX: u32 = 4;

/// Whether the user hasn't said yet who is in the chat, one where a stranger may come.
fn unsaid(r: &ChatRecord) -> bool {
    r.vetted == Some(false) && matches!(r.chat.kind, ChatKind::OneOnOne | ChatKind::Group)
}

/// Whether `op`, its turn come, may go on: not to a stranger's chat, where it is kept "Not sent" (a reaction, let
/// go). While that isn't known, it is asked, a request at most, and `op` waits for its next turn; no answer holds it
/// back as any request of its own does.
pub(super) fn may_go(w: &mut Worker, op: &OpRecord, now: Instant) -> bool {
    if !w.copy.as_ref().and_then(|c| c.chat(&op.chat)).is_some_and(|r| unsaid(&r)) {
        return true;
    }
    if is_strangers_chat(w, &op.chat) {
        keep_back(w, op, Unsent::NotAccepted);
        return false;
    }
    let (key, fresh) = (w.key_of(&op.chat), |at: &Instant| now.saturating_duration_since(*at) <= FRESH);
    if w.outbox.asked.get(&key).is_some_and(fresh) {
        return true;
    }
    if !w.may(Route::Members, now) {
        return false;
    }
    let e = match who_is_there(w, &op.chat, now) {
        // Asked for another way, at its next turn.
        Ok(None) => return false,
        Ok(Some(true)) => {
            w.outbox.held.forget(op.seq);
            w.outbox.asked.retain(|_, at| fresh(at));
            w.outbox.asked.insert(key, now);
            return false;
        }
        Ok(Some(false)) => None,
        Err(e) => Some(e),
    };
    let said = e.as_ref().map_or_else(|| "refused".into(), kind);
    log::warn!("teams: who is in conversation {} couldn't be read ({said}); what is to go there waits", w.hashed(&op.chat));
    if e.as_ref().is_some_and(busy) {
        w.busy_wait(now);
        return false;
    }
    if matches!(e, Some(NetError::Auth(_))) {
        return false;
    }
    let counts = w.outbox.held.unanswered(op.seq, w.answered, now);
    if w.outbox.held.counted(op.seq) >= ASKED_MAX {
        // All that waits there, as each would wait as long.
        let ops = w.copy.as_ref().map(Copy::ops).unwrap_or_default();
        for op in ops.iter().filter(|o| o.chat == op.chat && o.state == OpState::Waiting) {
            keep_back(w, op, Unsent::MembersUnknown);
        }
    } else if let Some(e) = e.filter(|e| !counts && of_the_network(e)) {
        w.pause(&e, now);
    }
    false
}

/// `op` isn't made, for `why`: someone from outside is there whom the user hasn't accepted, or it isn't known who is.
fn keep_back(w: &mut Worker, op: &OpRecord, why: Unsent) {
    log::warn!("teams: {} conversation {} isn't made: {why:?}", changes::named(&op.what), w.hashed(&op.chat));
    w.outbox.uploads.remove(&op.seq);
    w.outbox.held.forget(op.seq);
    if matches!(op.what, OutKind::React { .. }) {
        return changes::let_go(w, op.clone(), why, None);
    }
    settle(w, &OpRecord { state: OpState::NotSent { reason: why, code: None }, ..op.clone() });
}

/// Whether `chat` is a stranger's, as the copy has it.
pub(super) fn is_strangers_chat(w: &Worker, chat: &str) -> bool {
    let r = w.copy.as_ref().and_then(|c| c.chat(chat));
    r.is_some_and(|r| is_strangers(&r, &w.settings.object_id, &w.settings.tenant_id))
}

/// `op` answered "Not sent": a message kept so ([`take`]), nothing of a change. A chat to mark read isn't one: it is
/// read here alone.
pub(crate) fn withheld(w: &mut Worker, op: Op) {
    let (chat, local, what, body, mentions) = match op {
        Op::Send { chat, local, body, mentions, parts } => return take(w, chat, local, body, mentions, parts),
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
    refuse(w, &ops, op, Unsent::NotAccepted);
}
