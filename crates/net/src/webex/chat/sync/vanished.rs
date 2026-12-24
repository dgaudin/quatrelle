// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is gone, by what isn't in an answer any more. Webex says nothing of a deletion, so an absence is
//! only believed where it can't be anything else:
//!
//! * a space, when the whole list was read to its end, each row of it readable, and not empty; missing
//!   from two in a row when it came in several pages (a space that moves between two of them may be
//!   skipped) or when half of them would go at once; and never one just made, or just heard of, which the
//!   list may not have yet;
//! * a message, when it is of a moment strictly between those of the first and the last of a page whose
//!   every row says which message it is and is older than the one before it ([`Proof::strict`]), and older
//!   than Webex's listings may be behind. One missing at the page's end is asked for on its own, once.

use std::collections::HashSet;

use quatrelle_model::pim::teams::ChatMessage;
use quatrelle_model::pim::webex::Event;
use quatrelle_model::pim::webex::assumed::LAG_MS;

use super::super::read::Proof;
use super::super::store::pages::key_of;
use super::super::store::spaces::{Key, SpaceRecord};
use super::super::worker::Worker;
use super::listing::Listing;
use super::{lagging, written};

/// The most messages asked for because a page's end hasn't them.
const DOUBTS: usize = 5;
/// This many spaces gone at once are never half of them.
const FEW: usize = 3;

/// The messages the copy of `r` has and `page` (of its newest: `fresh`) should have, and hasn't.
pub(super) fn from_page(w: &mut Worker, r: &SpaceRecord, page: &[ChatMessage], proof: Proof, fresh: bool, now: i64) -> Vec<String> {
    let there: HashSet<&str> = page.iter().map(|m| m.id.as_str()).collect();
    w.sync.doubted.retain(|id| !there.contains(id.as_str()));
    let old = |m: &ChatMessage| m.deleted.is_none() && m.created < now.saturating_sub(LAG_MS);
    let mut gone = Vec::new();
    if let (Some(low), Some(high), true) = (page.first(), page.last(), proof.strict) {
        let kept = w.copy.between(r, &key_of(low), &key_of(high));
        // Of the moment the page ends at, some may be past its end.
        let within = |m: &ChatMessage| m.created > low.created && m.created < high.created;
        gone = kept.into_iter().filter(|m| old(m) && within(m) && !there.contains(m.id.as_str())).map(|m| m.id).collect();
    }
    if fresh {
        let last = page.last().map(key_of).unwrap_or_else(|| Key { at: 0, id: String::new() });
        for m in w.copy.last_pages(r, DOUBTS).into_iter().filter(|m| key_of(m) > last && old(m)) {
            if w.sync.doubts.len() < DOUBTS && w.sync.doubted.insert(m.id.clone()) {
                w.sync.doubts.push_back((r.space.id.clone(), m.id));
            }
        }
    }
    gone
}

/// The spaces the whole list `listing`, read to its end, hasn't.
pub(super) fn spaces(w: &mut Worker, listing: &Listing) {
    if listing.seen.is_empty() {
        return;
    }
    let listed = |r: &SpaceRecord| listing.seen.contains(&r.space.id) || lagging::may_be_unlisted(w, r, listing.started);
    let absent: HashSet<String> = w.sync.spaces.values().filter(|r| !listed(r)).map(|r| r.space.id.clone()).collect();
    let many = absent.len() > FEW && absent.len().saturating_mul(2) >= w.sync.spaces.len();
    let gone: Vec<String> = absent.iter().filter(|id| !(many || listing.read > 1) || w.sync.missing.contains(*id)).cloned().collect();
    w.sync.missing = absent.into_iter().filter(|id| !gone.contains(id)).collect();
    for chat in gone {
        forget(w, &chat);
    }
}

/// `chat` isn't the user's any more: out of the copy, and of the screen.
pub(super) fn forget(w: &mut Worker, chat: &str) {
    written(w.copy.remove_space(chat));
    let s = &mut w.sync;
    s.spaces.remove(chat);
    s.told.remove(chat);
    s.retry.remove(chat);
    s.behind.remove(chat);
    s.met.remove(chat);
    s.filled.remove(chat);
    s.strangers.remove(chat);
    s.members_wanted.remove(chat);
    s.members_failed.remove(chat);
    s.first.retain(|c| c != chat);
    s.doubts.retain(|(c, _)| c != chat);
    s.parents.retain(|(c, _)| c != chat);
    if w.open.as_deref() == Some(chat) {
        (w.open, s.shown, s.told_open, s.opening) = (None, None, None, false);
    }
    w.emit(Event::Gone { chat: chat.to_string() });
}
