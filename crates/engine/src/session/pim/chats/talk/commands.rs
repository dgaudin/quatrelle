// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Talk commands ask of the engine: a room opened, older messages, a message sent (or
//! sent again, or taken out of the outbox), a room read, a room made, an invitation answered.
//! Every param was checked by the command, and is checked again against what the engine knows
//! (a room listed, an invitation waiting).

use quatrelle_model::pim::talk::TalkInvitation;

use super::*;

mod asked;
mod later;

pub use asked::{AgentTalk, AgentTalkDoes, AgentTalkField, AgentTalkSaid};
pub(crate) use later::Laters;
pub use later::{TalkLaterLeft, TalkLaters};

/// The most creations waiting for an answer.
const ASKS_MAX: usize = 16;

impl Session {
    /// Why Talk's conversations can't be used now, for a command to say.
    pub(crate) fn talk_unavailable(&self) -> Option<&'static str> {
        if !self.talk_available() {
            Some("sign in to a Nextcloud server in File › Info first")
        } else if self.talk_chats.running.is_empty() {
            Some("this Nextcloud server's Talk can't be used for conversations here")
        } else {
            None
        }
    }

    /// Whether a conversation can be made and read now: an account's Nextcloud server chats.
    pub fn talk_can_chat(&self) -> bool {
        self.talk_unavailable().is_none()
    }

    /// `chat`, the conversation a box asked for, is the open one: what it asked for (a message,
    /// the files picked) never goes to another opened since, whose people aren't those meant.
    pub(crate) fn talk_still_open(&self, chat: &str) -> Result<(), CmdError> {
        if self.talk_chats.open.as_deref() == Some(chat) { Ok(()) } else { Err(CmdError::Disabled("that isn't the open conversation".into())) }
    }

    /// `room` (a listed room's row id, or none) on screen: its window filled again by the worker,
    /// and the room left told to stop watching. Open already, it is left first: its worker says nothing
    /// of a room it has open.
    pub(crate) fn talk_show(&mut self, room: Option<String>) {
        let focused = !self.talk_chats.background;
        let again = room.is_some() && self.talk_chats.open == room;
        let before = self.talk_chats.open.as_deref().and_then(talk::split_row_id).map(|(a, _)| a.to_string());
        let now = room.as_deref().and_then(talk::split_row_id).map(|(a, t)| (a.to_string(), t.to_string()));
        if let Some(account) = before.filter(|b| again || now.as_ref().is_none_or(|(a, _)| a != b)) {
            self.push_job(Job::Talk { job: talk::Job::Open { account, room: None, focused } });
        }
        self.talk_chats.open_room(room);
        self.talk_came_on_screen();
        if let Some((account, token)) = now {
            self.push_job(Job::Talk { job: talk::Job::Open { account, room: Some(token), focused } });
        }
    }

    /// The open room, as (account, token).
    pub(super) fn talk_open_room(&self) -> Result<(String, String), CmdError> {
        let open = self.talk_chats.open.as_deref().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        talk::split_row_id(open).map(|(a, t)| (a.to_string(), t.to_string())).ok_or_else(|| CmdError::Disabled("open a conversation first".into()))
    }

    /// The page before the open room's window asked of the worker, unless it was asked already.
    pub(crate) fn talk_older(&mut self) -> Result<bool, CmdError> {
        let (account, room) = self.talk_open_room()?;
        let Some(before) = self.talk_chats.older_page() else { return Ok(false) };
        self.push_job(Job::Talk { job: talk::Job::Older { account, room, before } });
        Ok(true)
    }

    /// Whether some account's server has what `of` says.
    pub(super) fn talk_some_can(&self, of: fn(&quatrelle_model::NextcloudCaps) -> bool) -> bool {
        self.talk_chats.running.keys().any(|a| self.talk_caps(a).is_some_and(of))
    }

    /// Whether what is sent to `chat` (a row id) can go without anyone being notified: a text, or,
    /// `with_files`, files and voice messages.
    pub fn talk_can_silence(&self, chat: &str, with_files: bool) -> bool {
        let caps = talk::split_row_id(chat).and_then(|(account, _)| self.talk_caps(account));
        caps.is_some_and(|c| if with_files { c.captions } else { c.silent })
    }

    /// Where what is written for `chat` goes: an answer to `reply_to`, a message the window shows
    /// that can be answered (`chat` is then the open one); nobody notified when `silent`, refused
    /// where the server would notify them all the same (`with_files`: what goes is a file or a
    /// voice message).
    pub(crate) fn talk_place(&self, chat: &str, reply_to: Option<&str>, silent: bool, with_files: bool) -> Result<talk::Place, CmdError> {
        if reply_to.is_some() {
            self.talk_still_open(chat)?;
        }
        let reply_to = self.talk_reply_target(reply_to)?;
        if silent && !self.talk_can_silence(chat, with_files) {
            return Err(CmdError::Disabled(NOT_THERE.into()));
        }
        Ok(talk::Place { silent, ..talk::Place::answering(reply_to) })
    }

    /// `text` (as Talk writes it) sent to the open room at `place` ([`Session::talk_place`]), `typed`
    /// being what the user wrote: a mention is shown by name while the message is going out. Its
    /// local id, until the server numbers it.
    pub(crate) fn talk_send_text(&mut self, text: &str, typed: &str, place: talk::Place) -> Result<String, CmdError> {
        let (account, room) = self.talk_open_room()?;
        if self.talk_chats.read_only {
            return Err(CmdError::Disabled("this conversation is read-only".into()));
        }
        if text.trim().is_empty() {
            return Err(CmdError::Params("`text` is empty".into()));
        }
        let longest = self.talk_longest(&account);
        if text.chars().count() > longest {
            return Err(CmdError::Params(format!("a message is at most {longest} characters")));
        }
        let local = format!("talk-{}", self.fresh_id());
        self.push_job(Job::Talk { job: talk::Job::Send { account, room, local: local.clone(), text: text.to_string(), place } });
        self.talk_chats.keep_shown(&local, typed);
        Ok(local)
    }

    /// The account whose outbox holds the message `local`.
    fn talk_outbox_of(&self, local: &str) -> Result<String, CmdError> {
        self.talk_chats
            .accounts
            .iter()
            .find(|(_, a)| a.outbox.iter().any(|o| o.local == local))
            .map(|(id, _)| id.clone())
            .ok_or_else(|| CmdError::Params("no such message going out".into()))
    }

    pub(crate) fn talk_retry_send(&mut self, local: &str) -> Result<(), CmdError> {
        let account = self.talk_outbox_of(local)?;
        self.push_job(Job::Talk { job: talk::Job::Retry { account, local: local.to_string() } });
        Ok(())
    }

    pub(crate) fn talk_discard_send(&mut self, local: &str) -> Result<(), CmdError> {
        let account = self.talk_outbox_of(local)?;
        self.push_job(Job::Talk { job: talk::Job::Discard { account, local: local.to_string() } });
        Ok(())
    }

    /// The open room read up to its message `last`, the last one the window shows.
    pub(crate) fn talk_mark_read(&mut self, last: i64) -> Result<(), CmdError> {
        let (account, room) = self.talk_open_room()?;
        let row = talk::row_id(&account, &room);
        self.talk_chats.marked = Some((row.clone(), last));
        self.talk_send_mark_read(&row, last);
        Ok(())
    }

    /// A room named `name` made on `account`'s server: the ask's number.
    pub(crate) fn talk_make(&mut self, account: &str, name: &str) -> Result<u64, CmdError> {
        self.talk_make_then(account, name, None)
    }

    /// [`Self::talk_make`], and `after` done once the room exists (nothing if it can't be made).
    pub(super) fn talk_make_then(&mut self, account: &str, name: &str, after: Option<After>) -> Result<u64, CmdError> {
        if !self.talk_chats.running.contains_key(account) {
            return Err(CmdError::Params(format!("`{account}` has no Nextcloud server that chats")));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > talk::MAX_NAME || name.chars().any(char::is_control) {
            return Err(CmdError::Params(format!("`name` is a name of at most {} characters on one line", talk::MAX_NAME)));
        }
        if self.talk_chats.asks.len() >= ASKS_MAX {
            return Err(CmdError::Disabled("too many conversations are being made: wait for their answers".into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.asks.insert(ask, account.to_string());
        if let Some(after) = after {
            self.talk_chats.after.insert(ask, after);
        }
        self.push_job(Job::Talk { job: talk::Job::Create { account: account.to_string(), ask, name: name.to_string() } });
        Ok(ask)
    }

    /// The invitation `id` of `account` answered.
    pub(crate) fn talk_answer(&mut self, account: &str, id: i64, accept: bool) -> Result<(), CmdError> {
        let waiting = self.talk_chats.invitations.iter().any(|(a, i): &(String, TalkInvitation)| a == account && i.id == id);
        if !waiting {
            return Err(CmdError::Params("no such invitation".into()));
        }
        self.push_job(Job::Talk { job: talk::Job::Invitation { account: account.to_string(), id, accept } });
        Ok(())
    }
}
