// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What came in the threads: a reply goes in the open thread, not in the conversation; it is new
//! until its thread is on screen (kept on this computer by the worker, [`talk::Job::ThreadSeen`]: the
//! server only knows how far the conversation is read); it is announced as its thread says, else as
//! its conversation does.
//!
//! Not written yet: a reply is a message of the conversation, as all the others.

use super::*;

impl TalkChats {
    /// What of `messages`, just come in the open conversation, its own window takes: not the replies
    /// of the threads known, which go in the open one or are only counted as new.
    pub(in super::super::super) fn sort_news(&mut self, _token: &str, messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
        messages
    }
}

impl Session {
    /// The open thread, on screen since the last frame, seen up to its last reply: told to the
    /// worker once for each last reply.
    pub(in super::super::super) fn talk_mark_thread_seen(&mut self) {}
}
