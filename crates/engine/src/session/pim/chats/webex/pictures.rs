// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The images shared in the open space, shown with their messages (`webex.preview`): asked for without
//! a click, for what the window shows. It is allowed because Webex is who the conversation is read from,
//! with the same sign-in, and shows them itself.
//!
//! What is hostile here: the file's name, type and size (its sender's, said by Webex) and its bytes. One
//! is asked for only when a message of the open space's window has it, not deleted, as an image within
//! [`WEBEX_PICTURE_MAX`] ([`shows_picture`]), and not while Webex can't be reached. One that Webex's
//! antivirus stopped, or couldn't look into, isn't shown: its card says so once it is asked for. Leaving
//! the space forgets all of it ([`super::super::previews`]).

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::teams::{Attachment, Picture};
use quatrelle_model::pim::webex::{WEBEX_PICTURE_MAX, shows_picture};

use super::*;

impl WebexChats {
    /// Whether `picture` was asked for and not answered yet, answered and not taken, or refused:
    /// the window doesn't ask for it again.
    pub fn preview_asked(&self, picture: &Picture) -> bool {
        self.previews.asked(picture)
    }

    /// The images answered, for the window to take. One taken may be asked again.
    pub fn take_previews(&mut self) -> Vec<(Picture, Vec<u8>)> {
        self.previews.take()
    }

    /// The images the worker said can't be had, for the window to take.
    pub fn take_no_previews(&mut self) -> Vec<Picture> {
        self.previews.take_refused()
    }
}

impl Session {
    /// The image `file` of the open space asked for, for what the window shows. Whether it was: not when
    /// it was asked before, when too many are being asked, or while Webex can't be reached.
    pub(crate) fn webex_preview(&mut self, file: &str) -> Result<bool, CmdError> {
        let c = &mut self.webex_chats;
        let chat = c.open.clone().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        let is = |a: &Attachment| matches!(a, Attachment::Shared { id, .. } if id == file) && shows_picture(a);
        let message = c.window.iter().find(|m| m.deleted.is_none() && m.attachments.iter().any(is)).map(|m| m.id.clone());
        let message = message.ok_or_else(|| CmdError::Disabled("that isn't an image of the open conversation".into()))?;
        if c.status == Status::Offline || !c.previews.ask(Picture::Shared { room: chat.clone(), file: file.to_string() }) {
            return Ok(false);
        }
        self.push_job(Job::WebexChat { job: webex::Job::Preview { chat, message, attachment: file.to_string() } });
        Ok(true)
    }

    /// What the worker says of an image.
    pub(super) fn webex_previewed(&mut self, chat: String, file: String, answer: PreviewAnswer) {
        let max = usize::try_from(WEBEX_PICTURE_MAX).unwrap_or(usize::MAX);
        self.webex_chats.previews.answered(Picture::Shared { room: chat, file }, answer, max);
    }
}
