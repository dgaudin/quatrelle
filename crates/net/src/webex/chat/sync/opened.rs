// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The space on screen: told from the copy at once, then read, and again as it comes round while the
//! window has the focus; the older messages, from the copy then from Webex, so that what is shown of them
//! is Webex's; its members, when it is opened and once an hour at most.

use quatrelle_model::pim::teams::OPEN_WINDOW;
use quatrelle_model::pim::webex::MAX_SPACE_MEMBERS;
use quatrelle_model::pim::webex::assumed::PAGE;

use super::super::store::spaces::Named;
use super::super::{people, read};
use super::*;

/// Another space is open ([`Worker::open`], [`Worker::focused`]), or the window's focus changed: its
/// messages are told from the copy.
pub(in crate::webex::chat) fn opened(w: &mut Worker) {
    w.open.take_if(|chat| !webex_id_ok(chat));
    if w.sync.shown != w.open {
        w.sync.shown.clone_from(&w.open);
        w.sync.opening = w.open.is_some();
        w.sync.parents.clear();
        w.sync.parents_asked.clear();
    }
    w.sync.told_open = None;
    let Some(chat) = w.open.clone() else { return };
    let Some(r) = w.sync.spaces.get(&chat) else { return };
    if r.read_at > 0 {
        let messages = w.copy.last_pages(r, OPEN_WINDOW);
        let older = has_older(r, messages.first());
        taking::wanted_parents(w, &chat, &messages);
        telling::messages(w, &chat, messages, true, older);
    }
    telling::open_space(w);
}

/// Whether there are messages of `r` before `first`, in the copy or in Webex.
fn has_older(r: &SpaceRecord, first: Option<&ChatMessage>) -> bool {
    r.more_before || r.gap.is_some() || first.is_some_and(|m| r.oldest().is_some_and(|o| *o < key_of(m)))
}

/// The messages of `chat` before `before` are told from the copy, then asked for.
pub(in crate::webex::chat) fn older(w: &mut Worker, chat: &str, before: i64) {
    let Some(r) = w.sync.spaces.get(chat) else { return };
    let messages = w.copy.before(r, before, PAGE);
    let older = has_older(r, messages.first());
    telling::messages(w, chat, messages, false, older);
    w.sync.older = Some((chat.to_string(), before));
}

/// The open space: what the person asked of it, its last page, its members.
pub(in crate::webex::chat) fn open_turn(w: &mut Worker) -> Turn {
    if let Some((chat, before)) = w.sync.older.take() {
        return older_turn(w, chat, before);
    }
    let Some(chat) = w.open.clone() else { return Turn::Idle(None) };
    let now = w.now();
    if let Some((_, until)) = w.sync.retry.get(&chat).filter(|(_, until)| *until > now) {
        return Turn::Idle(Some(until.saturating_sub(now)));
    }
    let Some(r) = w.sync.spaces.get(&chat) else { return meet(w, &chat) };
    if r.refused_until > w.unix() {
        w.sync.opening = false;
        return Turn::Idle(None);
    }
    if w.sync.opening || (w.focused && w.sync.open_due <= now) {
        if w.sync.opening {
            spent(w);
        }
        w.sync.open_due = now.saturating_add(w.slowed(w.d.timing.open));
        let read = w.ask(|api| api.messages(&chat, None)).and_then(|rows| taking::take(w, &chat, rows, None));
        if let Err(e) = &read {
            failed(w, &chat, e);
        }
        // Asked again once Webex can be, and not before.
        if read.is_ok() || w.blocked().is_none() {
            w.sync.opening = false;
        }
        return Turn::Worked;
    }
    if members_due(w, r) {
        spent(w);
        ask_members(w, &chat);
        return Turn::Worked;
    }
    Turn::Idle(w.focused.then(|| w.sync.open_due.saturating_sub(now)))
}

/// Whether the members of `r` were read too long ago.
fn members_due(w: &Worker, r: &SpaceRecord) -> bool {
    let hour = i64::try_from(w.d.timing.members.as_secs()).unwrap_or(i64::MAX);
    r.known.asked == 0 || w.unix().saturating_sub(r.known.asked) >= hour || r.known.asked > w.unix()
}

fn older_turn(w: &mut Worker, chat: String, before: i64) -> Turn {
    let now = w.now();
    let readable = w.sync.spaces.get(&chat).is_some_and(|r| r.refused_until <= w.unix());
    if !readable || w.sync.left_alone(&chat, now) {
        // Nothing was done: the turns go on without it.
        return Turn::Idle(Some(Duration::ZERO));
    }
    spent(w);
    // That moment with it: another message may be of it.
    let read = w
        .ask(|api| api.messages(&chat, Some(before.saturating_add(1))))
        .and_then(|rows| taking::take(w, &chat, rows, Some(before.saturating_add(1))));
    if let Err(e) = &read {
        failed(w, &chat, e);
        if w.blocked().is_some() && w.sync.older.is_none() {
            w.sync.older = Some((chat, before));
        }
    }
    Turn::Worked
}

/// `chat`, where a message just went, is in the list from now on: a conversation just made is asked for
/// once, not waited for until the list comes round (minutes, while the first copy goes). Nothing when
/// nothing can be asked: the list has it later.
pub(in crate::webex::chat) fn known_soon(w: &mut Worker, chat: &str) {
    if !w.sync.spaces.contains_key(chat) && w.blocked().is_none() {
        meet(w, chat);
    }
}

/// The space `chat` is open and no list had it yet: a conversation just made.
fn meet(w: &mut Worker, chat: &str) -> Turn {
    spent(w);
    match w.ask(|api| api.space(chat)).map(|v| read::space_of(&v).filter(|s| s.id == chat)) {
        Ok(Some(s)) => {
            let now = server_ms(w);
            // Someone may have written there before it was heard of.
            let mark = lagging::new_since(if w.sync.list.at > 0 { w.sync.list.at } else { now });
            let r = SpaceRecord::new(read::within(s, now), mark);
            lagging::met(w, chat, now);
            written(w.copy.put_space(&r));
            w.sync.spaces.insert(chat.to_string(), r);
            telling::rows(w, [chat]);
            telling::open_space(w);
        }
        Ok(None) => failed(w, chat, &ApiError::Damaged),
        Err(e) => {
            failed(w, chat, &e);
            if e == ApiError::Gone {
                vanished::forget(w, chat);
            }
        }
    }
    Turn::Worked
}

/// The members of `chat` asked for. Whatever comes of it, they aren't again before an hour, unless
/// nothing could be asked at all.
pub(super) fn ask_members(w: &mut Worker, chat: &str) {
    w.sync.members_wanted.remove(chat);
    let asked = w.ask(|api| api.members(chat));
    let unix = w.unix().max(1);
    match asked {
        Ok(rows) => {
            let mut seen = HashSet::new();
            let mut members: Vec<Member> = rows.items.iter().filter_map(read::member_of).filter(|m| seen.insert(m.user_id.clone())).collect();
            let more = rows.more || members.len() > MAX_SPACE_MEMBERS;
            members.truncate(MAX_SPACE_MEMBERS);
            members_read(w, chat, members, more, unix);
        }
        Err(_) if w.blocked().is_some() => {}
        Err(_) => change(w, chat, |r| r.known.asked = unix),
    }
}

fn members_read(w: &mut Worker, chat: &str, members: Vec<Member>, more: bool, asked: i64) {
    let Some(mut r) = w.sync.spaces.get(chat).cloned() else { return };
    if members.is_empty() {
        // The user is one of them, so this is no answer: what was known stays.
        return change(w, chat, |r| r.known.asked = asked);
    }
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
