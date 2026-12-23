// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Conversations a server opens to its users: those it lists ([`ListedRoom`]), and why one wasn't
//! joined ([`NotEntered`]). Pure, so it builds for wasm.
//!
//! What is hostile here: the name and the description of an open conversation are a stranger's, whom
//! the user has nothing to do with. Both are cleaned, kept short, and nothing is joined by reading
//! them.

use serde::{Deserialize, Serialize};

use super::super::teams::{ChatKind, clean_description, short_line};
use super::{MAX_NAME, ROOM_GONE, TALK_AWAY, TalkRoom, valid_token};

/// The most open conversations read, and the most bytes their list is read for.
pub const LISTED_MAX: usize = 200;
pub const LISTED_BODY: usize = 2 << 20;
/// The most characters shown of the description of one.
pub const LISTED_TEXT: usize = 300;
/// The longest search asked of them, in characters.
pub const LISTED_TERM: usize = 64;

/// It has a password, and none was given or not that one.
pub const ENTER_PASSWORD: &str = "This conversation asks for a password";
pub const ENTER_BANNED: &str = "You are banned from this conversation";
/// The user was let in and isn't in it any more once the session ended.
pub const ENTER_NOT_KEPT: &str = "Talk didn't keep you in this conversation: join it in the browser";
pub const ENTER_REFUSED: &str = "The server didn't let you in";

/// Every sentence said of a conversation that wasn't joined.
pub const ENTER_SAID: [&str; 6] = [ENTER_PASSWORD, ENTER_BANNED, ENTER_NOT_KEPT, ENTER_REFUSED, ROOM_GONE, TALK_AWAY];

/// A conversation the user can join without being added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedRoom {
    pub token: String,
    /// On one line, at most [`MAX_NAME`] characters.
    pub name: String,
    /// Its new lines kept, at most [`LISTED_TEXT`] characters; may be empty.
    #[serde(default)]
    pub description: String,
    /// Guests can join it too.
    #[serde(default)]
    pub public: bool,
    /// It has a password. Who the server lets find it may not be asked for it.
    #[serde(default)]
    pub password: bool,
}

impl ListedRoom {
    /// The open conversation `room` is, as the server lists it, within the bounds of this file; none
    /// for what isn't a group's (nothing else is ever open) or can't be named.
    pub fn of(room: &TalkRoom) -> Option<ListedRoom> {
        let name = short_line(&room.name, MAX_NAME);
        let group = matches!(room.kind, ChatKind::Group | ChatKind::Public) && !room.former;
        if !group || !valid_token(&room.token) || name.is_empty() {
            return None;
        }
        let description = clean_description(&room.description).trim().chars().take(LISTED_TEXT).collect();
        Some(ListedRoom { token: room.token.clone(), name, description, public: room.kind == ChatKind::Public, password: room.has_password })
    }
}

/// Why a conversation wasn't joined, or the note to oneself opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum NotEntered {
    Password,
    Banned,
    /// It is no longer there, or no longer open.
    Gone,
    /// Let in, then not among its people.
    NotKept,
    /// The server can't be reached: nothing was asked.
    Offline,
    /// 0: refused here, before anything was asked.
    Refused {
        status: u16,
    },
}

impl NotEntered {
    /// What a refusal of the server's says: its status and its word (`error`; may be empty).
    pub fn of_refusal(status: u16, word: &str) -> NotEntered {
        match (word, status) {
            ("ban", _) => NotEntered::Banned,
            ("password", _) => NotEntered::Password,
            (_, 404) => NotEntered::Gone,
            _ => NotEntered::Refused { status },
        }
    }

    /// The sentence said of it, in English (the interface translates it).
    pub fn said(self) -> &'static str {
        match self {
            NotEntered::Password => ENTER_PASSWORD,
            NotEntered::Banned => ENTER_BANNED,
            NotEntered::Gone => ROOM_GONE,
            NotEntered::NotKept => ENTER_NOT_KEPT,
            NotEntered::Offline => TALK_AWAY,
            NotEntered::Refused { .. } => ENTER_REFUSED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_conversation_is_a_strangers_and_kept_within_its_bounds() {
        let room = TalkRoom {
            token: "lunch123".into(),
            name: "Office\n\u{202E}life".into(),
            kind: ChatKind::Group,
            description: format!("Meals,\nouting\u{0}s {}", "é".repeat(900)),
            has_password: true,
            ..TalkRoom::default()
        };
        let listed = ListedRoom::of(&room).unwrap();
        assert_eq!((listed.name.as_str(), listed.public, listed.password), ("Office life", false, true));
        assert!(listed.description.starts_with("Meals,\noutings é") && listed.description.chars().count() == LISTED_TEXT);
        assert!(ListedRoom::of(&TalkRoom { kind: ChatKind::Public, ..room.clone() }).unwrap().public);
        for (what, bad) in [
            ("a token that isn't one", TalkRoom { token: "../x".into(), ..room.clone() }),
            ("no name", TalkRoom { name: " \u{200B}".into(), ..room.clone() }),
            ("of two", TalkRoom { kind: ChatKind::OneOnOne, ..room.clone() }),
            ("one's note", TalkRoom { kind: ChatKind::NoteToSelf, ..room.clone() }),
            ("the other left", TalkRoom { former: true, ..room.clone() }),
        ] {
            assert_eq!(ListedRoom::of(&bad), None, "{what}");
        }
    }

    #[test]
    fn every_refusal_has_its_sentence() {
        for (status, word, read) in [
            (403, "ban", NotEntered::Banned),
            (403, "password", NotEntered::Password),
            (404, "", NotEntered::Gone),
            (409, "", NotEntered::Refused { status: 409 }),
            (403, "", NotEntered::Refused { status: 403 }),
        ] {
            assert_eq!(NotEntered::of_refusal(status, word), read, "{status} {word:?}");
        }
        for e in [
            NotEntered::Password,
            NotEntered::Banned,
            NotEntered::Gone,
            NotEntered::NotKept,
            NotEntered::Offline,
            NotEntered::Refused { status: 409 },
        ] {
            assert!(ENTER_SAID.contains(&e.said()), "{e:?}");
            assert_eq!(serde_json::from_str::<NotEntered>(&serde_json::to_string(&e).unwrap()).unwrap(), e);
        }
    }
}
