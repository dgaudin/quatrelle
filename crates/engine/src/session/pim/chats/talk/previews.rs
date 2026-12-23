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
//! * Each (room, file) is asked once: at most [`FLIGHT_MAX`] at a time, one past it isn't asked
//!   yet (the window asks again). A refusal is remembered until the room is left: it is not asked
//!   again, and shown as nothing. A "later" (nothing could be asked now) is asked again when the
//!   account is back up.
//! * The answers wait for the window within [`PICTURES_MAX`] pictures and [`PICTURE_BYTES_MAX`]
//!   bytes, each at most [`PREVIEW_MAX`]; an answer to nothing asked is dropped. Leaving the room
//!   forgets all of it.

use std::collections::{HashSet, VecDeque};

use quatrelle_model::pim::talk::{PREVIEW_MAX, PreviewAnswer, file_number_ok};
use quatrelle_model::pim::teams::{Attachment, Picture};

use super::super::teams::{PICTURE_BYTES_MAX, PICTURES_MAX};
use super::*;

mod avatars;

pub(super) use avatars::Avatars;

/// The most previews asked of the worker and not answered, for the open room.
const FLIGHT_MAX: usize = 16;
/// The most previews remembered as asked: past it the memory is made anew.
const ASKED_MAX: usize = 5_000;
/// The most previews waiting to be asked again once the account is back up.
const LATER_MAX: usize = 200;

/// What the engine holds of the previews, in memory only.
#[derive(Default)]
pub(super) struct Previews {
    /// Asked and not answered, answered and not taken, or refused (never asked again).
    asked: HashSet<Picture>,
    /// Asked of the worker, and not answered.
    flight: HashSet<Picture>,
    /// Said "later" by the worker: asked again when the account is up.
    later: Vec<Picture>,
    /// Answered, for the window to take.
    pictures: VecDeque<(Picture, Vec<u8>)>,
    /// Said to be had no more, for the window to take.
    refused: VecDeque<Picture>,
}

impl TalkChats {
    /// Everything of the previews let go: the room was left.
    pub(super) fn forget_previews(&mut self) {
        self.previews = Previews::default();
    }

    /// Whether `picture` was asked for and not answered yet, answered and not taken, or refused:
    /// the window doesn't ask for it again.
    pub fn preview_asked(&self, picture: &Picture) -> bool {
        self.previews.asked.contains(picture)
    }

    /// The previews answered, for the window to take. One taken may be asked again (the window
    /// lets images go past its room and asks for them again once back on screen).
    pub fn take_previews(&mut self) -> Vec<(Picture, Vec<u8>)> {
        let taken: Vec<(Picture, Vec<u8>)> = self.previews.pictures.drain(..).collect();
        for (p, _) in &taken {
            self.previews.asked.remove(p);
        }
        taken
    }

    /// The previews the worker said can't be had, for the window to take. They stay asked: none
    /// is asked again until the room is left.
    pub fn take_no_previews(&mut self) -> Vec<Picture> {
        self.previews.refused.drain(..).collect()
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
        let p = &mut self.talk_chats.previews;
        if p.flight.len() >= FLIGHT_MAX || p.asked.contains(&picture) {
            return Ok(false);
        }
        if p.asked.len() >= ASKED_MAX {
            p.asked.clear();
        }
        p.asked.insert(picture.clone());
        p.flight.insert(picture);
        self.push_job(Job::Talk { job: talk::Job::Preview { account, room: token, file: file.to_string() } });
        Ok(true)
    }

    /// What the worker says of a preview. Taken only for one asked and not answered yet.
    pub(super) fn talk_previewed(&mut self, account: &str, room: &str, file: String, answer: PreviewAnswer) {
        let picture = Picture::Shared { room: talk::row_id(account, room), file };
        let p = &mut self.talk_chats.previews;
        if !p.flight.remove(&picture) {
            return;
        }
        match answer {
            PreviewAnswer::Bytes { bytes } if bytes.len() <= PREVIEW_MAX => {
                p.pictures.push_back((picture, bytes));
                let mut held: usize = p.pictures.iter().map(|(_, b)| b.len()).sum();
                while p.pictures.len() > PICTURES_MAX || held > PICTURE_BYTES_MAX {
                    let Some((dropped, b)) = p.pictures.pop_front() else { break };
                    held = held.saturating_sub(b.len());
                    // Never seen by the window: it may be asked again.
                    p.asked.remove(&dropped);
                }
            }
            PreviewAnswer::Bytes { .. } | PreviewAnswer::Refused => {
                if !p.refused.contains(&picture) {
                    p.refused.push_back(picture);
                }
                while p.refused.len() > PICTURES_MAX {
                    // Never seen by the window: it may be asked again (the worker answers at once).
                    if let Some(dropped) = p.refused.pop_front() {
                        p.asked.remove(&dropped);
                    }
                }
            }
            PreviewAnswer::Later => {
                if p.later.len() >= LATER_MAX {
                    let dropped = p.later.remove(0);
                    p.asked.remove(&dropped);
                }
                p.later.push(picture);
            }
        }
    }

    /// The account's server can be asked again: its previews that couldn't be asked are let go
    /// to be asked again by the window.
    pub(super) fn talk_previews_again(&mut self, account: &str) {
        let p = &mut self.talk_chats.previews;
        let (mine, others): (Vec<Picture>, Vec<Picture>) = std::mem::take(&mut p.later)
            .into_iter()
            .partition(|pic| matches!(pic, Picture::Shared { room, .. } if talk::split_row_id(room).is_some_and(|(a, _)| a == account)));
        p.later = others;
        for picture in mine {
            p.asked.remove(&picture);
        }
    }
}
