// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The presence of the people of a Talk conversation, as Nextcloud's user status says it: a kind
//! (online, away, do not disturb, invisible), an icon and a message that may clear itself at a
//! given time. Pure: no clock (the caller says what time it is), so it builds for wasm.

use serde::{Deserialize, Serialize};

use super::super::teams::{Presence, Sender};

/// The most characters of a status message kept.
pub const STATUS_TEXT: usize = 100;
/// The most characters of a status icon kept (an emoji, with its joiners).
pub const STATUS_ICON: usize = 8;
/// The most participants of a conversation read for their presence.
pub const MAX_PEOPLE: usize = 100;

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
