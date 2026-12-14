// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says in its notifications: never a panic, at most `MAX_NOTES` kept, a
//! token always plain (it goes into a path), the dates within the calendar, and the names on one
//! line within their cap.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{MAX_NOTES, NOTE_NAME, NoteKind, valid_token};
use quatrelle_net::nextcloud::notes_of;

fuzz_target!(|data: &[u8]| {
    if let Ok(notes) = notes_of(data) {
        assert!(notes.len() <= MAX_NOTES);
        for n in &notes {
            assert!(n.id > 0 && valid_token(&n.token), "{:?}", n.token);
            assert!((0..=253_402_300_799).contains(&n.at), "{}", n.at);
            if let NoteKind::Chat { message } = n.kind {
                assert!(message > 0);
            }
            let names = n.actor.iter().map(|a| a.name.as_str()).chain([n.room_name.as_str()]);
            for name in names {
                assert!(name.chars().count() <= NOTE_NAME, "{name:?}");
                assert!(!name.chars().any(|c| c.is_control() || c == '\n'), "{name:?}");
            }
        }
    }
});
