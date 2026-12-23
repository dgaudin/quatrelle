// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message of the user's edited or deleted. Asked twice, either does what it did once: one whose answer
//! was lost is asked again. The copy, and the screen, keep the old words until Webex has the new ones.

use super::*;

/// `message` has another change, at `by`: an edit that waits, or wasn't made, is let go for it.
pub(super) fn replaced(w: &mut Worker, message: &str, by: u64) {
    let before: Vec<u64> = w.outbox.records.iter().filter(|r| r.seq != by && r.what.message() == Some(message)).map(|r| r.seq).collect();
    for seq in before {
        remove(w, seq);
    }
    w.outbox.turned_away.retain(|r| r.what.message() != Some(message));
}

/// The change `r` asked of Webex.
pub(super) fn make(w: &mut Worker, r: &OutRecord) -> Turn {
    let seq = r.seq;
    if r.state != OutState::Sending {
        change(w, seq, |r| r.state = OutState::Sending);
        told(w);
    }
    let result = match &r.what {
        OutKind::Edit { message, .. } => match webex_write(&r.text.body, &r.text.mentions) {
            Ok(out) => w.tell(|api| api.put(&r.chat, message, &out)),
            Err(_) => Err(ApiError::TooLong),
        },
        OutKind::Delete { message, .. } => w.tell(|api| api.delete(message)).map(|()| Value::Null),
        _ => Err(ApiError::Damaged),
    };
    let e = match (result, &r.what) {
        (Ok(v), OutKind::Edit { message, .. }) => {
            edited(w, r, message, &v);
            return done(w, seq);
        }
        // It isn't there any more: that is what was asked.
        (Ok(_) | Err(ApiError::Gone), OutKind::Delete { message, .. }) => {
            sync::unsaid(w, &r.chat, message);
            return done(w, seq);
        }
        (Err(e), _) => e,
        (Ok(_), _) => ApiError::Damaged,
    };
    let status = match e {
        ApiError::Refused(status) => Some(status),
        ApiError::Forbidden => Some(403),
        ApiError::Gone => Some(404),
        ApiError::TooLong => Some(413),
        _ => None,
    };
    match e {
        ApiError::Busy { .. } | ApiError::Network | ApiError::SignIn => {
            change(w, seq, |r| r.state = OutState::Waiting);
            after_others(w, seq);
            told(w);
        }
        ApiError::TooLong => not_sent(w, seq, Unsent::TooLong, status),
        // The list hasn't its space any more either.
        ApiError::Gone if !w.sync.spaces.contains_key(&r.chat) => not_sent(w, seq, Unsent::Left, status),
        e if (e.may_pass() || e == ApiError::Damaged) && r.tries.saturating_add(1) < TRIES => {
            change(w, seq, |r| (r.tries, r.state) = (r.tries.saturating_add(1), OutState::Waiting));
            let wait = w.d.timing.back_off.saturating_mul(1 << r.tries.min(TRIES));
            hold(w, seq, wait);
            told(w);
        }
        _ => not_sent(w, seq, Unsent::Refused, status),
    }
    Turn::Worked
}

fn done(w: &mut Worker, seq: u64) -> Turn {
    remove(w, seq);
    told(w);
    Turn::Worked
}

/// The copy's `message` has the words of `r` now: as Webex says it, else as they were written. One the
/// copy hasn't isn't put there: what is around it isn't known.
fn edited(w: &mut Worker, r: &OutRecord, message: &str, v: &Value) {
    let Some(before) = w.sync.spaces.get(&r.chat).and_then(|space| w.copy.message(space, message)) else { return };
    let said = message_in(w, r, v).filter(|m| m.id == message && !m.unshowable);
    let now = said.unwrap_or_else(|| {
        let at = w.server_ms().max(before.created);
        ChatMessage { body: r.text.body.clone(), mentions: r.text.mentions.clone(), edited: Some(at), modified: at, ..before }
    });
    sync::mine(w, &r.chat, now);
}
