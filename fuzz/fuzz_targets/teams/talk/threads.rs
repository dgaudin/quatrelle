// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of threads: never a panic, within the model's bounds. A list of them:
//! each of a conversation whose token is one, numbered above 0, once, its title and its last line on
//! one line, its first and its last message its own; who follows one, or has seen it, isn't the
//! server's to say. And the marks of a page of messages: a thread is a number above 0, a title one
//! line, and no mark alone takes a message out of the conversation.
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{FOLLOWED_PAGE, valid_token};
use quatrelle_model::pim::teams::{ChatMessage, Fresh, THREAD_NAME, ThreadMark, is_invisible};
use quatrelle_net::nextcloud::{messages_of, threads_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(threads) = threads_of(data) {
        assert!(threads.len() <= FOLLOWED_PAGE);
        let mut seen = HashSet::new();
        for t in &threads {
            let s = &t.summary;
            assert!(valid_token(&t.token), "{:?}", t.token);
            number(&s.root);
            assert!(seen.insert((t.token.as_str(), s.root.as_str())), "{} twice", s.root);
            assert_eq!(s.clone().bounded().as_ref(), Some(s));
            assert!(s.title.as_deref().is_none_or(line) && (0..=253_402_300_799_000).contains(&s.last_at));
            assert!(s.fresh == Fresh::No && !s.own, "nobody here knows");
            let own = |m: &ChatMessage| m.chat == t.token && number(&m.id);
            assert!(t.first.as_ref().is_none_or(|m| own(m) && m.id == s.root));
            assert!(t.last.as_ref().is_none_or(|m| own(m) && m.id != s.root));
        }
    }
    let Ok(messages) = messages_of(data, "abc123") else { return };
    for m in &messages {
        assert!(m.in_thread(|_| false).is_none());
        if let Some(ThreadMark { root, title, .. }) = &m.thread {
            number(root);
            assert!(title.as_deref().is_none_or(line), "{title:?}");
        }
    }
});

/// A number as the server's messages have: it goes into an address.
fn number(id: &str) -> bool {
    assert!(id.parse::<i64>().is_ok_and(|n| n > 0 && n.to_string() == id), "{id:?}");
    true
}

/// A title: something on one line, no longer than one is.
fn line(t: &str) -> bool {
    (1..=THREAD_NAME).contains(&t.chars().count()) && !t.chars().any(|c| c.is_control() || is_invisible(c))
}
