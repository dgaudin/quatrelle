// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of the user's own Nextcloud, attached to a message as a public link or as a copy:
//! what a folder holds and what is found across them all ([`Place`]), a link and its rights, and
//! the jobs and events that carry them ([`crate::Job::Cloud`], [`crate::Event::Cloud`]). `account`
//! is the account's id in an event.
//!
//! Everything here that comes from the server is hostile until checked: a share's token is
//! [`valid_share_token`] before it makes a link, a date [`valid_date`], and a link that came back
//! more open than asked ([`looser`]) is taken off.

use serde::{Deserialize, Serialize};

use super::{NextcloudError, Secret};
use crate::AccountConfig;

mod finding;

pub use finding::{FOUND_MAX, NO_FAVORITES, NO_SEARCH, Place, RECENT_MAX, TERM_MAX, TERM_MIN, View, name_marks, name_words, search_term};

/// The most entries of a folder kept from one listing ([`Listing::more`] says there were more).
pub const MAX_ENTRIES: usize = 5_000;
/// The most links one message holds.
pub const MAX_LINKS: usize = 20;
/// The longest note of a link, in characters.
pub const MAX_LINK_NOTE: usize = 1_000;
/// The most transfers ([`Job::Fetch`], [`Job::Upload`]) of an account at a time.
pub const MAX_TRANSFERS: usize = 4;
/// The biggest file attached as a copy, in bytes, counted while it is read.
pub const COPY_MAX: u64 = 25 << 20;
/// Why a link was taken off as soon as it was made or changed: the server made it more open
/// than asked ([`looser`]).
pub const LINK_LOOSER: &str = "The server didn't keep the limits asked of this link, so it was taken off";

/// What the server lets links be: none at all, a password or an end it requires, one asked by
/// default. A server that says nothing offers no link (`allowed: false`): only copies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkPolicy {
    /// Public links can be made.
    pub allowed: bool,
    /// Every link needs a password.
    pub password_enforced: bool,
    /// A password is offered by default (not required).
    pub password_asked: bool,
    /// The days a link lasts by default (or at most, with `expire_enforced`).
    pub expire_days: Option<u32>,
    /// Every link ends, within `expire_days`.
    pub expire_enforced: bool,
}

/// A file or folder of a listing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudEntry {
    /// Its path from the user's root (`/Plans/site.pdf`), decoded.
    pub path: String,
    /// Its name, decoded.
    pub name: String,
    pub folder: bool,
    /// In bytes, when the server says.
    pub size: Option<u64>,
    /// Last changed, in seconds since 1970, when the server says.
    pub modified: Option<i64>,
    pub file_id: Option<u64>,
    /// The user may share it (`R` in its permissions).
    pub shareable: bool,
    /// The user may change it (`W` in its permissions).
    pub writable: bool,
    /// Its type, as the server says.
    pub mime: Option<String>,
    /// The user marked it with a star on Nextcloud.
    #[serde(default)]
    pub favorite: bool,
}

/// What a [`Place`] holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    /// The folder listed; the root for what is found across the folders.
    pub path: String,
    /// At most [`MAX_ENTRIES`] ([`FOUND_MAX`] found by their name, [`RECENT_MAX`] recent files).
    pub entries: Vec<CloudEntry>,
    /// There were more than are kept.
    pub more: bool,
}

/// What a link lets those who have it do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRights {
    /// They may change the file.
    pub edit: bool,
    /// They may see it but not download it.
    pub no_download: bool,
    /// The last day it works (`YYYY-MM-DD`); none: it doesn't end.
    pub expires: Option<String>,
    /// A note shown with the file (at most [`MAX_LINK_NOTE`] characters).
    pub note: String,
}

/// Which link: its share's id, its token, and the path of the file it is for, all three checked
/// before the link is changed or taken off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkId {
    pub id: u64,
    pub token: String,
    pub path: String,
}

/// A public link as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedLink {
    pub at: LinkId,
    pub rights: LinkRights,
    /// It has a password.
    pub protected: bool,
}

/// What becomes of a link's password. A password set serializes redacted ([`Secret`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasswordChange {
    #[default]
    Keep,
    Remove,
    Set(Secret),
}

/// Whether `t` can be a share's token: 1 to 64 of `A-Z a-z 0-9 _ -`.
pub fn valid_share_token(t: &str) -> bool {
    (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether `d` is a real day written `YYYY-MM-DD`.
pub fn valid_date(d: &str) -> bool {
    super::is_day(d)
}

/// The public link of the share `token` on the server at `base`: `{base}/s/{token}`, never the
/// address the server gives.
pub fn public_link(base: &str, token: &str) -> String {
    format!("{}/s/{token}", base.trim_end_matches('/'))
}

/// Whether `got` is more open than `asked` (and a password asked but not set).
///
/// More open: edit given unasked, download allowed though forbidden, no end or a later end than
/// asked (an end that isn't a real date counts as later), or no password when one was asked.
pub fn looser(asked: &LinkRights, password: bool, got: &SharedLink) -> bool {
    let edit = got.rights.edit && !asked.edit;
    let download = asked.no_download && !got.rights.no_download;
    let ends_later = match (&asked.expires, &got.rights.expires) {
        (None, _) => false,
        (Some(_), None) => true,
        // Both `YYYY-MM-DD`: their order as text is their order as days.
        (Some(want), Some(end)) => !valid_date(end) || end.as_str() > want.as_str(),
    };
    edit || download || ends_later || (password && !got.protected)
}

/// A job on the user's own Nextcloud files. Each is answered by its [`Event`], `ask` included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cloud", rename_all = "camelCase")]
pub enum Job {
    /// List what `of` holds: a folder, or files found across them all; answered by
    /// [`Event::Listed`].
    List { ask: u64, account: AccountConfig, of: Place },
    /// Make a public link to the file `path`, called `label`; answered by [`Event::Shared`].
    Share { ask: u64, account: AccountConfig, path: String, label: String, rights: LinkRights, password: Option<Secret> },
    /// Read a link again; answered by [`Event::Checked`].
    Check { ask: u64, account: AccountConfig, link: LinkId },
    /// Change a link's rights and password; answered by [`Event::Set`].
    Set { ask: u64, account: AccountConfig, link: LinkId, rights: LinkRights, password: PasswordChange },
    /// Take a link off; answered by [`Event::Unshared`].
    Unshare { account: AccountConfig, link: LinkId },
    /// Download the file `path` (at most [`COPY_MAX`] bytes); answered by [`Event::Fetched`].
    Fetch { ask: u64, account: AccountConfig, path: String },
    /// Put the local file `file` in the folder `folder`; answered by [`Event::Uploaded`].
    Upload { ask: u64, account: AccountConfig, file: String, folder: String },
}

impl Job {
    /// The job's own event, failed with `why`: the answer to a job that can't be run.
    pub fn refused(self, why: NextcloudError) -> Event {
        match self {
            Job::List { ask, account, .. } => Event::Listed { ask, account: account.id, result: Err(why) },
            Job::Share { ask, account, .. } => Event::Shared { ask, account: account.id, result: Err(why) },
            Job::Check { ask, account, .. } => Event::Checked { ask, account: account.id, result: Err(why) },
            Job::Set { ask, account, .. } => Event::Set { ask, account: account.id, result: Err(why) },
            Job::Unshare { account, link } => Event::Unshared { account: account.id, link, result: Err(why) },
            Job::Fetch { ask, account, .. } => Event::Fetched { ask, account: account.id, result: Err(why) },
            Job::Upload { ask, account, .. } => Event::Uploaded { ask, account: account.id, result: Err(why) },
        }
    }

    /// Whether the job moves a file ([`Job::Fetch`], [`Job::Upload`]): it runs on a thread of
    /// its own, at most [`MAX_TRANSFERS`] of an account at a time.
    pub fn is_transfer(&self) -> bool {
        matches!(self, Job::Fetch { .. } | Job::Upload { .. })
    }

    /// Whether the job looks through all the folders ([`Place`] other than one folder), which may
    /// take the server a while: it runs on a thread of its own, so that a folder opened meanwhile
    /// doesn't wait for it.
    pub fn is_search(&self) -> bool {
        matches!(self, Job::List { of, .. } if !matches!(of, Place::Folder(_)))
    }
}

/// What a job on the user's Nextcloud files came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cloud", rename_all = "camelCase")]
pub enum Event {
    Listed {
        ask: u64,
        account: String,
        result: Result<Listing, NextcloudError>,
    },
    Shared {
        ask: u64,
        account: String,
        result: Result<SharedLink, NextcloudError>,
    },
    Checked {
        ask: u64,
        account: String,
        result: Result<SharedLink, NextcloudError>,
    },
    Set {
        ask: u64,
        account: String,
        result: Result<SharedLink, NextcloudError>,
    },
    Unshared {
        account: String,
        link: LinkId,
        result: Result<(), NextcloudError>,
    },
    /// The file's name and its bytes.
    Fetched {
        ask: u64,
        account: String,
        result: Result<(String, Vec<u8>), NextcloudError>,
    },
    /// The path of the file put on the server.
    Uploaded {
        ask: u64,
        account: String,
        result: Result<String, NextcloudError>,
    },
}

#[cfg(test)]
mod tests;
