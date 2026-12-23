// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What everything that asks Webex shares: the signed request.

use quatrelle_model::WebexError;
use quatrelle_shield::Zeroizing;

use crate::http::Response;

/// Where the access token of a request comes from.
pub trait SignIn {
    /// The `Authorization` header's value: the token held, or a fresh one.
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError>;

    /// Webex refused the token held (401): the next [`SignIn::bearer`] is a fresh one, or says to
    /// sign in again.
    fn refused(&mut self);
}

/// `send` with the access token. A 401 drops the token, and it goes once more with a fresh one; a
/// second 401 means signing in again.
pub(super) fn signed<E: From<WebexError>>(sign_in: &mut dyn SignIn, mut send: impl FnMut(&str) -> Result<Response, E>) -> Result<Response, E> {
    for _ in 0..2 {
        let bearer = sign_in.bearer()?;
        let r = send(&bearer)?;
        if r.status != 401 {
            return Ok(r);
        }
        sign_in.refused();
    }
    Err(WebexError::SignIn.into())
}
