// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation's menu changes, shared by Talk and Teams: the settings of a chat (read,
//! favourite, notifications, mute, archive, name…), what removes one, how the service answered,
//! the filters of the list, the rule that decides whether a new message is announced, and the
//! bounds of every text and time a setting carries. Pure: no clock (`now` comes in) and no I/O.

use serde::{Deserialize, Serialize};

/// How a conversation tells of its news.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotifyLevel {
    /// What the account's own rule says.
    #[default]
    Default,
    /// Every message.
    All,
    /// Only what mentions the user.
    Mentions,
    /// Nothing.
    Never,
}

impl NotifyLevel {
    pub const ALL: [NotifyLevel; 4] = [NotifyLevel::Default, NotifyLevel::All, NotifyLevel::Mentions, NotifyLevel::Never];

    /// Talk's number for it: 0 default, 1 always, 2 on mention, 3 never.
    pub fn talk(self) -> u8 {
        match self {
            NotifyLevel::Default => 0,
            NotifyLevel::All => 1,
            NotifyLevel::Mentions => 2,
            NotifyLevel::Never => 3,
        }
    }

    /// The level of Talk's number; one past 3 is the default.
    pub fn of_talk(l: u8) -> NotifyLevel {
        match l {
            1 => NotifyLevel::All,
            2 => NotifyLevel::Mentions,
            3 => NotifyLevel::Never,
            _ => NotifyLevel::Default,
        }
    }

    /// The word a command takes for it.
    pub fn code(self) -> &'static str {
        match self {
            NotifyLevel::Default => "default",
            NotifyLevel::All => "all",
            NotifyLevel::Mentions => "mentions",
            NotifyLevel::Never => "never",
        }
    }

    pub fn from_code(c: &str) -> Option<NotifyLevel> {
        NotifyLevel::ALL.into_iter().find(|l| l.code() == c)
    }

    /// The English label (the screen translates it).
    pub fn label(self) -> &'static str {
        match self {
            NotifyLevel::Default => "Default",
            NotifyLevel::All => "All messages",
            NotifyLevel::Mentions => "Mentions only",
            NotifyLevel::Never => "Nothing",
        }
    }
}

/// One thing the menu changes about a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatSetting {
    Read,
    Unread,
    /// Unread from the message after `message` (the one before it): Talk reads the id `message`,
    /// Teams the time `at` (milliseconds since 1970).
    ReadUpTo {
        message: String,
        at: i64,
    },
    /// Read up to `message`, never less than it was, and no further: what came after stays unread
    /// (Teams; Talk has a request of its own).
    ReadTo {
        message: String,
    },
    Favorite(bool),
    Notify(NotifyLevel),
    /// Whether calls are told of.
    Calls(bool),
    /// Mute until this time (seconds since 1970); 0 lifts it.
    MuteUntil(i64),
    Archived(bool),
    Name(String),
    Description(String),
    Hidden(bool),
    Pin {
        message: String,
        on: bool,
    },
    /// Remind of a message at this time (seconds since 1970); 0 takes the reminder off.
    Remind {
        message: String,
        at: i64,
    },
}

impl ChatSetting {
    /// What a waiting value is kept under: one value waits per room and key. The read settings
    /// share one key (the last wins); a pin or a reminder is kept per message.
    pub fn key(&self) -> String {
        match self {
            ChatSetting::Read | ChatSetting::Unread | ChatSetting::ReadUpTo { .. } | ChatSetting::ReadTo { .. } => "read".to_string(),
            ChatSetting::Favorite(_) => "favorite".to_string(),
            ChatSetting::Notify(_) => "notify".to_string(),
            ChatSetting::Calls(_) => "calls".to_string(),
            ChatSetting::MuteUntil(_) => "mute".to_string(),
            ChatSetting::Archived(_) => "archived".to_string(),
            ChatSetting::Name(_) => "name".to_string(),
            ChatSetting::Description(_) => "description".to_string(),
            ChatSetting::Hidden(_) => "hidden".to_string(),
            ChatSetting::Pin { message, .. } => format!("pin:{message}"),
            ChatSetting::Remind { message, .. } => format!("remind:{message}"),
        }
    }
}

/// What takes a conversation away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Removal {
    Leave,
    Delete,
    ClearHistory,
}

/// How the service answered a setting or a removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Done,
    /// The service refused, with this status.
    Refused {
        code: u16,
    },
    /// There was no network: nothing was asked.
    Offline,
    /// The conversation isn't there any more.
    Gone,
}

/// Which conversations the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatFilter {
    #[default]
    All,
    Unread,
    Favorites,
    Archived,
    Hidden,
}

impl ChatFilter {
    pub const ALL: [ChatFilter; 5] = [ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites, ChatFilter::Archived, ChatFilter::Hidden];

    pub fn code(self) -> &'static str {
        match self {
            ChatFilter::All => "all",
            ChatFilter::Unread => "unread",
            ChatFilter::Favorites => "favorites",
            ChatFilter::Archived => "archived",
            ChatFilter::Hidden => "hidden",
        }
    }

    pub fn from_code(c: &str) -> Option<ChatFilter> {
        ChatFilter::ALL.into_iter().find(|f| f.code() == c)
    }

    /// The English label (the screen translates it).
    pub fn label(self) -> &'static str {
        match self {
            ChatFilter::All => "All",
            ChatFilter::Unread => "Unread",
            ChatFilter::Favorites => "Favorites",
            ChatFilter::Archived => "Archived",
            ChatFilter::Hidden => "Hidden",
        }
    }
}

/// Which new messages a service announces, for the conversations that say nothing themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotifyOf {
    /// Every message.
    #[default]
    All,
    /// Those of a conversation of two, and those that mention the user.
    Direct,
    /// None: only a conversation given a level of its own is announced.
    None,
}

impl NotifyOf {
    pub const ALL: [NotifyOf; 3] = [NotifyOf::All, NotifyOf::Direct, NotifyOf::None];

    /// The word a command takes for it.
    pub fn code(self) -> &'static str {
        match self {
            NotifyOf::All => "all",
            NotifyOf::Direct => "direct",
            NotifyOf::None => "none",
        }
    }

    pub fn from_code(c: &str) -> Option<NotifyOf> {
        NotifyOf::ALL.into_iter().find(|o| o.code() == c)
    }
}

/// What decides whether a new message is announced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Announce {
    /// The account's notifications are on.
    pub notify: bool,
    pub level: NotifyLevel,
    /// The conversation is muted now.
    pub muted: bool,
    /// The service's own rule, for a conversation left at the default.
    pub of: NotifyOf,
    /// The message is in a conversation of two.
    pub direct: bool,
    /// The message mentions the user.
    pub mentioned: bool,
}

/// Whether to announce the message: notifications off, "Nothing" or a mute say no; "Mentions
/// only" says yes to a mention; "All messages" says yes (and beats the service's own rule); the
/// default follows that rule.
pub fn should_announce(a: &Announce) -> bool {
    if !a.notify || a.muted {
        return false;
    }
    match a.level {
        NotifyLevel::Never => false,
        NotifyLevel::Mentions => a.mentioned,
        NotifyLevel::All => true,
        NotifyLevel::Default => match a.of {
            NotifyOf::All => true,
            NotifyOf::Direct => a.direct || a.mentioned,
            NotifyOf::None => false,
        },
    }
}

/// How long a conversation's message reminder stays in the Reminders window after its time,
/// unanswered.
pub const CHAT_REMINDER_KEPT: i64 = 30 * 86_400;

/// Whether a conversation's reminder due at `at` may still matter at `now`: listed for
/// [`CHAT_REMINDER_KEPT`], its answer kept a day longer. One older is kept nowhere (it would take
/// a place among the reminders kept, never to be seen).
pub fn chat_reminder_kept(at: i64, now: i64) -> bool {
    at >= now.saturating_sub(CHAT_REMINDER_KEPT).saturating_sub(86_400)
}

/// Whether a message's id can go in a reminder's key (`teams|<chat>|<message>|<time>`), taken
/// apart at its `|` from the end: the message's id can hold none (the chat's, before it, can).
pub fn reminder_message_ok(id: &str) -> bool {
    !id.contains('|')
}

/// A reminder set from here, kept to be taken off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetReminder {
    pub room: String,
    pub message: String,
    /// Seconds since 1970.
    pub at: i64,
}

/// A Teams conversation's settings that Graph doesn't keep, kept on this computer only: in a
/// file of their own beside the copy, one per Teams identity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalChat {
    /// The conversation's id.
    pub chat: String,
    pub favorite: bool,
    pub archived: bool,
    pub level: NotifyLevel,
    /// Seconds since 1970; 0 when not muted.
    pub muted_until: i64,
    /// Its messages' reminders, one per message.
    pub reminders: Vec<SetReminder>,
}

impl LocalChat {
    /// Nothing set: no record is kept for it.
    pub fn is_plain(&self) -> bool {
        !self.favorite && !self.archived && self.level == NotifyLevel::Default && self.muted_until == 0 && self.reminders.is_empty()
    }
}

/// The most Teams conversations with settings kept on this computer.
pub const MAX_LOCAL_CHATS: usize = 5_000;
/// The most reminders kept on this computer, over every Teams conversation.
pub const MAX_LOCAL_REMINDERS: usize = 500;
/// Why a setting kept on this computer was refused ([`super::Event::LocalRefused`]).
pub const LOCAL_TOO_MANY_CHATS: &str = "Quatrelle keeps its own settings for 5,000 Teams conversations at most";
pub const LOCAL_TOO_MANY_REMINDERS: &str = "Quatrelle keeps 500 reminders at most";
pub const LOCAL_NOT_KEPT: &str = "This setting isn't kept on this computer";
pub const LOCAL_UNWRITTEN: &str = "The setting couldn't be kept on this computer";
/// Signed out of Teams, or the file couldn't be opened.
pub const LOCAL_NOT_OPEN: &str = "The settings kept on this computer can't be read now";

/// A pinned message as the list shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedMessage {
    pub id: String,
    /// The author's name, on one line; empty for a deleted account.
    pub author: String,
    /// The message's text on one line, cut.
    pub excerpt: String,
    /// When it was pinned (the message's own time when the service doesn't say), in milliseconds
    /// since 1970, as a message's times.
    pub at: i64,
    /// When the message expires, as [`super::ChatMessage::expires`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

/// The longest name of a conversation, in characters (Talk's own limit).
pub const MAX_CHAT_NAME: usize = 255;
/// The longest description, in characters.
pub const MAX_DESCRIPTION: usize = 2_000;
/// How much of a description the menu shows.
pub const DESCRIPTION_HEAD: usize = 200;
/// How much of a name a question quotes.
pub const NAME_SHOWN: usize = 100;
/// How far ahead a time (a mute, a reminder) may be: a year and a day.
pub const MAX_AHEAD: i64 = 366 * 86_400;
/// The most pinned messages kept for a conversation.
pub const MAX_PINNED: usize = 50;
/// The most settings waiting for the network, over every conversation.
pub const MAX_PENDING: usize = 1_000;

/// A character that reorders or hides what is read: bidi controls and invisible spacing.
fn hidden_char(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}')
}

/// A conversation's name written by the user: trimmed, one to [`MAX_CHAT_NAME`] characters, on
/// one line, with no control, bidi or invisible character.
pub fn check_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("The name is empty");
    }
    if name.chars().count() > MAX_CHAT_NAME {
        return Err("The name is too long");
    }
    if name.chars().any(|c| c.is_control() || hidden_char(c)) {
        return Err("The name must be on one line, with no hidden character");
    }
    Ok(name.to_string())
}

/// The longest name of a Teams group chat, in characters (Graph's `topic`).
pub const MAX_TEAMS_TOPIC: usize = 250;

/// A Teams group chat's name written by the user: [`check_name`], at most [`MAX_TEAMS_TOPIC`]
/// characters and no colon, which Teams refuses in a chat's name.
pub fn check_topic(name: &str) -> Result<String, &'static str> {
    let name = check_name(name)?;
    if name.chars().count() > MAX_TEAMS_TOPIC {
        return Err("The name is too long");
    }
    if name.contains(':') {
        return Err("A Teams conversation's name can't have a colon");
    }
    Ok(name)
}

/// A description written by the user: at most [`MAX_DESCRIPTION`] characters; a control
/// character other than a new line is refused.
pub fn check_description(text: &str) -> Result<String, &'static str> {
    if text.chars().count() > MAX_DESCRIPTION {
        return Err("The description is too long");
    }
    if text.chars().any(|c| (c.is_control() && c != '\n') || hidden_char(c)) {
        return Err("The description has a character that can't be kept");
    }
    Ok(text.to_string())
}

/// A description read from a server: controls (a new line stays), bidi and invisible characters
/// taken out, cut at [`MAX_DESCRIPTION`] characters.
pub fn clean_description(raw: &str) -> String {
    raw.chars().filter(|&c| (!c.is_control() || c == '\n') && !hidden_char(c)).take(MAX_DESCRIPTION).collect()
}

/// A time (seconds since 1970) to remind or mute until: after `now`, at most [`MAX_AHEAD`] from it.
pub fn check_ahead(at: i64, now: i64) -> Result<i64, &'static str> {
    if at <= now {
        return Err("That time has passed");
    }
    if at > now.saturating_add(MAX_AHEAD) {
        return Err("That time is more than a year away");
    }
    Ok(at)
}
