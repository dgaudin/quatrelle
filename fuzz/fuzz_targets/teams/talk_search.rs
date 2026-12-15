// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says in the answer to a search of messages: never a panic, at most
//! `MAX_HITS` hits, each with a token that is plain (it goes into a path) and an id above 0, a
//! date within the calendar, a title and a line of one line within their cap, and a cursor, when
//! there is one, a short word of plain characters.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{CURSOR_MAX, HIT_TEXT, MAX_HITS, valid_token};
use quatrelle_model::pim::teams::{Sender, is_invisible};
use quatrelle_net::nextcloud::hits_of;

fuzz_target!(|data: &[u8]| {
    let Ok(found) = hits_of(data) else { return };
    assert!(found.hits.len() <= MAX_HITS);
    for h in &found.hits {
        assert!(valid_token(&h.token), "{:?}", h.token);
        assert!(h.message > 0, "{}", h.message);
        assert!((0..=253_402_300_799).contains(&h.at), "{}", h.at);
        for text in [&h.title, &h.line] {
            assert!(text.chars().count() <= HIT_TEXT, "{text:?}");
            assert!(!text.chars().any(|c| c.is_control() || is_invisible(c) || c == '\n'), "{text:?}");
        }
        // An author is a user, a guest or one of another server, and never has a name here.
        match &h.actor {
            None => {}
            Some(Sender::User { id, name, .. } | Sender::Guest { id, name } | Sender::Federated { id, name, .. }) => {
                assert!(!id.is_empty() && name.is_empty(), "{id:?} {name:?}");
                assert!(!id.chars().any(char::is_control), "{id:?}");
            }
            Some(other) => panic!("{other:?}"),
        }
    }
    if let Some(cursor) = &found.cursor {
        assert!((1..=CURSOR_MAX).contains(&cursor.len()), "{cursor:?}");
        assert!(cursor.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-')), "{cursor:?}");
    }
});
