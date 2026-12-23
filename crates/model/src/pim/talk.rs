// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud Talk conversations as Quatrelle keeps them: the rooms the server lists, an invitation
//! from another server, a room just made, and the objects a message carries (a shared file, a
//! mention). Messages themselves are the Teams module's [`ChatMessage`]. Pure: no clock and no
//! I/O, so it builds for wasm.

use serde::{Deserialize, Serialize};

use super::teams::{ChatKind, ChatSetting, NotifyLevel, Preview, Sender, clean_description};

mod avatar;
mod entering;
mod expiry;
mod groups;
mod job;
mod later;
mod notes;
mod parcel;
mod place;
mod polls;
mod rules;
mod search;
mod shared;
mod status;
mod threads;

pub use avatar::{
    AVATAR_FOR, AVATAR_MAX, AVATAR_SIDE, AVATAR_SVG, AVATAR_VERSION, AVATARS_AT_ONCE, AVATARS_BYTES, AVATARS_KEPT, AvatarLook, avatar_hash_ok,
    avatar_version_ok, emoji_alone,
};
pub use entering::{
    ENTER_BANNED, ENTER_NOT_KEPT, ENTER_PASSWORD, ENTER_REFUSED, ENTER_SAID, LISTED_BODY, LISTED_MAX, LISTED_TERM, LISTED_TEXT, ListedRoom,
    NotEntered,
};
pub use expiry::is_over;
pub use groups::{
    FOUND_BODY, FOUND_MAX, Left, MAX_PICKS, MEMBERS_BODY, MEMBERS_HIDDEN, MEMBERS_MAX, MemberError, NewRoom, NotStarted, StartedRoom, TalkMember,
    TalkPick, TalkRole, TalkSource, pick_of, pick_ok, picks_ok, sort_members,
};
pub use job::{Event, Job, PreviewAnswer, PushState};
pub use later::{
    LATER_BODY, LATER_FAILED, LATER_GONE, LATER_MAYBE, LATER_SAID, LATER_TOO_LONG, LATERS_MAX, LaterError, NewLater, TalkLater, later_id_ok,
};
pub use notes::{MAX_NOTES, NOTE_NAME, NOTE_TEXT, NoteActor, NoteKind, Noticed, TalkNote, TalkNotice, iso_seconds};
pub use parcel::{
    NewParcel, PARCEL_BODY, PARCEL_MAX, PARCEL_MAYBE, PARCEL_NO_ROOM, PARCEL_NOT_SHARED, PARCEL_PATH, PARCEL_SAID, PARCEL_THERE, PARCEL_TWICE,
    PARCEL_UNREAD, PARCELS_WAITING, ParcelLeft,
};
pub use place::{PLACE_TITLE, Place};
pub use polls::{
    NewPoll, POLL_ANSWER, POLL_BODY, POLL_CLOSED_ROOM, POLL_CUT, POLL_ENDED, POLL_GONE, POLL_MAYBE, POLL_NAMES, POLL_NO_VOTE, POLL_NOT_HERE,
    POLL_NOT_YOURS, POLL_OFFLINE, POLL_OPTIONS_MAX, POLL_OPTIONS_MIN, POLL_OPTIONS_READ, POLL_QUESTION, POLL_REFUSED, POLL_SAID, POLLS_KEPT,
    PollProblem, TalkPoll, poll_number, share_of,
};
pub use rules::{
    Bound, DESCRIPTION_DEFAULT, EXPIRE_CHOICES, EXPIRE_MAX, FixedBy, MentionAll, OpenTo, PASSWORD_WORDS, ROOM_GONE, ROOM_PASSWORD, RULE_FORCED,
    RULE_MODERATOR, RULE_NAME_FOLLOWS, RULE_NOT_TAKEN, RULE_PASSWORD, RULE_PASSWORD_REFUSED, RULE_PROTECTED, RULE_SAID, RULE_TEXT_FOLLOWS, RoomRule,
    RuleError, RuleKey, RuleState, Rules, TALK_AWAY, TIME_AHEAD, refused_words, rules_of,
};
pub use search::{
    CURSOR_MAX, HIT_TEXT, HITS_KEPT, MAX_HITS, SEARCH_MAX, SEARCH_MIN, SEARCH_MISSING, SEARCH_NO_ANSWER, TalkFound, TalkHit, cursor_ok, term_ok,
};
pub use shared::{SHARED_BODY, SHARED_FIRST, SHARED_FIRST_BODY, SHARED_KEPT, SHARED_PAGE, SHARED_READ, SharedAnswer, SharedKind};
pub use status::{
    CLEAR_MAX_SECS, ClearAfter, MAX_PEOPLE, MAX_PREDEFINED, Predefined, SET_TEXT, STATUS_ICON, STATUS_TEXT, StatusChange, StatusKind, TalkOwn,
    TalkPerson, TalkStatus,
};
pub use threads::{
    FOLLOWED_MAX, FOLLOWED_PAGE, THREAD_GONE, THREAD_KEPT_ONLY, THREAD_LONG_TITLE, THREAD_NO_RENAME, THREAD_NOT_YOURS, THREAD_OFFLINE, THREAD_SAID,
    THREAD_TITLE, THREAD_UNTITLED, THREADS_ASKED, THREADS_BETWEEN, THREADS_BODY, THREADS_KEPT, THREADS_OPENED, ThreadPage, place_key,
    split_place_key, thread_title, threads_written, written,
};

/// Who reacted to a message with one emoji (Talk's `reaction/<token>/<id>`); how many is `count`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkReactors {
    pub emoji: String,
    /// At most a hundred names in all, over every emoji of the message.
    pub people: Vec<Sender>,
    /// How many reacted so, counted before the cap on the names (so `people` may be shorter).
    #[serde(default)]
    pub count: u32,
    /// The user is one of them.
    pub mine: bool,
}

/// What answers something asked of a part of Talk that isn't written yet: nothing is done.
pub const NOT_YET: &str = "this can't be done yet";

/// The most rooms kept of an account.
pub const MAX_ROOMS: usize = 500;
/// The most messages kept of a room.
pub const MAX_KEPT: usize = 5_000;
/// The most characters of a message (Talk's own limit).
pub const MAX_TEXT: usize = 32_000;
/// The most rich objects kept of a message.
pub const MAX_OBJECTS: usize = 64;
/// The most servers an account's federated rooms may come from.
pub const MAX_SERVERS: usize = 8;
/// The longest name (room, file, user) kept.
pub const MAX_NAME: usize = 255;
/// The most a file shared in a room is taken when downloaded: 512 MiB.
pub const FILE_MAX_DOWNLOAD: u64 = 512 << 20;
/// The most a file put on the user's Nextcloud to be shared in a room can be: 100 MiB.
pub const FILE_MAX_UPLOAD: u64 = 100 << 20;
/// The most a voice message sent, and a sound fetched to be listened to, can be: 25 MiB.
pub const VOICE_MAX: u64 = 25 << 20;
pub const LISTEN_MAX: u64 = 25 << 20;
/// The longest a recording lasts, in seconds: it stops there by itself.
pub const VOICE_SECS: u64 = 600;
/// What is said of a voice message that wasn't sent.
pub const VOICE_KEPT: &str = "The voice message wasn't sent; it is kept here";
/// What is said of a conversation of another server whose files can't be shared from here.
pub const FILES_FEDERATED: &str = "Files can't be shared in a conversation on another server: this server's Talk doesn't allow it";

/// Whether this could be a room's token: ASCII letters and digits, 1 to 64 of them.
pub fn valid_token(t: &str) -> bool {
    (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The id of a room's row: the room's token and the account it is on.
pub fn row_id(account: &str, token: &str) -> String {
    format!("{token}@{account}")
}

/// The account and token of a row id ([`row_id`]); `None` unless the token is valid and the
/// account isn't empty. The token is what follows the last `@`.
pub fn split_row_id(id: &str) -> Option<(&str, &str)> {
    let (token, account) = id.split_once('@')?;
    (valid_token(token) && !account.is_empty() && !account.chars().any(char::is_control)).then_some((account, token))
}

/// The kind of room Talk's type number says; `None` for one not to be shown (a changelog room,
/// 4); another number is an [`ChatKind::Other`].
pub fn kind_of(room_type: i64) -> Option<ChatKind> {
    match room_type {
        1 => Some(ChatKind::OneOnOne),
        2 | 5 => Some(ChatKind::Group),
        3 => Some(ChatKind::Public),
        4 => None,
        6 => Some(ChatKind::NoteToSelf),
        _ => Some(ChatKind::Other { name: "unknown".to_string() }),
    }
}

/// The link that opens a room on the server at `base`.
pub fn call_link(base: &str, token: &str) -> String {
    format!("{}/call/{token}", base.trim_end_matches('/'))
}

/// A room as the server lists it. Times are seconds since 1970, as Talk gives them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkRoom {
    pub token: String,
    pub name: String,
    pub kind: ChatKind,
    pub read_only: bool,
    /// A call is going on.
    pub call: bool,
    /// When the call going on started, in seconds since 1970; 0 without a call.
    #[serde(default)]
    pub call_started: i64,
    pub federated: bool,
    /// Only moderators can talk until the meeting starts.
    pub lobby: bool,
    pub notification_level: u8,
    /// The id of the last message the user read.
    pub last_read: i64,
    /// The id of the last message everyone has read (`lastCommonReadMessage`); 0: unknown.
    #[serde(default)]
    pub last_common_read: i64,
    /// Whether [`TalkRoom::last_common_read`] counts someone besides the user, as far as the
    /// server's answers prove it (it only counts those who share how far they read, and never says
    /// who they are); none: nothing proves it either way yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others_counted: Option<bool>,
    /// How far someone besides the user is known to have read: the furthest that
    /// [`TalkRoom::last_common_read`] was proved to be theirs. Past it, it may be the user's own
    /// reading alone (they left, or keep theirs to themselves by now). 0: nobody is known to.
    #[serde(default)]
    pub read_by_others: i64,
    pub unread: u32,
    /// The user is mentioned in what is unread.
    pub mentioned: bool,
    pub last_activity: i64,
    pub preview: Option<Preview>,
    /// The other person's status, in a conversation of two only (a group has no status; a guest
    /// none).
    #[serde(default)]
    pub status: Option<TalkStatus>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub archived: bool,
    /// Calls are told of (`notificationCalls`).
    #[serde(default)]
    pub notify_calls: bool,
    /// What the user is in the room (`participantType`: 1 owner, 2 moderator, 3 user, 4 guest,
    /// 5 public-link user, 6 guest moderator); 0: unknown.
    #[serde(default)]
    pub participant_type: u8,
    /// The server lets the user leave it.
    #[serde(default)]
    pub can_leave: bool,
    /// The server lets the user delete it.
    #[serde(default)]
    pub can_delete: bool,
    /// The room's description, cleaned and at most [`super::teams::MAX_DESCRIPTION`] characters.
    #[serde(default)]
    pub description: String,
    /// Muted until this time (seconds since 1970); 0: not muted.
    #[serde(default)]
    pub muted_until: i64,
    /// In a conversation of two (type 1), the name the server gives the other person.
    #[serde(default)]
    pub peer: Option<String>,
    /// The id of the message pinned last (Talk's `lastPinnedId`); 0: none is pinned, or the server
    /// has no pinning.
    #[serde(default)]
    pub last_pinned: i64,
    /// It asks who comes by the link for a password.
    #[serde(default)]
    pub has_password: bool,
    /// When the waiting room ends (seconds since 1970); 0: when it is taken off.
    #[serde(default)]
    pub lobby_until: i64,
    /// How long after it was written a message goes, in seconds; 0: never.
    #[serde(default)]
    pub expire_after: u32,
    /// Only moderators write to everyone at once ([`MentionAll::of_room`]).
    #[serde(default)]
    pub mentions_moderators: bool,
    /// Who finds it and joins it without being added.
    #[serde(default)]
    pub open_to: OpenTo,
    /// What its server makes of it, as bits ([`TalkRoom::preserved`], [`TalkRoom::classified`],
    /// [`TalkRoom::announcement`]).
    #[serde(default)]
    pub attributes: u32,
    /// It was a conversation of two, whose other person is no longer there (type 5).
    #[serde(default)]
    pub former: bool,
    /// What it belongs to, when it is another thing's.
    #[serde(default)]
    pub bound: Option<Bound>,
    /// What the user may do in it, as bits; 0: what everyone may, or the server doesn't say
    /// ([`TalkRoom::can_write`]).
    #[serde(default)]
    pub permissions: u32,
    /// Messages of the user's wait there to be sent later; above 0, their number isn't sure.
    #[serde(default)]
    pub scheduled: u32,
    /// The version of its avatar, which changes with it; empty: the server doesn't say
    /// ([`TalkRoom::pictured`]).
    #[serde(default)]
    pub avatar: String,
    /// Its avatar was chosen, and isn't the drawing of its kind.
    #[serde(default)]
    pub custom_avatar: bool,
}

impl TalkRoom {
    /// Show a setting as made, before the server says so. Hiding, pinning and reminders change
    /// nothing of a room's own fields.
    pub fn apply(&mut self, s: &ChatSetting) {
        match s {
            ChatSetting::Read => {
                self.unread = 0;
                self.mentioned = false;
            }
            ChatSetting::Unread => self.unread = self.unread.max(1),
            ChatSetting::ReadUpTo { message, .. } => {
                if let Ok(id) = message.parse::<i64>() {
                    self.last_read = id;
                }
                self.unread = self.unread.max(1);
            }
            ChatSetting::Favorite(on) => self.favorite = *on,
            ChatSetting::Notify(l) => self.notification_level = l.talk(),
            ChatSetting::Calls(on) => self.notify_calls = *on,
            ChatSetting::MuteUntil(at) => self.muted_until = (*at).max(0),
            ChatSetting::Archived(on) => self.archived = *on,
            ChatSetting::Name(n) => self.name = n.clone(),
            ChatSetting::Description(d) => self.description = clean_description(d),
            ChatSetting::ReadTo { .. } | ChatSetting::Hidden(_) | ChatSetting::Pin { .. } | ChatSetting::Remind { .. } => {}
        }
    }

    /// The user can rename the room, change its description and pin messages: owner, moderator or
    /// guest moderator.
    pub fn moderates(&self) -> bool {
        matches!(self.participant_type, 1 | 2 | 6)
    }

    /// How the room tells of its news.
    pub fn level(&self) -> NotifyLevel {
        NotifyLevel::of_talk(self.notification_level)
    }
}

/// An invitation to a room of another server, waiting for an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkInvitation {
    pub id: i64,
    pub server: String,
    pub room: String,
    pub inviter: String,
    pub remote_token: String,
}

/// A room just made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkCreated {
    pub token: String,
    pub name: String,
    pub link: String,
}

/// The most people the server's suggestions of a mention keep.
pub const MAX_SUGGESTIONS: usize = 20;
/// The longest id of a mention, in bytes: it is written between quotes in the text sent.
pub const MAX_MENTION_ID: usize = 255;

/// Someone the server suggests to @mention in a room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkSuggestion {
    /// What goes between the quotes of `@"…"`: never empty, no `"`, no control character, at most
    /// [`MAX_MENTION_ID`] bytes ([`mention_id_ok`]).
    pub id: String,
    /// The name, on one line.
    pub name: String,
    /// What it is: `users`, `guests`, `federated_users` or `calls` (everyone).
    pub source: String,
}

/// Whether `id` can be written as `@"id"` in a message: not empty, no `"`, no control character,
/// at most [`MAX_MENTION_ID`] bytes.
pub fn mention_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_MENTION_ID && !id.chars().any(|c| c == '"' || c.is_control())
}

/// An object a message's text points to (`{file}`, `{mention-user1}`): its key in the text and
/// what Talk says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichObject {
    pub key: String,
    pub kind: String,
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub link: Option<String>,
    pub size: Option<u64>,
    pub mime: Option<String>,
    pub server: Option<String>,
    /// The server says it has a preview of the file (`preview-available` is `yes`).
    #[serde(default)]
    pub preview: bool,
    /// The file's shape as an image, when the server says it (whole numbers from 1 to
    /// [`MAX_SIDE`]; anything else is none).
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    /// The share asks that the file not be saved (`hide-download`).
    #[serde(default)]
    pub no_save: bool,
}

/// The longest side of an image's shape taken from a message: a bigger number, or none, is not
/// a shape.
pub const MAX_SIDE: u32 = 65_535;
/// How big a shared image's preview is asked for, on a side: the thumbnails of the conversations'
/// screen.
pub const PREVIEW_SIDE: u32 = 480;
/// The most bytes a preview's answer is read for: 2 MiB.
pub const PREVIEW_MAX: usize = 2 << 20;
/// The most previews being asked of a server at once, for an account.
pub const PREVIEWS_AT_ONCE: usize = 2;

/// Whether `id` could be the number of a file on the server: one to nineteen digits (it goes
/// into an address).
pub fn file_number_ok(id: &str) -> bool {
    (1..=19).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// What a shared file's preview may be asked for from a message's object: the object is a file
/// of the user's own server (it names none), the server says it has a preview, it is an image
/// and its number is plain. The shape is its `width` and `height` when both are given.
pub fn preview_of(o: &RichObject) -> Option<super::teams::SharedPreview> {
    let image = o.mime.as_deref().is_some_and(|m| m.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("image/")));
    if o.kind != "file" || o.server.is_some() || !o.preview || !image || !file_number_ok(&o.id) {
        return None;
    }
    Some(match (o.width, o.height) {
        (Some(width @ 1..=MAX_SIDE), Some(height @ 1..=MAX_SIDE)) => super::teams::SharedPreview { width, height },
        _ => super::teams::SharedPreview::default(),
    })
}

#[cfg(test)]
mod tests;
