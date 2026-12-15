// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's user status app: what each user's status is. A conversation of two says
//! the other's status when it is asked for (`includeStatus=1`), and so does the list of a
//! conversation's participants; a guest never has one. With [`Statuses::app`] off the server
//! doesn't have the app: its capabilities don't say so, and its routes are a 404.
//!
//! The user's own status is that of [`LOGIN`] (online, not chosen, until something says
//! otherwise): read, chosen, given a message (predefined or of their own), cleared of it, and
//! kept up by the heartbeat, which the fake notes (`heartbeats`) and which never undoes a status
//! the user chose.

use std::collections::BTreeMap;

use super::*;

/// The user status app's path.
const STATUS: &str = "/ocs/v2.php/apps/user_status/api/v1/";
/// The longest message the server takes.
const SET_TEXT: usize = 80;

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
    /// The `status` of every heartbeat it was sent, in order.
    pub heartbeats: Vec<String>,
    /// The ready-made messages it offers, as it writes each (`id`, `icon`, `message`, `clearAt`).
    pub predefined: Vec<Value>,
    /// The next this many requests to the app are answered "too many requests".
    pub busy: u16,
    /// The user's own status can't be read: this status answers it.
    pub own_fails: Option<u16>,
    /// The account has never had a status: the app is there, and reading it is a 404 with its
    /// OCS answer, as the real server does, until something writes one (a heartbeat, a choice).
    pub no_status_yet: bool,
    /// The own status leaves `statusIsUserDefined` out, as a server that doesn't have it does.
    pub omit_user_defined: bool,
}

impl Default for Statuses {
    fn default() -> Statuses {
        Statuses {
            app: true,
            users: BTreeMap::new(),
            heartbeats: Vec::new(),
            predefined: Vec::new(),
            busy: 0,
            own_fails: None,
            no_status_yet: false,
            omit_user_defined: false,
        }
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

fn own_json(s: &UserStatus, omit_user_defined: bool) -> Value {
    let some = |t: &str| if t.is_empty() { Value::Null } else { Value::String(t.into()) };
    let mut own = json!({
        "userId": LOGIN, "message": some(&s.message), "messageId": null, "messageIsPredefined": false, "icon": some(&s.icon),
        "clearAt": if s.clear_at > 0 { json!(s.clear_at) } else { Value::Null }, "status": s.status,
        "statusIsUserDefined": s.user_defined,
    });
    if omit_user_defined && let Some(map) = own.as_object_mut() {
        map.remove("statusIsUserDefined");
    }
    own
}

impl Data {
    /// Whether this path is the user status app's.
    pub(super) fn is_status(path: &str) -> bool {
        path.starts_with(STATUS)
    }

    /// The user's own status, `online` and not chosen until something says otherwise.
    pub(super) fn own(&mut self) -> &mut UserStatus {
        self.statuses.users.entry(LOGIN.into()).or_insert_with(|| UserStatus { status: "online".into(), ..UserStatus::default() })
    }

    /// A call to the user status app.
    pub(super) fn status_call(&mut self, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        if !self.statuses.app {
            return (404, json!({"message": "Page not found"}));
        }
        if self.statuses.busy > 0 {
            self.statuses.busy -= 1;
            self.headers_out.push(("Retry-After".into(), "7".into()));
            return ocs(429, json!({}));
        }
        let rest = path.strip_prefix(STATUS).unwrap_or_default();
        let sent = talk::form_pairs(body);
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let clear_at = get("clearAt").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        match (method, rest) {
            ("GET", "user_status") => match self.statuses.own_fails {
                Some(status) => ocs(status, json!({})),
                None if self.statuses.no_status_yet && !self.statuses.users.contains_key(LOGIN) => {
                    ocs(404, json!({"message": "No status for the current user"}))
                }
                None => {
                    let omit = self.statuses.omit_user_defined;
                    ocs(200, own_json(self.own(), omit))
                }
            },
            ("GET", "predefined_statuses") => ocs(200, Value::Array(self.statuses.predefined.clone())),
            ("PUT", "user_status/status") => match get("statusType") {
                Some(kind @ ("online" | "away" | "dnd" | "invisible" | "offline")) => {
                    let own = self.own();
                    (own.status, own.user_defined) = (kind.into(), true);
                    ocs(200, own_json(own, false))
                }
                _ => ocs(400, json!({})),
            },
            ("PUT", "user_status/message/predefined") => {
                let found = self.statuses.predefined.iter().find(|p| Some(p["id"].as_str().unwrap_or_default()) == get("messageId")).cloned();
                let Some(found) = found else { return ocs(400, json!({})) };
                let own = self.own();
                own.icon = found["icon"].as_str().unwrap_or_default().into();
                own.message = found["message"].as_str().unwrap_or_default().into();
                own.clear_at = clear_at;
                ocs(200, own_json(own, false))
            }
            ("PUT", "user_status/message/custom") => {
                let message = get("message").unwrap_or_default();
                if message.is_empty() || message.chars().count() > SET_TEXT {
                    return ocs(400, json!({}));
                }
                let (icon, message) = (get("statusIcon").unwrap_or_default().to_string(), message.to_string());
                let own = self.own();
                (own.icon, own.message, own.clear_at) = (icon, message, clear_at);
                ocs(200, own_json(own, false))
            }
            ("DELETE", "user_status/message") => {
                let own = self.own();
                (own.icon, own.message, own.clear_at) = (String::new(), String::new(), 0);
                ocs(200, json!([]))
            }
            ("PUT", "heartbeat") => {
                let Some(kind @ ("online" | "away")) = get("status") else { return ocs(400, json!({})) };
                self.statuses.heartbeats.push(kind.into());
                let own = self.own();
                // What the user chose is theirs: the heartbeat only says they are there.
                if !own.user_defined {
                    (own.status, own.user_defined) = (kind.into(), false);
                }
                ocs(200, own_json(own, false))
            }
            _ => ocs(404, json!({})),
        }
    }
}
