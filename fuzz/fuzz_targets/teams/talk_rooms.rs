// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of Talk's rooms, messages and invitations: never a panic, a
//! token always plain (it goes into a path), the counts within their caps, the dates within the
//! calendar, and a name on one line. A status is read as bounded text, never on a guest and never
//! on a room that isn't of two; the user's own status and the ready-made messages the same, the
//! latter at most fifty with plain ids.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{MAX_PEOPLE, MAX_PREDEFINED, MAX_ROOMS, Predefined, STATUS_ICON, STATUS_TEXT, TalkStatus, valid_token};
use quatrelle_model::pim::teams::{ChatKind, Sender};
use quatrelle_net::nextcloud::{changes_of, invitations_of, messages_of, own_of, people_of, predefined_of, reactors_of, rooms_of};

/// A status within its bounds: a message and an icon cut, a time inside the calendar.
fn bounded(s: &TalkStatus) -> bool {
    s.message.chars().count() <= STATUS_TEXT
        && s.icon.chars().count() <= STATUS_ICON
        && !s.message.chars().chain(s.icon.chars()).any(char::is_control)
        && (0..=253_402_300_799).contains(&s.clear_at)
}

fuzz_target!(|data: &[u8]| {
    if let Ok(rooms) = rooms_of(data) {
        assert!(rooms.len() <= MAX_ROOMS);
        for r in &rooms {
            assert!(valid_token(&r.token), "{:?}", r.token);
            assert!((0..=253_402_300_799).contains(&r.last_activity) && r.last_read >= 0);
            assert!(!r.name.chars().any(|c| c.is_control() || c == '\n'), "{:?}", r.name);
            // Only a room of two says a status, and what it says is bounded.
            assert!(r.status.is_none() || r.kind == ChatKind::OneOnOne);
            assert!(r.status.as_ref().is_none_or(bounded));
        }
    }
    if let Ok(people) = people_of(data) {
        assert!(people.len() <= MAX_PEOPLE);
        for p in &people {
            // A guest, a federated user or an app has no status.
            assert!(p.status.is_none() || matches!(p.who, Sender::User { .. }));
            assert!(p.status.as_ref().is_none_or(bounded));
            if let Sender::User { id, name, .. } | Sender::Guest { id, name } | Sender::Federated { id, name, .. } | Sender::App { id, name } = &p.who {
                assert!(!id.is_empty() && !name.chars().any(|c| c.is_control() || c == '\n'), "{name:?}");
            }
        }
    }
    if let Ok(Some(own)) = own_of(data) {
        assert!(bounded(&own.status));
    }
    if let Ok(list) = predefined_of(data) {
        assert!(list.len() <= MAX_PREDEFINED);
        for p in &list {
            assert!(Predefined::valid_id(&p.id), "{:?}", p.id);
            assert!(!p.message.is_empty() && !p.message.chars().chain(p.icon.chars()).any(char::is_control));
            assert!(p.message.chars().count() <= STATUS_TEXT && p.icon.chars().count() <= STATUS_ICON);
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
