// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Nextcloud's notifications of an account make the engine say ([`talk::Event::Notices`]):
//! a call rings (`ringing.rs`), and a missed call, a mention, a reply, a message that couldn't be
//! read and an invitation are announced, once each, by the announcer.
//!
//! The rules: nothing with notifications off, while Do not disturb holds or when the server doesn't ask to tell the user
//! (`should_notify`), nothing for the room open and looked at (its messages are marked read
//! instead; only the ring is kept), nothing for a notification the worker says isn't new. A
//! message the new-message announcement of the conversations already took in isn't said twice:
//! the one still held gets the notification's word instead ([`Announcer::mark`]). At the start,
//! past [`SUMMARY_FROM`] new announcements are said as one.
//!
//! A reminder that is due is never announced here: the worker's list of reminders says it, and
//! the Reminders window tells it (`reminders/chats.rs`), which takes from its notification who
//! wrote the message ([`TalkChats::reminder_note`]).
//!
//! What is hostile here: the notices came from a server and are bounded again: [`MAX_NOTES`] taken,
//! names and extracts put on one line and cut.

use quatrelle_model::pim::talk::{MAX_NOTES, NOTE_TEXT, NoteKind, Noticed, TalkNotice};

use quatrelle_model::pim::teams::{NEWS_CHARS, NotifyLevel, NotifyOf, first_line};

use super::*;

/// At the start, more new announcements than this are said as one.
const SUMMARY_FROM: usize = 3;

impl Session {
    /// An account's notifications, as the worker lists them whole: the rings first, then what is
    /// announced.
    pub(super) fn talk_notices(&mut self, account: &str, notices: Vec<TalkNotice>, first: bool) {
        let notices: Vec<TalkNotice> = notices.into_iter().take(MAX_NOTES).collect();
        self.talk_chats.note_reminders(account, &notices);
        self.talk_rings_from(account, &notices);
        let now = self.clock.now;
        let own = self.prefs.chat_notify(ChatService::Talk);
        if !own.show {
            return;
        }
        let silent = self.silence().is_some();
        let mut given: Vec<TeamsAnnouncement> = Vec::new();
        for n in notices.iter().filter(|n| n.fresh && n.note.should_notify) {
            let row = talk::row_id(account, &n.note.token);
            // What a thread kept apart has of it is told as the thread says (`gestures/threads/news.rs`).
            let within = match &n.note.kind {
                NoteKind::Chat { message, thread: Some(root) } if root != message => self.talk_chats.told_of(&row, *root),
                _ => None,
            };
            let mentions = matches!(n.what, Noticed::Mention { .. });
            let hidden = matches!(&n.note.kind, NoteKind::Chat { message, .. } if mentions && self.talk_hidden_reply(&row, *message));
            if !hidden && self.talk_shown_already(&row, within.as_ref(), mentions) {
                continue;
            }
            // A call that rang here (answered, ignored, or said already) or was held back says
            // nothing more as a missed call.
            if matches!(n.what, Noticed::MissedCall) && self.talk_chats.ringing.is_done(account, n.note.id) {
                continue;
            }
            let (kind, text, mentioned, key) = match (&n.what, &n.note.kind) {
                (Noticed::MissedCall, _) => (Announced::MissedCall, String::new(), false, note_key(n.note.id)),
                (Noticed::Mention { text }, NoteKind::Chat { message, .. }) => (Announced::Message, text.clone(), true, message.to_string()),
                (Noticed::Mention { text }, _) => (Announced::Message, text.clone(), true, note_key(n.note.id)),
                (Noticed::Reply { text }, NoteKind::Chat { message, .. }) => (Announced::Reply, text.clone(), false, message.to_string()),
                (Noticed::Reply { text }, _) => (Announced::Reply, text.clone(), false, note_key(n.note.id)),
                (Noticed::Unreadable, NoteKind::Chat { message, .. }) => (Announced::Message, String::new(), false, message.to_string()),
                (Noticed::Unreadable, _) => (Announced::Message, String::new(), false, note_key(n.note.id)),
                (Noticed::Invitation, _) => (Announced::Invitation, String::new(), false, note_key(n.note.id)),
                // A reminder that is due is told by the worker's list of reminders, not here.
                (Noticed::Ringing | Noticed::Plain | Noticed::Reminder { .. }, _) => continue,
            };
            // A message in a conversation left at the default, when none of those is asked for.
            let of_message = matches!(n.what, Noticed::Mention { .. } | Noticed::Reply { .. } | Noticed::Unreadable);
            let level = self.talk_chats.room(&row).map_or(NotifyLevel::Default, |r| r.level());
            let level = within.as_ref().map_or(level, |t| t.level_in(level));
            let muted = self.talk_chats.room(&row).is_some_and(|r| r.muted_until > now);
            if within.is_some() && (muted || level == NotifyLevel::Never) {
                continue;
            }
            if of_message && own.of == NotifyOf::None && level == NotifyLevel::Default {
                continue;
            }
            // A call that rang here and ended with no answer was said already (same key).
            if self.talk_chats.announcer.mark(&row, &key, n.note.at, kind, mentioned) || silent {
                continue;
            }
            let room = self.talk_chats.room(&row).map(|r| (r.name.clone(), r.kind.clone()));
            let named = room.as_ref().filter(|(_, k)| !matches!(k, ChatKind::OneOnOne)).map(|(name, _)| bounded_name(name));
            let chat_name = named.or_else(|| room.is_none().then(|| bounded_name(&n.note.room_name))).filter(|c| !c.is_empty());
            let (sender, guest) = match &n.note.actor {
                Some(a) => (actor_name(a), a.guest),
                None => (String::new(), false),
            };
            given.push(TeamsAnnouncement {
                chat: row,
                sender,
                chat_name,
                guest,
                mentioned,
                text: first_line(&text, NOTE_TEXT.min(NEWS_CHARS)),
                count: 1,
                chats: 1,
                kind,
                message: key,
                thread: within.map(|t| t.named()),
                ..TeamsAnnouncement::default()
            });
        }
        if first && given.len() > SUMMARY_FROM {
            let count = u32::try_from(given.len()).unwrap_or(u32::MAX);
            let summary = TeamsAnnouncement { kind: Announced::Waiting { count }, count, chats: count, ..TeamsAnnouncement::default() };
            self.talk_chats.announcer.add(summary, now);
            return;
        }
        for a in given {
            self.talk_chats.announcer.add(a, now);
        }
    }

    /// A call that rang without being answered, said as a missed call (once: the notification's
    /// key), unless notifications are off, the server doesn't ask to tell, or its room is looked at.
    pub(super) fn talk_missed_call(&mut self, ring: &TalkRing, should_notify: bool) {
        if !self.prefs.chat_notify(ChatService::Talk).show || !should_notify || self.talk_seen(&ring.chat) {
            return;
        }
        let key = note_key(ring.note);
        if self.talk_chats.announcer.mark(&ring.chat, &key, ring.since, Announced::MissedCall, false) || self.silence().is_some() {
            return;
        }
        let a = TeamsAnnouncement {
            chat: ring.chat.clone(),
            sender: ring.caller.clone(),
            chat_name: ring.chat_name.clone(),
            guest: ring.guest,
            count: 1,
            chats: 1,
            kind: Announced::MissedCall,
            message: key,
            ..TeamsAnnouncement::default()
        };
        let now = self.clock.now;
        self.talk_chats.announcer.add(a, now);
    }
}

/// What the notification of a reminder due says of it: who wrote its message (a name on one line,
/// cut) and the room's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReminderNote {
    /// The room's row id.
    pub(crate) row: String,
    pub(crate) message: String,
    pub(crate) sender: String,
    pub(crate) guest: bool,
    pub(crate) room_name: String,
}

impl TalkChats {
    /// The reminders' notifications of account `account`'s list (whole, bounded already), in place
    /// of those of its list before.
    fn note_reminders(&mut self, account: &str, notices: &[TalkNotice]) {
        let notes = notices
            .iter()
            .filter_map(|n| match (&n.what, &n.note.kind) {
                (Noticed::Reminder { .. }, NoteKind::Reminder { message }) if *message > 0 => Some(ReminderNote {
                    row: talk::row_id(account, &n.note.token),
                    message: message.to_string(),
                    sender: n.note.actor.as_ref().map(actor_name).unwrap_or_default(),
                    guest: n.note.actor.as_ref().is_some_and(|a| a.guest),
                    room_name: bounded_name(&n.note.room_name),
                }),
                _ => None,
            })
            .collect();
        self.reminder_notes.insert(account.to_string(), notes);
    }

    /// What the notification of the reminder due on message `message` of room `row` said.
    pub(crate) fn reminder_note(&self, row: &str, message: &str) -> Option<&ReminderNote> {
        let account = self.account_of(row)?;
        self.reminder_notes.get(account)?.iter().find(|n| n.row == row && n.message == message)
    }
}

/// What the announcer remembers a notification by when no message goes with it.
fn note_key(id: i64) -> String {
    format!("note-{id}")
}
