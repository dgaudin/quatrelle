// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: polls in the open Talk conversation (`talk.poll`, `talk.createPoll`, `talk.vote`,
//! `talk.closePoll`): what is asked of the worker, and what is refused before anything is.

use super::*;

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nothing_is_asked_of_the_worker_for_junk() {
    let mut s = started("talk-polls-junk");
    s.run("talk.open", &json!({"chat": chat()})).unwrap();
    s.take_jobs();
    let many: Vec<String> = (0..21).map(|i| i.to_string()).collect();
    for (id, params) in [
        ("talk.poll", json!({"chat": chat(), "poll": "../7"})),
        ("talk.poll", json!({"chat": "r2@sample", "poll": "7"})),
        ("talk.createPoll", json!({"chat": chat(), "question": "Which day?", "options": ["Monday"]})),
        ("talk.createPoll", json!({"chat": chat(), "question": " ", "options": ["Monday", "Tuesday"]})),
        ("talk.createPoll", json!({"chat": chat(), "question": "Which day?", "options": many})),
        ("talk.vote", json!({"chat": chat(), "poll": "7", "options": [-1]})),
        ("talk.vote", json!({"chat": chat(), "poll": "7", "options": "0"})),
        ("talk.closePoll", json!({"chat": chat()})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}
