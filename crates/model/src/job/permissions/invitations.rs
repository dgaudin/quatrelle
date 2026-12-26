// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Calendars shared with the account's owner that wait for their answer: a CalendarServer-like
//! server holds an invitation until it's accepted; others show the calendar at once.

use serde::{Deserialize, Serialize};

/// The most invitations read at once.
pub const MAX_SHARE_INVITATIONS: usize = 20;

/// Said when the server no longer holds an invitation as it was shown.
pub const INVITATION_CHANGED: &str = "this invitation changed on the server meanwhile: look at it again";

/// A calendar someone shares with the account's owner, held by the server until they answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInvitation {
    /// The invitation's id, and the shared calendar's address: both given back as they are.
    pub uid: String,
    pub host: String,
    /// The address invited, as the server wrote it.
    pub to: String,
    /// Who shares it: their name (maybe empty) and their address, or how the server names them.
    pub from: String,
    pub address: String,
    /// The calendar's name; empty when the server doesn't say it.
    pub calendar: String,
    /// It could be changed too, not only read.
    pub write: bool,
}

/// The answer given to an invitation, as it was when the person was shown it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareAnswer {
    pub to: ShareInvitation,
    pub accept: bool,
}

/// The invitations a server holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareInvitations {
    pub waiting: Vec<ShareInvitation>,
    /// There were more than [`MAX_SHARE_INVITATIONS`].
    #[serde(default)]
    pub more: bool,
    /// Some couldn't be read.
    #[serde(default)]
    pub unread: usize,
    /// The server holds none, ever: a calendar shared there shows by itself.
    #[serde(default)]
    pub by_itself: bool,
}
