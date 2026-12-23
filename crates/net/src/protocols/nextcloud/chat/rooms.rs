// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's rooms: the list, read as hostile JSON, and a public room made.

use quatrelle_model::pim::talk::{Bound, Event, MAX_NAME, MAX_ROOMS, OpenTo, TalkCreated, TalkRoom, avatar_version_ok, call_link, kind_of};
use quatrelle_model::pim::teams::{ChatKind, Preview, clean_description};

use super::messages::message_of;
use super::worker::{Worker, short};
use super::*;

mod making;
#[cfg(test)]
mod making_tests;
mod members;
#[cfg(test)]
mod members_tests;
mod own;
#[cfg(test)]
mod own_tests;
mod pending;
#[cfg(test)]
mod pending_tests;
mod pins;
#[cfg(test)]
mod pins_tests;
mod presence;
mod settings;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod tests;

pub use making::{found_of, listed_of};
pub(super) use members::Joining;
pub use members::{members_begun, members_of};
pub use own::{own_of, predefined_of};
pub(super) use pending::Pending;
pub(super) use pins::Reminders;
pub use pins::pinned_of;
pub(super) use presence::Watch;
pub use presence::people_of;
use presence::status_of;

/// Talk's number (`type`) of a conversation of two whose other person is no longer there.
const FORMER: i64 = 5;

/// The rooms of an answer, and what the server said beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rooms {
    pub rooms: Vec<TalkRoom>,
    /// The `modifiedSince` of the next ask (the server's `X-Nextcloud-Talk-Modified-Before`).
    pub modified_before: Option<i64>,
    /// How many invitations from other servers wait (`X-Nextcloud-Talk-Federation-Invites`).
    pub invitations: u32,
}

impl Nextcloud {
    /// The user's rooms, those changed since `since` (seconds) when it is given.
    /// `status_update`: the call may show the user as online (Talk's default).
    pub fn talk_rooms(&self, since: Option<i64>, status_update: bool) -> Result<Rooms, NextcloudError> {
        let since = since.map(|s| s.max(0).to_string());
        // The status of the other of a conversation of two goes with its row.
        let mut fields = vec![("includeStatus", "1")];
        if let Some(since) = &since {
            fields.push(("modifiedSince", since.as_str()));
        }
        if !status_update {
            fields.push(("noStatusUpdate", "1"));
        }
        let r = self.ocs("GET", "apps/spreed/api/v4/room", &fields, WITHIN)?;
        let header = |name: &str| r.header(name).and_then(|v| v.trim().parse::<i64>().ok());
        let rooms = if r.status == 200 { rooms_of(&r.body)? } else { Vec::new() };
        Ok(Rooms {
            rooms,
            modified_before: header("X-Nextcloud-Talk-Modified-Before").filter(|n| *n >= 0),
            invitations: u32::try_from(header("X-Nextcloud-Talk-Federation-Invites").unwrap_or(0).max(0)).unwrap_or(u32::MAX),
        })
    }

    /// Make a public room named `name`: its guests come in by the link.
    pub fn talk_create_public(&self, name: &str) -> Result<TalkCreated, NextcloudError> {
        let given: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
        if given.trim().is_empty() {
            return Err(NextcloudError::Failed("A conversation needs a name".into()));
        }
        let r = self.ocs("POST", "apps/spreed/api/v4/room", &[("roomType", "3"), ("roomName", &given)], WITHIN)?;
        let data = ocs_data(&r.body)?;
        let token = text(data.get("token"));
        if !valid_token(token) {
            return Err(NextcloudError::Failed("Talk's answer has no usable conversation token".into()));
        }
        let named = one_line(text(data.get("displayName")).trim());
        let name = if named.is_empty() { one_line(&given) } else { named };
        Ok(TalkCreated { token: token.into(), name, link: call_link(&self.base, token) })
    }
}

/// The rooms of a `/room` answer: at most [`MAX_ROOMS`], those without a plain token or of a kind
/// not shown left out. A fuzz target.
pub fn rooms_of(body: &[u8]) -> Result<Vec<TalkRoom>, NextcloudError> {
    let data = ocs_data(body)?;
    Ok(data.as_array().map(|rooms| rooms.iter().filter_map(room_of).take(MAX_ROOMS).collect()).unwrap_or_default())
}

/// How far the others have read, out of what the server says: a whole number, or one written as a
/// string; never below 0 (a value that is none, 0).
pub(super) fn common_read_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0).max(0),
        other => int(other).max(0),
    }
}

/// How many messages of the user's wait in a room to be sent later: a count, or (what a server says
/// isn't sure) whether there are any.
fn scheduled_of(v: Option<&Value>) -> u32 {
    match v {
        Some(Value::Bool(any)) => u32::from(*any),
        other => count(other),
    }
}

/// A room as the server says it, within the model's bounds; none without a plain token or of a kind
/// not shown. What isn't as it should be is what says the least: a number out of a choice leaves
/// the room closed, a bit field that isn't a number says nothing.
pub(super) fn room_of(v: &Value) -> Option<TalkRoom> {
    let token = text(v.get("token"));
    if !valid_token(token) {
        return None;
    }
    let number = int(v.get("type"));
    let kind = kind_of(number)?;
    let one_to_one = kind == ChatKind::OneOnOne;
    let shown = [text(v.get("displayName")), text(v.get("name"))].into_iter().map(one_line).find(|n| !n.is_empty()).unwrap_or_default();
    let preview = v.get("lastMessage").and_then(|m| message_of(token, m)).map(|m| Preview {
        text: one_line(&m.plain_or_files()),
        at: m.created,
        expires: m.expires,
        // Not on a number alone, which an answer may carry in no thread.
        thread: m.thread.as_ref().is_some_and(|t| t.sure() && t.root != m.id),
        sender: m.sender,
    });
    Some(TalkRoom {
        token: token.into(),
        name: shown,
        kind,
        read_only: flag(v.get("readOnly")),
        call: flag(v.get("hasCall")),
        call_started: secs(v.get("callStartTime")),
        federated: !text(v.get("remoteServer")).is_empty(),
        lobby: flag(v.get("lobbyState")),
        notification_level: u8::try_from(int(v.get("notificationLevel")).max(0)).unwrap_or(0),
        last_read: int(v.get("lastReadMessage")).max(0),
        last_common_read: common_read_of(v.get("lastCommonReadMessage")),
        unread: count(v.get("unreadMessages")),
        mentioned: flag(v.get("unreadMention")) || flag(v.get("unreadMentionDirect")),
        last_activity: secs(v.get("lastActivity")),
        preview,
        // Only a conversation of two says the other's status: a group has none, a guest none.
        status: if one_to_one { status_of(v) } else { None },
        favorite: flag(v.get("isFavorite")),
        archived: flag(v.get("isArchived")),
        notify_calls: flag(v.get("notificationCalls")),
        participant_type: u8::try_from(int(v.get("participantType")).max(0)).ok().filter(|n| *n <= 6).unwrap_or(0),
        can_leave: flag(v.get("canLeaveConversation")),
        can_delete: flag(v.get("canDeleteConversation")),
        description: clean_description(text(v.get("description"))),
        // A conversation of two is named by the other person's id.
        peer: one_to_one.then(|| word(text(v.get("name")), MAX_WORD)).filter(|p| !p.is_empty()),
        last_pinned: int(v.get("lastPinnedId")).max(0),
        has_password: flag(v.get("hasPassword")),
        lobby_until: secs(v.get("lobbyTimer")),
        expire_after: count(v.get("messageExpiration")),
        mentions_moderators: int(v.get("mentionPermissions")) == 1,
        open_to: OpenTo::of_scope(int(v.get("listable"))),
        attributes: count(v.get("attributes")),
        former: number == FORMER,
        bound: Bound::of(text(v.get("objectType"))),
        permissions: count(v.get("permissions")),
        scheduled: scheduled_of(v.get("hasScheduledMessages")),
        avatar: Some(text(v.get("avatarVersion"))).filter(|a| avatar_version_ok(a)).unwrap_or_default().into(),
        custom_avatar: flag(v.get("isCustomAvatar")),
        ..Default::default()
    })
}

impl Worker {
    /// Room `room`, just said by the server, in place of the one kept: with what waits to be changed
    /// of it, kept and told. A room that isn't listed is left to the list.
    pub(super) fn room_said(&mut self, mut room: TalkRoom) {
        self.pending.overlay(std::slice::from_mut(&mut room));
        self.who_counts(&mut room);
        self.laters_counted(&mut room);
        self.room_kept(room);
    }

    /// Room `room` in place of the one kept, and told.
    pub(super) fn room_kept(&mut self, mut room: TalkRoom) {
        let Some(rec) = self.rooms.get_mut(&room.token) else { return };
        // Read alone, a room doesn't say the other person's status: the list's stays.
        if room.status.is_none() {
            room.status = rec.room.status.clone();
        }
        rec.room = room.clone();
        if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.emit(Event::Rooms { account: self.account.clone(), rooms: vec![room], invitations: self.invites.clone(), full: false });
    }
}
