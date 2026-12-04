// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's settings checked before it's added or its servers are changed: each server
//! signed in to once, nothing written, and where a failure is, for the window to say it by the
//! field it's about rather than after the account is made.

use serde::{Deserialize, Serialize};

/// How one server's check went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Checked {
    /// Signed in.
    Ok,
    /// Not checked: the account has no such server, or signs in another way (in the browser).
    #[default]
    Skipped,
    /// It failed: `error` in words, `at` where the fix is.
    Failed { error: String, at: CheckedAt },
}

/// Where a failed check's fix is: the field the window says it under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckedAt {
    /// No server by that name.
    Server,
    /// Nothing answered at that server's port (or nothing in time).
    Port,
    /// The secure connection couldn't be made as chosen (TLS, STARTTLS, or what it offers).
    Security,
    /// The server refused the user name or password.
    Password,
    /// The server's certificate was refused (no authority vouches for it, or it's made out to
    /// other names): to be checked with whoever runs the server. Never an exception.
    Certificate,
    /// Anything else, said in its words.
    #[default]
    Other,
}

impl Checked {
    /// Whether it went through, or needed no check.
    pub fn passed(&self) -> bool {
        !matches!(self, Checked::Failed { .. })
    }

    /// A failure that may not be the settings at all (no network, the server down for now):
    /// the account can be added anyway, to connect when it can. Never a refused password or a
    /// refused certificate, which the settings or the server's administrator must answer.
    pub fn may_be_passing(&self) -> bool {
        matches!(self, Checked::Failed { at, .. } if !matches!(at, CheckedAt::Password | CheckedAt::Certificate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_reads_back_as_it_was() {
        for c in [
            Checked::Ok,
            Checked::Skipped,
            Checked::Failed { error: "no".into(), at: CheckedAt::Password },
            Checked::Failed { error: "x".into(), at: CheckedAt::Certificate },
        ] {
            let back: Checked = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
            assert_eq!(back, c);
        }
    }

    /// Only what may not be the settings can be added anyway.
    #[test]
    fn only_what_may_not_be_the_settings_can_be_added_anyway() {
        let failed = |at| Checked::Failed { error: String::new(), at };
        assert!(failed(CheckedAt::Port).may_be_passing() && failed(CheckedAt::Server).may_be_passing() && failed(CheckedAt::Other).may_be_passing());
        assert!(!failed(CheckedAt::Password).may_be_passing() && !failed(CheckedAt::Certificate).may_be_passing());
        assert!(!Checked::Ok.may_be_passing() && Checked::Skipped.passed() && !failed(CheckedAt::Port).passed());
    }
}
