// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The avatars of the conversations, as the engine keeps them ([`Avatars`]): asked for the rows on
//! screen (`talk.avatar`) where the server has them and there is one worth it
//! ([`TalkRoom::pictured`]), what each conversation's is once known ([`TalkChats::avatar`]), and the
//! images for the window to decode, each once by its content.
//!
//! As the previews, they come without a click: from the user's own server, with the sign-in the
//! conversations are read with. What is hostile here: the image, chosen by a moderator or by another
//! server. It is named by its content, decoded off the window's thread; an emoji is one the window
//! draws itself.

use quatrelle_model::pim::talk::{AvatarLook, NOT_YET};

use super::*;

/// Avatars can be asked for: said once they can.
const WRITTEN: bool = false;

/// What the engine holds of the avatars, in memory only.
#[derive(Default)]
pub(in super::super) struct Avatars {
    /// By conversation (a row id): the version it is of, and what it is.
    known: HashMap<String, (String, AvatarLook)>,
    /// Answered, for the window to take.
    pictures: VecDeque<(Picture, Vec<u8>)>,
}

impl Avatars {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        self.known.retain(|row, _| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.known.remove(row);
    }
}

impl TalkChats {
    /// What the avatar of conversation `chat` (a row id) is, once known.
    pub fn avatar(&self, chat: &str) -> Option<&AvatarLook> {
        self.avatars.known.get(chat).map(|(_, look)| look)
    }

    /// The avatars' images that came, for the window to take: each a [`Picture::Avatar`].
    pub fn take_avatars(&mut self) -> Vec<(Picture, Vec<u8>)> {
        self.avatars.pictures.drain(..).collect()
    }
}

impl Session {
    /// Whether the avatar of conversation `chat` (a row id) is to be asked for: its server has them,
    /// it has one, and nothing here has it as it is now.
    pub fn talk_wants_avatar(&self, chat: &str) -> bool {
        self.talk_avatar_refused(chat).is_none()
    }

    fn talk_avatar_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if !self.talk_caps(&account).is_some_and(|c| c.avatars) {
            return Some(NOT_THERE);
        }
        if !room.pictured(true) {
            return Some("this conversation has no avatar of its own");
        }
        (!WRITTEN).then_some(NOT_YET)
    }

    /// The avatar of the listed conversation `chat` asked for, for what the window shows. Whether it
    /// was: not while it is waited for, nor when it is known as it is now.
    pub(crate) fn talk_ask_avatar(&mut self, chat: &str) -> Result<bool, CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(self.talk_avatar_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// [`talk::Event::Avatar`]; no `_look`: it may be asked for again, later.
    pub(in super::super) fn talk_avatar_came(&mut self, _account: &str, _room: &str, _version: &str, _look: Option<AvatarLook>, _bytes: Vec<u8>) {}

    /// The account's server can be asked again: the avatars that couldn't be are let go, to be
    /// asked again by the window.
    pub(in super::super) fn talk_avatars_again(&mut self, _account: &str) {}
}
