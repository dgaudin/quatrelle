// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sounds in the open room, as the engine keeps them ([`Sounds`]): a voice message recorded by the
//! window sent (`talk.sendVoice`), and a shared sound's bytes fetched to be listened to
//! (`talk.listen`), handed to the window once ([`Session::take_talk_heard`]). The engine opens no
//! microphone and plays nothing: the window does.
//!
//! What is hostile here: the message's file is a stranger's (its path is asked for only when it is
//! on the user's own server, its bytes are bounded and never written to the disk), and the
//! command's `path`, an agent's to give: it must be a WAV, and a file that isn't one of the
//! window's own recordings is never deleted.

use quatrelle_model::pim::talk::NOT_YET;

use super::super::*;

/// A sound fetched, for the window to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkHeard {
    /// The message and its file, as the window knows them.
    pub message: String,
    pub attachment: String,
    /// Its bytes, or why they couldn't be had (on one line).
    pub result: Result<Vec<u8>, String>,
}

/// How a voice message went, for the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkVoiceSent {
    pub ask: u64,
    /// The conversation it was for (a row id), and its file: kept when it wasn't sent.
    pub chat: String,
    pub path: String,
    /// Why it wasn't sent.
    pub error: Option<String>,
}

/// What the engine keeps of the sounds.
#[derive(Clone, Debug, Default)]
pub struct Sounds {
    pub(super) heard: VecDeque<TalkHeard>,
    pub(super) sent: VecDeque<TalkVoiceSent>,
}

impl Sounds {
    /// `account`'s worker stopped: what was asked of it isn't waited for.
    pub(in super::super) fn forget(&mut self, _account: &str) {}
}

impl Session {
    /// Why voice messages can't be sent now, for a command to say.
    pub(crate) fn talk_voice_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or(Some(NOT_YET))
    }

    /// Why a shared sound can't be listened to now.
    pub(crate) fn talk_listen_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or(Some(NOT_YET))
    }

    /// Whether a voice message can be sent to `chat` (a row id): offered only where it can.
    pub fn talk_can_voice(&self, _chat: &str) -> bool {
        false
    }

    /// Whether the sound `attachment` of the open room's message `message` can be fetched to be
    /// listened to: on the user's own server, within the size taken.
    pub fn talk_can_listen(&self, _message: &str, _attachment: &str) -> bool {
        false
    }

    /// The WAV at `path` sent to the open room `chat` as a voice message, answering `reply_to`
    /// when given; its ask.
    pub(crate) fn talk_send_voice(&mut self, _chat: &str, _path: &str, _reply_to: Option<&str>) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The sound `attachment` of message `message` of the open room `chat` asked for; whether it
    /// was: not again while it is being fetched.
    pub(crate) fn talk_ask_sound(&mut self, _chat: &str, _message: &str, _attachment: &str) -> Result<bool, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The message's sound `attachment` is being fetched.
    pub fn talk_fetching_sound(&self, _message: &str, _attachment: &str) -> bool {
        false
    }

    /// The next sound fetched, once each.
    pub fn take_talk_heard(&mut self) -> Option<TalkHeard> {
        self.talk_chats.sounds.heard.pop_front()
    }

    /// How the next voice message sent went, once each.
    pub fn take_talk_voice_sent(&mut self) -> Option<TalkVoiceSent> {
        self.talk_chats.sounds.sent.pop_front()
    }

    /// [`talk::Event::VoiceSent`].
    pub(in super::super) fn talk_voice_sent(&mut self, _account: &str, _ask: u64, _error: Option<String>) {}

    /// [`talk::Event::Heard`].
    pub(in super::super) fn talk_sound_came(&mut self, _account: &str, _ask: u64, _result: Result<Vec<u8>, String>) {}
}
