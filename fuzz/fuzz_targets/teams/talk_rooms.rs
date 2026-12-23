// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of Talk's rooms, messages and invitations: never a panic, a
//! token always plain (it goes into a path), the counts within their caps, the dates within the
//! calendar, and a name on one line. A status is read as bounded text, never on a guest and never
//! on a room that isn't of two; the user's own status and the ready-made messages the same, the
//! latter at most fifty with plain ids and a clear time within 400 days; a message, an icon and a
//! name never hold a control or an invisible character, and a participant's id stays within its cap.
//! A room's description keeps no control but a new line and is cut; its peer is on one line, only on a room of two.
//! A shared file has a preview only with a plain number, an image's type and a shape within its
//! bounds (both sides or none); what an image's first bytes say it is is read without a panic.
//! What a room says of its settings is within its choices and the calendar, and its avatar's version
//! a short plain word; its settings are decided without a panic, none of another server's changed.
//! An open conversation is a group's, its name on one line and its description cut.
//! The pinned are at most fifty, each once, the newest first, of plain ids, on one line and cut.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::{
    CLEAR_MAX_SECS, ClearAfter, MAX_PEOPLE, MAX_PREDEFINED, MAX_ROOMS, Predefined, STATUS_ICON, STATUS_TEXT, TalkStatus, valid_token,
};
use quatrelle_model::pim::talk::{LISTED_MAX, LISTED_TEXT, MAX_NAME, MAX_SIDE, avatar_version_ok, file_number_ok, rules_of};
use quatrelle_model::pim::teams::{Attachment, ChatKind, MAX_DESCRIPTION, MAX_PINNED, Sender, SharedPreview, is_invisible};
use quatrelle_net::nextcloud::{
    changes_of, invitations_of, listed_of, messages_of, own_of, people_of, pinned_of, predefined_of, preview_kind, reactors_of, rooms_of,
};

/// The longest id of a participant or a sender kept.
const MAX_ID: usize = 2_048;

/// A text without a control or an invisible character.
fn plain(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || is_invisible(c))
}

/// A status within its bounds: a message and an icon cut, a time inside the calendar.
fn bounded(s: &TalkStatus) -> bool {
    s.message.chars().count() <= STATUS_TEXT
        && s.icon.chars().count() <= STATUS_ICON
        && plain(&s.message)
        && plain(&s.icon)
        && !s.icon.chars().any(char::is_whitespace)
        && (0..=253_402_300_799).contains(&s.clear_at)
}

/// A preview's number and shape as a message may carry them.
fn previewable(id: &str, p: &SharedPreview) -> bool {
    file_number_ok(id) && p.width <= MAX_SIDE && p.height <= MAX_SIDE && (p.width == 0) == (p.height == 0)
}

fuzz_target!(|data: &[u8]| {
    if let Some(kind) = preview_kind(data) {
        assert!(matches!(kind, "png" | "jpeg" | "gif" | "webp") && !data.is_empty());
    }
    if let Ok(rooms) = rooms_of(data) {
        assert!(rooms.len() <= MAX_ROOMS);
        for r in &rooms {
            assert!(valid_token(&r.token), "{:?}", r.token);
            assert!((0..=253_402_300_799).contains(&r.last_activity) && r.last_read >= 0);
            assert!(plain(&r.name), "{:?}", r.name);
            // A description keeps new lines only, is cut, and a room of two names its peer on one line.
            assert!(r.description.chars().count() <= MAX_DESCRIPTION, "{}", r.description.chars().count());
            assert!(r.description.chars().all(|c| (!c.is_control() || c == '\n') && !is_invisible(c)), "{:?}", r.description);
            assert!(r.peer.as_ref().is_none_or(|p| r.kind == ChatKind::OneOnOne && p.chars().count() <= MAX_ID && !p.chars().any(char::is_control)));
            assert!(r.participant_type <= 6);
            // Only a room of two says a status, and what it says is bounded.
            assert!(r.status.is_none() || r.kind == ChatKind::OneOnOne);
            assert!(r.status.as_ref().is_none_or(bounded));
            assert!((0..=253_402_300_799).contains(&r.lobby_until));
            assert!(r.avatar.is_empty() || avatar_version_ok(&r.avatar), "{:?}", r.avatar);
            assert!(!r.pictured(true) || avatar_version_ok(&r.avatar));
            assert!(!r.can_write(true) || !r.read_only);
            let rules = rules_of(r, &NextcloudCaps { lobby: true, open_rooms: true, ..NextcloudCaps::default() });
            assert!(!rules.any() || (r.moderates() && !r.federated));
        }
    }
    if let Ok(listed) = listed_of(data) {
        assert!(listed.len() <= LISTED_MAX);
        for (i, l) in listed.iter().enumerate() {
            assert!(valid_token(&l.token) && listed.iter().take(i).all(|m| m.token != l.token), "{:?}", l.token);
            assert!(!l.name.is_empty() && plain(&l.name) && l.name.chars().count() <= MAX_NAME, "{:?}", l.name);
            assert!(l.description.chars().count() <= LISTED_TEXT);
            assert!(l.description.chars().all(|c| (!c.is_control() || c == '\n') && !is_invisible(c)), "{:?}", l.description);
        }
    }
    if let Ok(people) = people_of(data) {
        assert!(people.len() <= MAX_PEOPLE);
        for p in &people {
            // A guest, a federated user or an app has no status.
            assert!(p.status.is_none() || matches!(p.who, Sender::User { .. }));
            assert!(p.status.as_ref().is_none_or(bounded));
            if let Sender::User { id, name, .. } | Sender::Guest { id, name } | Sender::Federated { id, name, .. } | Sender::App { id, name } = &p.who
            {
                assert!(!id.is_empty() && id.chars().count() <= MAX_ID && !id.chars().any(char::is_control), "{id:?}");
                assert!(plain(name), "{name:?}");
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
            assert!(!p.message.is_empty() && plain(&p.message) && plain(&p.icon));
            assert!(p.message.chars().count() <= STATUS_TEXT && p.icon.chars().count() <= STATUS_ICON);
            // A time to clear after is never zero minutes nor more than the farthest.
            if let ClearAfter::Minutes(m) = p.clear {
                assert!(m > 0 && i64::from(m) * 60 <= CLEAR_MAX_SECS, "{m}");
            }
        }
    }
    for token in ["abc123", "../x"] {
        if let Ok(messages) = messages_of(data, token) {
            assert!(token != "../x" || messages.is_empty());
            for m in &messages {
                assert_eq!(m.chat, token);
                assert!(m.id.parse::<i64>().is_ok_and(|id| id > 0), "{:?}", m.id);
                assert!((0..=253_402_300_799_000).contains(&m.created), "{}", m.created);
                // An end is after the message, and a date.
                assert!(m.expires.is_none_or(|end| end > m.created && end <= 253_402_300_799_000), "{:?}", m.expires);
                assert!(m.reactions.len() <= 50 && m.quoted.as_ref().is_none_or(|q| q.line.chars().count() <= 200 && !q.line.contains('\n')));
                for a in &m.attachments {
                    if let Attachment::Shared { id, preview: Some(p), mime, .. } = a {
                        assert!(previewable(id, p), "{id:?} {p:?}");
                        assert!(mime.as_deref().is_some_and(|m| m.to_ascii_lowercase().starts_with("image/")), "{mime:?}");
                    }
                }
                if let Some(i) = m.quoted.as_ref().and_then(|q| q.image.as_ref()) {
                    assert!(previewable(&i.file, &i.preview), "{:?}", i);
                }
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
    for token in ["abc123", "../x"] {
        if let Ok(pinned) = pinned_of(data, token) {
            assert!(pinned.len() <= MAX_PINNED && (token != "../x" || pinned.is_empty()));
            assert!(pinned.windows(2).all(|w| w[0].at >= w[1].at && w[0].id != w[1].id));
            for p in &pinned {
                assert!(p.id.parse::<i64>().is_ok_and(|id| id > 0), "{:?}", p.id);
                assert!((0..=253_402_300_799_000).contains(&p.at), "{}", p.at);
                assert!(p.excerpt.chars().count() <= 200 && plain(&p.excerpt), "{:?}", p.excerpt);
                assert!(plain(&p.author), "{:?}", p.author);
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
