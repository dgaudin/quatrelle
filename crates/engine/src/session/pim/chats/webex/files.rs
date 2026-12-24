// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files shared in the open space, and what is handed to the Webex application.
//!
//! A file is fetched when it is asked for, never by itself, each time: to be opened, it goes to the
//! folder of files handed to other applications; to be saved, to the place the user chose. Its state is
//! kept while it is among the last [`KEPT`] asked.
//!
//! What is hostile here: the params (a path) and the worker's word, whose files came from a stranger. A
//! file is said saved only where it was asked to be: at the place chosen to the letter, or in that folder
//! under a safe name; one that could run code is shown in its folder, by the name it has there, not
//! opened. One Webex couldn't check is fetched only once that was said. A link for the application is
//! made of the address alone, checked again, for one click ([`webex::app_link`]): none is ever taken from
//! a message.

use std::path::Path;

use quatrelle_model::pim::teams::{Attachment, ChatKind, FileOutcome, FileWhy, PATH_MAX, one_line};
use quatrelle_model::pim::webex::{AppLink, app_address, app_link};

use super::super::teams::{code_ok, in_open_folder};
use super::super::{TalkSaved, TalkSavedHow, TeamsFileState, TeamsOpen, teams_open};
use super::*;
use crate::sample::SAMPLE_NO_SERVER;

/// The most files whose state is kept.
const KEPT: usize = 64;
/// The most files fetched at once, and the most saved ones waiting for the window.
const AT_ONCE: usize = 8;
const SAVED_MAX: usize = 16;

/// A file asked for, and where it stands.
struct Asked {
    chat: String,
    message: String,
    attachment: String,
    /// The place chosen; none: to be opened.
    to: Option<String>,
    state: TeamsFileState,
}

/// What `files.rs` keeps.
#[derive(Default)]
pub(super) struct Files {
    /// Oldest first, each file once.
    asked: VecDeque<Asked>,
    saved: VecDeque<TalkSaved>,
    /// The link to open in the Webex application, for the window once.
    link: Option<String>,
}

impl Files {
    fn at(&self, chat: &str, message: &str, attachment: &str) -> Option<usize> {
        self.asked.iter().position(|a| a.chat == chat && a.message == message && a.attachment == attachment)
    }

    fn state(&self, chat: &str, message: &str, attachment: &str) -> Option<&TeamsFileState> {
        self.at(chat, message, attachment).and_then(|i| self.asked.get(i)).map(|a| &a.state)
    }
}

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

fn place_ok(place: &str) -> bool {
    place.len() <= PATH_MAX && !place.chars().any(char::is_control) && Path::new(place).is_absolute() && Path::new(place).file_name().is_some()
}

/// The name of the file at `path`, on one line.
fn name_at(path: &str) -> String {
    Path::new(path).file_name().map(|n| one_line(&n.to_string_lossy())).unwrap_or_default()
}

impl Session {
    /// A file of the open space fetched, to be opened or saved: whether it was asked for now (it may be
    /// on its way already).
    pub(crate) fn webex_download(&mut self, wanted: WantedFile) -> Result<bool, CmdError> {
        let WantedFile { message, attachment, to, unscanned } = wanted;
        let c = &mut self.webex_chats;
        let chat = c.open.clone().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        let m = c.window.iter().find(|m| m.id == message && m.deleted.is_none());
        let m = m.ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))?;
        let shared = |a: &Attachment| matches!(a, Attachment::Shared { id, path: Some(path), .. } if *id == attachment && !path.is_empty());
        if !m.attachments.iter().any(shared) {
            return Err(CmdError::Disabled("that isn't a file of the message".into()));
        }
        if to.as_deref().is_some_and(|to| !place_ok(to)) {
            return Err(CmdError::Params(format!("`to` is a file's full path, at most {PATH_MAX} bytes, without a control character")));
        }
        let state = c.files.state(&chat, &message, &attachment);
        if state == Some(&TeamsFileState::Asked) {
            return Ok(false);
        }
        if unscanned && !matches!(state, Some(TeamsFileState::Failed { why: FileWhy::Unscanned, .. })) {
            return Err(CmdError::Disabled("Webex hasn't said that it couldn't check this file".into()));
        }
        let asked = &mut c.files.asked;
        if asked.iter().filter(|a| a.state == TeamsFileState::Asked).count() >= AT_ONCE {
            return Err(CmdError::Disabled("too many files are being downloaded: wait for one to end".into()));
        }
        asked.retain(|a| (&a.chat, &a.message, &a.attachment) != (&chat, &message, &attachment));
        if asked.len() >= KEPT
            && let Some(oldest) = asked.iter().position(|a| a.state != TeamsFileState::Asked)
        {
            asked.remove(oldest);
        }
        let state = TeamsFileState::Asked;
        asked.push_back(Asked { chat: chat.clone(), message: message.clone(), attachment: attachment.clone(), to: to.clone(), state });
        self.push_job(Job::WebexChat { job: webex::Job::File { chat, message, attachment, to, unscanned } });
        Ok(true)
    }

    /// The worker's word on a file: taken for one asked for and not answered yet.
    pub(super) fn webex_file(&mut self, chat: &str, message: &str, attachment: &str, outcome: FileOutcome) {
        let f = &mut self.webex_chats.files;
        let asked = f.at(chat, message, attachment).and_then(|i| f.asked.get_mut(i)).filter(|a| a.state == TeamsFileState::Asked);
        let Some(asked) = asked else { return };
        let (path, how) = match (outcome, &asked.to) {
            (FileOutcome::Failed { why, code }, _) => {
                asked.state = TeamsFileState::Failed { why, code: code.filter(|c| code_ok(c)) };
                return;
            }
            (FileOutcome::Saved { path }, Some(to)) => (Some(path).filter(|p| p == to), TalkSavedHow::SavedAs),
            (FileOutcome::Saved { path }, None) => {
                let path = in_open_folder(&path);
                let how = match teams_open(&path.as_deref().map(name_at).unwrap_or_default()) {
                    TeamsOpen::Opened => TalkSavedHow::Open,
                    other => TalkSavedHow::Folder(other),
                };
                (path, how)
            }
        };
        let Some(path) = path else {
            log::warn!("webex: a file said saved somewhere it wasn't asked to was passed over");
            asked.state = TeamsFileState::Failed { why: FileWhy::Refused, code: None };
            return;
        };
        asked.state = TeamsFileState::Saved { path: path.clone() };
        f.saved.push_back(TalkSaved { name: name_at(&path), path, how });
        while f.saved.len() > SAVED_MAX {
            f.saved.pop_front();
        }
    }

    /// Where file `attachment` of message `message` of the open space stands, once it was asked for.
    pub fn webex_file_state(&self, message: &str, attachment: &str) -> Option<TeamsFileState> {
        self.webex_chats.files.state(self.webex_chats.open.as_deref()?, message, attachment).cloned()
    }

    /// A file saved, once, for the window to open, or to say.
    pub fn take_webex_saved(&mut self) -> Option<TalkSaved> {
        self.webex_chats.files.saved.pop_front()
    }

    /// The address of the other person of the one-to-one `chat`: as its row says it, else, for the open
    /// one, as its members do.
    pub(super) fn webex_address_of(&self, chat: &str) -> Option<String> {
        let c = &self.webex_chats;
        let row = c.row(chat).filter(|r| r.kind == ChatKind::OneOnOne)?;
        let other = || {
            let open = c.open.as_deref() == Some(chat);
            c.members.iter().find(|m| open && m.user_id != self.prefs.webex_chat.me.id).map(|m| m.address.clone())
        };
        row.link.as_deref().and_then(app_address).or_else(other).filter(|a| !a.is_empty())
    }

    /// The conversation with the other person of the one-to-one `chat`, or a call to them, handed to the
    /// window for the Webex application: its link.
    pub(crate) fn webex_app(&mut self, to: AppLink, chat: &str) -> Result<String, CmdError> {
        if self.sample_webex() {
            // Its people are nobody's in the real one.
            return Err(CmdError::Disabled(SAMPLE_NO_SERVER.into()));
        }
        let link = self.webex_address_of(chat).and_then(|a| app_link(to, &a));
        let link = link.ok_or_else(|| CmdError::Disabled("only a conversation with one person whose address is known opens in Webex".into()))?;
        self.webex_chats.files.link = Some(link.clone());
        Ok(link)
    }

    /// The link to open in the Webex application, once: one of [`quatrelle_model::pim::webex::app_link`]'s.
    pub fn take_webex_app_link(&mut self) -> Option<String> {
        self.webex_chats.files.link.take()
    }
}
