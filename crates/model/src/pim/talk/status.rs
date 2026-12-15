// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The presence of the people of a Talk conversation, as Nextcloud's user status says it: a kind
//! (online, away, do not disturb, invisible), an icon and a message that may clear itself at a
//! given time. Pure: no clock (the caller says what time it is), so it builds for wasm.

use serde::{Deserialize, Serialize};

use super::super::teams::{Presence, Sender};
use crate::dates;

/// The most characters of a status message kept.
pub const STATUS_TEXT: usize = 100;
/// The most characters of a status icon kept (an emoji, with its joiners).
pub const STATUS_ICON: usize = 8;
/// The most participants of a conversation read for their presence.
pub const MAX_PEOPLE: usize = 100;
/// The farthest a status message may be told to clear itself, in seconds: 400 days.
pub const CLEAR_MAX_SECS: i64 = 400 * 86_400;
/// The most characters of a status message sent (the server's own limit).
pub const SET_TEXT: usize = 80;
/// The most predefined statuses kept.
pub const MAX_PREDEFINED: usize = 50;

/// What someone's status says of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusKind {
    #[default]
    Online,
    Away,
    Dnd,
    Busy,
    Invisible,
    Offline,
}

impl StatusKind {
    /// The kind the server's `status` word names; `None` for a word it doesn't know (no dot is
    /// drawn for it: "offline" is never made up).
    pub fn of_server(s: &str) -> Option<StatusKind> {
        match s {
            "online" => Some(StatusKind::Online),
            "away" => Some(StatusKind::Away),
            "dnd" => Some(StatusKind::Dnd),
            "busy" => Some(StatusKind::Busy),
            "invisible" => Some(StatusKind::Invisible),
            "offline" => Some(StatusKind::Offline),
            _ => None,
        }
    }

    /// The word the server is sent for this kind.
    pub fn code(self) -> &'static str {
        match self {
            StatusKind::Online => "online",
            StatusKind::Away => "away",
            StatusKind::Dnd => "dnd",
            StatusKind::Busy => "busy",
            StatusKind::Invisible => "invisible",
            StatusKind::Offline => "offline",
        }
    }

    /// The user can choose it for themselves.
    pub fn settable(self) -> bool {
        matches!(self, StatusKind::Online | StatusKind::Away | StatusKind::Dnd | StatusKind::Invisible)
    }

    /// How it is drawn: a dot of the same colours as Teams'.
    pub fn presence(self) -> Presence {
        match self {
            StatusKind::Online => Presence::Available,
            StatusKind::Away => Presence::Away,
            StatusKind::Dnd => Presence::DoNotDisturb,
            StatusKind::Busy => Presence::Busy,
            StatusKind::Invisible | StatusKind::Offline => Presence::Offline,
        }
    }
}

/// Someone's status: its kind, and the message beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkStatus {
    pub kind: StatusKind,
    /// The message's icon, at most [`STATUS_ICON`] characters; empty for none.
    pub icon: String,
    /// The message, on one line, at most [`STATUS_TEXT`] characters.
    pub message: String,
    /// When the message clears itself, in seconds since 1970; 0: never.
    pub clear_at: i64,
}

impl TalkStatus {
    /// The icon and the text of the message at time `now` (seconds since 1970); `None` for an
    /// empty message, or one whose time is past (the server may still say it).
    pub fn shown_message(&self, now: i64) -> Option<(&str, &str)> {
        let expired = self.clear_at > 0 && self.clear_at <= now;
        (!self.message.is_empty() && !expired).then_some((self.icon.as_str(), self.message.as_str()))
    }
}

/// A participant of a conversation, and their status when the server gives one. A guest never
/// has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkPerson {
    pub who: Sender,
    pub status: Option<TalkStatus>,
}

/// When a status message clears itself, as the user or the server's predefined statuses say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClearAfter {
    Never,
    /// This many minutes from now.
    Minutes(u32),
    /// At the next local midnight.
    Today,
    /// At the next Monday's local midnight.
    Week,
}

impl ClearAfter {
    /// The time it names, seconds since 1970, with `clock` saying what time it is and where; 0
    /// for [`ClearAfter::Never`]. "Today" is the next local midnight, "this week" the next Monday
    /// at 00:00 local (a Sunday: the next day), each by the calendar of the clock's zone.
    pub fn at(self, clock: &dates::Clock) -> i64 {
        match self {
            ClearAfter::Never => 0,
            ClearAfter::Minutes(n) => clock.now.saturating_add(i64::from(n).saturating_mul(60)),
            ClearAfter::Today => clock.midnight(clock.local_day(clock.now).saturating_add(1)),
            ClearAfter::Week => {
                let day = clock.local_day(clock.now);
                // 1970-01-01 was a Thursday: a day `d` is a Monday when `(d + 3) mod 7 == 0`.
                let since_monday = day.saturating_add(3).rem_euclid(7);
                clock.midnight(day.saturating_add(7 - since_monday))
            }
        }
    }
}

/// The user's own status as the server has it, and whether they chose it themselves (a status
/// the heartbeat made isn't one).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkOwn {
    pub status: TalkStatus,
    pub user_defined: bool,
}

/// A message the server offers ready made ("In a meeting"); `id` is 1 to 64 characters of
/// `A-Za-z0-9_-`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predefined {
    pub id: String,
    pub icon: String,
    pub message: String,
    pub clear: ClearAfter,
}

impl Predefined {
    /// Whether `id` can name a predefined message in a request: 1 to 64 characters of
    /// `A-Za-z0-9_-`.
    pub fn valid_id(id: &str) -> bool {
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }
}

/// What the user changes of their own status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusChange {
    /// Be online, away, do not disturb or invisible (a kind that is not
    /// [`settable`](StatusKind::settable) is refused).
    Kind(StatusKind),
    /// A predefined message, clearing itself at `clear_at` (0: never).
    Predefined { id: String, clear_at: i64 },
    /// A message of one's own, clearing itself at `clear_at` (0: never).
    Custom { icon: String, text: String, clear_at: i64 },
    /// Take the message away.
    ClearMessage,
}
