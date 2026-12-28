// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation drawn keeps from one frame to the next: [`Reading`]. The messages and the
//! box read and write [`ConversationsUi::reading`](super::ConversationsUi::reading) alone, so what
//! is drawn beside the conversation keeps one of its own, put in that place while it is drawn and
//! taken back after. What is the window's (the drafts of every box, the picture shown big, the
//! computer's sound, a question asked of a conversation) stays in
//! [`ConversationsUi`](super::ConversationsUi), one for all.

use std::collections::HashSet;

use quatrelle_engine::model::pim::teams::Picture;

use super::chat;
use super::menus::PrivateDraft;
use crate::rich_edit::Picker;

/// What the conversation being drawn keeps between frames: where it is scrolled to, what it asked
/// for, and what the user is doing with its messages.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// Where it is drawn, when that isn't the conversation's own place: a word no other has in the
    /// frame. It names all egui keeps of it (its scroll, its box, its menus) and its draft
    /// ([`Reading::key`]): of two drawn in a frame, of one chat even, neither takes the other's.
    pub place: String,
    /// The chat the following are for: its messages whose pictures were asked for (each once),
    /// and the page before last asked for (by its first message's time).
    pub hosted_for: Option<String>,
    /// It was drawn since it was opened: before, nobody knows whether its end is on screen.
    pub drawn: bool,
    pub hosted_asked: HashSet<String>,
    pub older_asked: Option<i64>,
    /// The chat's scroll at the last frame.
    pub chat_view: Option<Scrolled>,
    /// The chat whose last message was under the view at the last frame. The engine leaves it unread, and
    /// announces what comes in it. One just opened, or whose messages can't be had, isn't.
    pub scrolled_up: Option<String>,
    /// Where the chat is to be scrolled to (older messages came in above).
    pub chat_scroll_to: Option<f32>,
    /// The opening at a message (a search's hit, numbered by the engine) the chat was scrolled to,
    /// and when (the window's clock, in seconds): each opening scrolled to once, then its message
    /// tinted a moment.
    pub went_to: Option<(u64, f64)>,
    /// The open chat's messages' heights, so only those in view are laid out (`chat/heights.rs`).
    pub(crate) heights: chat::Heights,
    /// The open chat's message to edit in the box (its id), asked for from the message itself:
    /// loaded at the next frame when it can be edited here.
    pub edit_asked: Option<String>,
    /// The message whose bar is shown (its id) and where the bar was at the last frame: the bar
    /// stays while the pointer goes from the message onto it.
    pub hovered: Option<(String, egui::Rect)>,
    /// The message whose ⋯ menu is open (its id) and the menu's id: the bar stays while it is.
    pub(crate) more_open: Option<(String, egui::Id)>,
    /// The user's own message asked to be deleted (its id): the question is asked over the window.
    pub deleting: Option<String>,
    /// The message the user answers (Talk): its chat and its id; the quote over the box, sent as
    /// `replyTo` and forgotten.
    pub replying: Option<(String, String)>,
    /// The message of the window a quote was clicked for, scrolled to (Talk), and the going-to it
    /// numbers: the target last told and how many were (`chat/quote.rs`).
    pub quote_target: Option<String>,
    pub opening: u64,
    pub opening_for: Option<String>,
    /// The message another emoji is chosen for (Talk's "More reactions"), and the picker's state.
    pub(crate) reacting: Option<(String, Picker)>,
    /// The message whose "who reacted" was last asked for (Talk): asked once each.
    pub reactors_asked: Option<String>,
    /// A private reply being written in the open room's box, and the user dropped it: the engine
    /// is told at the next frame.
    pub private_draft: Option<PrivateDraft>,
    pub private_cancel: bool,
}

/// Where a chat was scrolled to at a frame, told by the message in the middle of the view: what comes in
/// or goes above that one doesn't move it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scrolled {
    pub chat: String,
    /// That message, how many of the window's were before it, and where it ended in the chat.
    pub message: String,
    pub place: usize,
    pub ends: f32,
    /// How far the chat was scrolled.
    pub offset: f32,
}

impl Reading {
    /// The key of `chat`'s draft here, which its box is named by too: the chat's id, in the
    /// conversation's own place.
    pub(crate) fn key(&self, chat: &str) -> String {
        if self.place.is_empty() { chat.to_string() } else { format!("{chat}\u{1}{}", self.place) }
    }

    /// `chat` is what is read here now. Another than the last: what was asked for that one, or
    /// being done with its messages (its quote, its going-to, its emoji picker), doesn't hold, and
    /// it's true.
    pub(super) fn turn_to(&mut self, chat: &str) -> bool {
        self.drawn = true;
        if self.hosted_for.as_deref() == Some(chat) {
            return false;
        }
        self.hosted_for = Some(chat.to_string());
        self.hosted_asked.clear();
        self.older_asked = None;
        self.chat_view = None;
        self.scrolled_up = None;
        self.chat_scroll_to = None;
        self.went_to = None;
        self.heights = chat::Heights::default();
        self.hovered = None;
        self.deleting = None;
        self.replying = None;
        self.quote_target = None;
        self.opening_for = None;
        self.reacting = None;
        self.reactors_asked = None;
        true
    }

    /// Pictures let go for room: their messages ask for them again once on screen, all of them
    /// when some let go were too many to remember (`lost`).
    pub(super) fn let_go(&mut self, pictures: &[Picture], lost: bool) {
        if lost {
            self.hosted_asked.clear();
        }
        for picture in pictures {
            if let Picture::Hosted { message, .. } = picture {
                self.hosted_asked.remove(message);
            }
        }
    }
}
