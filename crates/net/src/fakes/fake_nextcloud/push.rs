// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's Client Push (notify_push), its HTTP side: the capabilities announce it
//! (`notify_push`, with its two addresses) when it is on, and `POST /apps/notify_push/pre_auth`
//! hands a signed-in user a new token each time, which the server notes ([`Server::push_tokens`]).
//!
//! A test can make the announced addresses others (another host, `ws://` on an `https` server,
//! anything at all), and the token's answer another status (a redirect with its `Location`, a
//! 401) or another body (too long, blank, two words).

use super::*;

/// The fake's Client Push.
#[derive(Clone, Debug, Default)]
pub struct FakePush {
    /// The server has Client Push: its capabilities say so, and its token is handed out.
    pub on: bool,
    /// The WebSocket's address announced, in place of `{ws-base}/push/ws` (`ws://127.0.0.1:<port>`).
    pub websocket: Option<String>,
    /// The token's address announced, in place of `{base}/apps/notify_push/pre_auth`.
    pub pre_auth: Option<String>,
    /// The status the token's request gets; 0: 200 and a new token.
    pub pre_auth_status: u16,
    /// The `Location` that answer carries (a redirect's).
    pub pre_auth_location: Option<String>,
    /// That answer's body, in place of a new token (with 200 when `pre_auth_status` is 0).
    pub pre_auth_body: Option<String>,
    /// The tokens handed out, in order. Each is good for one connection.
    pub tokens: Vec<String>,
}

/// The token's path, after the path the server is installed under.
pub(super) const PRE_AUTH: &str = "/apps/notify_push/pre_auth";

impl Data {
    /// What the capabilities say of Client Push (`notify_push`), when it is on.
    pub(super) fn push_caps(&self) -> Option<Value> {
        if !self.push.on {
            return None;
        }
        let ws_base = self.base.replacen("http://", "ws://", 1);
        let websocket = self.push.websocket.clone().unwrap_or_else(|| format!("{ws_base}/push/ws"));
        let pre_auth = self.push.pre_auth.clone().unwrap_or_else(|| format!("{}{}{PRE_AUTH}", self.base, self.under));
        Some(json!({"type": ["files", "activities", "notifications"], "endpoints": {"websocket": websocket, "pre_auth": pre_auth}}))
    }

    /// `POST /apps/notify_push/pre_auth`: a new token, as plain text, for a signed-in user who
    /// came through the CSRF check (`OCS-APIRequest: true`), as a set status or body says.
    pub(super) fn pre_auth(&mut self, who: Who, ocs_request: bool) -> (u16, Value) {
        if !self.push.on {
            return (404, json!({"message": "Page not found"}));
        }
        if !ocs_request {
            return (412, json!({"message": "CSRF check failed"}));
        }
        if self.push.pre_auth_status != 0 {
            if let Some(location) = &self.push.pre_auth_location {
                self.headers_out.push(("Location".into(), location.clone()));
            }
            let body = self.push.pre_auth_body.clone().unwrap_or_default();
            self.raw_out = Some(("text/plain; charset=utf-8".into(), body.into_bytes()));
            return (self.push.pre_auth_status, Value::Null);
        }
        if !who.signed() {
            return (401, Value::Null);
        }
        let body = match &self.push.pre_auth_body {
            Some(body) => body.clone(),
            None => {
                let token = format!("push-token-{:04}", self.push.tokens.len() + 1);
                self.push.tokens.push(token.clone());
                token
            }
        };
        self.raw_out = Some(("text/plain; charset=utf-8".into(), body.into_bytes()));
        (200, Value::Null)
    }
}

impl Server {
    /// The Client Push tokens handed out, in order; each is good for one connection.
    pub fn push_tokens(&self) -> Vec<String> {
        self.data.lock().unwrap().push.tokens.clone()
    }
}
