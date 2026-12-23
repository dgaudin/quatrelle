// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The requests about spaces and messages, over the client everything that asks Webex shares
//! ([`Client`]: the token to the API alone, answers capped, listings bounded). What each says is in its
//! own file: what is read ([`reading`]), what is written ([`writing`]), what is in a file
//! ([`contents`]).

use crate::webex::access::{Shared, SharedAccess};
use crate::webex::{CallError, Client};

mod contents;
mod reading;
mod writing;

/// Why a request came to nothing. Never with Webex's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ApiError {
    /// The sign-in is over: the person signs in again.
    SignIn,
    /// Too many requests: how many seconds Webex says to wait, when it does.
    Busy { retry_after: Option<u64> },
    /// Webex couldn't be reached: nothing was done.
    Network,
    /// What was sent may have been done: the answer didn't come.
    Unconfirmed,
    /// Not allowed (403): a permission is missing, or the space is closed to the integration.
    Forbidden,
    /// It isn't there, or no longer (404).
    Gone,
    /// Longer than Webex takes (413).
    TooLong,
    /// Any other status, a redirect included (none is followed).
    Refused(u16),
    /// The answer isn't what was asked for, or an address isn't one of the API's.
    Damaged,
}

impl ApiError {
    /// Whether Webex didn't do what was asked for a reason of its own, which may pass: no answer, or a
    /// server's trouble (5xx).
    pub(super) fn may_pass(&self) -> bool {
        match self {
            ApiError::Busy { .. } | ApiError::Network | ApiError::Unconfirmed => true,
            ApiError::Refused(status) => *status >= 500,
            ApiError::SignIn | ApiError::Forbidden | ApiError::Gone | ApiError::TooLong | ApiError::Damaged => false,
        }
    }

    /// As it is said in the log: a kind and a status.
    pub(super) fn kind(&self) -> String {
        match self {
            ApiError::SignIn => "sign-in".into(),
            ApiError::Busy { .. } => "busy".into(),
            ApiError::Network => "network".into(),
            ApiError::Unconfirmed => "no answer".into(),
            ApiError::Forbidden => "refused 403".into(),
            ApiError::Gone => "refused 404".into(),
            ApiError::TooLong => "refused 413".into(),
            ApiError::Refused(status) => format!("refused {status}"),
            ApiError::Damaged => "unreadable".into(),
        }
    }
}

impl From<CallError> for ApiError {
    fn from(e: CallError) -> ApiError {
        match e {
            CallError::SignIn => ApiError::SignIn,
            CallError::Limited(retry_after) => ApiError::Busy { retry_after },
            CallError::Status(403) => ApiError::Forbidden,
            CallError::Status(404) => ApiError::Gone,
            CallError::Status(413) => ApiError::TooLong,
            CallError::Status(status) => ApiError::Refused(status),
            CallError::TooBig | CallError::Unreadable | CallError::Elsewhere => ApiError::Damaged,
            CallError::Unconfirmed => ApiError::Unconfirmed,
            CallError::NoAnswer => ApiError::Network,
            // Only the check counts its requests.
            CallError::Spent => ApiError::Busy { retry_after: None },
        }
    }
}

/// Webex's API, as the chat asks it. Its worker asks through [`super::worker::Worker::ask`], which
/// counts.
pub(crate) struct Api {
    pub(super) client: Client<Shared>,
    /// The API's address, for a thread that asks on its own (a file).
    pub(super) base: String,
    pub(super) access: SharedAccess,
}

impl Api {
    /// The API at `base` ([`crate::webex::API`], or a test's), with the sign-in `access`.
    pub(crate) fn new(base: &str, access: SharedAccess) -> Api {
        Api { client: Client::new(base, Shared::new(access.clone())), base: base.to_string(), access }
    }
}
