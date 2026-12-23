// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says in its notifications: never a panic, at most `MAX_NOTES` kept, a
//! token always plain (it goes into a path), the dates within the calendar, and the names on one
//! line within their cap; a reminder's message is a plain number or none. A message read for a
//! notification says a text of one line within its cap and at most 20 users mentioned. The people
//! suggested for an @ are at most 20, of a known source, and an id is never empty, never has a
//! quote or a control character.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{MAX_NOTES, MAX_SUGGESTIONS, NOTE_NAME, NOTE_TEXT, NoteKind, mention_id_ok, valid_token};
use quatrelle_model::pim::teams::is_invisible;
use quatrelle_net::nextcloud::{note_message_of, notes_of, suggestions_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(notes) = notes_of(data) {
        assert!(notes.len() <= MAX_NOTES);
        for n in &notes {
            assert!(n.id > 0 && valid_token(&n.token), "{:?}", n.token);
            assert!((0..=253_402_300_799).contains(&n.at), "{}", n.at);
            match n.kind {
                NoteKind::Chat { message, thread } => assert!(message > 0 && thread.is_none_or(|t| t > 0)),
                // A reminder names its message, or none (0) when the room is kept private.
                NoteKind::Reminder { message } => assert!(message >= 0),
                NoteKind::Call | NoteKind::Room => {}
            }
            let names = n.actor.iter().flat_map(|a| [Some(a.name.as_str()), a.federated.as_deref()]).flatten().chain([n.room_name.as_str()]);
            for name in names {
                assert!(name.chars().count() <= NOTE_NAME, "{name:?}");
                assert!(!name.chars().any(|c| c.is_control() || is_invisible(c) || c == '\n'), "{name:?}");
            }
        }
    }
    for (token, id) in [("abc123", 7), ("abc123", 1), ("x", i64::MAX)] {
        if let Some(m) = note_message_of(data, token, id) {
            assert!(m.text.chars().count() <= NOTE_TEXT, "{:?}", m.text);
            assert!(!m.text.chars().any(|c| c.is_control() || is_invisible(c) || c == '\n'), "{:?}", m.text);
            assert!(m.mentioned.len() <= 20, "{}", m.mentioned.len());
            assert!(m.thread.is_none_or(|t| t > 0 && t != id), "{:?}", m.thread);
        }
    }
    if let Ok(list) = suggestions_of(data) {
        assert!(list.len() <= MAX_SUGGESTIONS, "{}", list.len());
        for p in &list {
            assert!(mention_id_ok(&p.id) && !p.id.contains('"'), "{:?}", p.id);
            assert!(["users", "guests", "calls", "federated_users"].contains(&p.source.as_str()), "{:?}", p.source);
            assert!(p.name.chars().count() <= NOTE_NAME && !p.name.chars().any(|c| c.is_control()), "{:?}", p.name);
        }
    }
});
