// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex, through its public REST API.
//!
//! * `client`: what everything that asks Webex shares: the signed request (a token refused is
//!   renewed once), and a bounded client for listings and messages.
//! * [`check`]: what Webex allows someone's own account, before a chat is built on it
//!   (`quatrelle-cli webex check`).
//! * `meetings`: the scheduled meetings of appointments ([`Webex`]).
//!
//! Webex is a service of Quatrelle, not of an account. Its integration is the user's own: the
//! client id comes from the settings, and the client secret from the keychain, or typed.

use quatrelle_model::AccountConfig;
use quatrelle_shield::Zeroizing;

use crate::oauth::Provider;

pub mod check;
mod client;
mod meetings;

#[doc(hidden)]
pub use client::next_page_of;
use client::signed;
pub use client::{Answer, CallError, Client, FileHead, OddLink, Page, Pages, Seen, SignIn, valid_id};
pub use meetings::{Webex, meeting_of, refusal_of};

/// Webex's API, its sign-in page and token form, and the permissions the meetings ask for.
pub const API: &str = "https://webexapis.com/v1";
pub const AUTHORIZE_URL: &str = "https://webexapis.com/v1/authorize";
pub const TOKEN_URL: &str = "https://webexapis.com/v1/access_token";
pub const SCOPE: &str = "meeting:schedules_read meeting:schedules_write spark:people_read";

/// The permissions reading a chat takes, and the one writing takes: never full access
/// (`spark:all`).
pub const CHAT_SCOPES: [&str; 5] = ["spark:rooms_read", "spark:messages_read", "spark:memberships_read", "spark:people_read", "spark:kms"];
pub const CHAT_WRITE_SCOPE: &str = "spark:messages_write";

/// What the keychain entries are called.
pub const REFRESH_KEY: &str = "webex-refresh";
pub const SECRET_KEY: &str = "webex-secret";

/// Where the keychain keeps Webex's secrets: an entry of their own, no account's.
pub fn keyring() -> AccountConfig {
    AccountConfig { id: "webex".into(), email: "webex".into(), ..Default::default() }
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
