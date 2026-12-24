// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A page of a space's messages put in its copy, and what is told of it: what is new, what changed, what
//! is gone, what is unread, what to announce.
//!
//! A page that doesn't meet what the copy has leaves a hole that is known ([`Gap`]) and filled page after
//! page; past [`FILLED`] pages, what is before it is let go of: Webex has it still. Nothing the copy shows
//! ever skips over messages without saying so.

use std::collections::HashMap;

use quatrelle_model::pim::teams::{ChatMessage, Member, Sender};

use super::super::api::ApiError;
use super::super::api::reading::Rows;
use super::super::store::pages::{Upserted, key_of, quotes_unknown};
use super::super::store::short;
use super::super::store::spaces::{Gap, Key, SpaceRecord};
use super::super::worker::Worker;
use super::super::{people, read};
use super::{lagging, members, server_ms, telling, vanished};

/// The most pages a hole is filled with, and of the open space: as many as its window holds.
const FILLED: usize = 2;
const FILLED_OPEN: usize = 5;
/// The most quoted messages waiting to be asked for.
const PARENTS: usize = 20;

/// What the copy couldn't keep isn't read: the space is tried again later.
fn unkept(e: &quatrelle_store::StoreError) -> ApiError {
    log::warn!("webex: the copy couldn't be written: {}", short(e));
    ApiError::Damaged
}

/// `rows`, a page of `chat`'s messages (its newest, or those created before `before`), read, kept and
/// told: the page as the copy has it now, the oldest first. A space the copy hasn't is only read.
pub(super) fn take(w: &mut Worker, chat: &str, rows: Rows, before: Option<i64>) -> Result<Vec<ChatMessage>, ApiError> {
    let now = server_ms(w);
    let (page, proof) = read::page_of(&rows.items, chat, now);
    w.sync.unsound |= !proof.whole;
    let Some(known) = w.sync.spaces.get(chat) else { return Ok(page) };
    let mut r = known.clone();
    let (low, high) = (page.first().map(key_of), page.last().map(key_of));
    holes(w, &mut r, &rows, before, low.as_ref()).map_err(|e| unkept(&e))?;
    // Whether Webex has older ones still, when this page is where the copy begins.
    let first = match (&low, r.oldest()) {
        (Some(low), Some(oldest)) => low <= oldest,
        (None, Some(oldest)) => before.is_some_and(|at| at <= oldest.at.saturating_add(1)),
        (_, None) => true,
    };
    if first {
        r.more_before = rows.more;
    }
    let mut done = w.copy.upsert(&mut r, page.clone(), now).map_err(|e| unkept(&e))?;
    if before.is_none() {
        r.seen = r.seen.max(high.as_ref().map_or(0, |k| k.at));
        if lagging::caught_up(w, &r, &page, now) {
            r.seen = r.seen.max(r.space.activity);
        }
        (r.read_at, r.refused_until) = (w.unix(), 0);
        r.newest = r.newest.max(high.clone().unwrap_or_default());
    }
    if r.gap.is_some() && w.sync.filled.get(chat).is_some_and(|n| *n >= limit(w, chat)) {
        let above = r.gap.as_ref().map(|g| g.above.clone()).unwrap_or_default();
        w.copy.cut_before(&mut r, &above).map_err(|e| unkept(&e))?;
    }
    if r.gap.is_none() {
        w.sync.filled.remove(chat);
    }
    let gone = vanished::from_page(w, &r, &page, proof, before.is_none(), now);
    done.changed.extend(w.copy.delete_messages(&mut r, &gone, now).map_err(|e| unkept(&e))?);
    w.sync.retry.remove(chat);
    // As the copy has them: with what it knows better than a page.
    let mut kept: HashMap<String, ChatMessage> = match (&low, &high) {
        (Some(low), Some(high)) => {
            let (from, to) = (Key { at: low.at.saturating_sub(1), id: "~".into() }, Key { at: high.at.saturating_add(1), id: String::new() });
            w.copy.between(&r, &from, &to).into_iter().map(|m| (m.id.clone(), m)).collect()
        }
        _ => HashMap::new(),
    };
    let page: Vec<ChatMessage> = page.into_iter().map(|m| kept.remove(&m.id).unwrap_or(m)).collect();
    let shown = w.open.as_deref() == Some(chat);
    let say = match before {
        Some(_) => shown.then(|| (page.clone(), false)),
        None if shown && w.sync.opening => Some((page.clone(), true)),
        None => Some((done.new.clone(), true)).filter(|(new, _)| shown && !new.is_empty()),
    };
    let say = say.map(|(messages, fresh)| {
        let from = messages.first().map(key_of);
        let older = r.more_before || r.gap.is_some() || from.is_some_and(|from| r.oldest().is_some_and(|o| *o < from));
        (messages, fresh, older)
    });
    settle(w, r, done);
    if let Some((messages, fresh, older)) = say {
        wanted_parents(w, chat, &messages);
        telling::messages(w, chat, messages, fresh, older);
    }
    Ok(page)
}

/// How many pages a hole of `chat` is filled with.
fn limit(w: &Worker, chat: &str) -> usize {
    if w.open.as_deref() == Some(chat) { FILLED_OPEN } else { FILLED }
}

/// Whether a page whose oldest message is `low` leaves a hole in the copy of `r`, or fills one.
fn holes(w: &mut Worker, r: &mut SpaceRecord, rows: &Rows, before: Option<i64>, low: Option<&Key>) -> quatrelle_store::Result<()> {
    let chat = r.space.id.clone();
    match (before, r.gap.clone()) {
        (None, gap) => {
            let Some(low) = low.filter(|low| rows.more && r.newest != Key::default() && **low > r.newest) else { return Ok(()) };
            // One hole at a time: what is before the last one goes.
            if let Some(gap) = gap {
                w.copy.cut_before(r, &gap.above)?;
            }
            r.gap = Some(Gap { below: r.newest.clone(), above: low.clone() });
            w.sync.filled.insert(chat, 0);
        }
        (Some(before), Some(gap)) if before >= gap.above.at => {
            if !rows.more || low.is_some_and(|low| *low <= gap.below) {
                r.gap = None;
            } else {
                let above = low.filter(|low| **low < gap.above).cloned().unwrap_or(gap.above);
                r.gap = Some(Gap { above, below: gap.below });
                let n = w.sync.filled.entry(chat).or_default();
                *n = n.saturating_add(1);
            }
        }
        _ => {}
    }
    Ok(())
}

/// `r` as it is now, with what `done` changed in its messages: kept, and told.
fn settle(w: &mut Worker, mut r: SpaceRecord, done: Upserted) {
    let chat = r.space.id.clone();
    // Writing in a space, here or elsewhere, is having read it so far.
    if let Some(mine) = done.new.iter().filter(|m| telling::is_from(m, &w.me.id)).map(key_of).max() {
        r.mark = r.mark.max(mine);
    }
    let members = telling::members_of(w, &chat);
    telling::reckon(w, &mut r, Some(&members));
    who_are_they(w, &r, &members, done.new.iter().chain(&done.changed));
    // When it was read says nothing worth a write of its own.
    let same = w.sync.spaces.get(&chat).is_some_and(|before| {
        let mut before = before.clone();
        before.read_at = r.read_at;
        before == r
    });
    if !same {
        super::written(w.copy.put_space(&r));
    }
    w.sync.spaces.insert(chat.clone(), r.clone());
    telling::changed(w, &chat, done.changed);
    telling::news(w, &r, &done.new, &members);
    telling::rows(w, [chat.as_str()]);
    telling::open_space(w);
}

/// Someone of `messages` who isn't a member as they were last read, and wrote since: the members are read
/// again, once for each of them. The directory is asked for the names of the others.
fn who_are_they<'a>(w: &mut Worker, r: &SpaceRecord, members: &[Member], messages: impl Iterator<Item = &'a ChatMessage>) {
    if members.is_empty() {
        return;
    }
    let chat = &r.space.id;
    let strangers = w.sync.strangers.get(chat);
    let is_stranger = |id: &String| strangers.is_some_and(|s| s.contains(id));
    let (mut joined, mut unnamed) = (false, Vec::new());
    let names = telling::Names::of(w, members);
    let since = members::may_have_joined(w, r);
    for m in messages {
        // A space with more members than are kept says nothing by who isn't among them.
        let may = match &m.sender {
            Sender::User { id, .. } => {
                m.created >= since && !r.known.more && *id != w.me.id && !is_stranger(id) && !members.iter().any(|x| x.user_id == *id)
            }
            _ => false,
        };
        if may {
            joined = true;
        } else {
            unnamed.extend(names.unnamed(m));
        }
    }
    if joined {
        w.sync.members_wanted.insert(chat.clone());
    }
    people::want(w, unnamed);
}

/// The messages those of the open space `chat` quote and the copy hasn't are asked for, once each.
pub(super) fn wanted_parents(w: &mut Worker, chat: &str, messages: &[ChatMessage]) {
    for id in messages.iter().rev().filter_map(quotes_unknown) {
        if w.sync.parents.len() < PARENTS && w.sync.parents_asked.insert(id.to_string()) {
            w.sync.parents.push_back((chat.to_string(), id.to_string()));
        }
    }
}

/// Messages of `chat` put in the copy as Webex says them now, apart from any page, and told.
pub(super) fn put(w: &mut Worker, chat: &str, messages: Vec<ChatMessage>) {
    let Some(mut r) = w.sync.spaces.get(chat).cloned() else { return };
    let now = server_ms(w);
    match w.copy.upsert(&mut r, messages, now) {
        Err(e) => log::warn!("webex: the copy couldn't be written: {}", short(&e)),
        Ok(done) => {
            let new = done.new.clone();
            let older = r.more_before || r.gap.is_some() || new.first().is_some_and(|m| r.oldest().is_some_and(|o| *o < key_of(m)));
            settle(w, r, done);
            if !new.is_empty() && w.open.as_deref() == Some(chat) {
                telling::messages(w, chat, new, true, older);
            }
        }
    }
}

/// The messages `ids` of `chat` are gone from Webex: in the copy, and on screen.
pub(super) fn deleted(w: &mut Worker, chat: &str, ids: &[String]) {
    let Some(mut r) = w.sync.spaces.get(chat).cloned() else { return };
    let now = server_ms(w);
    match w.copy.delete_messages(&mut r, ids, now) {
        Err(e) => log::warn!("webex: the copy couldn't be written: {}", short(&e)),
        Ok(changed) => settle(w, r, Upserted { new: Vec::new(), changed }),
    }
}
