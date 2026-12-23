// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a notification about a conversation carries, what was done on it, and what the desktop
//! does with the notifications it is given.

use quatrelle_engine::ChatService;

/// A place in a conversation: what a notification is about, and where a click on it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSpot {
    pub service: ChatService,
    /// The conversation's row id; empty for a summary of several.
    pub chat: String,
    /// The message; empty when it isn't known.
    pub message: String,
    /// The thread that message answers in, by its first message's id.
    pub thread: Option<String>,
}

impl ChatSpot {
    /// Whether it names a message of the conversation. What Talk names one by is a number; anything
    /// else stands for a notification (a missed call's, say).
    pub(crate) fn names_message(&self) -> bool {
        match self.service {
            ChatService::Talk => self.message.parse::<i64>().is_ok_and(|m| m > 0),
            ChatService::Teams | ChatService::Webex => !self.message.is_empty(),
        }
    }
}

/// The words of the buttons on a conversation's notification, where the desktop has buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatButtons {
    pub reply: String,
    /// None when it is about no message: there is nothing to read up to.
    pub read: Option<String>,
}

/// What was done on a conversation's notification ([`crate::Services::notify_chat`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatNoteAction {
    /// Clicked: the window comes forward at the message.
    Open,
    /// Its "Reply" button: the same, with the keyboard in the box to write in.
    Reply,
    /// Its "Mark as read" button: the conversation is marked read, the window left as it is.
    Read,
}

/// Why the desktop shows nothing of what it is given, as it says itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticesHidden {
    /// Its own "do not disturb" is on.
    DoNotDisturb,
    /// Its settings turn Quatrelle's notifications off, or show no banner of them.
    TurnedOff,
}
