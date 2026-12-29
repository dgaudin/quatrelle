// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's spaces and messages as Quatrelle keeps them, beside Teams' and Talk's, whose rows,
//! messages, members and outbox they share ([`crate::pim::teams`]): who signed in, a space, what the
//! worker is asked and answers ([`Job`], [`Event`]), and the bounds on what Webex can make Quatrelle
//! hold. What is only supposed of Webex is in [`assumed`], and nowhere else. Pure: no clock (times come
//! in, in milliseconds since 1970) and no I/O.
//!
//! What is hostile here: everything Webex or a member of a space says, and the copy read back. An id
//! goes in an address or a record's name only when [`webex_id_ok`] takes it; an address goes to the
//! Webex application only by [`app_link`].

use serde::{Deserialize, Serialize};

use crate::pim::teams::{Attachment, ChatKind, ChatText, Member, Mention};

pub mod assumed;
mod job;
mod links;

pub use job::{Event, First, Job};
pub use links::{AppLink, app_address, app_link, app_link_ok, webex_address_ok};

/// Whether the chat is offered: `false`, its switch isn't shown in File › Options › Webex and nothing
/// turns it on, the meetings staying as they are.
pub const WRITTEN: bool = true;
/// Whether files can go with a message.
pub const ATTACH: bool = true;

/// The longest id of a space, a message or a person, in bytes.
pub const MAX_WEBEX_ID: usize = 256;
/// The most spaces kept, the most members of one, and the most messages of one (the oldest go first).
pub const MAX_SPACES: usize = 1_000;
pub const MAX_SPACE_MEMBERS: usize = 500;
pub const MAX_KEPT: usize = 5_000;
/// The most people whose name is kept.
pub const MAX_NAMES: usize = 5_000;
/// The spaces copied at first, the most recently active: the others are when they're opened.
pub const FIRST_SPACES: usize = 30;
/// The most bytes read of what a message says, whichever way it says it.
pub const MAX_WRITTEN: usize = 32 << 10;
/// The most bytes of a file fetched or sent (100 MiB).
pub const WEBEX_FILE_MAX: u64 = 100 << 20;
/// The most bytes of an image shown with its message (10 MiB): Webex has no smaller one to give.
pub const WEBEX_PICTURE_MAX: u64 = 10 << 20;
/// How long a message may have waited to be read and still be announced, in milliseconds: one older
/// (the computer slept) is counted, not announced.
pub const ANNOUNCED_WITHIN_MS: i64 = 10 * 60 * 1_000;
/// The longest Webex is believed to ask to wait, in seconds.
pub const MAX_RETRY_AFTER: u64 = 3_600;

/// What a [`Status::Failed`](crate::pim::teams::Status::Failed) says when it isn't that the copy couldn't be
/// opened: Webex won't say whose the sign-in is, so nothing else is asked; or the copy takes no more
/// writing, so what waits to be sent isn't.
pub const WHOSE_UNKNOWN: &str = "Webex didn't say who is signed in";
pub const COPY_UNWRITTEN: &str = "The copy of the conversations can't be written";

/// Whether `id` could be one of Webex's: 1 to [`MAX_WEBEX_ID`] ASCII letters, digits, `_`, `-` and `=`.
pub fn webex_id_ok(id: &str) -> bool {
    (1..=MAX_WEBEX_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'='))
}

/// Whether `file` is an image shown with its message, without a click: Webex says that it is one the
/// window can draw, by its type or else by its name, and that it has at most [`WEBEX_PICTURE_MAX`]
/// bytes. What its bytes are is only known once they came.
pub fn shows_picture(file: &Attachment) -> bool {
    let Attachment::Shared { path: Some(path), name, size: Some(size), mime, .. } = file else { return false };
    let drawn = match mime.as_deref() {
        Some(m) if m.starts_with("image/") => matches!(m, "image/png" | "image/jpeg" | "image/gif" | "image/webp"),
        _ => name.rsplit_once('.').is_some_and(|(_, e)| ["png", "jpg", "jpeg", "gif", "webp"].iter().any(|k| e.eq_ignore_ascii_case(k))),
    };
    drawn && !path.is_empty() && (1..=WEBEX_PICTURE_MAX).contains(size)
}

/// Who is signed in to Webex.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebexMe {
    /// Their id, which names their copy.
    pub id: String,
    pub name: String,
    pub address: String,
    /// Their organisation's id: a member of another is external.
    pub org: String,
}

impl WebexMe {
    /// Whether a copy can be kept for them.
    pub fn usable(&self) -> bool {
        webex_id_ok(&self.id)
    }

    /// Whether `other` is the same person: by their id alone.
    pub fn same(&self, other: &WebexMe) -> bool {
        self.id == other.id
    }
}

/// File › Options › Webex: the chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebexChatSettings {
    /// Webex messaging is used in Quatrelle.
    pub on: bool,
    /// The last sign-in was given the chat's permissions.
    pub allowed: bool,
    /// The note that a space's settings stay on this computer was read.
    pub noted: bool,
    /// How many messages waited to be sent when the chat was last stopped with its copy kept: while it
    /// isn't running, nothing else says it.
    pub waiting: u32,
    /// Who signed in with the chat's permissions: whose copy is kept.
    pub me: WebexMe,
}

impl WebexChatSettings {
    pub fn is_default(&self) -> bool {
        *self == WebexChatSettings::default()
    }
}

/// A space. Times are milliseconds since 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Space {
    pub id: String,
    /// Its title on one line; none when Webex couldn't give it.
    pub title: Option<String>,
    /// [`ChatKind::OneOnOne`] or [`ChatKind::Group`].
    pub kind: ChatKind,
    /// When something last happened in it.
    pub activity: i64,
    pub created: i64,
    /// Only its moderators change it.
    pub locked: bool,
    pub read_only: bool,
    /// Only its moderators write in it.
    pub announcements: bool,
    /// Webex couldn't say all of it: what was known before stays.
    pub broken: bool,
}

/// Whether a member is of the organisation `org` (the user's, [`WebexMe::org`]): by the organisation
/// Webex gives them ([`Member::tenant_id`]). One it gives none is external.
pub fn is_internal(m: &Member, org: &str) -> bool {
    !org.is_empty() && m.tenant_id.as_deref() == Some(org)
}

/// Whether the user can write in a space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MayWrite {
    #[default]
    Yes,
    /// Its moderators alone write there, and the user isn't one.
    Moderators,
    ReadOnly,
    /// Webex doesn't let it be read here.
    Unreadable,
}

/// How far a space is read, on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mark {
    All,
    /// Its last message from someone else is new again.
    Unread,
    /// Up to this message, never less than it was.
    UpTo(String),
}

/// Who a one-to-one conversation is with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirectTo {
    /// Someone the directory gave, by their id.
    Person(String),
    /// An address the user wrote whole ([`webex_address_ok`]).
    Address(String),
}

/// What is written for a message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewText {
    pub body: ChatText,
    /// The mentions of `body`; one whose [`Mention::user_id`] is [`assumed::EVERYONE`] is for everyone.
    pub mentions: Vec<Mention>,
}

#[cfg(test)]
mod tests;
