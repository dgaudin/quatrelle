// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together in the open conversation, with the words that go with them, as the engine
//! keeps them ([`Parcels`]): what is on its way (`talk.sendFiles`), how far it is, and what wasn't
//! shared, given back to the window with its words as the command was given them
//! ([`Session::take_talk_parcel_left`]).
//!
//! What is hostile here: the paths are the command's, an agent's too (each is an ordinary file of 1
//! byte to [`FILE_MAX_UPLOAD`] or nothing is sent, and a recording of the user's voice is refused to
//! an agent: `Session::agent_may_run`), and what the worker says of a file is one of the sentences
//! it has.

use quatrelle_model::pim::talk::{NOT_YET, NewParcel, ParcelLeft};

use super::*;

/// Files can be shared together: said once they can.
const WRITTEN: bool = false;

/// Files on their way to a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkParcel {
    /// The conversation (a row id).
    pub chat: String,
    /// How many of them are there, and how many go.
    pub done: u32,
    pub of: u32,
}

/// What of the files sent to a conversation wasn't shared, for its box.
#[derive(Clone, Debug, PartialEq)]
pub struct TalkParcelLeft {
    pub chat: String,
    /// The params of `talk.sendFiles` for what is left: the files that weren't shared, and the words
    /// when they didn't go either. As a refused command's, they go back in the box.
    pub params: Value,
    /// Why, for each of these files.
    pub why: Vec<ParcelLeft>,
}

/// What the engine keeps of the files going together.
#[derive(Debug, Default)]
pub(in super::super) struct Parcels {
    /// By ask.
    going: BTreeMap<u64, TalkParcel>,
    left: VecDeque<TalkParcelLeft>,
}

impl Session {
    /// Whether files can be sent to `chat` (a row id): offered only where they can.
    pub fn talk_can_send_files(&self, chat: &str) -> bool {
        self.talk_parcel_refused(chat).is_none()
    }

    /// Why `chat` takes no files: nothing can be written in it (read-only, or a waiting room its
    /// moderators alone go past), or it is on another server that takes none from here.
    fn talk_parcel_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if !self.talk_chats.can_write(chat) {
            Some("this conversation is read-only")
        } else if room.lobby && !room.moderates() {
            Some("only moderators can write in this conversation for now")
        } else if room.federated && !self.talk_federated_files(&account) {
            Some(FILES_FEDERATED)
        } else {
            (!WRITTEN).then_some(NOT_YET)
        }
    }

    /// `parcel` (checked: [`NewParcel::check`]) sent to the open conversation `chat`; `_given`, the
    /// command's params, kept for what isn't shared. Its ask.
    pub(crate) fn talk_send_parcel(&mut self, chat: &str, _parcel: NewParcel, _given: &Value) -> Result<u64, CmdError> {
        self.talk_still_open(chat)?;
        Err(CmdError::Disabled(self.talk_parcel_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// The files going to `chat`, the first asked for.
    pub fn talk_parcel(&self, chat: &str) -> Option<&TalkParcel> {
        self.talk_chats.parcels.going.values().find(|p| p.chat == chat)
    }

    /// How many lots of files are on their way: lost, or not known to have gone, if Quatrelle
    /// closes now.
    pub fn talk_parcels_sending(&self) -> usize {
        self.talk_chats.parcels.going.len()
    }

    /// What the next lot of files couldn't share, once each, the oldest first.
    pub fn take_talk_parcel_left(&mut self) -> Option<TalkParcelLeft> {
        self.talk_chats.parcels.left.pop_front()
    }

    /// [`talk::Event::ParcelStep`].
    pub(in super::super) fn talk_parcel_step(&mut self, _account: &str, ask: u64, done: u32, of: u32) {
        if let Some(p) = self.talk_chats.parcels.going.get_mut(&ask) {
            (p.done, p.of) = (done, of);
        }
    }

    /// [`talk::Event::ParcelDone`]: also told of an account that stopped meanwhile, whose files may
    /// have arrived all the same ([`Session::talk_parcels_stopped`]).
    pub(in super::super) fn talk_parcel_done(&mut self, _account: &str, ask: u64, _left: Vec<ParcelLeft>, _caption_left: bool) {
        self.talk_chats.parcels.going.remove(&ask);
    }

    /// `account`'s worker stopped: what was on its way for it isn't waited for any more.
    pub(in super::super) fn talk_parcels_stopped(&mut self, account: &str) {
        self.talk_chats.parcels.going.retain(|_, p| talk::split_row_id(&p.chat).is_none_or(|(a, _)| a != account));
    }
}
