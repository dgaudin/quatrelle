// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written in a space: a message sent, one of the user's own edited or deleted, what wasn't sent
//! sent again or let go. Not written yet: nothing goes. What may be edited or deleted is.

use quatrelle_mime::{Typed, teams_typed};
use quatrelle_model::pim::teams::{MessageKind, OutKind, Part, Sender};

use super::super::common::chat_change_in;
use super::*;

/// What `writing.rs` keeps.
#[derive(Default)]
pub(super) struct Writing {}

/// A message to send.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewSend {
    /// The space it goes to.
    pub chat: String,
    pub typed: Typed,
    /// The message it answers, one of the open space's.
    pub reply_to: Option<String>,
    /// The files that go with it: each in a message of its own, the words with the last.
    pub parts: Vec<Part>,
}

impl Session {
    /// `new` handed to the worker: the local id of each message it makes, in order.
    pub(crate) fn webex_send(&mut self, _new: NewSend) -> Result<Vec<String>, CmdError> {
        Err(not_yet())
    }

    /// The words of the user's own `message` of the open space `chat` are now `typed`: the edit's local
    /// id.
    pub(crate) fn webex_edit_message(&mut self, _chat: &str, _message: &str, _typed: &Typed) -> Result<String, CmdError> {
        Err(not_yet())
    }

    /// The user's own `message` of the open space `chat` deleted: the deletion's local id.
    pub(crate) fn webex_delete_message(&mut self, _chat: &str, _message: &str) -> Result<String, CmdError> {
        Err(not_yet())
    }

    /// What wasn't sent, sent again.
    pub(crate) fn webex_retry(&mut self, _local: &str) -> Result<(), CmdError> {
        Err(not_yet())
    }

    /// What wasn't sent, let go.
    pub(crate) fn webex_discard(&mut self, _local: &str) -> Result<(), CmdError> {
        Err(not_yet())
    }

    /// Whether `m`, a message of the open space, is the user's own, and not being deleted.
    fn webex_own(&self, m: &ChatMessage) -> bool {
        let me = self.prefs.webex_chat.me.id.as_str();
        let deleting = chat_change_in(&self.webex_chats.outgoing, &m.id).is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
        let mine = !me.is_empty() && matches!(&m.sender, Sender::User { id, .. } if id == me);
        mine && m.kind == MessageKind::Message && m.deleted.is_none() && !deleting
    }

    /// Whether `m`, a message of the open space, can be edited now: the user's own, without a file, in a
    /// space they can write in, and whose words the box can hold whole.
    pub fn webex_editable(&self, m: &ChatMessage) -> bool {
        let there = self.webex_own(m) && !m.unshowable && m.attachments.is_empty() && self.webex_chats.may_write == MayWrite::Yes;
        there && self.webex_typed(&m.id).is_some()
    }

    /// Whether `m`, a message of the open space, can be deleted now: the user's own.
    pub fn webex_deletable(&self, m: &ChatMessage) -> bool {
        self.webex_own(m)
    }

    /// What the box loads to edit `message`, of the open space: the words of its edit going out when
    /// there is one, else its own; none when it can't hold them whole.
    pub fn webex_typed(&self, message: &str) -> Option<Typed> {
        let c = &self.webex_chats;
        let edit = c.outgoing.iter().rev().find(|o| matches!(&o.what, OutKind::Edit { message: m, .. } if m == message));
        match edit {
            Some(o) => teams_typed(&o.body, &o.mentions),
            None => c.message(message).and_then(|m| teams_typed(&m.body, &m.mentions)),
        }
    }
}
