// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says was shared in a conversation, by kind: never a panic, within the
//! model's bounds. The first look has each kind once and few messages of each; a page has no more
//! than what is read. Each message is one of the conversation asked for, with a number above 0,
//! each once, the newest first; a token that isn't one has none.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{SHARED_FIRST, SHARED_READ, SharedKind};
use quatrelle_model::pim::teams::ChatMessage;
use quatrelle_net::nextcloud::{overview_of, shared_of};

fuzz_target!(|data: &[u8]| {
    for token in ["abc123", "../x"] {
        if let Ok(first) = overview_of(data, token) {
            assert!(first.next.is_none() && first.kinds.len() <= SharedKind::ALL.len());
            for (i, (kind, messages)) in first.kinds.iter().enumerate() {
                assert!(first.kinds.iter().take(i).all(|(k, _)| k != kind), "{kind:?} twice");
                assert!(messages.len() <= SHARED_FIRST);
                bounded(messages, token);
            }
        }
        if let Ok(messages) = shared_of(data, token) {
            assert!(messages.len() <= SHARED_READ);
            bounded(&messages, token);
        }
    }
});

fn bounded(messages: &[ChatMessage], token: &str) {
    assert!(token != "../x" || messages.is_empty());
    assert!(messages.iter().all(|m| m.chat == token));
    let number = |m: &ChatMessage| m.id.parse::<i64>().unwrap_or(0);
    assert!(messages.iter().all(|m| number(m) > 0));
    assert!(messages.windows(2).all(|w| number(&w[0]) > number(&w[1])), "the newest first, each once");
}
