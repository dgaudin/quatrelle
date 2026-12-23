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

use quatrelle_model::pim::talk::{NOT_YET, SharedAnswer, SharedKind, is_over};

use super::*;

/// What is shared can be asked for: said once it is.
const WRITTEN: bool = false;

/// What was shared of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkSharedList {
    pub kind: SharedKind,
    /// The newest first.
    pub messages: Vec<ChatMessage>,
    /// Where the next page goes on from; none when all of it is here.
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
}

impl TalkShared {
    fn messages(&self) -> impl Iterator<Item = &ChatMessage> {
        self.lists.iter().flat_map(|l| &l.messages)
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
    /// A message of the open conversation that is here: one its window shows, else one of what was
    /// shared in it.
    pub fn message_here(&self, id: &str) -> Option<&ChatMessage> {
        self.window.iter().chain(self.shared.messages()).find(|m| m.id == id)
    }

    /// The messages of the open conversation that are here, those of its window first; one that was
    /// shared can come twice.
    pub(in super::super) fn messages_here(&self) -> impl Iterator<Item = &ChatMessage> {
        self.window.iter().chain(self.shared.messages())
    }
}

impl Session {
    /// Whether some account's server lists what was shared: it then has its place in the menus.
    pub(in crate::session::pim::chats) fn talk_has_shared(&self) -> bool {
        WRITTEN && self.talk_some_can(|c| c.shared_items)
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
        (!WRITTEN).then_some(NOT_YET)
    }

    /// What was shared in the open conversation `chat` asked for: the newest of each kind, or, with
    /// `kind`, that one alone (`more`: the page after what is here). Whether it was asked: not again
    /// while the same is waited for.
    pub(crate) fn talk_ask_shared(&mut self, chat: &str, _kind: Option<SharedKind>, _more: bool) -> Result<bool, CmdError> {
        self.talk_still_open(chat)?;
        Err(CmdError::Disabled(self.talk_shared_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// [`talk::Event::SharedCame`]: taken for the ask waited for alone, while its room is open.
    pub(in super::super) fn talk_shared_came(
        &mut self,
        _account: &str,
        _room: &str,
        ask: u64,
        _kind: Option<SharedKind>,
        _result: Result<SharedAnswer, String>,
    ) {
        self.talk_chats.shared.waiting.take_if(|a| *a == ask);
    }
}
