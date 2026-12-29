// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The previews of images shared in the open Talk room, as the engine keeps them: asked of the
//! worker (`talk.preview`) for what the window shows, answered into a queue the window empties
//! every frame ([`TalkChats::take_previews`], decoded by the same thread and held in the same
//! budget as Teams' pictures), and the files the worker said can't be had.
//!
//! This is the one thing in Talk asked for without a click for what a message names. It is
//! allowed because the server is the one the conversation is read from, with the same sign-in.
//! What is hostile here: the file's number, shape and flags (a sender's, read by the worker
//! within bounds), and the preview's bytes (the image the other person chose). What it protects:
//! the user's own privacy and the window.
//!
//! * A file is asked for only if a message of the open room that is here (in its window, or among
//!   what was shared in it: `files/shared.rs`) shares it, or quotes a message that does, as an image whose preview the server said it has and whose number is
//!   plain (`Attachment::Shared::preview`, `Quote::image`: never set for a file of another
//!   server), in a room of the user's own server, and not while the account is offline.
//! * Each (room, file) is asked once, and its answer waits for the window, within the bounds of
//!   [`super::super::previews`], each at most [`PREVIEW_MAX`]. Leaving the room forgets all of it.

use quatrelle_model::pim::talk::{PREVIEW_MAX, PreviewAnswer, file_number_ok};
use quatrelle_model::pim::teams::{Attachment, Picture};

use super::super::previews::Previews;
use super::*;

mod avatars;

pub(super) use avatars::Avatars;

impl TalkChats {
    /// Everything of the previews let go: the room was left.
    pub(super) fn forget_previews(&mut self) {
        self.previews = Previews::default();
    }

    /// Whether `picture` was asked for and not answered yet, answered and not taken, or refused:
    /// the window doesn't ask for it again.
    pub fn preview_asked(&self, picture: &Picture) -> bool {
        self.previews.asked(picture)
    }

    /// The previews answered, for the window to take. One taken may be asked again (the window
    /// lets images go past its room and asks for them again once back on screen).
    pub fn take_previews(&mut self) -> Vec<(Picture, Vec<u8>)> {
        self.previews.take()
    }

    /// The previews the worker said can't be had, for the window to take. They stay asked: none
    /// is asked again until the room is left.
    pub fn take_no_previews(&mut self) -> Vec<Picture> {
        self.previews.take_refused()
    }

    /// Whether a message of the open room that is here (in its window, or among what was shared in
    /// it) shares the image `file` (with a preview the server said it has), or quotes one that does.
    fn shows_preview(&self, file: &str) -> bool {
        self.messages_here().filter(|m| m.deleted.is_none()).any(|m| {
            let shared = m.attachments.iter().any(|a| matches!(a, Attachment::Shared { id, preview: Some(_), .. } if id == file));
            shared || m.quoted.as_ref().and_then(|q| q.image.as_ref()).is_some_and(|i| i.file == file)
        })
    }
}

impl Session {
    /// The preview of the image `file` of the open room asked of its account's worker, for what
    /// the window shows. Whether it was asked: not when it was asked before, when too many are
    /// being asked, or when the account is offline (the window asks again later). A file no message
    /// here holds as a previewable image is an error: nothing is asked.
    pub(crate) fn talk_preview(&mut self, file: &str) -> Result<bool, CmdError> {
        if !file_number_ok(file) {
            return Err(CmdError::Params("`file` is a file's number: one to nineteen digits".into()));
        }
        let (account, token, federated) = self.talk_files_room()?;
        let room = self.talk_chats.open.clone().unwrap_or_default();
        // A room of another server numbers its files on that server: the user's own isn't asked
        // for what isn't theirs.
        if federated {
            return Err(CmdError::Disabled("a conversation of another server shows no previews".into()));
        }
        if !self.talk_chats.shows_preview(file) {
            return Err(CmdError::Disabled("that isn't an image of the open conversation with a preview".into()));
        }
        if self.talk_chats.accounts.get(&account).is_some_and(|a| a.status == Status::Offline) {
            return Ok(false);
        }
        let picture = Picture::Shared { room, file: file.to_string() };
        if !self.talk_chats.previews.ask(picture) {
            return Ok(false);
        }
        self.push_job(Job::Talk { job: talk::Job::Preview { account, room: token, file: file.to_string() } });
        Ok(true)
    }

    /// What the worker says of a preview. Taken only for one asked and not answered yet.
    pub(super) fn talk_previewed(&mut self, account: &str, room: &str, file: String, answer: PreviewAnswer) {
        let picture = Picture::Shared { room: talk::row_id(account, room), file };
        self.talk_chats.previews.answered(picture, answer, PREVIEW_MAX);
    }

    /// The account's server can be asked again: its previews that couldn't be asked are let go
    /// to be asked again by the window.
    pub(super) fn talk_previews_again(&mut self, account: &str) {
        let mine = |p: &Picture| matches!(p, Picture::Shared { room, .. } if talk::split_row_id(room).is_some_and(|(a, _)| a == account));
        self.talk_chats.previews.again(mine);
    }
}
