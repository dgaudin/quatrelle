// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex: its spaces, read and written in Quatrelle. Only the Webex worker asks Webex and keeps the
//! copy; the engine holds a bounded window of it (`Session::webex_chats`). The module is shown once its
//! messaging is switched on (File › Options › Webex) and allowed. Its list ([`list`]) is where the folders
//! are in Mail; the open space ([`chat`]) is drawn by the screen Teams' and Talk's conversations use
//! (`conversations/chat.rs`, through [`ChatView::of_webex`](super::conversations::ChatView::of_webex)). A
//! new conversation is written in its place, as Teams' and Talk's are (`conversations/new_chat/webex.rs`).
//!
//! What is hostile here: every name, title and line came from Webex, or from people of other
//! organisations: drawn on one line, cut to the pane, never able to push "External" off its row.

mod chat;
mod list;

pub(crate) use chat::chat;
#[cfg(test)]
pub(crate) use list::tell;
pub(crate) use list::{announce, go_to, list, new_conversation, sign_in_word, standing};
