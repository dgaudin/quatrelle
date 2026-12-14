// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's notifications (the `notifications` app, API v2) of Talk: calls, messages and
//! invitations, read as hostile JSON. Only the structured fields are read, never `subject`,
//! `message` or `link`: what comes out is ids, a date, a room's token and plain names.

use quatrelle_model::pim::plain_name;
use quatrelle_model::pim::talk::{MAX_NOTES, NOTE_NAME, NoteActor, NoteKind, TalkNote, iso_seconds};

use super::*;

/// The Talk notifications of an answer: at most [`MAX_NOTES`], those of another app, of a kind not
/// shown, with a token out of Talk's pattern, an id not above 0 or a date unreadable left out.
/// A fuzz target.
pub fn notes_of(body: &[u8]) -> Result<Vec<TalkNote>, NextcloudError> {
    let data = ocs_data(body)?;
    Ok(data.as_array().map(|all| all.iter().filter_map(note_of).take(MAX_NOTES).collect()).unwrap_or_default())
}

fn note_of(v: &Value) -> Option<TalkNote> {
    if text(v.get("app")) != "spreed" {
        return None;
    }
    let id = int(v.get("notification_id"));
    if id <= 0 {
        return None;
    }
    let object = text(v.get("object_id"));
    let (token, kind) = match text(v.get("object_type")) {
        "call" => (object, NoteKind::Call),
        "chat" => {
            let (token, message) = object.split_once('/')?;
            let message = message.parse::<i64>().ok().filter(|m| *m > 0)?;
            (token, NoteKind::Chat { message })
        }
        "room" => (object, NoteKind::Room),
        _ => return None,
    };
    if !valid_token(token) {
        return None;
    }
    let at = iso_seconds(text(v.get("datetime")))?;
    let params = v.get("subjectRichParameters");
    let named = |key: &str| params.and_then(|p| p.get(key));
    let actor = named("user")
        .filter(|u| text(u.get("type")) == "user")
        .map(|u| (u, false))
        .or_else(|| named("guest").filter(|g| text(g.get("type")) == "guest" || flag(g.get("guest"))).map(|g| (g, true)));
    let actor = actor.and_then(|(a, guest)| {
        let name = short(text(a.get("name")));
        (!name.is_empty()).then(|| NoteActor { id: word(text(a.get("id")), MAX_WORD), name, guest })
    });
    let room_name = named("call").map(|c| short(text(c.get("name")))).unwrap_or_default();
    let should_notify = v.get("shouldNotify").is_none_or(|s| s.is_null() || flag(Some(s)));
    Some(TalkNote { id, token: token.into(), kind, at, actor, should_notify, room_name })
}

/// A name on one line, without control or bidi characters, at most [`NOTE_NAME`] characters.
fn short(name: &str) -> String {
    plain_name(&name.chars().take(NOTE_NAME.saturating_mul(4)).collect::<String>()).chars().take(NOTE_NAME).collect::<String>().trim().to_string()
}
