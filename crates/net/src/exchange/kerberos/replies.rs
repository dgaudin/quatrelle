// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What [`super::kdc::KdcClient`] notes of the last KDC exchange, so the service ticket can be
//! kept once the server accepted the sign-in ([`super::cache`]): the raw `KRB-ERROR` that asked
//! for pre-authentication (it carries ETYPE-INFO2, the salt), the AS-REP and the TGS-REP. The
//! buffers are secrets-adjacent (the AS-REP and TGS-REP hold encrypted keys), so each is a
//! `Zeroizing<Vec<u8>>`, wiped when taken and dropped, and no `Debug` shows a byte of them.

use zeroize::Zeroizing;

/// The `KRB-ERROR` code of "pre-authentication required".
pub(super) const PREAUTH_REQUIRED: i32 = 25;
/// The AS-REP's application tag, 11 (`0x6b`), and the TGS-REP's, 13 (`0x6d`).
const AS_REP_TAG: u8 = 0x6b;
const TGS_REP_TAG: u8 = 0x6d;

/// The raw answers of the last exchange, without their 4-byte framing prefix.
#[derive(Default)]
pub struct Replies {
    /// The last `KRB-ERROR` that asked for pre-authentication.
    pub(crate) preauth_error: Option<Zeroizing<Vec<u8>>>,
    /// The AS-REP.
    pub(crate) as_rep: Option<Zeroizing<Vec<u8>>>,
    /// The TGS-REP.
    pub(crate) tgs_rep: Option<Zeroizing<Vec<u8>>>,
    /// The local clock (seconds since 1970) when the AS-REP came in, for the clock offset with
    /// the controller; 0 when there is no AS-REP.
    pub(crate) as_rep_at: i64,
}

impl std::fmt::Debug for Replies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Replies")
            .field("preauth_error", &self.preauth_error.is_some())
            .field("as_rep", &self.as_rep.is_some())
            .field("tgs_rep", &self.tgs_rep.is_some())
            .finish_non_exhaustive()
    }
}

impl Replies {
    /// Whether nothing is noted.
    #[allow(dead_code)] // the EWS sign-in checks it in the next commit
    pub(crate) fn is_empty(&self) -> bool {
        self.preauth_error.is_none() && self.as_rep.is_none() && self.tgs_rep.is_none()
    }

    /// Note one answer (without its prefix). `krb_error_code` is the code already read from it,
    /// if it is a `KRB-ERROR`. Whatever isn't one of the three kinds is not kept.
    pub(super) fn note(&mut self, body: &[u8], krb_error_code: Option<i32>) {
        match (body.first(), krb_error_code) {
            (_, Some(PREAUTH_REQUIRED)) => self.preauth_error = Some(Zeroizing::new(body.to_vec())),
            (Some(&AS_REP_TAG), None) => {
                self.as_rep = Some(Zeroizing::new(body.to_vec()));
                self.as_rep_at = unix_now();
            }
            (Some(&TGS_REP_TAG), None) => self.tgs_rep = Some(Zeroizing::new(body.to_vec())),
            _ => {}
        }
    }

    /// Replies made of given bytes (the tests and the fuzz target).
    pub(crate) fn from_bytes(preauth_error: &[u8], as_rep: &[u8], tgs_rep: &[u8]) -> Replies {
        let some = |b: &[u8]| (!b.is_empty()).then(|| Zeroizing::new(b.to_vec()));
        Replies { preauth_error: some(preauth_error), as_rep: some(as_rep), tgs_rep: some(tgs_rep), as_rep_at: unix_now() }
    }
}

/// The local clock, in seconds since 1970 (0 if the clock is before it).
pub(super) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
}
