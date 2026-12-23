// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A quote opens the conversation at the message it quotes: the worker is asked for the messages
//! around it (its copy's, or the server's context of the message), and the window is replaced by
//! them. They come to be shown and are not kept, so the window stops at them: what comes after is
//! not added to it until the user goes back to the newest (`newer_left_out`).
//!
//! A reply that a thread keeps apart isn't in the conversation: its thread is opened, at it.
//!
//! What is hostile here: the params (a message's id: digits, as the server writes them), and the
//! answer, which is taken only for the message asked for, in the room still open, once. What it
//! protects: the window is never replaced by what nobody asked for, and a message the server
//! doesn't have leaves the conversation as it was, with a note, not an error.

use quatrelle_model::pim::teams::MAX_ID;

use super::*;

/// What the open room says when the quoted message is not in what was read.
const OLDER: &str = "This message is older than the page loaded";
/// The most messages of the answer the window takes.
const AROUND_MAX: usize = 100;

/// A message's id as the server writes it: digits, above 0.
pub(super) fn message_number(message: &str) -> Result<i64, CmdError> {
    message
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == message && message.len() <= MAX_ID)
        .ok_or_else(|| CmdError::Params("`message` is a message's id".into()))
}

impl Session {
    /// The messages around the open room `chat`'s message `message` asked of the worker; whether
    /// they were (a message of another room, or one that isn't a number, is refused).
    pub(crate) fn talk_open_at(&mut self, chat: &str, message: &str) -> Result<bool, CmdError> {
        if self.talk_chats.open.as_deref() != Some(chat) {
            return Err(CmdError::Disabled("that isn't the open conversation".into()));
        }
        let number = message_number(message)?;
        // The open thread alone shows it.
        if let Some(thread) = self.talk_chats.thread.as_ref().map(|t| t.root).filter(|_| self.talk_chats.in_thread_alone(message)) {
            return self.talk_open_thread(chat, thread, Some(number)).map(|()| true);
        }
        let (account, room) = self.talk_open_room()?;
        self.talk_chats.around_ask = Some(number);
        self.talk_chats.note = None;
        self.talk_chats.threads.quietly = false;
        self.push_job(Job::Talk { job: talk::Job::OpenAt { account, room, message: number } });
        Ok(true)
    }

    /// The answer to [`Self::talk_open_at`]: the window is replaced by the messages around the
    /// one asked for, or, when they aren't there, the room says so and stays as it is. Asked for again
    /// by the engine ([`Self::talk_say_again`]), the window alone changes: what the room says is of
    /// something else, and the thread open is the user's.
    pub(super) fn talk_around(&mut self, account: &str, token: &str, messages: Vec<ChatMessage>, at: &str, found: bool) {
        let now = self.talk_chats.server_now(account, self.clock.now);
        let t = &mut self.talk_chats;
        let row = talk::row_id(account, token);
        let asked = t.around_ask.map(|n| n.to_string());
        if t.open.as_deref() != Some(row.as_str()) || asked.as_deref() != Some(at) {
            return;
        }
        t.around_ask = None;
        let quietly = std::mem::take(&mut t.threads.quietly);
        let mut messages: Vec<ChatMessage> = messages.into_iter().filter(|m| m.chat == token && !m.expired(now)).take(AROUND_MAX).collect();
        if let Some(thread) = messages.iter().find(|m| found && m.id == at).and_then(|m| t.thread_answered(&row, m)) {
            if !quietly && self.talk_open_thread(&row, thread, asked.and_then(|n| n.parse().ok())).is_err() {
                self.talk_chats.note = Some(OLDER.into());
            }
            return;
        }
        messages.retain(|m| t.thread_answered(&row, m).is_none());
        if !found || !messages.iter().any(|m| m.id == at) {
            if !quietly {
                t.note = Some(OLDER.into());
            }
            return;
        }
        t.window.clear();
        // It stopped at an old message already: that no longer says what is taken.
        t.newer_left_out = false;
        if !quietly {
            t.note = None;
        }
        // Past the window's end the newest go, as when the user went back through the history.
        t.scrolled_back = true;
        t.asked_before = None;
        t.take_messages(token, messages, false);
        t.newer_left_out = true;
        t.more_before = true;
        t.focus = Some(at.to_string());
        // The conversation is seen again when the thread had its place.
        if !quietly && t.thread.as_ref().is_some_and(|x| x.alone) {
            self.talk_put_thread_away();
        }
    }
}
