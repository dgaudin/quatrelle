// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex, through its public REST API.
//!
//! * `client`: what everything that asks Webex shares: the signed request (a token refused is
//!   renewed once), and a bounded client for listings and messages.
//! * `access`: the sign-in the meetings and the chat share.
//! * `chat`: the spaces and their messages, on a thread of their own.
//! * [`check`]: what Webex allows someone's own account, before a chat is built on it
//!   (`quatrelle-cli webex check`).
//! * `meetings`: the scheduled meetings of appointments ([`Webex`]).
//!
//! Webex is a service of Quatrelle, not of an account. Its integration is the user's own: the
//! client id comes from the settings, and the client secret from the keychain, or typed.

use quatrelle_model::AccountConfig;
use quatrelle_shield::Zeroizing;

use crate::oauth::Provider;

pub(crate) mod access;
// Its parts wait for each other: what isn't used yet is said again once they are all written.
#[allow(dead_code)]
pub(crate) mod chat;
pub mod check;
mod client;
mod meetings;

#[doc(hidden)]
pub use chat::{fuzz_answers as fuzz_webex_answers, fuzz_copy as fuzz_webex_copy};
#[doc(hidden)]
pub use client::next_page_of;
use client::signed;
pub use client::{Answer, CallError, Client, FileHead, OddLink, Page, Pages, Seen, SignIn, valid_id};
pub use meetings::{Webex, meeting_of, refusal_of};
/// The permissions of the chat.
pub use quatrelle_model::pim::webex::assumed::{CHAT_SCOPES, CHAT_WRITE_SCOPE};

/// Webex's API, its sign-in page and token form, and the permissions the meetings ask for.
pub const API: &str = "https://webexapis.com/v1";
pub const AUTHORIZE_URL: &str = "https://webexapis.com/v1/authorize";
pub const TOKEN_URL: &str = "https://webexapis.com/v1/access_token";
pub const SCOPE: &str = "meeting:schedules_read meeting:schedules_write spark:people_read";

/// What the keychain entries are called.
pub const REFRESH_KEY: &str = "webex-refresh";
pub const SECRET_KEY: &str = "webex-secret";

/// Where the keychain keeps Webex's secrets: an entry of their own, no account's.
pub fn keyring() -> AccountConfig {
    AccountConfig { id: "webex".into(), email: "webex".into(), ..Default::default() }
}

/// The permissions a sign-in asks for: the meetings', and the chat's with them.
pub(crate) fn scope(chat: bool) -> String {
    let mut scopes: Vec<&str> = SCOPE.split(' ').collect();
    for s in CHAT_SCOPES.into_iter().chain([CHAT_WRITE_SCOPE]).filter(|_| chat) {
        if !scopes.contains(&s) {
            scopes.push(s);
        }
    }
    scopes.join(" ")
}

/// Webex's sign-in for an integration. `None` when the client id couldn't be one or the secret
/// is empty (they are typed or pasted by a person): nothing is sent anywhere for them.
pub fn provider(client_id: &str, client_secret: &str) -> Option<Provider> {
    let (client_id, client_secret) = (client_id.trim(), client_secret.trim());
    if !quatrelle_model::valid_oauth_client_id(client_id) || client_secret.is_empty() {
        return None;
    }
    Some(Provider {
        id: "webex".into(),
        name: "Webex".into(),
        auth_url: AUTHORIZE_URL.into(),
        token_url: TOKEN_URL.into(),
        scope: SCOPE.into(),
        client_id: client_id.into(),
        client_secret: Some(Zeroizing::new(client_secret.to_string())),
    })
}
