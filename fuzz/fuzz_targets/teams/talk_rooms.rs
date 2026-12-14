// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of Talk's rooms, messages and invitations: never a panic, a
//! token always plain (it goes into a path), the counts within their caps, the dates within the
//! calendar, and a name on one line.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{MAX_ROOMS, valid_token};
use quatrelle_net::nextcloud::{changes_of, invitations_of, messages_of, reactors_of, rooms_of};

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
                assert!(m.reactions.len() <= 50 && m.quoted.as_ref().is_none_or(|q| q.line.chars().count() <= 200 && !q.line.contains('\n')));
            }
        }
    }
    for token in ["abc123", "../x"] {
        if let Ok(changes) = changes_of(data, token) {
            assert!(changes.len() <= 500 && (token != "../x" || changes.is_empty()));
            for m in &changes {
                assert_eq!(m.chat, token);
                assert!(m.id.parse::<i64>().is_ok_and(|id| id > 0), "{:?}", m.id);
                assert!(m.reactions.len() <= 50 && m.quoted.as_ref().is_none_or(|q| q.line.chars().count() <= 200 && !q.line.contains('\n')));
            }
        }
    }
    if let Ok(reactions) = reactors_of(data, "me") {
        assert!(reactions.len() <= 50 && reactions.iter().map(|r| r.people.len()).sum::<usize>() <= 100);
        for r in &reactions {
            assert!(r.count > 0 && r.people.len() <= 100 && r.people.len() <= r.count as usize);
            assert!(r.emoji.chars().count() <= 8, "{:?}", r.emoji);
        }
    }
    if let Ok(invitations) = invitations_of(data) {
        for i in &invitations {
            assert!(i.id > 0 && valid_token(&i.remote_token));
        }
    }
});
