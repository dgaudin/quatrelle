// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of Talk's rooms, messages and invitations: never a panic, a
//! token always plain (it goes into a path), the counts within their caps, the dates within the
//! calendar, and a name on one line.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{MAX_ROOMS, valid_token};
use quatrelle_net::nextcloud::{invitations_of, messages_of, rooms_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(rooms) = rooms_of(data) {
        assert!(rooms.len() <= MAX_ROOMS);
        for r in &rooms {
            assert!(valid_token(&r.token), "{:?}", r.token);
            assert!((0..=253_402_300_799).contains(&r.last_activity) && r.last_read >= 0);
            assert!(!r.name.chars().any(|c| c.is_control() || c == '\n'), "{:?}", r.name);
        }
    }
    for token in ["abc123", "../x"] {
        if let Ok(messages) = messages_of(data, token) {
            assert!(token != "../x" || messages.is_empty());
            for m in &messages {
                assert_eq!(m.chat, token);
                assert!(m.id.parse::<i64>().is_ok_and(|id| id > 0), "{:?}", m.id);
                assert!((0..=253_402_300_799_000).contains(&m.created), "{}", m.created);
            }
        }
    }
    if let Ok(invitations) = invitations_of(data) {
        for i in &invitations {
            assert!(i.id > 0 && valid_token(&i.remote_token));
        }
    }
});
