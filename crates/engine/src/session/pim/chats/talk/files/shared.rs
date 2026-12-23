// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in the open conversation, as the engine keeps it while it is open ([`TalkShared`]):
//! its pictures, files, links, voice messages… by kind, as the messages that carry them
//! (`talk.shared`). One of those messages can be acted on as those of the window are: its file
//! opened, saved or listened to, its preview asked for ([`TalkChats::message_here`]). It goes from
//! the lists too once its time is past or it is deleted.
//!
//! What is hostile here: the messages are strangers' and the lists the server's (the worker read
//! them within bounds; at most [`SHARED_KEPT`](talk::SHARED_KEPT) are kept, all kinds together).
//! Nothing of them is fetched without a click but the preview of a picture on the user's own
//! server. What was left is forgotten: nothing is told of a conversation that isn't open.

use quatrelle_model::pim::talk::{SHARED_FIRST, SHARED_KEPT, SharedAnswer, SharedKind, is_over};

use super::*;

/// What was shared of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkSharedList {
    pub kind: SharedKind,
    /// The newest first.
    pub messages: Vec<ChatMessage>,
    /// Where the next page goes on from; none when all of it is here, or as much as is kept.
    pub next: Option<i64>,
}

/// What was shared in the open conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkShared {
    /// Each kind once, in the order they are shown; empty until the server has said.
    pub lists: Vec<TalkSharedList>,
    /// The ask waited for: another's answer isn't taken.
    pub waiting: Option<u64>,
    /// Why the last one wasn't answered.
    pub error: Option<String>,
    /// The server has said once what was shared.
    pub told: bool,
    /// What the ask waited for is of: its kind, and whether it is the page after what was here.
    pub(crate) asked: Option<(Option<SharedKind>, bool)>,
}

/// A message's number, for its order.
fn number(m: &ChatMessage) -> i64 {
    m.id.parse().unwrap_or(0)
}

/// `messages` in order, the newest first, each once.
fn ordered(messages: &mut Vec<ChatMessage>) {
    messages.sort_by_key(|m| std::cmp::Reverse(number(m)));
    messages.dedup_by(|a, b| a.id == b.id);
}

/// `messages`, the newest of `kind`, over what was here of it: what is older than them stays, with
/// where it went on from, when the two meet.
fn joined(kind: SharedKind, messages: Vec<ChatMessage>, next: Option<i64>, was: Option<TalkSharedList>) -> TalkSharedList {
    let mut list = TalkSharedList { kind, messages, next };
    let oldest = list.messages.iter().map(number).min();
    if let (Some(was), Some(oldest)) = (was, oldest)
        && was.messages.iter().any(|m| number(m) >= oldest)
        && was.messages.iter().any(|m| number(m) < oldest)
    {
        list.next = was.next;
        list.messages.extend(was.messages.into_iter().filter(|m| number(m) < oldest));
    }
    ordered(&mut list.messages);
    list
}

impl TalkShared {
    fn messages(&self) -> impl Iterator<Item = &ChatMessage> {
        self.lists.iter().flat_map(|l| &l.messages)
    }

    /// What was shared of `kind`, when there is some.
    pub fn of(&self, kind: SharedKind) -> Option<&TalkSharedList> {
        self.lists.iter().find(|l| l.kind == kind)
    }

    /// Whether as much is here as is kept: what is older isn't read.
    pub fn full(&self) -> bool {
        self.messages().count() >= SHARED_KEPT
    }

    /// What is waited for: a kind, or every one of them.
    pub fn waits_for(&self, kind: Option<SharedKind>) -> bool {
        self.waiting.is_some() && self.asked.is_some_and(|(k, _)| k == kind)
    }

    /// The first look, `answer`: each kind anew, but what had been read further back is kept.
    fn begin(&mut self, answer: SharedAnswer) {
        let mut old = std::mem::take(&mut self.lists);
        for kind in SharedKind::ALL {
            let messages = answer.of(kind);
            if messages.is_empty() {
                continue;
            }
            let was = old.iter().position(|l| l.kind == kind).map(|i| old.swap_remove(i));
            // The server doesn't say whether there is more: it is asked when the user wants it.
            let next = messages.iter().map(number).min();
            self.lists.push(joined(kind, messages.to_vec(), next, was));
        }
        if self.messages().count() > SHARED_KEPT
            && let Some(longest) = self.lists.iter().max_by_key(|l| l.messages.len()).map(|l| l.kind)
        {
            self.bound(longest);
        }
    }

    /// A page of `kind`: `after`, those before what is here; else its newest.
    fn page(&mut self, kind: SharedKind, after: bool, answer: SharedAnswer) {
        let next = answer.next;
        let mut messages: Vec<ChatMessage> = answer.kinds.into_iter().find(|(k, _)| *k == kind).map(|(_, m)| m).unwrap_or_default();
        let at = self.lists.iter().position(|l| l.kind == kind);
        let was = at.map(|i| self.lists.remove(i));
        let list = match was {
            Some(mut was) if after => {
                was.messages.append(&mut messages);
                TalkSharedList { next, ..was }
            }
            was => joined(kind, messages, next, was),
        };
        if !list.messages.is_empty() {
            self.lists.push(list);
            let place = |k: SharedKind| SharedKind::ALL.iter().position(|x| *x == k);
            self.lists.sort_by_key(|l| place(l.kind));
        }
        self.bound(kind);
    }

    /// At most [`SHARED_KEPT`] messages: the kinds other than `kind` go back to their first look
    /// first, then `kind` ends where it is.
    fn bound(&mut self, kind: SharedKind) {
        let count = |lists: &[TalkSharedList]| lists.iter().fold(0usize, |n, l| n.saturating_add(l.messages.len()));
        for list in self.lists.iter_mut() {
            ordered(&mut list.messages);
        }
        if count(&self.lists) >= SHARED_KEPT {
            for list in self.lists.iter_mut().filter(|l| l.kind != kind && l.messages.len() > SHARED_FIRST) {
                list.messages.truncate(SHARED_FIRST);
                list.next = list.messages.last().map(number);
            }
        }
        let over = count(&self.lists).saturating_sub(SHARED_KEPT);
        if let Some(list) = self.lists.iter_mut().find(|l| l.kind == kind) {
            list.messages.truncate(list.messages.len().saturating_sub(over));
        }
        if count(&self.lists) >= SHARED_KEPT {
            self.lists.iter_mut().filter(|l| l.kind == kind).for_each(|l| l.next = None);
        }
    }

    /// The messages `gone` says are, taken away.
    fn let_go(&mut self, gone: impl Fn(&ChatMessage) -> bool) {
        for list in &mut self.lists {
            list.messages.retain(|m| !gone(m));
        }
    }

    /// What is over at `now` (seconds since 1970, by the server's clock) taken away, the quotes of
    /// it too.
    pub(in super::super) fn expire(&mut self, now: i64) {
        if self.messages().any(|m| is_over(m.next_expiry(), now)) {
            for m in self.lists.iter_mut().flat_map(|l| &mut l.messages) {
                m.drop_expired_quote(now);
            }
            self.let_go(|m| m.expired(now));
        }
    }

    /// When each of them is over, or what it quotes, as the server says it.
    pub(in super::super) fn next_expiry(&self) -> impl Iterator<Item = i64> {
        self.messages().filter_map(ChatMessage::next_expiry)
    }

    /// Messages that changed: one deleted goes, one of those here takes its new words, and so do the
    /// quotes of it.
    pub(in super::super) fn take_changes(&mut self, token: &str, changed: &[ChatMessage], requote: &Requote) {
        for m in self.lists.iter_mut().flat_map(|l| &mut l.messages) {
            requote.apply(m);
        }
        for m in changed.iter().filter(|m| m.chat == token) {
            if m.deleted.is_some() {
                self.let_go(|x| x.id == m.id);
            } else if let Some(x) = self.lists.iter_mut().flat_map(|l| &mut l.messages).find(|x| x.id == m.id) {
                x.clone_from(m);
            }
        }
    }
}

impl TalkChats {
    /// A message of the open conversation that is here: one its window or its open thread shows
    /// ([`held`](Self::held)), else one of what was shared in it.
    pub fn message_here(&self, id: &str) -> Option<&ChatMessage> {
        self.messages_here().find(|m| m.id == id)
    }

    /// The messages of the open conversation that are here, those of its window first, then its open
    /// thread's; one can come twice.
    pub(in super::super) fn messages_here(&self) -> impl Iterator<Item = &ChatMessage> {
        self.window.iter().chain(self.thread_messages()).chain(self.shared.messages())
    }
}

impl Session {
    /// Whether some account's server lists what was shared: it then has its place in the menus.
    pub(in crate::session::pim::chats) fn talk_has_shared(&self) -> bool {
        self.talk_some_can(|c| c.shared_items)
    }

    /// Whether what was shared in `chat` can be shown.
    pub fn talk_can_shared(&self, chat: &str) -> bool {
        self.talk_shared_refused(chat).is_none()
    }

    /// Why what was shared in `chat` (a row id) can't be shown: its server can't list it, for a
    /// conversation of another server either (`federated-shared-items`).
    fn talk_shared_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        let caps = self.talk_caps(&account);
        if !caps.is_some_and(|c| c.shared_items && (c.federated_files || !room.federated)) {
            return Some(NOT_THERE);
        }
        None
    }

    /// What was shared in the open conversation `chat` asked for: the newest of each kind, or, with
    /// `kind`, that one alone (`more`: the page after what is here). Whether it was asked: not again
    /// while the same is waited for.
    pub(crate) fn talk_ask_shared(&mut self, chat: &str, kind: Option<SharedKind>, more: bool) -> Result<bool, CmdError> {
        self.talk_still_open(chat)?;
        if let Some(why) = self.talk_shared_refused(chat) {
            return Err(CmdError::Disabled(why.into()));
        }
        let (account, room, _) = self.talk_aimed(chat)?;
        let shared = &self.talk_chats.shared;
        // An agent's ask never takes the place of what the window waits for.
        if shared.waiting.is_some() && (shared.asked == Some((kind, more)) || self.talk_chats.groups.by_agent) {
            return Ok(false);
        }
        let before = match kind.filter(|_| more).map(|k| shared.of(k).and_then(|l| l.next)) {
            // All of it is here already, or nothing is yet.
            Some(None) => return Ok(false),
            Some(before) => before,
            None => None,
        };
        let ask = self.fresh_id();
        let shared = &mut self.talk_chats.shared;
        (shared.waiting, shared.asked, shared.error) = (Some(ask), Some((kind, more)), None);
        self.push_job(Job::Talk { job: talk::Job::Shared { account, room, ask, kind, before } });
        Ok(true)
    }

    /// [`talk::Event::SharedCame`]: taken for the ask waited for alone, while its room is open.
    pub(in super::super) fn talk_shared_came(
        &mut self,
        account: &str,
        room: &str,
        ask: u64,
        kind: Option<SharedKind>,
        result: Result<SharedAnswer, String>,
    ) {
        let t = &mut self.talk_chats;
        if t.shared.waiting != Some(ask) || t.open.as_deref() != Some(talk::row_id(account, room).as_str()) {
            return;
        }
        let shared = &mut t.shared;
        shared.waiting = None;
        let after = shared.asked.take().is_some_and(|(_, more)| more);
        match (result, kind) {
            (Err(why), _) => shared.error = Some(said(&why)),
            (Ok(answer), None) => {
                shared.begin(answer);
                shared.told = true;
            }
            (Ok(answer), Some(kind)) => shared.page(kind, after, answer),
        }
    }
}
