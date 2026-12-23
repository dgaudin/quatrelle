// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is read of the spaces as time goes: the list, the open space, what moved while nobody looked,
//! the first copy. Not written yet: nothing is asked and nothing is told.

use quatrelle_model::pim::teams::{ChatMessage, ChatSetting};
use quatrelle_model::pim::webex::Mark;

use super::api::ApiError;
use super::worker::{Turn, Worker};

/// What `sync` keeps between turns.
#[derive(Default)]
pub(super) struct Syncing {}

/// The worker starts, or starts again: the rows and what is open are told from the copy.
pub(super) fn begin(_w: &mut Worker) {}

/// What is due is due now: the computer woke, or the person signed in again.
pub(super) fn ask_at_once(_w: &mut Worker) {}

/// Another space is open ([`Worker::open`], [`Worker::focused`]), or the window's focus changed: its
/// messages are told from the copy.
pub(super) fn opened(_w: &mut Worker) {}

/// The messages of `chat` before `before` are told from the copy, then asked for.
pub(super) fn older(_w: &mut Worker, _chat: &str, _before: i64) {}

/// How far `chat` is read.
pub(super) fn mark(_w: &mut Worker, _chat: &str, _mark: Mark) {}

/// A setting of `chat` kept on this computer.
pub(super) fn keep(_w: &mut Worker, _chat: &str, _setting: &ChatSetting) {}

/// The open space, its last page.
pub(super) fn open_turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// The list, then the spaces that moved.
pub(super) fn turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// The first copy of the spaces, a little at a time.
pub(super) fn first_turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// The newest messages of `chat`, `pages` pages of them at most, from Webex and into the copy: for the
/// outbox to look for what it sent. The oldest first.
pub(super) fn fresh_page(_w: &mut Worker, _chat: &str, _pages: usize) -> Result<Vec<ChatMessage>, ApiError> {
    Err(ApiError::Network)
}
