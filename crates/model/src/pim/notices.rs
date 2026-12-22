// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting messages (iTIP) waiting for a calendar server that sends them itself (RFC 6638): the
//! organizer's invitation or change goes with the version the server stored, a cancellation once
//! the server deleted the meeting, and a guest's answer once it's known whether the server takes
//! it to the organizer itself (a meeting it put in the calendar) or Quatrelle mails it. And what
//! the meeting messages that came are weighed against: the version of each guest's answer
//! recorded, and the cancellations come before their invitation.

pub mod warnings;

use serde::{Deserialize, Serialize};

use crate::ical::CalEvent;

/// The most notices kept waiting for the server; past it, the oldest goes.
pub const MAX_NOTICES: usize = 500;

/// A meeting message waiting for the calendar server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub uid: String,
    /// `REQUEST` (an invitation), `UPDATE` (a change, sent as a `REQUEST` that says so),
    /// `CANCEL` or `REPLY`.
    pub method: String,
    /// A guest's answer (`ACCEPTED`, `TENTATIVE`, `DECLINED`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer: String,
    /// The meeting as it was (a cancelled or declined one is gone from the calendar), or the
    /// occurrence a cancellation names.
    #[serde(default)]
    pub event: CalEvent,
    /// The item to be deleted on the server first (empty: none).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub href: String,
    /// A guest's answer goes by mail whatever the server's copy says (the user's own copy was a
    /// guest's copy Quatrelle put there).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_mail: bool,
    /// The user's own words in a guest's answer: only a message from here carries them, so it
    /// goes by mail.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// The most guests' answers whose version is kept ([`AnswerStamp`]); past it, the oldest goes.
pub const MAX_ANSWER_STAMPS: usize = 2000;
/// The most cancellations kept for an invitation not in the calendar yet ([`EarlyCancel`]).
pub const MAX_EARLY_CANCELS: usize = 200;

/// Which of a guest's answers to the user's meeting the calendar has: when they wrote it
/// (`DTSTAMP`) and for which version (`SEQUENCE`). Their answers can come in any order (their
/// sources downloaded apart, or an old one sent again): one written before it changes nothing
/// (RFC 5546 §2.1.5).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerStamp {
    /// The meeting, and the occurrence the answer is for (`None`: all of it).
    pub uid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// The guest's address, lower case.
    pub guest: String,
    #[serde(default)]
    pub dtstamp: i64,
    #[serde(default)]
    pub sequence: u32,
}

impl AnswerStamp {
    /// Whether an answer written at `dtstamp` for version `sequence` came before this one: its
    /// `DTSTAMP` earlier (both known), else at the same one a lower `SEQUENCE`.
    pub fn after(&self, dtstamp: i64, sequence: u32) -> bool {
        if dtstamp > 0 && self.dtstamp > 0 && dtstamp != self.dtstamp {
            return dtstamp < self.dtstamp;
        }
        sequence < self.sequence
    }
}

/// An organizer's cancellation come before the invitation it calls off was put in the calendar
/// (the invitation waiting for the calendars, or its source coming later): kept, so the
/// invitation, once it's taken, doesn't put back what was cancelled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlyCancel {
    pub uid: String,
    /// The occurrences it calls off (empty: the whole meeting).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occurrences: Vec<i64>,
    /// Its version (`SEQUENCE`, `DTSTAMP`): an invitation newer than it stands.
    #[serde(default)]
    pub sequence: u32,
    #[serde(default)]
    pub dtstamp: i64,
    /// Who sent it (lower case): only the invitation's organizer cancels it.
    pub sender: String,
}
