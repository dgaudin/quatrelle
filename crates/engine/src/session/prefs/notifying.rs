// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is shown on the desktop, source by source (File › Options › Notifications): the mail,
//! the reminders, Talk, Teams and Webex each show a notification or not, of all their messages or some,
//! with a sound or not, saying what was written or only who wrote; and Do not disturb ([`Quiet`])
//! over them all.
//!
//! The settings from before this page stay where they were, with their commands: the mail's
//! ([`Prefs::notify`], [`Prefs::notify_sound`]) and Teams' (`prefs.teams.notify`,
//! `notify_only_direct`). Talk followed Teams' until it had its own: it goes on until Talk's or
//! Teams' are changed, when it takes what it had as its own ([`Prefs::talk_notify_apart`]).
//!
//! Another messaging service takes its place here with a [`ChatNotify`] and a line in
//! [`Prefs::chat_notify`].

use quatrelle_model::pim::teams::NotifyOf;

use super::*;
use crate::ChatService;

/// What a messaging service shows on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatNotify {
    /// A notification for a new message at all.
    pub show: bool,
    /// Of which messages, for a conversation with no level of its own.
    pub of: NotifyOf,
    /// With the system's new message sound.
    pub sound: bool,
    /// What was written; off, only who wrote and where.
    pub text: bool,
}

impl Default for ChatNotify {
    fn default() -> ChatNotify {
        ChatNotify { show: true, of: NotifyOf::All, sound: false, text: true }
    }
}

/// The notifications' settings that have no older place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notifying {
    /// A new mail notification says the subject.
    pub mail_text: bool,
    /// A reminder shows a notification, sounds, and says what it's about.
    pub reminders: bool,
    pub reminders_sound: bool,
    pub reminders_text: bool,
    /// Talk's own; none: as Teams' (before Talk had its own).
    talk: Option<ChatNotify>,
    /// Webex's own; none: as at first (every message, without a sound).
    #[serde(skip_serializing_if = "Option::is_none")]
    webex: Option<ChatNotify>,
    /// Talk's calls ring with a sound; none: as the mail's sound, which decided it before.
    ring: Option<bool>,
    /// Teams' that `prefs.teams` has no place for.
    pub teams_none: bool,
    pub teams_sound: bool,
    pub teams_text: bool,
    pub quiet: Quiet,
}

impl Default for Notifying {
    fn default() -> Notifying {
        Notifying {
            mail_text: true,
            reminders: true,
            reminders_sound: true,
            reminders_text: true,
            talk: None,
            webex: None,
            ring: None,
            teams_none: false,
            teams_sound: false,
            teams_text: true,
            quiet: Quiet::default(),
        }
    }
}

/// The settings as saved; what can't be read (a file edited by hand, a newer version's) as at first.
pub(super) fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Notifying, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

pub(super) fn is_first(n: &Notifying) -> bool {
    *n == Notifying::default()
}

impl Prefs {
    /// What `service` shows on the desktop.
    pub fn chat_notify(&self, service: ChatService) -> ChatNotify {
        let (t, n) = (&self.teams, &self.notifying);
        let of = match (n.teams_none, t.notify_only_direct) {
            (true, _) => NotifyOf::None,
            (false, true) => NotifyOf::Direct,
            (false, false) => NotifyOf::All,
        };
        let teams = ChatNotify { show: t.notify, of, sound: n.teams_sound, text: n.teams_text };
        match service {
            ChatService::Teams => teams,
            ChatService::Talk => n.talk.unwrap_or(ChatNotify { show: teams.show, of: teams.of, ..ChatNotify::default() }),
            ChatService::Webex => n.webex.unwrap_or_default(),
        }
    }

    pub(crate) fn set_chat_notify(&mut self, service: ChatService, c: ChatNotify) {
        match service {
            ChatService::Talk => self.notifying.talk = Some(c),
            ChatService::Webex => self.notifying.webex = Some(c),
            ChatService::Teams => {
                self.talk_notify_apart();
                self.teams.notify = c.show;
                self.teams.notify_only_direct = c.of == NotifyOf::Direct;
                (self.notifying.teams_none, self.notifying.teams_sound, self.notifying.teams_text) = (c.of == NotifyOf::None, c.sound, c.text);
            }
        }
    }

    /// Talk takes as its own what it had with Teams: a change of one is no change of the other.
    pub(crate) fn talk_notify_apart(&mut self) {
        self.notifying.talk = Some(self.chat_notify(ChatService::Talk));
    }

    /// Whether Talk's calls ring with a sound, and its missed calls are told with one.
    pub fn talk_rings(&self) -> bool {
        self.notifying.ring.unwrap_or(self.notify_sound)
    }

    pub(crate) fn set_talk_rings(&mut self, on: bool) {
        self.notifying.ring = Some(on);
    }
}

impl Session {
    /// The silence that holds now, if any.
    pub fn silence(&self) -> Option<Silence> {
        self.prefs.notifying.quiet.silence(&self.clock)
    }

    /// Whether a reminder that comes now is told on the desktop.
    pub fn reminders_told(&self) -> bool {
        self.prefs.notifying.reminders && !self.reminders_silenced()
    }

    /// Whether a silence holds now that the reminders keep too: their window stays in Quatrelle's.
    pub fn reminders_silenced(&self) -> bool {
        self.prefs.notifying.quiet.reminders && self.silence().is_some()
    }

    /// Whether a call that comes now rings on the desktop, as the settings and the silence say.
    pub(crate) fn calls_told(&self) -> bool {
        self.prefs.chat_notify(ChatService::Talk).show && !(self.prefs.notifying.quiet.calls && self.silence().is_some())
    }
}
