// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a Talk conversation, by kind ([`SharedKind`]): its pictures, files, links,
//! voice messages… as the messages that carry them. Pure, so it builds for wasm.
//!
//! What is hostile here: the lists are the server's. A kind it names that isn't one of these is
//! left out, and the caps below hold whatever it sends.

use serde::{Deserialize, Serialize};

use super::super::teams::ChatMessage;

/// The most messages asked of each kind for the first look, and the most bytes it is read for.
pub const SHARED_FIRST: usize = 20;
pub const SHARED_FIRST_BODY: usize = 2 << 20;
/// The messages asked in a page of one kind, the most read of it whatever the server sends, and the
/// most bytes it is read for.
pub const SHARED_PAGE: usize = 100;
pub const SHARED_READ: usize = 500;
pub const SHARED_BODY: usize = 8 << 20;
/// The most messages kept of a conversation, all kinds together, while it is open.
pub const SHARED_KEPT: usize = 1_000;

/// A kind of thing shared, as Talk sorts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SharedKind {
    /// Pictures and videos.
    Media,
    File,
    /// Sounds that aren't voice messages.
    Audio,
    Voice,
    /// Recordings of calls.
    Recording,
    Link,
    /// A place on a map.
    Location,
    /// A card of a board.
    Card,
    Poll,
    Other,
}

impl SharedKind {
    /// Every kind, in the order they are shown.
    pub const ALL: [SharedKind; 10] = [
        SharedKind::Media,
        SharedKind::File,
        SharedKind::Link,
        SharedKind::Voice,
        SharedKind::Audio,
        SharedKind::Recording,
        SharedKind::Location,
        SharedKind::Card,
        SharedKind::Poll,
        SharedKind::Other,
    ];

    /// The word Talk names it by (`objectType`), and the commands too.
    pub fn code(self) -> &'static str {
        match self {
            SharedKind::Media => "media",
            SharedKind::File => "file",
            SharedKind::Audio => "audio",
            SharedKind::Voice => "voice",
            SharedKind::Recording => "recording",
            SharedKind::Link => "link",
            SharedKind::Location => "location",
            SharedKind::Card => "deckcard",
            SharedKind::Poll => "poll",
            SharedKind::Other => "other",
        }
    }

    /// The kind a word of Talk's names; none for another (what is pinned is asked apart).
    pub fn of_code(code: &str) -> Option<SharedKind> {
        SharedKind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// The title of its section, in English (the interface translates it).
    pub fn title(self) -> &'static str {
        match self {
            SharedKind::Media => "Pictures and videos",
            SharedKind::File => "Files",
            SharedKind::Audio => "Sounds",
            SharedKind::Voice => "Voice messages",
            SharedKind::Recording => "Recordings",
            SharedKind::Link => "Links",
            SharedKind::Location => "Places",
            SharedKind::Card => "Cards",
            SharedKind::Poll => "Polls",
            SharedKind::Other => "Other",
        }
    }
}

/// What was asked of what a conversation shares: each kind once, its newest message first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedAnswer {
    pub kinds: Vec<(SharedKind, Vec<ChatMessage>)>,
    /// For a page of one kind: the message the next page goes on from (its id, below all those
    /// given); none when there is no more.
    #[serde(default)]
    pub next: Option<i64>,
}

impl SharedAnswer {
    /// The messages of `kind`.
    pub fn of(&self, kind: SharedKind) -> &[ChatMessage] {
        self.kinds.iter().find(|(k, _)| *k == kind).map(|(_, m)| m.as_slice()).unwrap_or_default()
    }

    /// How many messages it holds.
    pub fn count(&self) -> usize {
        self.kinds.iter().fold(0, |n, (_, m)| n.saturating_add(m.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_reads_back_from_its_word_and_no_other_word_is_one() {
        for kind in SharedKind::ALL {
            assert_eq!(SharedKind::of_code(kind.code()), Some(kind));
            assert!(!kind.title().is_empty());
        }
        for odd in ["", "pinned", "MEDIA", "card", "media ", "../file"] {
            assert_eq!(SharedKind::of_code(odd), None, "{odd:?}");
        }
        let mut codes: Vec<_> = SharedKind::ALL.iter().map(|k| k.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), SharedKind::ALL.len());
    }

    #[test]
    fn an_answer_is_looked_up_by_kind() {
        let m = |id: &str| ChatMessage { id: id.into(), ..ChatMessage::default() };
        let all = SharedAnswer { kinds: vec![(SharedKind::File, vec![m("9"), m("4")]), (SharedKind::Voice, vec![m("7")])], next: Some(4) };
        assert_eq!((all.count(), all.of(SharedKind::File).len(), all.of(SharedKind::Media).len()), (3, 2, 0));
        assert_eq!(serde_json::from_str::<SharedAnswer>(&serde_json::to_string(&all).unwrap()).unwrap(), all);
    }
}
