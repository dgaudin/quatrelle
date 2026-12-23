// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, SharedKind};

use super::super::worker_tests::{ACCOUNT, harness, room};

/// Whatever is asked of what is shared gets its answer: the window never waits for nothing.
#[test]
fn what_is_shared_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    for (ask, room, kind, before) in [(1, "abc123", None, None), (2, "abc123", Some(SharedKind::File), Some(-1)), (3, "../x", None, None)] {
        h.job(Job::Shared { account: ACCOUNT.into(), room: room.into(), ask, kind, before });
        assert!(h.take().iter().any(|e| matches!(e, Event::SharedCame { ask: a, kind: k, .. } if (*a, *k) == (ask, kind))), "{ask}");
    }
}
