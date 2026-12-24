// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What goes with a Teams message (files, pasted pictures), a file opened, the people the
//! directory names, and the caps on each.

use serde::{Deserialize, Serialize};

use super::{is_bidi, one_line};

/// The most parts (files and pictures) one message takes.
pub const PARTS_MAX: usize = 10;
/// The most bytes of a file sent or opened (100 MiB).
pub const FILE_MAX: u64 = 100 << 20;
/// The most bytes of a picture sent inside its message (4 MiB).
pub const PICTURE_INLINE_MAX: u64 = 4 << 20;
/// The most bytes of a part's path.
pub const PATH_MAX: usize = 4096;
/// The most characters of a file's name.
pub const FILE_NAME_MAX: usize = 255;
/// The most people one directory search keeps.
pub const PEOPLE_FOUND: usize = 25;
/// The most characters of a directory search.
pub const PEOPLE_QUERY_CHARS: usize = 64;
/// The most characters of a search of people in Teams: as many as the longest address has, for one typed
/// whole to be looked for.
pub const TEAMS_QUERY_CHARS: usize = super::OUTSIDE_MAX;
/// The most people a new conversation names.
pub const NEW_CHAT_PEOPLE: usize = 20;
/// The most people a file is shared with.
pub const SHARE_PEOPLE: usize = 100;
/// The most characters of an address.
pub const ADDRESS_MAX: usize = 320;

/// What goes with a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "part", rename_all = "camelCase")]
pub enum Part {
    /// A file, by its path.
    File { path: String },
    /// A pasted picture, by the path of the file it was put in.
    Picture { path: String },
}

/// A part as the conversation shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutPart {
    pub name: String,
    pub size: u64,
    pub picture: bool,
    /// The bytes gone up so far.
    pub sent: u64,
}

/// Someone a conversation can be made with: whom the directory names, whom of another organisation a
/// conversation has, or an address typed ([`Person::reached`] tells which; [`super::person_ok`] whether
/// it is any).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Their object id; empty for an address typed, whose id nobody knows yet.
    pub id: String,
    pub name: String,
    pub address: String,
    /// A guest of the organisation.
    pub guest: bool,
    /// The other organisation they are in: its id (a GUID) when a conversation said it, or the domain of
    /// the address typed. `None`: the user's own directory names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
}

/// Whether `id` is an object id: 8-4-4-4-12 hexadecimal digits.
pub fn is_object_id(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.len() == 5 && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Whether a name is one a person is shown by: its own [`one_line`], and not empty.
pub(super) fn person_name_ok(name: &str) -> bool {
    !name.is_empty() && one_line(name) == name
}

/// Whether an address of the directory's can go with a person: at most [`ADDRESS_MAX`] characters, no
/// white space, control or bidi character. It is shown and shared with, never put in a request's
/// address.
pub(super) fn plain_address(address: &str) -> bool {
    address.chars().count() <= ADDRESS_MAX && !address.chars().any(|c| c.is_whitespace() || c.is_control() || is_bidi(c))
}

/// How a file asked for ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "file", rename_all = "camelCase")]
pub enum FileOutcome {
    /// Saved at `path`.
    Saved { path: String },
    /// Not saved; `code` is Teams' answer when it gave one.
    Failed { why: FileWhy, code: Option<String> },
}

/// Why a file wasn't saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum FileWhy {
    TooBig,
    NoRoom,
    Refused,
    Offline,
    Stalled,
    Busy,
    Gone,
    /// The organisation's antivirus hasn't done with it yet (Webex).
    Scanning,
    /// The organisation's antivirus refused it (Webex).
    Infected,
    /// It couldn't be checked: it is fetched only if the user says so (Webex).
    Unscanned,
}

/// Why a conversation wasn't created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "notCreated", rename_all = "camelCase")]
pub enum NotCreated {
    Offline,
    Refused,
    TooMany,
    /// No answer came: it may be there (Webex).
    Unconfirmed,
    /// Teams refused it with someone outside the organisation: one of the two organisations doesn't allow
    /// it, or nobody uses Teams at that address. It doesn't say which.
    Outside,
}
