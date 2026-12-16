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
//! What is hostile here: the room, the message and the time came from a server through the
//! worker, checked there and again as they came in (`chats/talk/pins.rs`); the names are on one
//! line and cut; a key read back from the settings is taken apart with care.

use quatrelle_model::pim::talk;
use quatrelle_model::pim::teams::{ChatSetting, NAME_SHOWN, short_line};

use super::*;
use crate::session::pim::chats::ChatService;

/// How long a conversation's reminder stays in the window, unanswered, after its time; its answer
/// is kept a day longer (the server's notification can outlive it).
const CHAT_REMINDER_KEPT: i64 = 30 * 86_400;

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

/// The key a conversation's reminder is answered under: `talk|<row>|<message>|<time>`, the time
/// it was due (a new reminder on the same message is another key).
pub(crate) fn chat_reminder_key(service: ChatService, chat: &str, message: &str, at: i64) -> String {
    let service = match service {
        ChatService::Talk => "talk",
        ChatService::Teams => "teams",
    };
    format!("{service}|{chat}|{message}|{at}")
}

/// What a conversation's reminder key names: its service, row, message and time; `None` for any
/// other key (a calendar's, a task's or a message's of an account called `talk` has no row: no
/// valid token followed by `@`). Teams' come with its reminders kept on this computer.
fn chat_key_parts(key: &str) -> Option<(ChatService, &str, &str, i64)> {
    let rest = key.strip_prefix("talk|")?;
    let mut parts = rest.rsplitn(3, '|');
    let at = parts.next()?.parse::<i64>().ok()?;
    let message = parts.next()?;
    let chat = parts.next()?;
    let number = !message.is_empty() && message.len() <= 20 && message.bytes().all(|b| b.is_ascii_digit());
    (number && talk::split_row_id(chat).is_some()).then_some((ChatService::Talk, chat, message, at))
}

/// Whether `key` is a conversation's reminder's.
pub(super) fn is_chat_key(key: &str) -> bool {
    chat_key_parts(key).is_some()
}

/// Whether the answer under the conversation's reminder key `key` may still matter at `now`.
pub(super) fn chat_answer_kept(key: &str, now: i64) -> bool {
    chat_key_parts(key).is_some_and(|(_, _, _, at)| at >= now.saturating_sub(CHAT_REMINDER_KEPT).saturating_sub(86_400))
}

impl Session {
    /// The conversations' reminders due at `now`: Talk's as its workers last said them, a
    /// message's latest only, not dismissed here (nor replaced by a snooze the server took), at
    /// most [`CHAT_REMINDER_KEPT`] old. One whose message the server didn't name (a conversation
    /// kept private) can't be opened at it, and isn't listed.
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
            .collect()
    }

    /// Dismissed: its key at 0, nothing said to the server (its notification stays there, for the
    /// user's other devices). False, nothing done, for a key that isn't a conversation's.
    pub(super) fn dismiss_chat_reminder(&mut self, key: &str) -> bool {
        if !is_chat_key(key) {
            return false;
        }
        self.prefs.reminders.insert(key.to_string(), 0);
        true
    }

    /// The conversation's reminder `key` snoozed until `until` (seconds since 1970): Talk's, a new
    /// reminder on its message for that time, handed to the worker, which sends it when the
    /// network is there. It stays due until the server took it
    /// ([`Self::talk_reminder_taken`]). Refused, nothing sent, when the conversation isn't
    /// listed any more or its server can't set reminders.
    pub(crate) fn snooze_chat_reminder(&mut self, key: &str, until: i64) -> Result<(), CmdError> {
        let Some((service, chat, message, _)) = chat_key_parts(key) else {
            return Err(CmdError::Params(format!("no reminder `{key}` is due")));
        };
        match service {
            ChatService::Talk => self.talk_set(chat, ChatSetting::Remind { message: message.to_string(), at: until }),
            ChatService::Teams => Err(CmdError::Params(format!("no reminder `{key}` is due"))),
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
