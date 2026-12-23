// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files shared in the open space, and what is handed to the Webex application. Not written yet:
//! nothing is fetched nor opened.

use quatrelle_model::pim::webex::AppLink;

use super::super::{TalkSaved, TeamsFileState};
use super::*;

/// What `files.rs` keeps.
#[derive(Default)]
pub(super) struct Files {}

/// A file asked for ([`Session::webex_download`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WantedFile {
    pub(crate) message: String,
    pub(crate) attachment: String,
    /// Where to save it; none: opened.
    pub(crate) to: Option<String>,
    /// Though Webex couldn't check it, which the user was told.
    pub(crate) unscanned: bool,
}

impl Session {
    /// A file of the open space fetched, to be opened or saved: whether it was asked for now (it may be
    /// on its way already).
    pub(crate) fn webex_download(&mut self, _wanted: WantedFile) -> Result<bool, CmdError> {
        Err(not_yet())
    }

    /// Where file `attachment` of message `message` of the open space stands, once it was asked for.
    pub fn webex_file_state(&self, _message: &str, _attachment: &str) -> Option<TeamsFileState> {
        None
    }

    /// A file saved, once, for the window to open, or to say.
    pub fn take_webex_saved(&mut self) -> Option<TalkSaved> {
        None
    }

    /// The conversation with the other person of the one-to-one `chat`, or a call to them, handed to the
    /// window for the Webex application: its link.
    pub(crate) fn webex_app(&mut self, _to: AppLink, _chat: &str) -> Result<String, CmdError> {
        Err(not_yet())
    }

    /// The link to open in the Webex application, once: one of [`quatrelle_model::pim::webex::app_link`]'s.
    pub fn take_webex_app_link(&mut self) -> Option<String> {
        None
    }
}
