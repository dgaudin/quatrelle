// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Voice messages: a sound recorded here put on the user's server and shared in the room as one
//! ([`Job::Voice`]), and the bytes of a sound shared in a room fetched to be listened to
//! ([`Job::Listen`]).
//!
//! [`Job::Voice`]: quatrelle_model::pim::talk::Job::Voice
//! [`Job::Listen`]: quatrelle_model::pim::talk::Job::Listen

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::pim::talk::NOT_YET;

use super::*;

/// The sounds being fetched.
#[derive(Default)]
pub(in super::super) struct Listening {
    /// One is: another waits for it to end.
    going: Arc<AtomicBool>,
}

impl Worker {
    /// The local sound `file` sent to `room` (a token or a row's id) as a voice message.
    pub(in super::super) fn voice_job(&mut self, _room: &str, ask: u64, _file: String, _reply_to: Option<i64>) {
        self.emit(Event::VoiceSent { account: self.account.clone(), ask, error: Some(NOT_YET.into()) });
    }

    /// The bytes of the sound at `path`, shared in `room`.
    pub(in super::super) fn listen_job(&mut self, _room: &str, ask: u64, _path: String, _size: Option<u64>) {
        let why = if self.listening.going.load(Ordering::SeqCst) { "Another sound is being fetched" } else { NOT_YET };
        self.emit(Event::Heard { account: self.account.clone(), ask, result: Err(why.into()) });
    }
}
