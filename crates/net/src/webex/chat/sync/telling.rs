// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the engine is told: the rows of the list, the messages of the open space, its members, what is
//! new. People are called by the name the space's members have, never by one a message gives: until the
//! members are read, by their address; and a mention, by whom Webex says it is of.

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::teams::{ChatKind, ChatMessage, ChatRow, EVENT_ITEMS, Member, NEWS_CHARS, News, Sender, first_line, one_line};
use quatrelle_model::pim::webex::assumed::EVERYONE;
use quatrelle_model::pim::webex::{ANNOUNCED_WITHIN_MS, AppLink, Event, MayWrite, app_link, is_internal};

use super::super::files;
use super::super::read::{UNNAMED, call};
use super::super::store::pages::{key_of, quote_of};
use super::super::store::spaces::{Last, SpaceRecord};
use super::super::worker::Worker;
use super::{change, server_ms};

/// Whether `m` is from the user `me`.
pub(super) fn is_from(m: &ChatMessage, me: &str) -> bool {
    matches!(&m.sender, Sender::User { id, .. } if id == me)
}

/// What people are called in a space.
pub(super) struct Names<'a> {
    w: &'a Worker,
    members: HashMap<&'a str, &'a Member>,
}

impl<'a> Names<'a> {
    /// By `members`, the space's; empty: they aren't read yet.
    pub(super) fn of(w: &'a Worker, members: &'a [Member]) -> Names<'a> {
        Names { w, members: members.iter().map(|m| (m.user_id.as_str(), m)).collect() }
    }

    /// The name of the person `id`; none: nobody said it yet.
    fn name(&self, id: &str) -> Option<String> {
        if id == self.w.me.id {
            return Some(one_line(&self.w.me.name)).filter(|n| !n.is_empty());
        }
        let of = |name: &str, address: &str| Some(if name.is_empty() { address } else { name }.to_string()).filter(|n| !n.is_empty());
        match self.members.get(id) {
            Some(m) => of(&m.name, &m.address),
            None => self.w.people.name(id).and_then(|n| of(&n.name, &n.address)),
        }
    }

    fn sender(&self, s: &mut Sender) {
        // Members not read yet: whether they are of the organisation isn't known, so their address says
        // who they are.
        if let Sender::User { id, name, .. } = s
            && (!self.members.is_empty() || *id == self.w.me.id)
            && let Some(known) = self.name(id)
        {
            *name = known;
        }
    }

    /// `m` with the names people have here.
    pub(super) fn dressed(&self, mut m: ChatMessage) -> ChatMessage {
        self.sender(&mut m.sender);
        if let Some(q) = &mut m.quoted {
            self.sender(&mut q.sender);
        }
        for mention in &mut m.mentions {
            let Some(id) = mention.user_id.as_deref().filter(|id| *id != EVERYONE) else { continue };
            let name = self.name(id).unwrap_or_else(|| UNNAMED.to_string());
            call(&mut m.body, mention, &name);
        }
        m
    }

    /// `all`, messages of the space of `r`, [`Self::dressed`]; and the lines they quote, whose mentions
    /// are kept without a name, said again from the messages quoted.
    fn dressed_all(&self, r: Option<&SpaceRecord>, all: Vec<ChatMessage>) -> Vec<ChatMessage> {
        let nameless = |m: &ChatMessage| m.quoted.as_ref().filter(|q| q.line.contains(UNNAMED)).map(|q| q.id.clone());
        let wanted: HashSet<String> = all.iter().filter_map(nameless).collect();
        let mut quoted: Vec<ChatMessage> = all.iter().filter(|m| wanted.contains(&m.id)).cloned().collect();
        let elsewhere: HashSet<&str> = wanted.iter().map(String::as_str).filter(|id| !quoted.iter().any(|m| m.id == *id)).collect();
        // One look through the copy for all of them: some may not be in it.
        let kept = r.filter(|_| !elsewhere.is_empty()).map(|r| self.w.copy.messages(r, &elsewhere));
        quoted.extend(kept.into_iter().flatten());
        let lines: HashMap<String, String> = quoted.into_iter().map(|m| (m.id.clone(), quote_of(&self.dressed(m)).line)).collect();
        let quoting = |mut m: ChatMessage| {
            if let Some(q) = &mut m.quoted
                && let Some(line) = lines.get(&q.id)
            {
                q.line.clone_from(line);
            }
            self.dressed(m)
        };
        all.into_iter().map(quoting).collect()
    }

    /// The people of `m` whose name nobody said, once the members are read.
    pub(super) fn unnamed(&self, m: &ChatMessage) -> Vec<String> {
        if self.members.is_empty() {
            return Vec::new();
        }
        let of = |s: &Sender| if let Sender::User { id, .. } = s { Some(id.clone()) } else { None };
        let quoted = m.quoted.as_ref().and_then(|q| of(&q.sender));
        let mentioned = m.mentions.iter().filter_map(|x| x.user_id.clone()).filter(|id| id != EVERYONE);
        of(&m.sender).into_iter().chain(quoted).chain(mentioned).filter(|id| self.name(id).is_none()).collect()
    }
}

/// The members of `chat`, as kept.
pub(super) fn members_of(w: &Worker, chat: &str) -> Vec<Member> {
    match &w.sync.told_open {
        Some((open, members, _)) if open == chat && !members.is_empty() => members.clone(),
        _ if w.sync.spaces.get(chat).is_some_and(|r| r.known.count > 0) => w.copy.members(chat),
        _ => Vec::new(),
    }
}

/// What the list shows of `r` reckoned from its messages: the last one, and how many are unread.
/// `members`: its own, when the caller has them.
pub(super) fn reckon(w: &Worker, r: &mut SpaceRecord, members: Option<&[Member]>) {
    r.unread = w.copy.unread(r, &w.me.id);
    let recent = w.copy.last_pages(r, 20);
    r.meet(&w.me.id, recent.iter().rev().map(|m| &m.sender));
    let last = recent.into_iter().rfind(|m| m.deleted.is_none());
    let read;
    let members = match members {
        Some(members) => members,
        None => {
            read = members_of(w, &r.space.id);
            &read
        }
    };
    r.last = last.map(|m| {
        let external = outside(w, members, &m.sender).unwrap_or(false);
        Last { at: m.created, text: one_line(&Names::of(w, members).dressed(m.clone()).plain_or_files()), sender: m.sender, external }
    });
}

/// Whether `s` isn't proven to be of the user's organisation; none while the members aren't read.
fn outside(w: &Worker, members: &[Member], s: &Sender) -> Option<bool> {
    let Sender::User { id, .. } = s else { return Some(false) };
    if *id == w.me.id {
        return Some(false);
    }
    if members.is_empty() {
        return None;
    }
    Some(!members.iter().find(|m| m.user_id == *id).is_some_and(|m| is_internal(m, &w.me.org)))
}

/// Whether the user can write in `r`.
pub(super) fn may_write(w: &Worker, r: &SpaceRecord) -> MayWrite {
    if r.refused_until > w.unix() {
        MayWrite::Unreadable
    } else if r.space.read_only {
        MayWrite::ReadOnly
    } else if r.space.announcements && !r.known.moderator {
        MayWrite::Moderators
    } else {
        MayWrite::Yes
    }
}

/// What the list shows of a space. Its name is empty when Webex never gave its title. The title of a
/// one-to-one conversation is the name the other person chose: it stands only while nothing else is known,
/// and the row then says that nobody checked.
fn row_of(w: &Worker, r: &SpaceRecord) -> ChatRow {
    let direct = r.space.kind == ChatKind::OneOnOne;
    let other = r.known.other.as_ref();
    let title = r.space.title.clone().unwrap_or_default();
    let known = other.and_then(|o| [&o.name, &o.address].into_iter().map(|n| one_line(n)).find(|n| !n.is_empty()));
    let name = known.unwrap_or(title);
    // The first name of who wrote last, in a group.
    let who = r.last.as_ref().filter(|_| !direct).and_then(|l| match &l.sender {
        Sender::User { id, .. } if *id == w.me.id => None,
        Sender::User { id, name, .. } if r.known.count > 0 => {
            Some(w.people.name(id).map(|n| n.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| name.clone()))
        }
        Sender::User { name, .. } => Some(name.clone()),
        _ => None,
    });
    let first = who.and_then(|n| n.split(' ').next().map(str::to_string)).filter(|n| !n.is_empty());
    let text = r.last.as_ref().map(|l| l.text.clone()).unwrap_or_default();
    ChatRow {
        id: r.space.id.clone(),
        name,
        kind: r.space.kind.clone(),
        last_line: first.filter(|_| !text.is_empty()).map_or_else(|| text.clone(), |first| one_line(&format!("{first}: {text}"))),
        last_external: r.last.as_ref().is_some_and(|l| l.external),
        at: r.last.as_ref().map(|l| l.at).or(Some(r.space.activity.max(r.space.created))).filter(|at| *at > 0),
        unread: r.unread,
        hidden: false,
        left: false,
        unreadable: r.refused_until > w.unix(),
        external: r.known.external,
        unchecked: r.unchecked(),
        members: r.known.count,
        person: other.map(|o| o.id.clone()),
        call: false,
        federated: false,
        source: None,
        favorite: r.favorite,
        archived: false,
        muted: r.muted_until > w.unix(),
        link: other.and_then(|o| app_link(AppLink::Im, &o.address)),
        foreign: false,
        join_url: None,
        stranger: false,
        members_said: false,
        people: Vec::new(),
    }
}

/// Every row, said again.
pub(super) fn all_rows(w: &mut Worker) {
    let rows: Vec<ChatRow> = w.sync.spaces.values().map(|r| row_of(w, r)).collect();
    w.sync.told = rows.iter().map(|r| (r.id.clone(), r.clone())).collect();
    w.emit(Event::Chats { rows, whole: true });
    next_mute(w);
}

/// The rows of `chats`, those that are otherwise than they were said.
pub(super) fn rows<'a>(w: &mut Worker, chats: impl IntoIterator<Item = &'a str>) {
    let rows: Vec<ChatRow> =
        chats.into_iter().filter_map(|id| w.sync.spaces.get(id)).map(|r| row_of(w, r)).filter(|row| w.sync.told.get(&row.id) != Some(row)).collect();
    for part in rows.chunks(EVENT_ITEMS) {
        w.emit(Event::Chats { rows: part.to_vec(), whole: false });
    }
    w.sync.told.extend(rows.into_iter().map(|r| (r.id.clone(), r)));
}

/// The settings kept on this computer, of every space that has some.
pub(super) fn kept(w: &Worker) {
    let mut chats: Vec<_> = w.sync.spaces.values().map(SpaceRecord::local).filter(|l| !l.is_plain()).collect();
    chats.sort_by(|a, b| a.chat.cmp(&b.chat));
    w.emit(Event::Kept { chats });
}

/// When a mute ends next.
pub(super) fn next_mute(w: &mut Worker) {
    let unix = w.unix();
    w.sync.mute_ends = w.sync.spaces.values().map(|r| r.muted_until).filter(|at| *at > unix).min();
}

/// The rows whose mute ended are said again.
pub(super) fn mutes_over(w: &mut Worker) {
    if w.sync.mute_ends.is_none_or(|at| at > w.unix()) {
        return;
    }
    let muted: Vec<String> = w.sync.spaces.values().filter(|r| r.muted_until > 0).map(|r| r.space.id.clone()).collect();
    rows(w, muted.iter().map(String::as_str));
    next_mute(w);
}

/// Messages of `chat`, the open space: `fresh` and `older` as [`Event::Messages`] says them. What their
/// files are called is asked for next.
pub(super) fn messages(w: &mut Worker, chat: &str, messages: Vec<ChatMessage>, fresh: bool, older: bool) {
    files::shown(w, chat, &messages);
    let members = members_of(w, chat);
    let names = Names::of(w, &members);
    let all = names.dressed_all(w.sync.spaces.get(chat), messages);
    if all.is_empty() {
        return w.emit(Event::Messages { chat: chat.to_string(), messages: all, fresh, older });
    }
    for part in all.chunks(EVENT_ITEMS) {
        w.emit(Event::Messages { chat: chat.to_string(), messages: part.to_vec(), fresh, older });
    }
}

/// Messages of `chat` as they are now, if it is the open one.
pub(super) fn changed(w: &Worker, chat: &str, messages: Vec<ChatMessage>) {
    if w.open.as_deref() != Some(chat) || messages.is_empty() {
        return;
    }
    let members = members_of(w, chat);
    let names = Names::of(w, &members);
    let all = names.dressed_all(w.sync.spaces.get(chat), messages);
    for part in all.chunks(EVENT_ITEMS) {
        w.emit(Event::Changed { chat: chat.to_string(), messages: part.to_vec() });
    }
}

/// The open space's members and whether it can be written in, when they are otherwise than they were
/// said.
pub(super) fn open_space(w: &mut Worker) {
    let Some(r) = w.open.as_deref().and_then(|open| w.sync.spaces.get(open)) else { return };
    let (chat, may) = (r.space.id.clone(), may_write(w, r));
    let members = if r.known.count > 0 { w.copy.members(&chat) } else { Vec::new() };
    let now = (chat, members, may);
    if w.sync.told_open.as_ref() != Some(&now) {
        let (chat, members, may_write) = now.clone();
        w.sync.told_open = Some(now);
        w.emit(Event::Opened { chat, members, may_write });
    }
}

/// What `new`, messages of `chat` nobody had seen, are to announce: those of others, after what is read,
/// and not from long ago (the computer slept).
pub(super) fn news(w: &Worker, r: &SpaceRecord, new: &[ChatMessage], members: &[Member]) {
    let since = server_ms(w).saturating_sub(ANNOUNCED_WITHIN_MS);
    let direct = r.space.kind == ChatKind::OneOnOne;
    let names = Names::of(w, members);
    let news: Vec<News> = new
        .iter()
        .filter(|m| !is_from(m, &w.me.id) && m.deleted.is_none() && key_of(m) > r.mark && m.created >= since)
        .map(|m| {
            let external = outside(w, members, &m.sender).unwrap_or(true);
            let to_me = |id: &str| id == w.me.id || id == EVERYONE;
            let m = names.dressed(m.clone());
            News {
                chat: r.space.id.clone(),
                sender: if let Sender::User { name, .. } = &m.sender { name.clone() } else { String::new() },
                external,
                app: false,
                mentions_me: m.mentions.iter().any(|x| x.user_id.as_deref().is_some_and(to_me)),
                chat_name: if direct { None } else { r.space.title.clone() },
                direct,
                hidden: false,
                text: first_line(&m.plain_or_files(), NEWS_CHARS),
                at: m.created,
                message: m.id,
                address: String::new(),
                stranger: false,
            }
        })
        .collect();
    for part in news.chunks(EVENT_ITEMS) {
        w.emit(Event::News { news: part.to_vec() });
    }
}

/// Names were learned: what shows them is said again.
pub(in crate::webex::chat) fn named(w: &mut Worker, people: &[String]) {
    let shows = |r: &&SpaceRecord| matches!(r.last.as_ref().map(|l| &l.sender), Some(Sender::User { id, .. }) if people.contains(id));
    let chats: Vec<String> = w.sync.spaces.values().filter(shows).map(|r| r.space.id.clone()).collect();
    for chat in &chats {
        change(w, chat, |_| {});
    }
    rows(w, chats.iter().map(String::as_str));
    let Some(open) = w.open.clone() else { return };
    let Some(r) = w.sync.spaces.get(&open) else { return };
    let of = |s: &Sender| matches!(s, Sender::User { id, .. } if people.contains(id));
    let names_them = |m: &ChatMessage| {
        let mentioned = m.mentions.iter().any(|x| x.user_id.as_ref().is_some_and(|id| people.contains(id)));
        of(&m.sender) || m.quoted.as_ref().is_some_and(|q| of(&q.sender)) || mentioned
    };
    let again: Vec<ChatMessage> =
        w.copy.last_pages(r, quatrelle_model::pim::teams::WINDOW_MAX).into_iter().filter(|m| m.deleted.is_none() && names_them(m)).collect();
    changed(w, &open, again);
}
