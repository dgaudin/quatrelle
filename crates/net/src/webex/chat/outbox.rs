// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written here and goes to Webex: kept until it went, or didn't, in the order it was written in
//! each space. Webex has nothing to tell a message sent twice: one whose answer was lost is looked for
//! before it is sent again. Not written yet: nothing goes, and what waits for an answer has one.

use quatrelle_model::pim::teams::{ChatMessage, OutKind, OutState};
use quatrelle_model::pim::webex::{Job, NewText};
use serde_json::Value;

use super::api::ApiError;
use super::worker::{Turn, Worker, unanswered};

/// What `outbox` keeps between turns.
#[derive(Default)]
pub(super) struct Outbox {}

/// A file that goes with a message, as it was when it was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutFile {
    pub(super) path: String,
    pub(super) name: String,
    pub(super) size: u64,
    /// When it was last changed, in milliseconds since 1970: changed since, it isn't sent.
    pub(super) modified: i64,
}

/// Something going out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OutRecord {
    /// Its place in the outbox.
    pub(super) seq: u64,
    /// The space it goes to; empty for the first message of a conversation not made yet.
    pub(super) chat: String,
    /// The engine's id for it.
    pub(super) local: String,
    pub(super) text: NewText,
    pub(super) reply_to: Option<String>,
    pub(super) file: Option<OutFile>,
    pub(super) what: OutKind,
    /// When it was written, in milliseconds since 1970.
    pub(super) made: i64,
    /// How many times it was sent.
    pub(super) tries: u32,
    pub(super) state: OutState,
}

/// The worker starts, or starts again: what waits is told, and what was going as it ended is looked for.
pub(super) fn begin(_w: &mut Worker) {}

/// A send, a change, a deletion, a new conversation; one sent again, or taken out.
pub(super) fn job(w: &mut Worker, job: Job) {
    if let Some(event) = unanswered(&job) {
        w.emit(event);
    }
}

/// The first of what waits, in a space where nothing goes.
pub(super) fn turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// `out` is Webex's message `m` now: out of the outbox, into the copy and on screen.
pub(super) fn sent(_w: &mut Worker, _out: &OutRecord, _m: ChatMessage) {}

/// The message numbered `seq`, which went up with its file ([`super::files::upload`]), came to this:
/// Webex's answer, or why there is none.
pub(super) fn uploaded(_w: &mut Worker, _seq: u64, _result: Result<Value, ApiError>) {}
