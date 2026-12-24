// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The gestures on a Talk message: a reply, a reaction set or taken back, an edit, a deletion.
//! Each is handed to the worker as a send is (it goes through the outbox, in order) and drawn at
//! once over the open room's messages until the worker lists it, so a chip clicked twice shows
//! the last wish and sends both ([`shown_reactions`]).
//!
//! What may be done: only where the server's `spreed` says it can (`reactions`, `edit-messages`,
//! `delete-messages`); an edit only of the user's own message (not a system line, nor one with a
//! file, nor deleted) in the day it was written ([`EDIT_SECS`]), a deletion in its first six hours
//! ([`DELETE_SECS`]) or, where the server says so (`delete-messages-unlimited`), at any time; a
//! reaction an emoji ([`reactable`]), at most [`MAX_REACTIONS`] kinds on a message; a reply to a
//! message the open room's window shows and Talk lets be answered.
//!
//! What is hostile here: the commands' params (a message's id, an emoji, a text, a reply's
//! target), checked before anything is drawn or sent, and the answer to "who reacted" (cut to a
//! hundred names, the emojis checked). What it protects: only the user's own messages are changed,
//! nothing is ever sent for a message the window doesn't show, and what the screen draws is what
//! was handed over.

use quatrelle_mime::{Typed, teams_typed};
use quatrelle_model::pim::teams::{MAX_ID, MAX_REACTIONS, MessageKind, OutKind, OutState, Sender, reactable, same_reaction};

use super::super::chat_change_in;
use super::super::teams::shown_reactions;
use super::*;

mod polls;
mod threads;

pub use polls::{PollMaking, Polls};
pub use threads::{OpenThread, TalkFollowed, Threads};

/// How long after it was written the user's message can be edited, in seconds.
pub const EDIT_SECS: i64 = 86_400;
/// How long after it was written the user's message can be deleted, in seconds, on a server that
/// has a limit.
pub const DELETE_SECS: i64 = 21_600;
/// The most names kept of "who reacted", over every emoji of the message.
const REACTORS_MAX: usize = 100;
/// The prefix of the id of a message still going out, as the worker reads it.
pub(super) const LOCAL: &str = "local:";

/// What an account's server lets be done to a message.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Can {
    pub(super) reactions: bool,
    pub(super) edit: bool,
    pub(super) delete: bool,
    /// A deletion has no time limit.
    pub(super) delete_old: bool,
    /// Who may write in a room is a right it says of the user (`chat-permission`).
    pub(super) writing_is_a_right: bool,
    /// It has threads.
    pub(super) threads: bool,
}

/// A message's id as the server numbers it: digits, as `to_string` writes them.
fn numbered(id: &str) -> Option<i64> {
    id.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == id)
}

impl TalkChats {
    fn can(&self, of: fn(&Can) -> bool) -> bool {
        let account = self.open.as_deref().and_then(talk::split_row_id).map(|(a, _)| a);
        account.and_then(|a| self.gestures.get(a)).is_some_and(of)
    }

    /// `m`'s chips: its reactions with the user's own going out drawn over them.
    pub fn shown_reactions<'a>(&'a self, m: &'a ChatMessage) -> Vec<super::super::teams::ShownReaction<'a>> {
        // The one of the two that shows the message has what goes out of it.
        let of = self.thread.as_ref().filter(|t| t.outgoing.iter().any(|o| o.what.message() == Some(m.id.as_str())));
        shown_reactions(of.map_or(&self.outgoing, |t| &t.outgoing), m, "")
    }

    /// Whether a reaction is offered on the open room's messages: the server has them.
    pub fn can_react(&self) -> bool {
        self.can(|c| c.reactions)
    }

    /// Whether a deletion of the open room's message `id` is going out.
    fn deleting(&self, id: &str) -> bool {
        self.going_out().any(|o| matches!(&o.what, OutKind::Delete { message, .. } if message == id))
    }

    /// Whether `m` (of the user `me`) may be edited now (`now`, seconds): their own message, not
    /// a system line, not deleted, without a file, written less than a day ago, not being
    /// deleted, on a server that edits.
    pub fn editable(&self, m: &ChatMessage, me: &str, now: i64) -> bool {
        self.can(|c| c.edit) && own(m, me) && m.attachments.is_empty() && fresh(m, now, EDIT_SECS) && !self.deleting(&m.id)
    }

    /// Whether `m` may be deleted now: their own message, not a system line, not deleted, written
    /// less than six hours ago (at any time on a server without that limit), not being deleted, on
    /// a server that deletes.
    pub fn deletable(&self, m: &ChatMessage, me: &str, now: i64) -> bool {
        self.can(|c| c.delete) && own(m, me) && (self.can(|c| c.delete_old) || fresh(m, now, DELETE_SECS)) && !self.deleting(&m.id)
    }

    /// The answer to a "who reacted" asked for: kept when it is the one waited for and the room
    /// is still open, at most [`REACTORS_MAX`] names, only emojis a reaction can be.
    pub(super) fn take_reactors(&mut self, account: &str, ask: u64, room: &str, message: String, list: Vec<talk::TalkReactors>) {
        let row = talk::row_id(account, room);
        if self.reactors_ask != Some(ask) || self.open.as_deref() != Some(row.as_str()) || message.len() > MAX_ID {
            return;
        }
        self.reactors_ask = None;
        let mut left = REACTORS_MAX;
        let list = list
            .into_iter()
            .filter(|r| reactable(&r.emoji))
            .take(MAX_REACTIONS)
            .map(|mut r| {
                r.people.truncate(left);
                left = left.saturating_sub(r.people.len());
                r
            })
            .collect();
        self.reactors = Some((row, message, list));
    }
}

/// Whether `m` is a message of the user `me` (not a system line, not deleted, shown).
fn own(m: &ChatMessage, me: &str) -> bool {
    !me.is_empty()
        && m.kind == MessageKind::Message
        && m.deleted.is_none()
        && !m.unshowable
        && matches!(&m.sender, Sender::User { id, .. } if id == me)
}

/// Whether `m` was written less than `secs` seconds before `now`.
fn fresh(m: &ChatMessage, now: i64, secs: i64) -> bool {
    now.saturating_sub(m.created / 1000) < secs
}

impl Session {
    /// The open room `chat`'s message `message`, as the window shows it, and its number.
    pub(super) fn talk_shown(&self, chat: &str, message: &str) -> Result<(&ChatMessage, i64), CmdError> {
        let gone = || CmdError::Disabled("that message isn't in the open conversation".into());
        if self.talk_chats.open.as_deref() != Some(chat) {
            return Err(CmdError::Disabled("that isn't the open conversation".into()));
        }
        let number = numbered(message).ok_or_else(gone)?;
        let m = self.talk_chats.held(message).ok_or_else(gone)?;
        Ok((m, number))
    }

    /// The number of the message a reply answers: one the window shows that can be answered.
    pub(crate) fn talk_reply_target(&self, reply_to: Option<&str>) -> Result<Option<i64>, CmdError> {
        let Some(id) = reply_to else { return Ok(None) };
        let refused = || CmdError::Params("`replyTo` names a message of the open conversation that can be answered".into());
        let number = numbered(id).ok_or_else(refused)?;
        let m = self.talk_chats.held(id).ok_or_else(refused)?;
        if !m.replyable || m.deleted.is_some() || m.kind != MessageKind::Message {
            return Err(refused());
        }
        Ok(Some(number))
    }

    /// The user's id on the account of the open room.
    fn talk_me(&self, account: &str) -> String {
        self.talk_user(account).unwrap_or_default().to_string()
    }

    /// The gesture `what` handed to the worker for the open room, drawn at once; its local id.
    fn talk_queue(&mut self, what: OutKind, text: &str, typed: Option<&str>) -> Result<String, CmdError> {
        let (account, room) = self.talk_open_room()?;
        let row = talk::row_id(&account, &room);
        if self.talk_chats.read_only {
            return Err(CmdError::Disabled("this conversation is read-only".into()));
        }
        let waiting = usize::try_from(self.talk_chats.unsent).unwrap_or(usize::MAX).saturating_add(self.talk_chats.drawn.len());
        if waiting >= OUTBOX_MAX {
            return Err(CmdError::Disabled("too many messages are going out: wait for them".into()));
        }
        let local = format!("talk-{}", self.fresh_id());
        if let Some(typed) = typed {
            self.talk_chats.keep_shown(&local, typed);
        }
        let shown = Outgoing {
            seq: 0,
            local: local.clone(),
            chat: row,
            body: ChatText::default(),
            mentions: Vec::new(),
            what: what.clone(),
            parts: Vec::new(),
            state: OutState::Waiting,
            thread: None,
            title: None,
            page: None,
            refused: Vec::new(),
        };
        self.talk_chats.drawn.push(shown);
        let extra = self.talk_chats.drawn.len().saturating_sub(OUTBOX_MAX);
        self.talk_chats.drawn.drain(..extra);
        self.talk_chats.remake_outgoing();
        self.push_job(Job::Talk { job: talk::Job::Change { account, room, local: local.clone(), what, text: text.to_string() } });
        Ok(local)
    }

    /// The user's reaction `emoji` on the open room `chat`'s message `message` set, or taken back
    /// when it is theirs now (as the chips show it), drawn at once. Its local id, and whether it
    /// is set.
    pub(crate) fn talk_react(&mut self, chat: &str, message: &str, emoji: &str) -> Result<(String, bool), CmdError> {
        if !self.talk_chats.can_react() {
            return Err(CmdError::Disabled("this Nextcloud server doesn't take reactions".into()));
        }
        let (m, _) = self.talk_shown(chat, message)?;
        if m.deleted.is_some() || m.unshowable || m.kind != MessageKind::Message || self.talk_chats.deleting(message) {
            return Err(CmdError::Disabled("this message takes no reaction".into()));
        }
        if !reactable(emoji) {
            return Err(CmdError::Params("a reaction is an emoji".into()));
        }
        let shown = self.talk_chats.shown_reactions(m);
        let chip = shown.iter().find(|r| same_reaction(r.emoji, emoji));
        if chip.is_none() && shown.len() >= MAX_REACTIONS {
            return Err(CmdError::Disabled("this message has all the reactions it can show".into()));
        }
        let on = !chip.is_some_and(|r| r.mine);
        let created = m.created;
        let what = OutKind::React { message: message.to_string(), created, emoji: emoji.to_string(), on };
        Ok((self.talk_queue(what, "", None)?, on))
    }

    /// The message `message` of the open room edited to `text` (Talk's form; `typed` what the user
    /// wrote, shown while it goes out), or, with `local`, a message of the user's going out: a
    /// send not gone yet takes the new text in place, one posted waits for its number. Its local
    /// id.
    pub(crate) fn talk_edit(&mut self, chat: &str, message: Option<&str>, local: Option<&str>, text: &str, typed: &str) -> Result<String, CmdError> {
        if text.trim().is_empty() {
            return Err(CmdError::Params("`text` is empty".into()));
        }
        let (account, _) = self.talk_open_room()?;
        let longest = self
            .nextcloud
            .accounts
            .get(&account)
            .and_then(|n| n.caps.as_ref())
            .map_or(MAX_TEXT, |c| usize::try_from(c.max_length).unwrap_or(MAX_TEXT).min(MAX_TEXT));
        if text.chars().count() > longest {
            return Err(CmdError::Params(format!("a message is at most {longest} characters")));
        }
        if self.talk_chats.open.as_deref() != Some(chat) {
            return Err(CmdError::Disabled("that isn't the open conversation".into()));
        }
        let target = match (message, local) {
            (Some(m), None) => Edited::Message(m),
            (None, Some(l)) => Edited::Local(l),
            _ => return Err(CmdError::Params("`message` (one's own message) or `local` (one going out) is required, not both".into())),
        };
        match target {
            Edited::Message(message) => {
                if !self.talk_chats.can(|c| c.edit) {
                    return Err(CmdError::Disabled("this Nextcloud server doesn't take edits".into()));
                }
                let (m, _) = self.talk_shown(chat, message)?;
                let me = self.talk_me(&account);
                if !self.talk_chats.editable(m, &me, self.clock.now) {
                    return Err(CmdError::Disabled("only one's own message of the last day can be edited".into()));
                }
                let what = OutKind::Edit { message: message.to_string(), created: m.created };
                self.talk_queue(what, text, Some(typed))
            }
            Edited::Local(local) => {
                let going = self.talk_chats.going_out().find(|o| o.local == local && o.what == OutKind::Send);
                let Some(going) = going else { return Err(CmdError::Params("no such message going out".into())) };
                if matches!(going.state, OutState::Waiting | OutState::NotSent { .. }) {
                    self.talk_chats.keep_shown(local, typed);
                    self.talk_chats.remake_outgoing();
                    self.push_job(Job::Talk { job: talk::Job::Revise { account, local: local.to_string(), text: text.to_string() } });
                    return Ok(local.to_string());
                }
                if !self.talk_chats.can(|c| c.edit) {
                    return Err(CmdError::Disabled("this Nextcloud server doesn't take edits".into()));
                }
                let what = OutKind::Edit { message: format!("{LOCAL}{local}"), created: 0 };
                self.talk_queue(what, text, Some(typed))
            }
        }
    }

    /// The open room's message `message` deleted, drawn at once. Its local id.
    pub(crate) fn talk_delete_message(&mut self, chat: &str, message: &str) -> Result<String, CmdError> {
        let (m, _) = self.talk_shown(chat, message)?;
        let (account, _) = self.talk_open_room()?;
        let me = self.talk_me(&account);
        if !self.talk_chats.deletable(m, &me, self.clock.now) {
            return Err(CmdError::Disabled("only one's own message of the last hours can be deleted, once".into()));
        }
        let what = OutKind::Delete { message: message.to_string(), created: m.created };
        self.talk_queue(what, "", None)
    }

    /// The user as the open room's account has them: their messages are the ones whose author it is.
    pub(in super::super) fn talk_reader(&self) -> Option<&str> {
        self.talk_user(self.talk_chats.account_of(self.talk_chats.open.as_deref()?)?)
    }

    /// What the box of the open room loads to edit message `message` of those shown there ([`Self::talk_words`]).
    pub(in super::super) fn talk_typed(&self, message: &str) -> Option<Typed> {
        self.talk_words(self.talk_chats.window.iter(), &self.talk_chats.outgoing, message)
    }

    /// The same for the box of the thread open beside it: its first message and its answers.
    pub fn talk_thread_typed(&self, message: &str) -> Option<Typed> {
        self.talk_words(self.talk_chats.thread_messages(), &self.talk_chats.thread.as_ref()?.outgoing, message)
    }

    /// The words of `message` for an edit: an id of `shown` that can be edited now, its edit going out
    /// (in `outgoing`) before its own; or `local:` and the local id of a message of `outgoing`. None
    /// when the box can't hold them whole.
    fn talk_words<'a>(&self, mut shown: impl Iterator<Item = &'a ChatMessage>, outgoing: &[Outgoing], message: &str) -> Option<Typed> {
        if let Some(local) = message.strip_prefix(LOCAL) {
            let o = outgoing.iter().find(|o| o.local == local && o.what == OutKind::Send)?;
            return teams_typed(&o.body, &o.mentions);
        }
        let m = shown.find(|m| m.id == message)?;
        if !self.talk_chats.editable(m, self.talk_reader()?, self.clock.now) {
            return None;
        }
        match chat_change_in(outgoing, &m.id).filter(|o| matches!(o.what, OutKind::Edit { .. })) {
            Some(o) => teams_typed(&o.body, &o.mentions),
            None => teams_typed(&m.body, &m.mentions),
        }
    }

    /// Who reacted to the open room's message `message` asked of the worker: the ask's number.
    pub(crate) fn talk_ask_reactors(&mut self, chat: &str, message: &str) -> Result<u64, CmdError> {
        if !self.talk_chats.can_react() {
            return Err(CmdError::Disabled("this Nextcloud server doesn't take reactions".into()));
        }
        let (_, number) = self.talk_shown(chat, message)?;
        let (account, room) = self.talk_open_room()?;
        let ask = self.fresh_id();
        self.talk_chats.reactors = None;
        self.talk_chats.reactors_ask = Some(ask);
        self.push_job(Job::Talk { job: talk::Job::Reactors { account, room, message: number, ask } });
        Ok(ask)
    }
}

/// What an edit aims at.
enum Edited<'a> {
    /// A message of the room, by its id.
    Message(&'a str),
    /// A message of the user's going out, by its local id.
    Local(&'a str),
}
