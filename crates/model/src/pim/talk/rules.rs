// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a Talk conversation its moderators change: guests, a password, read-only, the
//! waiting room, how long messages last, who writes to everyone, whom it is open to
//! ([`RoomRule`]); which of them a conversation has and can be changed from here ([`rules_of`]), and
//! why one wasn't ([`RuleError`]). Pure, so it builds for wasm.
//!
//! **One rule for everyone**: the window draws, the command takes and an agent is asked by what
//! [`rules_of`] says and [`Rules::check`] lets through, nothing else decides. It only saves a refusal
//! the server would make: a right the server announced is a hint, its refusal stands.
//!
//! What is hostile here: the flags and dates of a room are its server's, any number at all. A bit
//! not known says nothing. A password is a [`Secret`]: its `Debug` and what it serializes to are
//! redacted. The server's own words are kept for one thing only, why a password is refused (its
//! documentation asks for it), cut and cleaned by [`refused_words`].

use serde::{Deserialize, Serialize};

use super::super::teams::{ChatKind, check_ahead, short_line};
use super::TalkRoom;
use crate::NextcloudCaps;
use crate::job::Secret;

/// The longest password of a conversation, in characters.
pub const ROOM_PASSWORD: usize = 255;
/// The longest a server's words about a password are, in characters.
pub const PASSWORD_WORDS: usize = 200;
/// How long messages last, in seconds, as they are offered; 0: they stay.
pub const EXPIRE_CHOICES: [u32; 6] = [3_600, 28_800, 86_400, 604_800, 2_419_200, 0];
/// The longest messages can be told to last: a year.
pub const EXPIRE_MAX: u32 = 366 * 86_400;
/// The description's length on a server that doesn't say, in characters.
pub const DESCRIPTION_DEFAULT: u32 = 500;

/// Only a moderator changes it.
pub const RULE_MODERATOR: &str = "Only a moderator can change this";
/// The administrator of the server keeps it as it is.
pub const RULE_FORCED: &str = "Set by the server's administrator";
/// The conversation is one its server keeps as it is.
pub const RULE_PROTECTED: &str = "Kept as it is: this conversation is protected";
/// The conversation is a calendar event's, which names and describes it.
pub const RULE_NAME_FOLLOWS: &str = "Its name follows the calendar";
pub const RULE_TEXT_FOLLOWS: &str = "Its description follows the calendar";
/// Open to guests, a conversation of this server has a password.
pub const RULE_PASSWORD: &str = "This server wants a password here";
/// Why a password was refused, `{words}` the server's ([`refused_words`]).
pub const RULE_PASSWORD_REFUSED: &str = "The server refused this password: “{words}”";
/// Any other refusal.
pub const RULE_NOT_TAKEN: &str = "The server didn't take this change";
/// A time that is past, or too far.
pub const TIME_AHEAD: &str = "Pick a time in the future.";
/// Nothing is asked without the network.
pub const TALK_AWAY: &str = "Nextcloud can't be reached right now";
/// The conversation is gone.
pub const ROOM_GONE: &str = "This conversation is no longer there";

/// Every sentence said of the settings of a conversation.
pub const RULE_SAID: [&str; 11] = [
    RULE_MODERATOR,
    RULE_FORCED,
    RULE_PROTECTED,
    RULE_NAME_FOLLOWS,
    RULE_TEXT_FOLLOWS,
    RULE_PASSWORD,
    RULE_PASSWORD_REFUSED,
    RULE_NOT_TAKEN,
    TIME_AHEAD,
    TALK_AWAY,
    ROOM_GONE,
];

/// The bits of [`TalkRoom::attributes`] that say something here.
const PRESERVED: u32 = 2;
const CLASSIFIED: u32 = 4;
const ANNOUNCEMENT: u32 = 16;
/// The bit of [`TalkRoom::permissions`] that lets messages be written and files shared.
const MAY_WRITE: u32 = 128;

/// Who finds a conversation and joins it without being added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenTo {
    /// Nobody: its participants only.
    #[default]
    Participants,
    /// The accounts of its server.
    Users,
    /// These, and the accounts made for guests by the server's Guests app.
    Everyone,
}

impl OpenTo {
    pub const ALL: [OpenTo; 3] = [OpenTo::Participants, OpenTo::Users, OpenTo::Everyone];

    /// Talk's number for it (`scope`, `listable`).
    pub fn scope(self) -> u8 {
        match self {
            OpenTo::Participants => 0,
            OpenTo::Users => 1,
            OpenTo::Everyone => 2,
        }
    }

    /// What Talk's number says; another is taken for the closed one.
    pub fn of_scope(scope: i64) -> OpenTo {
        OpenTo::ALL.into_iter().find(|o| i64::from(o.scope()) == scope).unwrap_or_default()
    }

    /// The word the commands take it by.
    pub fn code(self) -> &'static str {
        match self {
            OpenTo::Participants => "participants",
            OpenTo::Users => "users",
            OpenTo::Everyone => "everyone",
        }
    }

    pub fn of_code(code: &str) -> Option<OpenTo> {
        OpenTo::ALL.into_iter().find(|o| o.code() == code)
    }
}

/// Who can write to everyone at once (`@all`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MentionAll {
    #[default]
    Everyone,
    Moderators,
}

impl MentionAll {
    pub const ALL: [MentionAll; 2] = [MentionAll::Everyone, MentionAll::Moderators];

    /// What a room says of it ([`TalkRoom::mentions_moderators`]).
    pub fn of_room(room: &TalkRoom) -> MentionAll {
        if room.mentions_moderators { MentionAll::Moderators } else { MentionAll::Everyone }
    }

    /// Talk's number for it (`mentionPermissions`).
    pub fn number(self) -> u8 {
        match self {
            MentionAll::Everyone => 0,
            MentionAll::Moderators => 1,
        }
    }

    /// The word the commands take it by.
    pub fn code(self) -> &'static str {
        match self {
            MentionAll::Everyone => "all",
            MentionAll::Moderators => "moderators",
        }
    }

    pub fn of_code(code: &str) -> Option<MentionAll> {
        MentionAll::ALL.into_iter().find(|m| m.code() == code)
    }
}

/// What a conversation belongs to, when it is another thing's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Bound {
    /// An event of a calendar.
    Event,
    /// A file, whose readers talk about it.
    File,
    /// A conversation it is a small group of.
    Breakout,
    /// Something else, which changes nothing here.
    Other,
}

impl Bound {
    /// What Talk's `objectType` says; none for a conversation of its own.
    pub fn of(object_type: &str) -> Option<Bound> {
        match object_type {
            "" => None,
            "event" => Some(Bound::Event),
            "file" => Some(Bound::File),
            "room" => Some(Bound::Breakout),
            _ => Some(Bound::Other),
        }
    }
}

impl TalkRoom {
    /// Its server keeps it from being deleted, and its guests and openness as they are.
    pub fn preserved(&self) -> bool {
        self.attributes & PRESERVED != 0
    }

    /// Its server locks it for what is confidential.
    pub fn classified(&self) -> bool {
        self.attributes & CLASSIFIED != 0
    }

    /// Its administrators announce there, to everyone.
    pub fn announcement(&self) -> bool {
        self.attributes & ANNOUNCEMENT != 0
    }

    /// Whether the user can write in it: not read-only and, on a server that says who may
    /// (`by_permission`, its `chat-permission`), among those who may. A room that says nothing of it
    /// (0) lets them. The waiting room is another matter.
    pub fn can_write(&self, by_permission: bool) -> bool {
        let may = !by_permission || self.permissions == 0 || self.permissions & MAY_WRITE != 0;
        !self.read_only && may
    }
}

/// A setting of a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleKey {
    Name,
    Description,
    Guests,
    Password,
    ReadOnly,
    Lobby,
    Expire,
    MentionAll,
    OpenTo,
}

impl RuleKey {
    /// In the order they are shown.
    pub const ALL: [RuleKey; 9] = [
        RuleKey::Name,
        RuleKey::Description,
        RuleKey::Guests,
        RuleKey::Password,
        RuleKey::OpenTo,
        RuleKey::ReadOnly,
        RuleKey::Lobby,
        RuleKey::Expire,
        RuleKey::MentionAll,
    ];
}

/// A change of one setting. The name and the description are changed as they always were
/// ([`ChatSetting`](super::super::teams::ChatSetting)).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoomRule {
    /// Anyone with the link can join, without an account; `password`: what they are asked for.
    Guests {
        on: bool,
        password: Option<Secret>,
    },
    /// The password asked of who comes by the link; none: taken off.
    Password(Option<Secret>),
    /// Nobody writes or calls.
    ReadOnly(bool),
    /// Only moderators come in, until `until` (seconds since 1970; 0: until it is taken off).
    Lobby {
        on: bool,
        until: i64,
    },
    /// A message goes this many seconds after it was written; 0: never.
    Expire(u32),
    MentionAll(MentionAll),
    OpenTo(OpenTo),
}

impl RoomRule {
    /// The setting it changes.
    pub fn key(&self) -> RuleKey {
        match self {
            RoomRule::Guests { .. } => RuleKey::Guests,
            RoomRule::Password(_) => RuleKey::Password,
            RoomRule::ReadOnly(_) => RuleKey::ReadOnly,
            RoomRule::Lobby { .. } => RuleKey::Lobby,
            RoomRule::Expire(_) => RuleKey::Expire,
            RoomRule::MentionAll(_) => RuleKey::MentionAll,
            RoomRule::OpenTo(_) => RuleKey::OpenTo,
        }
    }
}

/// What keeps a setting as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedBy {
    NotModerator,
    /// The server protects the conversation.
    Protected,
    /// Its calendar event names and describes it.
    Calendar,
}

/// Whether a setting is one of a conversation's, and can be changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleState {
    /// This conversation has no such setting, or its server can't change it: not shown.
    #[default]
    Absent,
    /// Shown as it is, with why.
    Fixed(FixedBy),
    Possible,
}

/// The settings of a conversation, as [`rules_of`] says them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub name: RuleState,
    pub description: RuleState,
    pub guests: RuleState,
    pub password: RuleState,
    pub read_only: RuleState,
    pub lobby: RuleState,
    pub expire: RuleState,
    pub mention_all: RuleState,
    pub open_to: RuleState,
    /// The server wants a password on a conversation guests can join.
    pub password_needed: bool,
}

/// Which settings `room` has on a server of `caps`, and which the user can change.
///
/// * None on another server: no call about them goes there.
/// * A group's conversation, open to guests or not, has them all. A conversation of two only says
///   how long its messages last; the note to oneself, that, its name and its description. One of two
///   whose other person left has none.
/// * What the server lacks is absent; so is the password of a conversation guests can't join, and
///   the guests and the waiting room of a small group of another conversation (they are its own).
/// * A protected conversation keeps its guests and whom it is open to; one of announcements, whom it
///   is open to. An event names and describes its conversation.
/// * Who doesn't moderate it changes nothing.
pub fn rules_of(room: &TalkRoom, caps: &NextcloudCaps) -> Rules {
    if room.federated || room.former {
        return Rules::default();
    }
    let group = matches!(room.kind, ChatKind::Group | ChatKind::Public);
    let note = room.kind == ChatKind::NoteToSelf;
    let two = room.kind == ChatKind::OneOnOne;
    let breakout = room.bound == Some(Bound::Breakout);
    let calendar = (room.bound == Some(Bound::Event)).then_some(FixedBy::Calendar);
    let protected = (room.preserved() || room.classified()).then_some(FixedBy::Protected);
    let state = |has: bool, fixed: Option<FixedBy>| {
        let fixed = if room.moderates() { fixed } else { Some(FixedBy::NotModerator) };
        match fixed {
            _ if !has => RuleState::Absent,
            Some(by) => RuleState::Fixed(by),
            None => RuleState::Possible,
        }
    };
    Rules {
        name: state(group || note, calendar),
        description: state(caps.room_description && (group || note), calendar),
        guests: state(group && !breakout, protected),
        password: state(room.kind == ChatKind::Public, None),
        read_only: state(caps.read_only_rooms && group, None),
        lobby: state(caps.lobby && group && !breakout, None),
        expire: state(caps.expiration && (group || note || two), None),
        mention_all: state(caps.mention_rules && group, None),
        open_to: state(caps.open_rooms && group, protected.or(room.announcement().then_some(FixedBy::Protected))),
        password_needed: caps.force_passwords,
    }
}

impl Rules {
    pub fn of(&self, key: RuleKey) -> RuleState {
        match key {
            RuleKey::Name => self.name,
            RuleKey::Description => self.description,
            RuleKey::Guests => self.guests,
            RuleKey::Password => self.password,
            RuleKey::ReadOnly => self.read_only,
            RuleKey::Lobby => self.lobby,
            RuleKey::Expire => self.expire,
            RuleKey::MentionAll => self.mention_all,
            RuleKey::OpenTo => self.open_to,
        }
    }

    /// Whether there is anything to change: the window is offered then only.
    pub fn any(&self) -> bool {
        RuleKey::ALL.into_iter().any(|k| self.of(k) == RuleState::Possible)
    }

    /// Whether `rule` can be asked for at `now` (seconds since 1970): a setting this conversation
    /// has and the user can change, with what the server wants and within the bounds of this file.
    pub fn check(&self, rule: &RoomRule, now: i64) -> Result<(), RuleError> {
        match self.of(rule.key()) {
            RuleState::Possible => {}
            RuleState::Absent | RuleState::Fixed(FixedBy::Calendar) => return Err(RuleError::Kind),
            RuleState::Fixed(FixedBy::NotModerator) => return Err(RuleError::NotModerator),
            RuleState::Fixed(FixedBy::Protected) => return Err(RuleError::Preserved),
        }
        let refused = Err(RuleError::Refused { status: 0 });
        match rule {
            RoomRule::Guests { on: true, password } | RoomRule::Password(password) => match password.as_ref().map(|p| p.0.chars().count()) {
                None | Some(0) if self.password_needed => Err(RuleError::PasswordNeeded),
                Some(0) => refused,
                Some(n) if n > ROOM_PASSWORD => refused,
                _ => Ok(()),
            },
            // Closing it takes no password.
            RoomRule::Guests { on: false, password: Some(_) } => refused,
            RoomRule::Lobby { on: true, until } if *until != 0 => check_ahead(*until, now).map(|_| ()).map_err(|_| RuleError::Time),
            RoomRule::Expire(secs) if *secs > EXPIRE_MAX => refused,
            RoomRule::Guests { .. }
            | RoomRule::Lobby { .. }
            | RoomRule::Expire(_)
            | RoomRule::ReadOnly(_)
            | RoomRule::MentionAll(_)
            | RoomRule::OpenTo(_) => Ok(()),
        }
    }
}

impl FixedBy {
    /// The sentence said beside the setting `key`, in English (the interface translates it).
    pub fn said(self, key: RuleKey) -> &'static str {
        match self {
            FixedBy::NotModerator => RULE_MODERATOR,
            FixedBy::Protected => RULE_PROTECTED,
            FixedBy::Calendar if key == RuleKey::Description => RULE_TEXT_FOLLOWS,
            FixedBy::Calendar => RULE_NAME_FOLLOWS,
        }
    }
}

/// Why a setting wasn't changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum RuleError {
    NotModerator,
    /// The administrator of the server sets it.
    Forced,
    /// The server protects the conversation.
    Preserved,
    /// Not a setting of this sort of conversation.
    Kind,
    /// The waiting room would end in the past, or too far.
    Time,
    PasswordNeeded,
    /// `words`: the server's, as [`refused_words`] makes them; may be empty.
    PasswordRefused {
        words: String,
    },
    /// The server can't be reached: nothing was asked.
    Offline,
    Gone,
    /// 0: refused here, before anything was asked.
    Refused {
        status: u16,
    },
}

impl RuleError {
    /// What a refusal of the server's says of a change of `key`: its status, its word (`error`; may
    /// be empty) and, for a password alone, what it says of it (`message`), cleaned here.
    pub fn of_refusal(key: RuleKey, status: u16, word: &str, message: &str) -> RuleError {
        let password = || RuleError::PasswordRefused { words: refused_words(message) };
        match (word, key, status) {
            ("forced", ..) => RuleError::Forced,
            ("preserved" | "classified", ..) => RuleError::Preserved,
            ("password", RuleKey::Guests | RuleKey::Password, _) | ("value", RuleKey::Password, _) => password(),
            ("type" | "object" | "breakout-room" | "event", ..) => RuleError::Kind,
            (_, _, 403) => RuleError::NotModerator,
            (_, _, 404) => RuleError::Gone,
            _ => RuleError::Refused { status },
        }
    }

    /// The sentence said of it, in English (the interface translates it);
    /// [`RULE_PASSWORD_REFUSED`] has a place for its `words`.
    pub fn said(&self) -> &'static str {
        match self {
            RuleError::NotModerator => RULE_MODERATOR,
            RuleError::Forced => RULE_FORCED,
            RuleError::Preserved => RULE_PROTECTED,
            RuleError::Time => TIME_AHEAD,
            RuleError::PasswordNeeded => RULE_PASSWORD,
            RuleError::PasswordRefused { words } if !words.is_empty() => RULE_PASSWORD_REFUSED,
            RuleError::Offline => TALK_AWAY,
            RuleError::Gone => ROOM_GONE,
            RuleError::Kind | RuleError::PasswordRefused { .. } | RuleError::Refused { .. } => RULE_NOT_TAKEN,
        }
    }
}

/// What a server says of a password it refuses, as it can be shown between quotes: on one line,
/// without control, direction or invisible characters, at most [`PASSWORD_WORDS`] characters.
pub fn refused_words(raw: &str) -> String {
    short_line(raw, PASSWORD_WORDS)
}

#[cfg(test)]
mod tests;
