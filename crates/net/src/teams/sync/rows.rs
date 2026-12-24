// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the engine is sent: a chat's row of the list when it changed, and messages, each event
//! carrying at most [`EVENT_ITEMS`]. Rows wait until the user's own id is known: without it, the
//! user would count among a chat's others (its name, its External mark).
//!
//! A row says who as the chat's members do: its name ([`row_name`]), "External" when a member
//! isn't proven of the organisation, and its last line's sender judged by
//! [`sender_internal`] (a sender the members don't have was looked for among them before, and is
//! External if they still don't; the user's own last line never is).
//! The open chat's members and link go too, for its header, its mentions and "Open in Teams":
//! when it's opened, and again when they change. The link is Teams' own to the conversation, built
//! ([`built_chat_link`]); Graph's `webUrl` only for a chat it can't be built for. Every row carries
//! that link too, Graph's only when it is a link to Teams of at most [`MAX_MESSAGE_LINK`] bytes
//! ([`is_teams_chat_link`]): "Copy link" and "Open in Teams" of a row not open take it. A row
//! shows the settings waiting to go as wanted ([`overlay`](crate::teams::outbox::overlay)). It says
//! too whether another organisation made the chat (never while the user's own isn't known), whether it is
//! a stranger's ([`is_strangers`]), the link its meeting is joined by, and who is in it ([`people_of`]), for
//! what is asked of the user about a chat that isn't open.

use super::links::built_chat_link;
use super::reads::theirs;
use super::strangers::{is_strangers, is_whole, lone, with_outsiders};
use super::*;
use quatrelle_model::ical::is_teams_chat_link;
use quatrelle_model::pim::teams::{
    ChatKind, ChatMessage, ChatRow, EVENT_ITEMS, Event, MAX_MESSAGE_LINK, Member, ROW_PEOPLE, RowPerson, is_internal, one_line, outside_address_ok,
    row_name, sender_internal,
};
use sha2::{Digest, Sha256};

/// A chat whose row may have changed: sent at the end of the pass, or once [`EVENT_ITEMS`] wait.
pub(crate) fn dirty(w: &mut Worker, chat: &str) {
    if !id_ok(chat) {
        return;
    }
    if w.sync.dirtied.insert(chat.to_string()) {
        w.sync.dirty.push(chat.to_string());
    }
    if w.sync.dirty.len() >= EVENT_ITEMS {
        flush(w);
    }
}

/// The rows waiting that changed since last sent, in events of at most [`EVENT_ITEMS`]. Nothing
/// until the user's own id is known.
pub(crate) fn flush(w: &mut Worker) {
    let (me, tenant) = (w.settings.object_id.clone(), w.settings.tenant_id.clone());
    if me.is_empty() || w.sync.dirty.is_empty() {
        return;
    }
    let chats = std::mem::take(&mut w.sync.dirty);
    w.sync.dirtied.clear();
    if w.open.as_ref().is_some_and(|o| chats.contains(o)) {
        say_members(w);
    }
    let mut rows = Vec::new();
    for chat in chats {
        let Some(r) = w.copy.as_ref().and_then(|c| c.chat(&chat)) else { continue };
        w.pictures.met(&r.chat.members, &tenant);
        let mut row = row_of(&r, &me, &tenant);
        crate::teams::outbox::overlay(w, &mut row);
        let (key, sum) = (w.key_of(&chat), row_hash(&row));
        let shown = &mut w.sync.shown;
        if shown.get(&key) == Some(&sum) {
            continue;
        }
        if shown.len() < MAX_CHATS || shown.contains_key(&key) {
            shown.insert(key, sum);
        }
        rows.push(row);
    }
    for part in rows.chunks(EVENT_ITEMS) {
        w.say(Event::Chats { rows: part.to_vec() });
    }
}

/// The open chat's members and link, from the copy, in events of at most [`EVENT_ITEMS`]
/// members, unless the engine was last sent them as they are. The link is built when it can be,
/// whatever Graph gives; else Graph's, if any.
pub(crate) fn say_members(w: &mut Worker) {
    let Some(chat) = w.open.clone() else { return };
    let Some(r) = w.copy.as_ref().and_then(|c| c.chat(&chat)) else { return };
    let members = &r.chat.members;
    let web_url = built_chat_link(&chat, &w.settings.tenant_id).or_else(|| r.chat.web_url.clone());
    let sum = members_hash(members, web_url.as_deref());
    if w.sync.members_said == Some(sum) {
        return;
    }
    w.sync.members_said = Some(sum);
    let mut parts = members.chunks(EVENT_ITEMS).peekable();
    if parts.peek().is_none() {
        return w.say(Event::Members { chat, members: Vec::new(), web_url, first: true });
    }
    for (i, part) in parts.enumerate() {
        w.say(Event::Members { chat: chat.clone(), members: part.to_vec(), web_url: web_url.clone(), first: i == 0 });
    }
}

/// A chat's members and link's fingerprint: what tells the engine has them already.
fn members_hash(members: &[Member], web_url: Option<&str>) -> u64 {
    let sum = Sha256::digest(serde_json::to_vec(&(members, web_url)).unwrap_or_default());
    sum.iter().take(8).fold(0, |n, b| (n << 8) | u64::from(*b))
}

/// A chat's messages sent, in creation order as given: `fresh`, news to announce; `older`, a page
/// before the window.
pub(crate) fn say_messages(w: &Worker, chat: &str, messages: &[ChatMessage], fresh: bool, older: bool) {
    for part in messages.chunks(EVENT_ITEMS) {
        w.say(Event::Messages { chat: chat.to_string(), messages: part.to_vec(), fresh, older });
    }
}

/// What the list shows of a chat, `me` being the user and `tenant` their organisation. Its unread
/// count is the copy's; when the copy has none of them, its preview says whether it's unread (a
/// chat Graph doesn't serve has only that). It is External while its members are unknown, or some
/// of them (refused): nobody in it is proven of the organisation.
fn row_of(r: &ChatRecord, me: &str, tenant: &str) -> ChatRow {
    let c = &r.chat;
    let others = || c.members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me));
    let preview_unread = c.preview.as_ref().is_some_and(|p| theirs(&p.sender, me) && r.last_read().is_none_or(|t| p.at > t));
    let unread = if r.unread.is_empty() { u32::from(preview_unread) } else { u32::try_from(r.unread.len()).unwrap_or(u32::MAX) };
    ChatRow {
        id: c.id.clone(),
        name: row_name(c, me),
        kind: c.kind.clone(),
        last_line: last_line(c, me),
        last_external: c.preview.as_ref().is_some_and(|p| theirs(&p.sender, me) && !sender_internal(&p.sender, &c.members, tenant)),
        at: c.last_activity,
        unread,
        hidden: c.hidden,
        left: c.left,
        unreadable: c.unreadable.is_some(),
        external: with_outsiders(c, me, tenant),
        members: u32::try_from(c.members.len()).unwrap_or(u32::MAX),
        person: if c.kind == ChatKind::OneOnOne { others().next().map(|m| m.user_id.clone()) } else { None },
        call: false,
        unchecked: false,
        federated: false,
        source: None,
        favorite: false,
        archived: false,
        muted: false,
        stranger: is_strangers(r, me, tenant),
        members_said: r.asked || !c.members.is_empty(),
        foreign: !tenant.is_empty() && c.tenant_id.as_deref().is_some_and(|t| !t.eq_ignore_ascii_case(tenant)),
        join_url: c.join_url.clone(),
        people: people_of(c, me, tenant),
        link: built_chat_link(&c.id, tenant).or_else(|| c.web_url.clone().filter(|u| u.len() <= MAX_MESSAGE_LINK && is_teams_chat_link(u))),
    }
}

/// Who is in a chat besides the user (`me`), those outside the organisation `tenant` first, each by a sound
/// address or, of the organisation, by their id: the first [`ROW_PEOPLE`]. Nobody when the list isn't whole
/// ([`is_whole`]).
fn people_of(c: &Chat, me: &str, tenant: &str) -> Vec<RowPerson> {
    if !is_whole(&c.kind, &c.members, me) || lone(c, &c.members, me, tenant) {
        return Vec::new();
    }
    let said = |m: &Member| {
        let outside = !is_internal(m, tenant);
        let address = Some(&m.address).filter(|a| outside_address_ok(a)).cloned();
        let known_by = address.unwrap_or_else(|| if outside { String::new() } else { m.user_id.clone() });
        RowPerson { name: one_line(&m.name), known_by, outside }
    };
    let (outside, ours): (Vec<&Member>, Vec<&Member>) =
        c.members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me)).partition(|m| !is_internal(m, tenant));
    outside.into_iter().chain(ours).take(ROW_PEOPLE).map(said).collect()
}

/// A chat's last line: its last message's text, after its sender's first name in a chat of more
/// than two ("Paul: it's fixed"), the name a member has when the sender is one. On one line.
fn last_line(c: &Chat, me: &str) -> String {
    let Some(p) = &c.preview else { return String::new() };
    let who = match &p.sender {
        _ if c.kind == ChatKind::OneOnOne => None,
        Sender::User { id, name, .. } if !id.eq_ignore_ascii_case(me) => {
            Some(c.members.iter().find(|m| m.user_id.eq_ignore_ascii_case(id)).map_or(name.as_str(), |m| m.name.as_str()))
        }
        Sender::App { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let first = who.and_then(|n| one_line(n).split(' ').next().map(str::to_string)).filter(|n| !n.is_empty());
    match first {
        Some(first) => one_line(&format!("{first}: {}", p.text)),
        None => p.text.clone(),
    }
}

/// A row's fingerprint: what tells the engine has it already.
fn row_hash(row: &ChatRow) -> u64 {
    let sum = Sha256::digest(serde_json::to_vec(row).unwrap_or_default());
    sum.iter().take(8).fold(0, |n, b| (n << 8) | u64::from(*b))
}
