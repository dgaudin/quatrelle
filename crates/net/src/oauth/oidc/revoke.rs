// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An OpenID Connect sign-in given back as its account is removed (RFC 7009): the token kept for
//! it goes to the issuer's revocation endpoint, so a copy of it left behind (a keychain's backup,
//! a memory dump) no longer opens the mailbox. Only to the endpoint the issuer publishes on its
//! own host over https ([`super::checked`]): another host, or none, and nothing is sent.
//! Never in the removal's way: the account is gone from this computer before anything is sent,
//! the time is bounded, and an issuer that refuses or doesn't answer is logged, never the token.

use std::time::Duration;

use quatrelle_shield::Zeroizing;

use super::discover;
use crate::http::{Request, form, send_within_unfollowed};

/// How long the revocation itself may take, its connection to the last byte of its answer
/// (after the discovery document, bounded on its own at 15 s).
const REVOKE_WITHIN: Duration = Duration::from_secs(10);

/// The largest answer read: a revocation endpoint answers with an empty body (RFC 7009 §2.2),
/// or a short error.
const ANSWER_MAX: usize = 16 * 1024;

/// Which token goes back, said to the issuer as its hint (RFC 7009 §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// The lasting sign-in kept in the keychain: the access tokens made from it go with it.
    Refresh,
    /// The access token of a sign-in that gave no lasting one, while it still runs.
    Access,
}

impl TokenKind {
    fn hint(self) -> &'static str {
        match self {
            TokenKind::Refresh => "refresh_token",
            TokenKind::Access => "access_token",
        }
    }
}

/// What came of a revocation, said without the token.
#[derive(Debug, PartialEq, Eq)]
pub enum Revoked {
    /// The issuer took the token back (HTTP 200).
    Done,
    /// Nothing was sent, and why: no revocation endpoint of the issuer's own, or its discovery
    /// document couldn't be read.
    NotSent(String),
    /// Sent, and refused or unanswered: why (its status, the connection's failure), never the
    /// token nor what the issuer answered.
    Failed(String),
}

/// Give `token` back to the OpenID Connect `issuer`, as the public client `client_id`.
pub fn revoke(issuer: &str, client_id: &str, token: &str, kind: TokenKind) -> Revoked {
    let d = match discover(issuer) {
        Ok(d) => d,
        Err(e) => return Revoked::NotSent(format!("the issuer's discovery document couldn't be read: {e}")),
    };
    let Some(endpoint) = d.revocation_endpoint else {
        return Revoked::NotSent("the issuer publishes no revocation endpoint of its own (https, on its host)".into());
    };
    let pairs = [("token", token), ("token_type_hint", kind.hint()), ("client_id", client_id)];
    // Never redirected: the token goes to the address checked, and nowhere else.
    let req = Request::post(&endpoint, "application/x-www-form-urlencoded", form(&pairs), ANSWER_MAX);
    match send_within_unfollowed(&req, REVOKE_WITHIN) {
        Ok(mut r) => {
            // What the issuer answered may say the token back: wiped, never logged.
            drop(Zeroizing::new(std::mem::take(&mut r.body)));
            if r.status == 200 { Revoked::Done } else { Revoked::Failed(format!("the issuer answered HTTP {}", r.status)) }
        }
        Err(e) => Revoked::Failed(e.to_string()),
    }
}
