// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, NewParcel};

use super::super::worker_tests::{ACCOUNT, harness, room};

/// Whatever is asked of files gets its answer: the window never waits for nothing.
#[test]
fn files_shared_are_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let parcel =
        |files: &[&str]| NewParcel { files: files.iter().map(|f| f.to_string()).collect(), caption: "The plan".into(), ..NewParcel::default() };
    for (ask, room, files) in [(1, "abc123", ["/nowhere/a.pdf", "/nowhere/b.pdf"].as_slice()), (2, "nope1234", &["/nowhere/a.pdf"]), (3, "../x", &[])]
    {
        h.job(Job::Parcel { account: ACCOUNT.into(), room: room.into(), ask, parcel: parcel(files) });
        let done = h.hear_until(|e| matches!(e, Event::ParcelDone { ask: a, .. } if *a == ask));
        let Event::ParcelDone { left, caption_left, .. } = done else { panic!("{done:?}") };
        assert_eq!(left.iter().map(|l| l.file).collect::<Vec<_>>(), (0..u32::try_from(files.len()).unwrap()).collect::<Vec<_>>());
        assert!(caption_left && left.iter().all(|l| !l.why.is_empty()));
    }
    assert!(h.routes_matching("/shares").is_empty());
}
