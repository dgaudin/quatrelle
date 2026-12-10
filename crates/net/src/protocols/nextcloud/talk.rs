// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's conversations for appointments (API v4): one made public for a meeting (its guests
//! come in by the link), bound to its event unless the appointment repeats; renamed, unbound
//! when its times change, and deleted with it.
//!
//! A conversation's token goes into the address of every request about it: one out of Talk's
//! pattern is refused, from an answer or from the caller, and never sent.

use quatrelle_model::{NextcloudError, TalkFields, TalkMeeting, talk_link, valid_talk_token};
use serde_json::json;

use super::*;

/// Talk's conversations.
const ROOM: &str = "apps/spreed/api/v4/room";
/// The longest conversation name Talk takes, in characters.
const MAX_ROOM_NAME: usize = 255;
/// A public conversation: guests come in by its link.
const PUBLIC: u8 = 3;

impl Nextcloud {
    /// Make a public conversation named after `fields`' title. `event_room`: the server can
    /// unbind one from its event (`unbind-conversation`), so a single appointment's belongs to
    /// it (`objectType=event`, `objectId=<start>#<end>`); a series' is an ordinary one.
    pub fn talk_create(&self, fields: &TalkFields, event_room: bool) -> Result<TalkMeeting, NextcloudError> {
        let mut body = json!({"roomType": PUBLIC, "roomName": room_name(&fields.title)});
        if event_room && !fields.series {
            body["objectType"] = json!("event");
            body["objectId"] = json!(format!("{}#{}", fields.start, fields.end));
        }
        let data = self.answer(&self.ocs_json("POST", ROOM, Some(body))?, "talk create")?;
        let token = data.get("token").and_then(Value::as_str).unwrap_or_default();
        if !valid_talk_token(token) {
            return Err(NextcloudError::Failed("Talk's answer has no usable conversation token".into()));
        }
        Ok(TalkMeeting { token: token.into(), link: talk_link(&self.base, token) })
    }

    /// Send a conversation what changed between `before` and `after`. Talk doesn't rename one
    /// that belongs to an event, and would end it at the event's old end: a new title, new
    /// times or a series unbind it first (an ordinary one already is fine); a new title then
    /// renames it.
    pub fn talk_update(&self, token: &str, before: &TalkFields, after: &TalkFields) -> Result<(), NextcloudError> {
        let room = room(token)?;
        let renamed = after.title != before.title;
        let moved = (after.start, after.end, after.series) != (before.start, before.end, before.series);
        if renamed || moved {
            let r = self.send(&self.ocs_json("DELETE", &format!("{room}/object"), None)?, "talk unbind")?;
            if !r.ok() && !nothing_to_unbind(&r) {
                return Err(refusal(&r));
            }
        }
        if renamed {
            let body = json!({"roomName": room_name(&after.title)});
            let r = self.send(&self.ocs_json("PUT", &room, Some(body))?, "talk rename")?;
            if !r.ok() {
                return Err(refusal(&r));
            }
        }
        Ok(())
    }

    /// Delete a conversation; one already gone (404: deleted by hand, or by Talk itself) is.
    pub fn talk_delete(&self, token: &str) -> Result<(), NextcloudError> {
        let r = self.send(&self.ocs_json("DELETE", &room(token)?, None)?, "talk delete")?;
        if r.ok() || r.status == 404 { Ok(()) } else { Err(refusal(&r)) }
    }
}

/// The path of a conversation, for a token of Talk's pattern only.
fn room(token: &str) -> Result<String, NextcloudError> {
    if !valid_talk_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    Ok(format!("{ROOM}/{token}"))
}

/// A conversation's name: the title, cut at Talk's limit on a character.
fn room_name(title: &str) -> String {
    title.chars().take(MAX_ROOM_NAME).collect()
}

/// Whether Talk had nothing to unbind: the conversation belongs to no event (400
/// `object-type`), or this Talk can't unbind at all (404: it made ordinary conversations only;
/// one that is gone is told by the renaming, or by nothing when there is none to make).
fn nothing_to_unbind(r: &Response) -> bool {
    r.status == 404 || (r.status == 400 && ocs_data(&r.body).is_ok_and(|data| data.get("error").and_then(Value::as_str) == Some("object-type")))
}
