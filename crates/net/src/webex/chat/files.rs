// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files shared: their names, one fetched when the person asks, one sent with its message; each of
//! the two on a thread of its own, one at a time. Not written yet: nothing is fetched nor sent, and what
//! waits for an answer has one.

use quatrelle_model::pim::webex::Job;

use super::outbox::OutRecord;
use super::worker::{Turn, Worker, unanswered};

/// What `files` keeps between turns.
#[derive(Default)]
pub(super) struct Files {}

/// A file asked for ([`Job::File`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) chat: String,
    pub(super) message: String,
    pub(super) attachment: String,
    pub(super) to: Option<String>,
    pub(super) unscanned: bool,
}

/// What a file's thread says ([`super::worker::Msg::File`]).
#[derive(Debug)]
pub(crate) enum FileNews {}

/// A file is to be fetched: answered by [`quatrelle_model::pim::webex::Event::File`].
pub(super) fn fetch(w: &mut Worker, wanted: Wanted) {
    let Wanted { chat, message, attachment, to, unscanned } = wanted;
    if let Some(event) = unanswered(&Job::File { chat, message, attachment, to, unscanned }) {
        w.emit(event);
    }
}

pub(super) fn heard(_w: &mut Worker, news: FileNews) {
    match news {}
}

/// The names, types and sizes of the files on screen, one at a time.
pub(super) fn turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// `out` goes up with its file, on a thread of its own; `false`: another one is going, or files can't
/// be sent yet. Answered by [`super::outbox::uploaded`].
pub(super) fn upload(_w: &mut Worker, _out: &OutRecord) -> bool {
    false
}
