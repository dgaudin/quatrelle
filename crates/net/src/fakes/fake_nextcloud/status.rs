// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's user status app: what each user's status is. A conversation of two says
//! the other's status when it is asked for (`includeStatus=1`), and so does the list of a
//! conversation's participants; a guest never has one. With [`Statuses::app`] off the server
//! doesn't have the app: its capabilities don't say so.

use std::collections::BTreeMap;

/// One user's status, as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserStatus {
    /// `online`, `away`, `dnd`, `invisible` or `offline`.
    pub status: String,
    pub icon: String,
    pub message: String,
    /// When the message clears itself, seconds since 1970; 0: never.
    pub clear_at: i64,
    /// The user chose the status (not the heartbeat).
    pub user_defined: bool,
}

/// What the fake keeps of the user status app.
#[derive(Clone, Debug)]
pub struct Statuses {
    /// The app is installed.
    pub app: bool,
    /// Each user's status, by id.
    pub users: BTreeMap<String, UserStatus>,
}

impl Default for Statuses {
    fn default() -> Statuses {
        Statuses { app: true, users: BTreeMap::new() }
    }
}

impl Statuses {
    /// The status fields of `user` as Talk writes them in a room or a participant, when there is
    /// a status to say.
    pub(super) fn fields(&self, user: &str) -> serde_json::Map<String, serde_json::Value> {
        let mut out = serde_json::Map::new();
        if let Some(s) = self.users.get(user) {
            out.insert("status".into(), s.status.clone().into());
            if !s.icon.is_empty() {
                out.insert("statusIcon".into(), s.icon.clone().into());
            }
            if !s.message.is_empty() {
                out.insert("statusMessage".into(), s.message.clone().into());
            }
            if s.clear_at > 0 {
                out.insert("statusClearAt".into(), s.clear_at.into());
            }
        }
        out
    }
}
