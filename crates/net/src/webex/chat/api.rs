// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The requests about spaces and messages, over the client everything that asks Webex shares
//! ([`Client`]: the token to the API alone, answers capped, listings bounded). What each says is in its
//! own file: what is read ([`reading`]), what is written ([`writing`]), what is in a file
//! ([`contents`]).

use quatrelle_model::pim::webex::webex_id_ok;

use crate::webex::access::{Shared, SharedAccess, locked};
use crate::webex::{CallError, Client};

pub(super) mod contents;
pub(super) mod reading;
pub(super) mod writing;

/// Why a request came to nothing. Never with Webex's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ApiError {
    /// The sign-in is over: the person signs in again.
    SignIn,
    /// Too many requests: how many seconds Webex says to wait, when it does.
    Busy { retry_after: Option<u64> },
    /// Webex couldn't be reached. Nothing was posted; what can be asked again (a reading, a change, a
    /// deletion) may have been done.
    Network,
    /// What was posted may have been done: the answer didn't come.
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
    /// The file to send isn't the one that was added: changed, gone, or not a file. Nothing was sent.
    FileGone,
}

impl ApiError {
    /// Whether Webex didn't do what was asked for a reason of its own, which may pass: no answer, or a
    /// server's trouble (5xx).
    pub(super) fn may_pass(&self) -> bool {
        match self {
            ApiError::Busy { .. } | ApiError::Network | ApiError::Unconfirmed => true,
            ApiError::Refused(status) => *status >= 500,
            ApiError::SignIn | ApiError::Forbidden | ApiError::Gone | ApiError::TooLong | ApiError::Damaged | ApiError::FileGone => false,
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
            ApiError::FileGone => "the file changed".into(),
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

/// Webex's API, as the chat asks it for one person. Its worker asks through
/// [`super::worker::Worker::ask`], which counts.
pub(crate) struct Api {
    pub(super) client: Client<Shared>,
    /// The API's address, for a thread that asks on its own (a file).
    pub(super) base: String,
    pub(super) access: SharedAccess,
    person: String,
}

impl Api {
    /// The API at `base` ([`crate::webex::API`], or a test's), with the sign-in `access`, for the person
    /// of this id: nothing is asked with anyone else's.
    pub(crate) fn new(base: &str, access: SharedAccess, person: &str) -> Api {
        let client = Client::new(base, Shared::of(person, access.clone()));
        Api { client, base: base.to_string(), access, person: person.to_string() }
    }

    /// The same sign-in, for a thread that asks on its own (a file).
    pub(super) fn sign_in(&self) -> Shared {
        Shared::of(&self.person, self.access.clone())
    }

    /// Whose sign-in it is, by their id: from now on, nobody else's threads ask with it. It is asked for
    /// whoever that is, and an answer got with a sign-in that isn't here any more says nothing: the person
    /// signs in again, or did.
    pub(super) fn whose(&mut self) -> Result<String, ApiError> {
        let mut asking = Client::new(&self.base, Shared::new(self.access.clone()));
        asking.within = self.client.within;
        let answer = asking.get("people/me");
        self.client.date = asking.date.or(self.client.date);
        let me = answer?.body;
        let id = me.get("id").and_then(serde_json::Value::as_str).filter(|id| webex_id_ok(id)).ok_or(ApiError::Damaged)?;
        if locked(&self.access).owned_by(asking.sign_in().sign_in(), id) { Ok(id.to_string()) } else { Err(ApiError::SignIn) }
    }
}
