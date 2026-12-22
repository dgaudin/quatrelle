// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message pinned in its room, a reminder on a message, a room unread from a message. Pinning
//! is a moderator's, on a server with `pinned-messages`: the open room's pinned messages are its
//! worker's list ([`TalkChats::pinned`]), a pin shown at once, the list read again after a
//! refusal. A reminder (`remind-me-later`) is after now and at most a year ahead, at most
//! [`REMINDERS_MAX`] set from here an account, and taken off only when it is known; it shows at
//! once, the worker's word stands. Unread from a message is read up to the one before it.
//!
//! What is hostile here: the pinned list and the reminders came from a server, through the
//! worker: an id is a message's number, a room's token is checked, a name and an excerpt are put
//! on one line and cut, the counts and the times are bounded.

use quatrelle_model::pim::talk::valid_token;
use quatrelle_model::pim::teams::{ChatSetting, MAX_AHEAD, MAX_PINNED, NAME_SHOWN, PinnedMessage, SetReminder, short_line};

use super::sharing::sender_name;
use super::*;

/// How much of a pinned message's text the band shows.
const EXCERPT: usize = 200;
/// The most reminders kept of an account, set from here or due.
const REMINDERS_MAX: usize = 500;

/// A reminder's place: soonest first, then by room and message.
fn by_time(a: &SetReminder, b: &SetReminder) -> std::cmp::Ordering {
    (a.at, &a.room, &a.message).cmp(&(b.at, &b.room, &b.message))
}

impl TalkChats {
    /// The reminders shown, made again from what the workers last said.
    pub(super) fn reminders_again(&mut self) {
        let (mut here, mut due) = (Vec::new(), Vec::new());
        for (h, d) in self.reminders_said.values() {
            here.extend(h.iter().cloned());
            due.extend(d.iter().cloned());
        }
        here.sort_by(by_time);
        due.sort_by(by_time);
        self.reminders_here = here;
        self.reminders_due = due;
    }

    /// The reminder on message `message` of room `row` shown again as account `account`'s worker
    /// last said it (a change of it refused).
    fn reminder_back(&mut self, account: &str, row: &str, message: &str) {
        let of = |x: &SetReminder| x.room == row && x.message == message;
        self.reminders_here.retain(|x| !of(x));
        self.reminders_due.retain(|x| !of(x));
        if let Some((h, d)) = self.reminders_said.get(account) {
            self.reminders_here.extend(h.iter().filter(|x| of(x)).cloned());
            self.reminders_due.extend(d.iter().filter(|x| of(x)).cloned());
        }
        self.reminders_here.sort_by(by_time);
        self.reminders_due.sort_by(by_time);
    }
}

impl Session {
    /// [`talk::Event::Pinned`]: the open room's pinned messages, each a message's number, the name
    /// and the excerpt on one line and cut, at most [`MAX_PINNED`]; another room's are passed over.
    pub(super) fn talk_pinned(&mut self, account: &str, token: &str, messages: Vec<PinnedMessage>) {
        let row = talk::row_id(account, token);
        if !valid_token(token) || self.talk_chats.open.as_deref() != Some(row.as_str()) {
            return;
        }
        let list = messages
            .into_iter()
            .filter(|p| message_number(&p.id).is_ok())
            .take(MAX_PINNED)
            .map(|p| PinnedMessage { author: short_line(&p.author, NAME_SHOWN), excerpt: short_line(&p.excerpt, EXCERPT), ..p })
            .collect();
        self.talk_chats.pinned = Some((row, list));
    }

    /// Message `message` of the listed room `chat` pinned (`on`) or unpinned: a moderator's, on a
    /// server with `pinned-messages`. The open room's band shows it at once.
    pub(crate) fn talk_pin(&mut self, chat: &str, message: &str, on: bool) -> Result<(), CmdError> {
        self.talk_set(chat, ChatSetting::Pin { message: message.to_string(), on })?;
        let t = &self.talk_chats;
        let shown = t.window.iter().find(|m| on && t.open.as_deref() == Some(chat) && m.id == message).map(|m| PinnedMessage {
            id: m.id.clone(),
            author: sender_name(&m.sender),
            excerpt: short_line(&m.plain_or_files(), EXCERPT),
            at: self.clock.now.saturating_mul(1000),
            expires: m.expires,
        });
        if let Some((row, list)) = self.talk_chats.pinned.as_mut()
            && row == chat
        {
            list.retain(|p| p.id != message);
            if let Some(p) = shown {
                list.insert(0, p);
                list.truncate(MAX_PINNED);
            }
        }
        Ok(())
    }

    /// A pin of message `message` of room `token` refused: a pin shown goes, and the open room's
    /// list is read again from the server.
    pub(super) fn talk_pin_refused(&mut self, account: &str, token: &str, message: &str, on: bool) {
        let row = talk::row_id(account, token);
        let Some((shown, list)) = self.talk_chats.pinned.as_mut() else { return };
        if *shown != row {
            return;
        }
        if on {
            list.retain(|p| p.id != message);
        }
        self.push_job(Job::Talk { job: talk::Job::Pinned { account: account.to_string(), room: token.to_string() } });
    }

    /// A reminder on message `message` of the listed room `chat` at `at` (seconds since 1970:
    /// after now, at most a year ahead), or taken off (`at` 0) when one is known on it, on a
    /// server with `remind-me-later`. Shown at once.
    pub(crate) fn talk_remind(&mut self, chat: &str, message: &str, at: i64) -> Result<(), CmdError> {
        let (account, _, _) = self.talk_aimed(chat)?;
        let of = |x: &SetReminder| x.room == chat && x.message == message;
        let t = &self.talk_chats;
        if at == 0 && !t.reminders_here.iter().chain(&t.reminders_due).any(of) {
            return Err(CmdError::Disabled("no reminder on that message is known".into()));
        }
        let set = t.reminders_here.iter().filter(|x| t.account_of(&x.room) == Some(account.as_str()) && !of(x)).count();
        if at != 0 && set >= REMINDERS_MAX {
            return Err(CmdError::Disabled("too many reminders are set: take some off first".into()));
        }
        self.talk_set(chat, ChatSetting::Remind { message: message.to_string(), at })?;
        let t = &mut self.talk_chats;
        t.reminders_here.retain(|x| !of(x));
        t.reminders_due.retain(|x| !of(x));
        if at > 0 {
            t.reminders_here.push(SetReminder { room: chat.to_string(), message: message.to_string(), at });
            t.reminders_here.sort_by(by_time);
        }
        Ok(())
    }

    /// A reminder on message `message` of room `token` refused: shown again as the worker last
    /// said it.
    pub(super) fn talk_remind_refused(&mut self, account: &str, token: &str, message: &str) {
        let row = talk::row_id(account, token);
        self.talk_chats.reminder_back(account, &row, message);
    }

    /// [`talk::Event::Reminders`]: account `account`'s reminders, set from here and due, in place
    /// of those it said before; a room's token checked, an id a message's number, a time after
    /// 1970 and at most a year ahead, at most [`REMINDERS_MAX`] of each.
    pub(super) fn talk_reminders(&mut self, account: &str, set_here: Vec<SetReminder>, due: Vec<SetReminder>) {
        let last = self.clock.now.saturating_add(MAX_AHEAD);
        let keep = |list: Vec<SetReminder>| -> Vec<SetReminder> {
            list.into_iter()
                .filter(|x| valid_token(&x.room) && message_number(&x.message).is_ok() && x.at > 0 && x.at <= last)
                .take(REMINDERS_MAX)
                .map(|x| SetReminder { room: talk::row_id(account, &x.room), ..x })
                .collect()
        };
        let said = (keep(set_here), keep(due));
        self.talk_chats.reminders_said.insert(account.to_string(), said);
        self.talk_chats.reminders_again();
    }

    /// The open room `chat` unread from its message `message`, another's that the window shows:
    /// read up to the message before it, on a server with `chat-unread`. It stays unread while
    /// on screen.
    pub(crate) fn talk_unread_from(&mut self, chat: &str, message: &str) -> Result<(), CmdError> {
        let (m, number) = self.talk_shown(chat, message)?;
        if self.talk_mine(chat, m) {
            return Err(CmdError::Disabled("one's own message is read already".into()));
        }
        let window = &self.talk_chats.window;
        let before = window.iter().position(|w| w.id == message).and_then(|i| i.checked_sub(1)).and_then(|i| window.get(i));
        let (before, at) = match before {
            Some(b) => (b.id.clone(), b.created),
            None if number > 1 => (number.saturating_sub(1).to_string(), m.created.saturating_sub(1)),
            None => return Err(CmdError::Disabled("nothing is before that message".into())),
        };
        self.talk_set(chat, ChatSetting::ReadUpTo { message: before, at })
    }
}
