// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the people of a conversation (`talk.members`, `talk.addPeople`,
//! `talk.removePerson`, `talk.setModerator`): what is asked of the worker, and what is refused
//! before anything is.

use super::*;

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nobody_is_added_nor_taken_out_for_junk() {
    let mut s = started("talk-members-junk");
    s.take_jobs();
    let chat = row_id("sample", "r1");
    for (id, params) in [
        ("talk.members", json!({"chat": "nope@sample"})),
        ("talk.addPeople", json!({"chat": chat, "people": "ana"})),
        ("talk.addPeople", json!({"chat": chat, "people": [{"source": "user", "id": ""}]})),
        ("talk.addPeople", json!({"chat": chat, "people": [{"source": "guest", "id": "g"}]})),
        ("talk.removePerson", json!({"chat": chat, "person": -1})),
        ("talk.removePerson", json!({"chat": chat, "person": 4})),
        ("talk.setModerator", json!({"chat": chat, "person": 4})),
        ("talk.setModerator", json!({"chat": chat, "person": "4", "on": true})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}
