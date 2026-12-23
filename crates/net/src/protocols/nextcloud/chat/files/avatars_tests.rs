// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of conversations, on the fake server.

use quatrelle_model::pim::talk::{Event, Job};

use super::super::worker_tests::{ACCOUNT, harness, room};

/// An avatar asked for gets its answer, and one asked twice is fetched once.
#[test]
fn an_avatar_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let asked = |room: &str, version: &str| Job::Avatar { account: ACCOUNT.into(), room: room.into(), version: version.into() };
    h.job(asked("abc123", "v1"));
    h.job(asked("abc123", "v1"));
    h.hear_until(|e| matches!(e, Event::Avatar { room, version, .. } if room == "abc123" && version == "v1"));
    h.settle();
    assert!(!h.take().iter().any(|e| matches!(e, Event::Avatar { .. })));
    for (room, version) in [("../x", "v1"), ("abc123", ""), ("abc123", "a/b")] {
        h.job(asked(room, version));
        h.hear_until(|e| matches!(e, Event::Avatar { room: r, version: v, .. } if r == room && v == version));
    }
}
