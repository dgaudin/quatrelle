// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Client Push (Nextcloud's notify_push): where the server says it listens, the token that opens
//! its channel, and the words the channel says. Nothing here keeps a state.
//!
//! What the server says is hostile input. Its two addresses are used only when they are on the
//! account's own server, encrypted; anything else leaves Client Push unused, and the log says why
//! without the address. The token is asked with the account's sign-in, which follows no redirect,
//! and only of the account's own server; it travels in a [`Secret`], never logged. A word of the
//! channel counts only when it is exactly one of the three read here: nothing else in it is used.

use std::time::Duration;

use quatrelle_model::job::Secret;
use quatrelle_model::{NextcloudError, same_origin};
use quatrelle_shield::Zeroizing;
use serde_json::Value;

use super::{Nextcloud, WITHIN, refusal, usable_secret};
use crate::http::{Request, Url};

mod channel;
pub use channel::push_frames_of;
pub(crate) use channel::{PushEnd, PushLimits, PushNews, PushRun, spawn_channel};

/// The longest answer to the token's request read: the token is a word of a few dozen bytes.
const MAX_PUSH_TOKEN: usize = 4096;
/// The token's request, as the log names it (and `answered` knows it).
pub(super) const PUSH_TOKEN: &str = "push token";

/// Where Client Push listens (`websocket`) and where its token is asked for (`pre_auth`), as the
/// server announced them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushEndpoints {
    pub websocket: String,
    pub pre_auth: String,
}

/// Why announced addresses aren't used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushRefused {
    /// In clear text (`ws://`, `http://`) for an account that is encrypted.
    NotSecure,
    /// On another host or port than the account's.
    OtherServer,
    /// Not addresses: missing, of another type or scheme, too long, with credentials or control
    /// characters.
    Unreadable,
}

/// What the server's capabilities say of Client Push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushOffer {
    /// Offered, at these addresses of the account's server.
    Offered(PushEndpoints),
    /// Not announced: the server doesn't have it.
    NotOffered,
    /// Announced at addresses that aren't used.
    Refused(PushRefused),
}

/// A word of the channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushSignal {
    /// The token was taken: the channel is open (`authenticated`).
    Authenticated,
    /// The user's notifications changed (`notify_notification`).
    Notifications,
    /// The user's files changed (`notify_file`).
    Files,
    /// Anything else: another kind of news, a refusal, or not a word of Client Push.
    Other,
}

/// What `capabilities` (`ocs.data.capabilities`) say of Client Push for the account at `base`,
/// read as hostile JSON. The two addresses are used only on the account's own server (its scheme,
/// host and port): `wss://` and `https://`, or `ws://` and `http://` on an `http` server (only the
/// tests' fake is one). Each is read as the model reads a server's address: at most 2048 bytes,
/// without credentials, control characters or spaces. The addresses are kept as announced.
pub fn push_endpoints_of(capabilities: &Value, base: &str) -> PushOffer {
    let Some(push) = capabilities.get("notify_push").filter(|v| v.is_object()) else { return PushOffer::NotOffered };
    let address = |name: &str| push.get("endpoints").and_then(|e| e.get(name)).and_then(Value::as_str);
    let (Some(websocket), Some(pre_auth)) = (address("websocket"), address("pre_auth")) else {
        return PushOffer::Refused(PushRefused::Unreadable);
    };
    let Some(websocket_as_http) = as_http(websocket) else { return PushOffer::Refused(PushRefused::Unreadable) };
    match on_server(&websocket_as_http, base).and_then(|()| on_server(pre_auth, base)) {
        Ok(()) => PushOffer::Offered(PushEndpoints { websocket: websocket.into(), pre_auth: pre_auth.into() }),
        Err(why) => PushOffer::Refused(why),
    }
}

/// A WebSocket's address as its HTTP twin (`wss://` as `https://`, `ws://` as `http://`, in any
/// letter case), to be compared with the account's; `None` for any other scheme.
fn as_http(websocket: &str) -> Option<String> {
    match strip_ci(websocket, "wss://") {
        Some(rest) => Some(format!("https://{rest}")),
        None => strip_ci(websocket, "ws://").map(|rest| format!("http://{rest}")),
    }
}

/// Whether `url` (`http` or `https`) is on the account's server at `base`, and why not.
fn on_server(url: &str, base: &str) -> Result<(), PushRefused> {
    // An address the model can read is of its own origin: one it can't (too long, credentials,
    // control characters, another scheme) is of none.
    if !same_origin(url, url) {
        return Err(PushRefused::Unreadable);
    }
    let plain = |u: &str| strip_ci(u, "http://").is_some();
    if plain(url) && !plain(base) {
        return Err(PushRefused::NotSecure);
    }
    if !same_origin(url, base) {
        return Err(PushRefused::OtherServer);
    }
    Ok(())
}

/// `s` without `prefix`, matched in any letter case.
fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) { s.get(prefix.len()..) } else { None }
}

/// What a text of the channel says, read by its exact word: the whole text, in its letter case,
/// without trimming.
pub fn push_signal_of(text: &str) -> PushSignal {
    match text {
        "authenticated" => PushSignal::Authenticated,
        "notify_notification" => PushSignal::Notifications,
        "notify_file" => PushSignal::Files,
        _ => PushSignal::Other,
    }
}

impl Nextcloud {
    /// Whether the server offers Client Push, read from its capabilities ([`push_endpoints_of`]).
    /// Addresses refused are logged with the reason and the account's origin, never themselves.
    pub fn push_offer(&self) -> Result<PushOffer, NextcloudError> {
        self.push_offer_in(WITHIN)
    }

    /// [`push_offer`](Self::push_offer) within `within`: the channel's opening is bounded as a
    /// whole.
    pub(crate) fn push_offer_in(&self, within: Duration) -> Result<PushOffer, NextcloudError> {
        let data = self.capabilities_data_in(within)?;
        let offer = push_endpoints_of(&data["capabilities"], &self.base);
        if let PushOffer::Refused(why) = offer {
            let origin = Url::parse(&self.base).map(|u| u.origin()).unwrap_or_default();
            log::info!("nextcloud: client push at {origin} isn't used: its addresses are refused ({why:?})");
        }
        Ok(offer)
    }

    /// A new token for Client Push's channel (`POST pre_auth`, signed in as every request of the
    /// account is): one for each connection. Asked only of the account's own server, following
    /// no redirect; 401 is [`NextcloudError::SignIn`], though it never marks an organization's
    /// token as turned down (a proxy in front of Client Push may answer it, not the account's
    /// server). The answer is the token alone, as text: once trimmed, one word of at most 1024
    /// bytes, or it is refused.
    pub fn push_token(&self, at: &PushEndpoints) -> Result<Secret, NextcloudError> {
        self.push_token_in(at, WITHIN)
    }

    /// [`push_token`](Self::push_token) within `within`.
    pub(crate) fn push_token_in(&self, at: &PushEndpoints, within: Duration) -> Result<Secret, NextcloudError> {
        let authorization = self.authorization().ok_or(NextcloudError::SignIn)?;
        // Endpoints not read from this account's capabilities never get its sign-in.
        if !same_origin(&at.pre_auth, &self.base) {
            return Err(NextcloudError::Failed("Client Push's address is on another server; nothing was sent".into()));
        }
        let mut req = Request::get(&at.pre_auth, MAX_PUSH_TOKEN).header("OCS-APIRequest", "true").header("Authorization", &authorization);
        req.method = "POST".into();
        // Signed, it follows no redirect.
        let r = self.send_in(&req, PUSH_TOKEN, within)?;
        if !r.ok() {
            return Err(refusal(&r));
        }
        let unusable = || NextcloudError::Failed("Nextcloud's Client Push token can't be used".into());
        // The answer is the token itself: read from a wiped buffer.
        let body = Zeroizing::new(r.body);
        let token = std::str::from_utf8(&body).map_err(|_| unusable())?.trim();
        if !usable_secret(token) {
            return Err(unusable());
        }
        Ok(Secret::from(token))
    }
}

#[cfg(test)]
mod tests;
