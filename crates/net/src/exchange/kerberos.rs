// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Kerberos sign-in for on-premises Exchange (EWS), in HTTP Negotiate: the `sspi` crate makes
//! the SPNEGO tokens and hands Quatrelle the KDC exchanges as `NetworkRequest`s, which
//! [`kdc::KdcClient`] answers over TCP to the confirmed domain controllers only, within its
//! bounds, reading itself the error code of every `KRB-ERROR` (`sspi` overwrites them).

mod cache;
pub mod context;
pub mod guard;
pub(crate) mod kdc;
mod replies;

pub(crate) use cache::{CachedAp, Stamp, clear as clear_tickets, finish_cached, forget, keep, kept_token, stamp, sweep as sweep_tickets, wipe};
pub use cache::{server_answer_is_accepted, ticket_is_kept};
pub use context::{KerberosContext, KerberosFailure, channel_bindings_bytes};
pub use kdc::KdcClient;

/// What one connection to Exchange saw of its KDC exchanges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KdcSeen {
    /// Exchanges made (the cap is 8).
    pub exchanges: usize,
    /// Whether a confirmed KDC answered at all.
    pub reached: bool,
    /// The error code read from the last `KRB-ERROR`, if any.
    pub error: Option<KrbErrorSeen>,
}

/// A `KRB-ERROR`'s code, read by Quatrelle itself (never from an error's text), and whether it
/// answered an AS-REQ or a TGS-REQ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KrbErrorSeen {
    pub code: i32,
    pub from_tgs: bool,
}

/// The `KRB-ERROR`'s error code in `answer` (without the TCP length prefix), read with
/// `picky-krb` behind a `catch_unwind`: the answer is hostile. `None` when there is none or it
/// doesn't parse. The first byte of a `KRB-ERROR` is its application tag, 30 (`0x7e`).
pub fn krb_error_code(answer: &[u8]) -> Option<i32> {
    if answer.first() != Some(&0x7e) {
        return None;
    }
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        picky_asn1_der::from_bytes::<picky_krb::messages::KrbError>(answer).ok().map(|e| i32::try_from(e.0.error_code.0).unwrap_or(-1))
    }));
    // A real KRB-ERROR code fits a small range; anything else is a hostile or broken answer
    // read as "no code", never as a code the mapping could mistake for a refusal.
    parsed.ok().flatten().filter(|c| (0..=127).contains(c))
}

/// The account's principal name, when it has Kerberos settings: what its guard and its kept
/// tickets are keyed by.
fn principal_of(account: &quatrelle_model::AccountConfig) -> Option<String> {
    let user = if account.username.is_empty() { &account.email } else { &account.username };
    // This computer's session has neither: the system keeps its tickets, and no password is sent.
    let k = account.kerberos.as_ref().filter(|k| !k.session)?;
    quatrelle_model::addr::kerberos::kerberos_name(user, &k.realm).ok()
}

/// The account's service tickets kept in memory go: it was removed, or its password or its
/// Kerberos settings changed (the network worker).
pub(crate) fn forget_tickets_of(account: &quatrelle_model::AccountConfig) {
    if let Some(name) = principal_of(account) {
        cache::forget_name(&name);
    }
}

/// The user typed the account's password: the refusals the guard holds for it go
/// ([`guard::lift`]), so that password is sent, once.
pub(crate) fn lift_refusals_of(account: &quatrelle_model::AccountConfig) {
    if let Some(name) = principal_of(account) {
        guard::lift(&name);
    }
}
