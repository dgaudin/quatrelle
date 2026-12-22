// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a conversation begun with people the directory gave (`talk.people`,
//! `talk.startWith`): what is asked of the worker, and what is refused before anything is.

use super::*;

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nobody_is_looked_for_nor_written_to_for_junk() {
    let mut s = started("talk-start-junk");
    s.take_jobs();
    let ana = json!({"source": "user", "id": "ana"});
    let many: Vec<_> = (0..21).map(|i| json!({"source": "user", "id": i.to_string()})).collect();
    for (id, params) in [
        ("talk.people", json!({"account": "sample", "query": "x".repeat(65)})),
        ("talk.people", json!({"account": "sample", "query": "a\nb"})),
        ("talk.people", json!({"account": "nobody", "query": "ana"})),
        ("talk.startWith", json!({"account": "sample", "people": [], "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": many, "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": [{"source": "phones", "id": "1"}], "text": "Hello"})),
        ("talk.startWith", json!({"account": "sample", "people": [ana], "text": "Hello", "name": 7})),
        // Someone the directory never gave.
        ("talk.startWith", json!({"account": "sample", "people": [ana], "text": "Hello"})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

#[test]
fn a_conversation_can_be_begun_with_the_accounts_that_chat() {
    let mut s = sample_session("talk-writers");
    assert!(s.talk_writers().is_empty());
    nextcloud(&mut s, "sample", true);
    assert_eq!(s.talk_writers(), ["sample"]);
    assert!(s.talk_makes_groups("sample"), "until its server says not");
    let caps = NextcloudCaps { create_groups: false, ..caps(true) };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(!s.talk_makes_groups("sample"));
    done(s);
}
