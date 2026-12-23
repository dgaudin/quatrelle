// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people: those the directory finds for a new conversation, and the names of those who wrote. Not
//! written yet: a search finds nobody, and says so.

use quatrelle_model::pim::webex::Event;

use super::worker::{Turn, Worker};

/// What `people` keeps between turns.
#[derive(Default)]
pub(super) struct People {}

/// Someone is looked for: answered by [`Event::People`] with the same `ask`.
pub(super) fn search(w: &mut Worker, ask: u64, _query: String) {
    w.emit(Event::People { ask, people: Vec::new(), failed: true });
}

/// The search the person waits for.
pub(super) fn turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}

/// The names that aren't known, many at once.
pub(super) fn names_turn(_w: &mut Worker) -> Turn {
    Turn::Idle(None)
}
