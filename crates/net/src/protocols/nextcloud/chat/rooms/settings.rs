// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the user's menu changes in a Talk room, sent to the server: a setting (a pin or a
//! reminder of one of its messages too), or what takes the room away. Every token and id is
//! checked before it goes into a path, a setting the server lacks (by its capability) sends
//! nothing, and what the server refuses stays a refusal: the rights a room announced are hints,
//! never a permission.

use quatrelle_model::job::NextcloudCaps;
use quatrelle_model::pim::teams::{ChatSetting, NotifyLevel, Outcome, Removal, check_description, check_name};

use super::super::*;

mod rules;
#[cfg(test)]
mod rules_tests;

/// The path of a room (API v4) for a token of Talk's pattern only.
fn room_path(token: &str) -> Result<String, NextcloudError> {
    if !valid_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    Ok(format!("apps/spreed/api/v4/room/{token}"))
}

/// What a 404 about a message is said as: a refusal, the room not taken for gone.
const MESSAGE_MISSING: &str = "the message isn't there";

/// A refusal made here, before any request.
fn lacking(what: &str) -> NextcloudError {
    NextcloudError::Failed(format!("{what} is not available"))
}

/// A message id Talk can have: a whole number above 0.
fn message_id(id: &str) -> Result<i64, NextcloudError> {
    id.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| NextcloudError::Failed("not a Talk message".into()))
}

impl Nextcloud {
    /// Change one setting of room `token`. `newest`: the id of the room's newest message, the
    /// marker of a read on a server that can't read to the last by itself. A setting whose
    /// capability `caps` lacks, a default level (Talk takes 1 to 3 only) and a setting that isn't
    /// Talk's here are `Failed`, with no request.
    pub fn talk_setting(&self, token: &str, s: &ChatSetting, newest: i64, caps: &NextcloudCaps) -> Result<(), NextcloudError> {
        let chat = chat_path(token)?;
        let room = room_path(token)?;
        let level;
        let call = match s {
            ChatSetting::Read if caps.chat_read_last => ("POST", format!("{chat}/read"), Vec::new()),
            ChatSetting::Read if newest > 0 => ("POST", format!("{chat}/read"), vec![("lastReadMessage", newest.to_string())]),
            ChatSetting::Read => return Err(NextcloudError::Failed("there is no message to read up to".into())),
            ChatSetting::Unread if caps.chat_unread => ("DELETE", format!("{chat}/read"), Vec::new()),
            ChatSetting::ReadUpTo { message, .. } if caps.chat_unread => {
                ("POST", format!("{chat}/read"), vec![("lastReadMessage", message_id(message)?.to_string())])
            }
            ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => return Err(lacking("Marking as unread")),
            ChatSetting::Favorite(on) if caps.favorites => (if *on { "POST" } else { "DELETE" }, format!("{room}/favorite"), Vec::new()),
            ChatSetting::Favorite(_) => return Err(lacking("Favourites")),
            ChatSetting::Notify(l) if caps.notification_levels && *l != NotifyLevel::Default => {
                level = l.talk().to_string();
                ("POST", format!("{room}/notify"), vec![("level", level.clone())])
            }
            ChatSetting::Notify(_) => return Err(lacking("This notification level")),
            ChatSetting::Calls(on) if caps.notification_calls => ("POST", format!("{room}/notify-calls"), vec![("level", u8::from(*on).to_string())]),
            ChatSetting::Calls(_) => return Err(lacking("Call notifications")),
            ChatSetting::Archived(on) if caps.archived => (if *on { "POST" } else { "DELETE" }, format!("{room}/archive"), Vec::new()),
            ChatSetting::Archived(_) => return Err(lacking("Archiving")),
            ChatSetting::Name(name) => {
                let name = check_name(name).map_err(|e| NextcloudError::Failed(e.into()))?;
                ("PUT", room, vec![("roomName", name)])
            }
            ChatSetting::Description(text) if caps.room_description => {
                let text = check_description(text).map_err(|e| NextcloudError::Failed(e.into()))?;
                ("PUT", format!("{room}/description"), vec![("description", text)])
            }
            ChatSetting::Description(_) => return Err(lacking("A description")),
            ChatSetting::Pin { message, on } if caps.pinned_messages => {
                let path = format!("{chat}/{}/pin", message_id(message)?);
                return self.message_write(if *on { "POST" } else { "DELETE" }, &path, &[]);
            }
            ChatSetting::Pin { .. } => return Err(lacking("Pinning")),
            ChatSetting::Remind { message, at } if caps.remind_me_later => {
                let path = format!("{chat}/{}/reminder", message_id(message)?);
                return match *at {
                    0 => self.message_write("DELETE", &path, &[]),
                    at if (1..=MAX_SECS).contains(&at) => self.message_write("POST", &path, &[("timestamp", &at.to_string())]),
                    _ => Err(NextcloudError::Failed("not a time to remind at".into())),
                };
            }
            ChatSetting::Remind { .. } => return Err(lacking("Reminders")),
            ChatSetting::MuteUntil(_) | ChatSetting::Hidden(_) | ChatSetting::ReadTo { .. } => return Err(lacking("This setting")),
        };
        let (method, path, fields) = call;
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.settle_write(method, &path, &fields)
    }

    /// What takes room `token` away: leaving it, deleting it for everyone, clearing its history.
    pub fn talk_removal(&self, token: &str, what: Removal) -> Result<(), NextcloudError> {
        let path = match what {
            Removal::Leave => format!("{}/participants/self", room_path(token)?),
            Removal::Delete => room_path(token)?,
            Removal::ClearHistory => chat_path(token)?,
        };
        self.settle_write("DELETE", &path, &[])
    }

    /// A write about one message (a pin, a reminder) whose answer is only whether it was taken: a
    /// 404 is a message the server doesn't have (or a room it doesn't show), a refusal that
    /// stands, never taken for a room that is gone (the listing says that); a 412 is the lobby.
    fn message_write(&self, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<(), NextcloudError> {
        match self.ocs(method, path, fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => Err(NextcloudError::Refused { status: 404, message: MESSAGE_MISSING.into() }),
            Ok(a) if a.status == 412 => Err(NextcloudError::Refused { status: 412, message: String::new() }),
            r => r.map(|_| ()),
        }
    }

    /// A write whose answer is only whether it was taken: a 404 is a room that is gone.
    fn settle_write(&self, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<(), NextcloudError> {
        match self.ocs(method, path, fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => Err(NextcloudError::Gone),
            r => r.map(|_| ()),
        }
    }
}

/// How the service answered: done; the room gone (404); refused with its status (0 when Quatrelle
/// refused before asking); or nothing asked or answered, the network or a wait.
pub(crate) fn outcome_of(r: &Result<(), NextcloudError>) -> Outcome {
    match r {
        Ok(()) => Outcome::Done,
        Err(NextcloudError::Refused { status: 404, message }) if message == MESSAGE_MISSING => Outcome::Refused { code: 404 },
        Err(NextcloudError::Gone | NextcloudError::Refused { status: 404, .. }) => Outcome::Gone,
        Err(NextcloudError::Refused { status, .. }) => Outcome::Refused { code: *status },
        Err(NextcloudError::Network(_) | NextcloudError::Busy { .. }) => Outcome::Offline,
        Err(NextcloudError::SignIn) => Outcome::Refused { code: 401 },
        Err(_) => Outcome::Refused { code: 0 },
    }
}
