// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A new one-to-one conversation, which its first message makes. The window waits for it: it goes now, or
//! it is told that it didn't, and what was typed stays there.
//!
//! It has no space yet, so one whose answer was lost is looked for among the conversations of two that
//! were active since. Found, with the right person, it went. Not found, it is never sent again unasked: it
//! would make itself twice. The window is told so; and if Quatrelle ended meanwhile, when no window waits
//! for it any more, it stays in the outbox, not confirmed. So does one the copy says never went.

use std::collections::VecDeque;

use quatrelle_model::pim::teams::{ChatKind, NotCreated};
use quatrelle_model::pim::webex::{First, MAX_SPACE_MEMBERS};

use super::checking::{Look, MARGIN, afresh, judged};
use super::*;
use crate::webex::chat::api::reading::listing;
use crate::webex::chat::store::outbox::to_ok;

/// The most conversations looked through.
const LOOKED: usize = 10;

/// Where it is looked for, one request at a turn.
#[derive(Default)]
pub(super) struct Seek {
    /// The conversations left to read; none: the list wasn't yet.
    left: Option<VecDeque<String>>,
    /// One that is it, but for whom it is with.
    maybe: Option<ChatMessage>,
}

fn answer(w: &Worker, local: &str, result: Result<String, NotCreated>) {
    w.emit(Event::Started { local: local.to_string(), result });
}

/// `text` is written to `to`.
pub(super) fn start(w: &mut Worker, local: String, to: DirectTo, text: NewText) {
    if w.outbox.records.iter().any(|o| o.local == local) {
        return;
    }
    let mut r = OutRecord { by: w.me.id.clone(), local, to: Some(to), text, made: w.unix().max(0).saturating_mul(1_000), ..OutRecord::default() };
    if w.offline || w.theirs != Some(true) || w.blocked().is_some() {
        return answer(w, &r.local, Err(NotCreated::Offline));
    }
    let why = if !local_ok(&r.local) || !r.to.as_ref().is_some_and(to_ok) { Some(Unsent::Refused) } else { refused(w, &mut r) };
    match why {
        Some(Unsent::TooMany) => answer(w, &r.local, Err(NotCreated::TooMany)),
        Some(_) => answer(w, &r.local, Err(NotCreated::Refused)),
        None => match keep(w, r) {
            Ok(seq) => {
                w.outbox.awaited.insert(seq);
            }
            Err(r) => answer(w, &r.local, Err(NotCreated::Refused)),
        },
    }
}

/// The conversation of the copy with `to`, when it has one.
pub(super) fn known_with(w: &Worker, to: &DirectTo) -> Option<String> {
    let with = |other: &crate::webex::chat::store::spaces::Other| is(to, &other.id, &other.address);
    w.sync.spaces.values().find(|r| r.known.other.as_ref().is_some_and(with)).map(|r| r.space.id.clone())
}

fn is(to: &DirectTo, id: &str, address: &str) -> bool {
    match to {
        DirectTo::Person(who) => who == id,
        DirectTo::Address(at) => at.eq_ignore_ascii_case(address),
    }
}

/// Whom the first message `local` is for, as the copy names them: `to` says one of the two.
pub(super) fn first(w: &Worker, local: &str, to: &DirectTo) -> First {
    let known = match to {
        DirectTo::Person(id) => w.people.name(id),
        DirectTo::Address(_) => None,
    };
    let address = match to {
        DirectTo::Person(_) => known.map(|n| n.address.clone()).unwrap_or_default(),
        DirectTo::Address(address) => address.clone(),
    };
    First { local: local.to_string(), name: known.map(|n| n.name.clone()).unwrap_or_default(), address }
}

/// It went: `m` is its message, in the conversation it made or that there was. One no list had yet is
/// asked for first: its row, and its message, are there as soon as its window is told.
pub(super) fn went(w: &mut Worker, r: &OutRecord, m: ChatMessage) {
    let chat = m.chat.clone();
    sync::known_soon(w, &chat);
    sent(w, r, m);
    answer(w, &r.local, Ok(chat));
}

/// The window that waits for the one at `seq` is told why it didn't go, and keeps what was typed: it isn't
/// kept here as well. Nobody waits for it: it stays as it is.
pub(super) fn failed(w: &mut Worker, seq: u64, why: NotCreated) {
    if !w.outbox.awaited.contains(&seq) {
        return;
    }
    let Some(local) = at(w, seq).map(|r| r.local.clone()) else { return };
    remove(w, seq);
    told(w);
    answer(w, &local, Err(why));
}

/// It wasn't taken, and `e` says why: the window that waits is told now.
pub(super) fn put_off(w: &mut Worker, seq: u64, e: &ApiError) {
    failed(w, seq, if matches!(e, ApiError::Busy { .. }) { NotCreated::TooMany } else { NotCreated::Offline });
}

/// `r`, which may have gone, is looked for.
pub(super) fn look(w: &mut Worker, r: &OutRecord) -> Turn {
    let r = &OutRecord { since: first_sent(w, r), ..r.clone() };
    let mut seek = w.outbox.seeking.remove(&r.seq).unwrap_or_default();
    let Some(to) = &r.to else { return Turn::Idle(None) };
    let from = r.since.saturating_sub(MARGIN);
    let asked: Result<(), ApiError> = if let Some(m) = seek.maybe.take() {
        // Whom it is with.
        match w.ask(|api| api.members(&m.chat)) {
            Ok(rows) => {
                let with = |m: &quatrelle_model::pim::teams::Member| m.user_id != w.me.id && is(to, &m.user_id, &m.address);
                if rows.items.iter().take(MAX_SPACE_MEMBERS).filter_map(read::member_of).any(|m| with(&m)) {
                    went(w, r, m);
                    return Turn::Worked;
                }
                Ok(())
            }
            Err(e) => {
                seek.maybe = w.blocked().is_some().then_some(m);
                Err(e)
            }
        }
    } else if let Some(left) = &mut seek.left {
        match left.pop_front() {
            None => {
                over(w, r);
                return Turn::Worked;
            }
            Some(chat) => match w.ask(|api| api.messages(&chat, None)) {
                Ok(rows) => {
                    let (page, _) = read::page_of(&rows.items, &chat, w.server_ms());
                    if let Look::Found(m) = judged(r, &w.me.id, &page) {
                        seek.maybe = Some(*m);
                    }
                    Ok(())
                }
                Err(e) => {
                    if w.blocked().is_some() {
                        left.push_front(chat);
                    }
                    Err(e)
                }
            },
        }
    } else {
        w.ask(|api| api.spaces(&mut listing(false))).map(|rows| {
            let two = rows.iter().filter_map(read::space_of).filter(|s| s.kind == ChatKind::OneOnOne && s.activity.max(s.created) >= from);
            let known = known_with(w, to);
            let others = two.map(|s| s.id).filter(|id| Some(id) != known.as_ref());
            seek.left = Some(known.clone().into_iter().chain(others).take(LOOKED).collect());
        })
    };
    if asked.is_err() && w.blocked().is_some() {
        after_others(w, r.seq);
    } else if asked.is_err() && seek.left.is_none() {
        // Refused for good: there is nowhere to look.
        over(w, r);
        return Turn::Worked;
    }
    w.outbox.seeking.insert(r.seq, seek);
    Turn::Worked
}

/// It wasn't found.
fn over(w: &mut Worker, r: &OutRecord) {
    if r.again {
        return afresh(w, r.seq);
    }
    not_sent(w, r.seq, Unsent::Unconfirmed, None);
    failed(w, r.seq, NotCreated::Unconfirmed);
}
