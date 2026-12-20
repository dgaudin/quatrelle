// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting messages (iTIP) waiting for a calendar server that sends them itself (RFC 6638): the
//! organizer's invitation or change goes with the version the server stored, a cancellation once
//! the server deleted the meeting, and a guest's answer once it's known whether the server takes
//! it to the organizer itself (a meeting it put in the calendar) or Quatrelle mails it.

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
}
