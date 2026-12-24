// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The members of a space, which say who is from outside: read when it is opened and once an hour at most,
//! when someone writes who may have joined, before its messages are when it moves, and when its row is on
//! screen and nothing says yet who is in it.
//!
//! Until they are read, nobody is taken for someone of the organisation: the row says that nobody checked,
//! and a conversation of two is called by an address. A reading that fails is made again, sooner than the
//! next hour ([`AGAIN_MAX`]), and what was known stays meanwhile.

use quatrelle_model::pim::teams::OPEN_WINDOW;
use quatrelle_model::pim::webex::MAX_SPACE_MEMBERS;
use quatrelle_model::pim::webex::assumed::LAG_MS;

use super::super::store::spaces::Named;
use super::super::{people, read};
use super::*;

/// How long members that couldn't be read aren't asked for, at first and at most: twice as long each time.
const AGAIN: Duration = Duration::from_secs(30);
const AGAIN_MAX: Duration = Duration::from_secs(1_800);
/// The most rows on screen.
const ROWS: usize = 100;

/// The rows of the list on screen.
pub(in crate::webex::chat) fn shown(w: &mut Worker, mut chats: Vec<String>) {
    chats.retain(|chat| webex_id_ok(chat));
    chats.truncate(ROWS);
    w.sync.rows_shown = chats;
}

/// Whether the members of `chat` couldn't be read a moment ago.
fn waits(w: &Worker, chat: &str) -> bool {
    w.sync.members_failed.get(chat).is_some_and(|(_, until)| *until > w.now())
}

/// Whether the members of `r` are to be read before anything is said of it: they never were.
pub(super) fn lacks(w: &Worker, r: &SpaceRecord) -> bool {
    r.known.asked == 0 && !waits(w, &r.space.id)
}

/// Whether the members of `r`, the open space, were read too long ago.
pub(super) fn due(w: &Worker, r: &SpaceRecord) -> bool {
    let hour = i64::try_from(w.d.timing.members.as_secs()).unwrap_or(i64::MAX);
    let old = r.known.asked == 0 || w.unix().saturating_sub(r.known.asked) >= hour || r.known.asked > w.unix();
    old && !waits(w, &r.space.id)
}

/// Whose members are read next: where someone may have joined, then the rows on screen, from the top.
pub(super) fn next(w: &Worker) -> Option<String> {
    if let Some(chat) = w.sync.members_wanted.iter().find(|chat| !waits(w, chat)) {
        return Some(chat.clone());
    }
    // The first copy reads those of the most recent ones.
    let rows = w.sync.rows_shown.iter().filter(|_| !copying(w));
    rows.filter_map(|chat| w.sync.spaces.get(chat)).find(|r| lacks(w, r)).map(|r| r.space.id.clone())
}

/// Since when, by Webex's time in milliseconds, someone who wrote in the space of `r` and isn't one of its
/// members may have joined: those who wrote before the members were read, and aren't among them, left.
pub(super) fn may_have_joined(w: &Worker, r: &SpaceRecord) -> i64 {
    let ago = w.unix().saturating_sub(r.known.asked).max(0).saturating_mul(1_000);
    server_ms(w).saturating_sub(ago).saturating_sub(LAG_MS)
}

/// The members of `chat` asked for.
pub(super) fn ask(w: &mut Worker, chat: &str) {
    w.sync.members_wanted.remove(chat);
    // A server that fails on them says nothing of the rest.
    let why = match w.tell(|api| api.members(chat)) {
        Ok(rows) => {
            let mut seen = HashSet::new();
            let mut members: Vec<Member> = rows.items.iter().filter_map(read::member_of).filter(|m| seen.insert(m.user_id.clone())).collect();
            let more = rows.more || members.len() > MAX_SPACE_MEMBERS;
            members.truncate(MAX_SPACE_MEMBERS);
            if !members.is_empty() {
                w.sync.members_failed.remove(chat);
                let unix = w.unix().max(1);
                return known(w, chat, members, more, unix);
            }
            // The user is one of them, so this is no answer.
            ApiError::Damaged
        }
        // Not its trouble: asked for once Webex can be.
        Err(ApiError::SignIn | ApiError::Busy { .. }) => return,
        Err(e) => e,
    };
    let now = w.now();
    let (fails, until) = w.sync.members_failed.entry(chat.to_string()).or_default();
    *until = now.saturating_add(AGAIN.saturating_mul(1 << (*fails).min(10)).min(AGAIN_MAX));
    *fails = fails.saturating_add(1);
    log::info!("webex: the members of a space couldn't be read ({}), {fails} times in a row", why.kind());
    if w.sync.spaces.get(chat).is_some_and(|r| r.known.asked > 0) {
        w.sync.members_wanted.insert(chat.to_string());
    }
}

fn known(w: &mut Worker, chat: &str, members: Vec<Member>, more: bool, asked: i64) {
    let Some(mut r) = w.sync.spaces.get(chat).cloned() else { return };
    let before = telling::members_of(w, chat);
    people::met(w, members.iter().map(|m| (m.user_id.clone(), Named { name: m.name.clone(), address: m.address.clone() })));
    r.know(&members, more, asked, &w.me.id, &w.me.org);
    telling::reckon(w, &mut r, Some(&members));
    written(w.copy.put_members(&r, &members));
    // Who wrote and isn't one of them left, or isn't a person who joins: their name is the directory's.
    let last = w.copy.last_pages(&r, OPEN_WINDOW);
    let strangers = w.sync.strangers.entry(chat.to_string()).or_default();
    strangers.clear();
    for m in &last {
        if let quatrelle_model::pim::teams::Sender::User { id, .. } = &m.sender
            && !members.iter().any(|x| x.user_id == *id)
        {
            strangers.insert(id.clone());
        }
    }
    let unnamed: Vec<String> = {
        let names = telling::Names::of(w, &members);
        last.iter().flat_map(|m| names.unnamed(m)).collect()
    };
    people::want(w, unnamed);
    w.sync.spaces.insert(chat.to_string(), r);
    telling::rows(w, [chat]);
    telling::open_space(w);
    if before != members {
        // The names on screen may be others.
        telling::changed(w, chat, last.into_iter().filter(|m| m.deleted.is_none()).collect());
    }
}
