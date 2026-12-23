// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the rooms, for a server that has them and a window that shows them
//! ([`Job::Start`]'s `threads`: nothing of what follows is done, nor asked, without it): those of a
//! room, told before its messages and kept in the copy (`store/threads.rs`); the one open, its
//! messages shown and never kept (they would leave a hole between the copy's pages); those the user
//! follows, in every room.
//!
//! What is hostile here: the lists and the messages are the server's, read within the bounds of the
//! model. A message leaves the conversation's list only for a thread that is known, and one that is
//! gone (404) is that thread's trouble: its room stays, and its copy.
//!
//! Not written yet: a room's threads are neither read nor told, and none can be shown.
//!
//! [`Job::Start`]: quatrelle_model::pim::talk::Job::Start

use std::time::Duration;

use quatrelle_model::pim::talk::{Event, NOT_YET};
use quatrelle_model::pim::teams::ChatMessage;

use super::super::Page;
use super::super::store::id_of;
use super::super::worker::{Worker, token_of};

/// What the worker holds of the threads, in memory only.
#[derive(Default)]
pub(in super::super) struct Threads {
    /// They are kept apart from the rooms' messages.
    pub(in super::super) apart: bool,
    /// The soonest something of them is read again by the worker itself.
    next: Option<Duration>,
}

impl Worker {
    /// The threads are kept apart from now on (`on`), or no longer: [`Job::Start`] says it each time.
    ///
    /// [`Job::Start`]: quatrelle_model::pim::talk::Job::Start
    pub(in super::super) fn threads_apart(&mut self, on: bool) {
        self.threads.apart = on;
    }

    /// Room `token` was just opened: its threads are told, before its messages, as the copy has them,
    /// then read at the turn that follows when they weren't lately.
    pub(in super::super) fn threads_opened(&mut self, _token: &str) {}

    /// What `messages` of room `token` the conversation's list shows: not the replies of the threads
    /// known.
    pub(in super::super) fn listed_of_room(&self, _token: &str, messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
        messages
    }

    /// The page of room `token` without the system messages that only say a thread was begun or
    /// renamed: its threads are then read again ([`Worker::threads_moved`]). As it came when threads
    /// aren't kept apart: those messages are lines like any other.
    pub(in super::super) fn without_thread_lines(&mut self, token: &str, page: &mut Page) {
        if !self.threads.apart || page.threads_moved.is_empty() {
            return;
        }
        page.messages.retain(|m| !page.threads_moved.contains(&id_of(m)));
        self.threads_moved(token);
    }

    /// Something said that a thread of room `token` was begun or renamed: they are read again, once
    /// every [`THREADS_BETWEEN`](quatrelle_model::pim::talk::THREADS_BETWEEN) seconds at most.
    fn threads_moved(&mut self, _token: &str) {}

    /// The threads of `room` (a token or a row's id), read again now.
    pub(in super::super) fn threads_job(&mut self, _room: &str) {}

    /// The thread `thread` of `room` shown (none: closed), at its message `at` when it is given.
    pub(in super::super) fn open_thread_job(&mut self, room: &str, thread: Option<i64>, _at: Option<i64>) {
        if let Some(thread) = thread {
            self.no_thread_yet(room, thread);
        }
    }

    /// The replies of `thread` before the message `before`.
    pub(in super::super) fn thread_older_job(&mut self, room: &str, thread: i64, _before: i64) {
        self.no_thread_yet(room, thread);
    }

    /// `thread` of `room` seen up to the message `last`: kept in the copy, then the threads told.
    pub(in super::super) fn thread_seen_job(&mut self, _room: &str, _thread: i64, _last: i64) {}

    /// The threads the user follows, read now.
    pub(in super::super) fn followed_job(&mut self) {
        self.emit(Event::Followed { account: self.account.clone(), threads: Vec::new(), more: false, error: Some(NOT_YET.into()) });
    }

    fn no_thread_yet(&self, room: &str, thread: i64) {
        let room = token_of(room).unwrap_or_else(|| room.to_string());
        self.emit(Event::Thread { account: self.account.clone(), room, thread, page: Err(NOT_YET.into()) });
    }

    /// What is to be read of the threads by now, read.
    pub(in super::super) fn threads_turn(&mut self) {}

    /// When that is next due, if it is.
    pub(in super::super) fn threads_due(&self) -> Option<Duration> {
        self.threads.next.filter(|_| self.threads.apart)
    }

    /// Room `token` is gone, or its history cleared: its threads went with it.
    pub(in super::super) fn threads_left(&mut self, _token: &str) {}
}
