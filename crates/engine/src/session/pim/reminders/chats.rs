// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation's message reminder in the Reminders window, beside the calendar's and the
//! tasks'. Talk's: the server keeps it and says it is due by a notification, which the worker
//! reads into its list of the reminders due ([`TalkChats::reminders_due`], from
//! `talk::Event::Reminders`): that list is the one word here, the notification itself never
//! being announced as a conversation's news too. Who wrote the message is what that notification
//! says ([`TalkChats::reminder_note`]).
//!
//! Answered as the others are, under a key of its own ([`chat_reminder_key`]): dismissed here
//! only (its key at 0, the server told nothing: its notification stays there, for the user's
//! other devices); snoozed by a new reminder on the server, the old key put at 0 only once the
//! server took it, so a snooze waiting for the network, or refused, leaves the reminder due.
//!
//! Teams' are kept on this computer only, with the chat's other settings of its own
//! (`chats/teams/local.rs`): one comes due at its time, also when Quatrelle was closed then (its
//! file read back at start). Dismissed, its key goes to 0 and it is taken off the file; snoozed,
//! its new time is set here at once (a refusal puts the old one back, due again).
//!
//! What is hostile here: the room, the message and the time came from a server through the
//! worker, checked there and again as they came in (`chats/talk/pins.rs`, `chats/teams/local.rs`);
//! the names are on one line and cut; a key read back from the settings is taken apart with care.

use quatrelle_model::pim::talk;
use quatrelle_model::pim::teams::{CHAT_REMINDER_KEPT, ChatSetting, MAX_ID, NAME_SHOWN, chat_reminder_kept, short_line};

use super::*;
use crate::session::pim::chats::ChatService;

/// The message of a conversation a reminder is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatReminder {
    pub service: ChatService,
    /// The conversation's row id (Talk's: [`talk::row_id`]).
    pub chat: String,
    /// The message's id.
    pub message: String,
    /// Who wrote it, as its notification says, on one line and cut; empty when it doesn't say.
    pub sender: String,
    /// The writer is a guest: always marked as one.
    pub guest: bool,
    /// The conversation's name, on one line and cut; empty when nothing names it.
    pub conversation: String,
}

/// The key a conversation's reminder is answered under: `talk|<row>|<message>|<time>` (or
/// `teams|<chat>|…`), the time it was due (a new reminder on the same message is another key).
pub(crate) fn chat_reminder_key(service: ChatService, chat: &str, message: &str, at: i64) -> String {
    format!("{}|{chat}|{message}|{at}", service.code())
}

/// What a conversation's reminder key names: its service, row, message and time; `None` for any
/// other key (a calendar's, a task's or a message's of an account called `talk` has no row: no
/// valid token followed by `@`; Teams' chat ids have a colon, an account's id never has).
fn chat_key_parts(key: &str) -> Option<(ChatService, &str, &str, i64)> {
    let (code, rest) = key.split_once('|')?;
    let service = ChatService::from_code(code)?;
    let mut parts = rest.rsplitn(3, '|');
    let at = parts.next()?.parse::<i64>().ok()?;
    let message = parts.next()?;
    let chat = parts.next()?;
    let ok = match service {
        ChatService::Talk => {
            let number = !message.is_empty() && message.len() <= 20 && message.bytes().all(|b| b.is_ascii_digit());
            number && talk::split_row_id(chat).is_some()
        }
        ChatService::Teams => teams_id(chat) && chat.contains(':') && teams_id(message),
        // None is set on a message of Webex's.
        ChatService::Webex => false,
    };
    ok.then_some((service, chat, message, at))
}

/// An id of Teams as a key may hold one: not empty, at most [`MAX_ID`] bytes, no control character.
fn teams_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

/// Whether `key` is a conversation's reminder's: snoozing it sets a new reminder (on Talk's
/// server, or kept here for Teams'), which an agent asks for first.
pub(crate) fn is_chat_key(key: &str) -> bool {
    chat_key_parts(key).is_some()
}

/// Whether the answer under the conversation's reminder key `key` may still matter at `now`: kept
/// a day longer than the reminder is listed ([`CHAT_REMINDER_KEPT`]; the server's notification
/// can outlive it).
pub(super) fn chat_answer_kept(key: &str, now: i64) -> bool {
    chat_key_parts(key).is_some_and(|(_, _, _, at)| chat_reminder_kept(at, now))
}

impl Session {
    /// The conversations' reminders due at `now`: Talk's as its workers last said them, a
    /// message's latest only, not dismissed here (nor replaced by a snooze the server took), at
    /// most [`CHAT_REMINDER_KEPT`] old. One whose message the server didn't name (a conversation
    /// kept private) can't be opened at it, and isn't listed. Then Teams' kept on this computer
    /// ([`Self::teams_reminders_due`]).
    pub(crate) fn chat_reminders_due(&self, now: i64) -> Vec<DueReminder> {
        let t = &self.talk_chats;
        let since = now.saturating_sub(CHAT_REMINDER_KEPT);
        let mut latest: std::collections::BTreeMap<(&str, &str), i64> = std::collections::BTreeMap::new();
        for r in t.reminders_due.iter().filter(|r| !r.message.is_empty() && (since..=now).contains(&r.at)) {
            let at = latest.entry((r.room.as_str(), r.message.as_str())).or_insert(r.at);
            *at = (*at).max(r.at);
        }
        latest
            .into_iter()
            .filter_map(|((row, message), at)| {
                let key = chat_reminder_key(ChatService::Talk, row, message, at);
                if self.prefs.reminders.get(&key) == Some(&0) {
                    return None;
                }
                let (account, _) = talk::split_row_id(row)?;
                let note = t.reminder_note(row, message);
                let conversation = match t.room(row) {
                    Some(room) => short_line(&room.name, NAME_SHOWN),
                    None => note.map(|n| n.room_name.clone()).unwrap_or_default(),
                };
                let chat = ChatReminder {
                    service: ChatService::Talk,
                    chat: row.to_string(),
                    message: message.to_string(),
                    sender: note.map(|n| n.sender.clone()).unwrap_or_default(),
                    guest: note.is_some_and(|n| n.guest),
                    conversation: conversation.clone(),
                };
                Some(DueReminder {
                    key,
                    account: account.to_string(),
                    uid: message.to_string(),
                    occurrence: at,
                    summary: conversation,
                    location: String::new(),
                    start: at,
                    end: at,
                    all_day: false,
                    due: at,
                    task: false,
                    message: None,
                    chat: Some(chat),
                })
            })
            .chain(self.teams_reminders_due(now))
            .collect()
    }

    /// Teams' reminders kept on this computer due at `now` (one per message, as kept), not
    /// dismissed here, at most [`CHAT_REMINDER_KEPT`] old: named by the chat's row and by who
    /// wrote the message when the open chat's window shows it.
    fn teams_reminders_due(&self, now: i64) -> Vec<DueReminder> {
        let since = now.saturating_sub(CHAT_REMINDER_KEPT);
        let t = &self.teams;
        let mut out = Vec::new();
        for c in t.local.values() {
            for r in c.reminders.iter().filter(|r| (since..=now).contains(&r.at)) {
                let key = chat_reminder_key(ChatService::Teams, &c.chat, &r.message, r.at);
                if self.prefs.reminders.get(&key) == Some(&0) {
                    continue;
                }
                let conversation = t.row(&c.chat).map(|row| short_line(&row.name, NAME_SHOWN)).unwrap_or_default();
                let (sender, guest) = t.writer_of(&c.chat, &r.message);
                let chat = ChatReminder {
                    service: ChatService::Teams,
                    chat: c.chat.clone(),
                    message: r.message.clone(),
                    sender,
                    guest,
                    conversation: conversation.clone(),
                };
                out.push(DueReminder {
                    key,
                    account: "teams".to_string(),
                    uid: r.message.clone(),
                    occurrence: r.at,
                    summary: conversation,
                    location: String::new(),
                    start: r.at,
                    end: r.at,
                    all_day: false,
                    due: r.at,
                    task: false,
                    message: None,
                    chat: Some(chat),
                });
            }
        }
        out
    }

    /// Dismissed: its key at 0. Talk's: nothing said to the server (its notification stays
    /// there, for the user's other devices). Teams': taken off the file too, when it is still the
    /// one kept. False, nothing done, for a key that isn't a conversation's.
    pub(super) fn dismiss_chat_reminder(&mut self, key: &str) -> bool {
        let Some((service, chat, message, at)) = chat_key_parts(key) else { return false };
        self.prefs.reminders.insert(key.to_string(), 0);
        match service {
            ChatService::Talk | ChatService::Webex => {}
            ChatService::Teams => self.teams_reminder_answered(chat, message, at),
        }
        true
    }

    /// The conversation's reminder `key` snoozed until `until` (seconds since 1970): Talk's, a new
    /// reminder on its message for that time, handed to the worker, which sends it when the
    /// network is there. It stays due until the server took it
    /// ([`Self::talk_reminder_taken`]). Teams', its new time kept here at once (due again if the
    /// worker refuses it). Refused, nothing sent, when the conversation isn't listed any more or
    /// its server can't set reminders.
    pub(crate) fn snooze_chat_reminder(&mut self, key: &str, until: i64) -> Result<(), CmdError> {
        let Some((service, chat, message, _)) = chat_key_parts(key) else {
            return Err(CmdError::Params(format!("no reminder `{key}` is due")));
        };
        match service {
            ChatService::Talk => self.talk_set(chat, ChatSetting::Remind { message: message.to_string(), at: until }),
            ChatService::Teams => self.teams_set_local(chat, ChatSetting::Remind { message: message.to_string(), at: until }),
            ChatService::Webex => Err(CmdError::Params(format!("no reminder `{key}` is due"))),
        }
    }

    /// A reminder on message `message` of account `account`'s room `token`, for `at`, taken by
    /// the server: those due on that message before then are answered (a snooze done), so the
    /// server's older notification doesn't bring them back.
    pub(crate) fn talk_reminder_taken(&mut self, account: &str, token: &str, message: &str, at: i64) {
        let row = talk::row_id(account, token);
        let answered: Vec<String> = self
            .talk_chats
            .reminders_due
            .iter()
            .filter(|r| r.room == row && r.message == message && r.at < at)
            .map(|r| chat_reminder_key(ChatService::Talk, &row, message, r.at))
            .collect();
        for key in answered {
            self.prefs.reminders.insert(key, 0);
        }
    }
}
