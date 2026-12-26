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
//!
//! Which new mail is told ([`MailOf`]), for every account or for one apart, and what its
//! notification can be answered with ([`MailButton`]).

use quatrelle_model::pim::teams::NotifyOf;

use super::*;
use crate::ChatService;

/// Which new mail shows a notification. (What a rule tells of, or a snooze that ends, is told
/// whatever this says: it was asked for.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MailOf {
    /// All that comes to an Inbox, what a rule here then files elsewhere too.
    #[default]
    All,
    /// What stays in the Inbox.
    Inbox,
    /// What the Inbox sorts under Focused, whether its tabs are shown or not.
    Focused,
    /// What the user's contacts and favorite people write.
    People,
    None,
}

impl MailOf {
    pub const ALL: [MailOf; 5] = [MailOf::All, MailOf::Inbox, MailOf::Focused, MailOf::People, MailOf::None];

    /// The word a command and the settings take for it.
    pub fn code(self) -> &'static str {
        match self {
            MailOf::All => "all",
            MailOf::Inbox => "inbox",
            MailOf::Focused => "focused",
            MailOf::People => "people",
            MailOf::None => "none",
        }
    }

    pub fn from_code(c: &str) -> Option<MailOf> {
        MailOf::ALL.into_iter().find(|o| o.code() == c)
    }
}

/// A button on a new mail notification: what it does to the message shown, and to no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MailButton {
    Read,
    Delete,
    Flag,
}

impl MailButton {
    /// In the order they're shown.
    pub const ALL: [MailButton; 3] = [MailButton::Read, MailButton::Delete, MailButton::Flag];

    /// The word a command, the settings and the desktop's answer take for it.
    pub fn code(self) -> &'static str {
        match self {
            MailButton::Read => "read",
            MailButton::Delete => "delete",
            MailButton::Flag => "flag",
        }
    }

    pub fn from_code(c: &str) -> Option<MailButton> {
        MailButton::ALL.into_iter().find(|b| b.code() == c)
    }
}

/// The most accounts with a choice of their own kept (a preferences file isn't trusted).
const MAIL_ACCOUNTS_MAX: usize = 200;

/// A choice of mail as saved; a word this version doesn't know is the first choice, the other
/// settings kept.
fn read_of<'de, D: serde::Deserializer<'de>>(d: D) -> Result<MailOf, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(MailOf::from_code).unwrap_or_default())
}

fn write_of<S: serde::Serializer>(of: &MailOf, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(of.code())
}

/// The accounts' own choices as saved, those that can't be read left out.
fn read_accounts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, MailOf>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let known = |(id, of): (&String, &serde_json::Value)| Some((id.clone(), of.as_str().and_then(MailOf::from_code)?));
    Ok(v.as_object().map(|o| o.iter().filter_map(known).take(MAIL_ACCOUNTS_MAX).collect()).unwrap_or_default())
}

fn write_accounts<S: serde::Serializer>(of: &BTreeMap<String, MailOf>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(of.iter().map(|(id, of)| (id, of.code())))
}

/// The buttons as saved: a list; anything else is all of them, a button not known left out.
fn read_buttons<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<MailButton>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v.as_array() {
        Some(list) => list.iter().filter_map(|b| b.as_str().and_then(MailButton::from_code)).collect(),
        None => MailButton::ALL.into(),
    })
}

fn write_buttons<S: serde::Serializer>(of: &BTreeSet<MailButton>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(of.iter().map(|b| b.code()))
}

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
    /// Which new mail is told, for an account that says nothing itself.
    #[serde(deserialize_with = "read_of", serialize_with = "write_of")]
    pub mail_of: MailOf,
    /// The accounts with a choice of their own, by id.
    #[serde(deserialize_with = "read_accounts", serialize_with = "write_accounts", skip_serializing_if = "BTreeMap::is_empty")]
    pub mail_accounts: BTreeMap<String, MailOf>,
    /// What a new mail notification can be answered with, where the desktop shows buttons.
    #[serde(deserialize_with = "read_buttons", serialize_with = "write_buttons")]
    pub mail_buttons: BTreeSet<MailButton>,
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
            mail_of: MailOf::All,
            mail_accounts: BTreeMap::new(),
            mail_buttons: MailButton::ALL.into(),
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

impl Notifying {
    /// Which new mail of `account` is told.
    pub fn mail_of(&self, account: &str) -> MailOf {
        self.mail_accounts.get(account).copied().unwrap_or(self.mail_of)
    }

    /// Give `account` a choice of its own, or none (`None`: as the others). False when there are
    /// too many already.
    pub(crate) fn set_mail_of(&mut self, account: &str, of: Option<MailOf>) -> bool {
        match of {
            None => drop(self.mail_accounts.remove(account)),
            Some(_) if self.mail_accounts.len() >= MAIL_ACCOUNTS_MAX && !self.mail_accounts.contains_key(account) => return false,
            Some(of) => drop(self.mail_accounts.insert(account.to_string(), of)),
        }
        true
    }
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
    /// Those of `fresh`, new mail of the Inbox `folder`, that its account's choice tells of.
    pub(in crate::session) fn mail_told(&mut self, account: &str, folder: &str, fresh: Vec<Summary>) -> Vec<Summary> {
        let of = self.prefs.notifying.mail_of(account);
        // Filed elsewhere by a rule, it isn't the Inbox's any more. Looked for all at once, no
        // further than the last of them: the newest are first in a folder's list.
        let stayed: HashSet<u32> = match of {
            MailOf::Inbox | MailOf::Focused if !fresh.is_empty() => {
                let came: HashSet<u32> = fresh.iter().map(|m| m.key.uid).collect();
                let there = self.folder_state(account, folder).messages.iter().map(|m| m.key.uid);
                there.filter(|uid| came.contains(uid)).take(came.len()).collect()
            }
            _ => HashSet::new(),
        };
        let told = |m: &Summary| match of {
            MailOf::All => true,
            MailOf::Inbox => stayed.contains(&m.key.uid),
            MailOf::Focused => stayed.contains(&m.key.uid) && self.is_focused(m),
            MailOf::People => self.is_favorite_person(&m.from.email) || self.person_by_email(&m.from.email).is_some(),
            MailOf::None => false,
        };
        fresh.into_iter().filter(|m| told(m)).collect()
    }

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
