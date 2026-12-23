// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together in a Talk conversation ([`NewParcel`]): one to ten of them, with the words
//! that go with them, checked before anything is asked; and those that weren't shared
//! ([`ParcelLeft`]). Pure, so it builds for wasm: what a file is (there, ordinary, its size) is for
//! whoever opens it.

use serde::{Deserialize, Serialize};

use super::{MAX_TEXT, Place};

/// The most files of a parcel, as for Teams.
pub const PARCEL_MAX: usize = 10;
/// The most parcels waiting for their turn, for an account.
pub const PARCELS_WAITING: usize = 8;
/// The longest full path of a file, in bytes.
pub const PARCEL_PATH: usize = 4_096;
/// The most bytes read of the answer that says where the files are put.
pub const PARCEL_BODY: usize = 64 << 10;

/// The user's server has no room for the file (507).
pub const PARCEL_NO_ROOM: &str = "Your Nextcloud has no room left for this file";
/// The file isn't one, isn't there, or can't be opened.
pub const PARCEL_UNREAD: &str = "This file can't be read";
/// The server was asked to share it and didn't, or its answer was lost and the conversation
/// doesn't have it: never tried again on its own.
pub const PARCEL_NOT_SHARED: &str = "The server didn't share this file";
/// The server took it and never answered, and the conversation doesn't have it yet: it may come.
pub const PARCEL_MAYBE: &str = "The server may still be sharing this file: look at the conversation in a few minutes before sending it again";

/// The same file is on its way there already.
pub const PARCEL_TWICE: &str = "This file is being shared already";

/// It went before without anyone having heard so, and may be wanted a second time: only who asks
/// knows.
pub const PARCEL_THERE: &str = "This file is already in the conversation, from an earlier send: send it again to share it a second time";

/// Every sentence said of a file that wasn't shared, but for those of
/// [`NextcloudError`](crate::NextcloudError).
pub const PARCEL_SAID: [&str; 6] = [PARCEL_NO_ROOM, PARCEL_UNREAD, PARCEL_NOT_SHARED, PARCEL_MAYBE, PARCEL_TWICE, PARCEL_THERE];

/// Files to share in a conversation, one after the other, in this order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewParcel {
    /// The full path of each on this computer.
    pub files: Vec<String>,
    /// The words that go with them, as Talk writes them (a mention is `@"id"`); empty: none.
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub place: Place,
    /// Those of [`files`](NewParcel::files) that were given back before without anyone knowing whether
    /// they went (their account stopped): one found in the conversation is there, not shared again.
    #[serde(default)]
    pub again: Vec<String>,
}

impl NewParcel {
    /// Whether it can be asked for: one to [`PARCEL_MAX`] files, each once and by a path that could
    /// be one, a caption no longer than a message, a place the server could take.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.files.is_empty() {
            return Err("choose the files to share first");
        }
        if self.files.len() > PARCEL_MAX {
            return Err("at most 10 files are shared at once");
        }
        if self.files.iter().any(|f| f.trim().is_empty() || f.len() > PARCEL_PATH || f.chars().any(char::is_control)) {
            return Err("each file is named by its full path, without a control character");
        }
        if self.files.iter().enumerate().any(|(i, f)| self.files.iter().take(i).any(|g| g == f)) {
            return Err("each file is shared once");
        }
        if self.again.len() > PARCEL_MAX || self.again.iter().any(|f| !self.files.contains(f)) {
            return Err("the files sent again are among those shared");
        }
        if self.caption.chars().count() > MAX_TEXT {
            return Err("the text is at most 32,000 characters");
        }
        if !self.place.sound() {
            return Err("that message can't be answered");
        }
        Ok(())
    }

    /// The caption, when it says something.
    pub fn words(&self) -> Option<&str> {
        Some(self.caption.trim()).filter(|c| !c.is_empty())
    }
}

/// A file of a parcel that wasn't shared.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParcelLeft {
    /// Its place in [`NewParcel::files`], from 0.
    pub file: u32,
    /// One of [`PARCEL_SAID`], or what a [`NextcloudError`](crate::NextcloudError) reads as.
    pub why: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parcel(files: usize) -> NewParcel {
        NewParcel { files: (0..files).map(|i| format!("/home/ana/plan-{i}.pdf")).collect(), ..NewParcel::default() }
    }

    #[test]
    fn a_parcel_is_checked_before_it_is_asked() {
        assert_eq!(parcel(1).check(), Ok(()));
        assert_eq!(parcel(PARCEL_MAX).check(), Ok(()));
        assert!(parcel(0).check().is_err() && parcel(PARCEL_MAX + 1).check().is_err());
        let one = |file: String| NewParcel { files: vec![file], ..NewParcel::default() }.check();
        for bad in ["", "  ", "/a\nb", "/a\0b"] {
            assert!(one(bad.into()).is_err(), "{bad:?}");
        }
        assert!(one("x".repeat(PARCEL_PATH)).is_ok() && one("x".repeat(PARCEL_PATH + 1)).is_err());
        let twice = NewParcel { files: vec!["/a".into(), "/b".into(), "/a".into()], ..NewParcel::default() };
        assert!(twice.check().is_err(), "a file is never shared twice");
        let again = |files: &[&str]| NewParcel { again: files.iter().map(ToString::to_string).collect(), ..parcel(2) }.check();
        assert!(again(&["/home/ana/plan-1.pdf"]).is_ok() && again(&["/home/ana/other.pdf"]).is_err());
        assert!(again(&["/home/ana/plan-1.pdf"; PARCEL_MAX + 1]).is_err());
        assert!(NewParcel { caption: "é".repeat(MAX_TEXT), ..parcel(2) }.check().is_ok());
        assert!(NewParcel { caption: "é".repeat(MAX_TEXT + 1), ..parcel(2) }.check().is_err());
        assert!(NewParcel { place: Place::answering(Some(-1)), ..parcel(2) }.check().is_err());
    }

    #[test]
    fn a_caption_of_spaces_says_nothing() {
        assert_eq!(NewParcel { caption: " \n".into(), ..parcel(1) }.words(), None);
        assert_eq!(NewParcel { caption: " The plan ".into(), ..parcel(1) }.words(), Some("The plan"));
    }
}
