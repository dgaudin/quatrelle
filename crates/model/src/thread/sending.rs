// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message asks of its sending, beside what's written in it: a delivery receipt, and what
//! becomes of the sender's own copy. It travels with the message ([`crate::Job::Send`], the
//! Outbox's file), never in it: a chosen folder's name is nobody else's to read.

use serde::{Deserialize, Serialize};

/// The longest folder path kept in an option, in characters.
pub const MAX_COPY_FOLDER: usize = 1000;

/// Said when the folder chosen for a sent message's copy couldn't take it.
pub const COPY_IN_SENT: &str = "sent, but the folder chosen for its copy couldn't be used: the copy is in Sent Items";
/// Said when a copy the user didn't want, or wanted elsewhere, stayed where the server put it.
pub const COPY_STAYED: &str = "sent, but the server's copy couldn't be taken out of Sent Items: it's still there";
/// Said when a message left the Outbox without the delivery receipt asked for.
pub const SENT_WITHOUT_RECEIPT: &str = "sent without asking for a delivery receipt: the outgoing server doesn't offer them";

/// Why a mail merge's message may have gone: Quatrelle stopped before its server answered.
pub const SEND_CUT_SHORT: &str = "Quatrelle stopped as it was being sent";
/// Why a mail merge waits: what's about to go is written down first, and couldn't be. Followed by
/// what the disk said.
pub const MERGE_NOT_WRITTEN: &str = "the Outbox couldn't be written";
/// Why a mail merge waits: its server refused several of its messages in the same words, which
/// follow.
pub const MERGE_REFUSED_ALIKE: &str = "it refused the messages before this one the same way";
/// Why a mail merge's message isn't sent: what was written down of its merge is gone, or can't be
/// read, and nothing else says it may go.
pub const MERGE_LOST: &str = "what the Outbox kept of its mail merge is lost: send it again if they don't have it";

/// What becomes of the sender's copy of a message sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SentCopy {
    /// In Sent, as any message.
    #[default]
    Usual,
    /// None is kept.
    None,
    /// In this folder of the same account (its path).
    Folder(String),
}

impl SentCopy {
    pub fn is_usual(&self) -> bool {
        *self == SentCopy::Usual
    }

    /// The folder chosen for it, if one was.
    pub fn folder(&self) -> Option<&str> {
        match self {
            SentCopy::Folder(f) => Some(f),
            _ => None,
        }
    }

    /// The copy in `path`, when a folder can be called that (a path empty, too long or holding a
    /// control character is no folder's).
    pub fn in_folder(path: &str) -> Option<SentCopy> {
        let fits = !path.trim().is_empty() && path.chars().count() <= MAX_COPY_FOLDER && !path.chars().any(char::is_control);
        fits.then(|| SentCopy::Folder(path.to_string()))
    }
}

/// Read leniently: a value a later version wrote, or a damaged file's, is the usual copy. The
/// message waiting with it is still read, and still goes.
impl<'de> Deserialize<'de> for SentCopy {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<SentCopy, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(match (v.as_str(), v.get("folder").and_then(serde_json::Value::as_str)) {
            (Some("none"), _) => SentCopy::None,
            (_, Some(f)) => SentCopy::in_folder(f).unwrap_or_default(),
            _ => SentCopy::Usual,
        })
    }
}

/// What a message asks of its sending.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SendOptions {
    /// Ask the servers to say when it's delivered (RFC 3461; Exchange's and Graph's own field).
    #[serde(skip_serializing_if = "std::ops::Not::not", deserialize_with = "lenient_bool")]
    pub delivery_receipt: bool,
    #[serde(skip_serializing_if = "SentCopy::is_usual")]
    pub copy: SentCopy,
}

fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(false))
}

impl SendOptions {
    /// Nothing asked: sent as any message.
    pub fn is_plain(&self) -> bool {
        *self == SendOptions::default()
    }

    /// Read from a file whose other fields matter more than these: anything unreadable is
    /// nothing asked.
    pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SendOptions, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(SendOptions::deserialize(v).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_come_back_as_they_were_written() {
        for copy in [SentCopy::Usual, SentCopy::None, SentCopy::Folder("INBOX/Été 2026".into())] {
            let o = SendOptions { delivery_receipt: true, copy };
            let text = serde_json::to_string(&o).unwrap();
            assert_eq!(serde_json::from_str::<SendOptions>(&text).unwrap(), o, "{text}");
        }
        assert_eq!(serde_json::to_string(&SendOptions::default()).unwrap(), "{}");
    }

    /// A later version's value, or a damaged one, never keeps the message from being read.
    #[test]
    fn what_isnt_known_is_the_usual_sending() {
        for text in [
            r#"{"copy":"twice"}"#,
            r#"{"copy":7}"#,
            r#"{"copy":{"folder":""}}"#,
            r#"{"copy":{"folder":"a\r\nb"}}"#,
            r#"{"copy":{"elsewhere":[1]},"deliveryReceipt":"yes"}"#,
            r#"{"copy":null,"deliveryReceipt":null,"later":{}}"#,
        ] {
            assert!(serde_json::from_str::<SendOptions>(text).unwrap().is_plain(), "{text}");
        }
        let long = SentCopy::Folder("x".repeat(MAX_COPY_FOLDER + 1));
        assert_eq!(serde_json::from_str::<SentCopy>(&serde_json::to_string(&long).unwrap()).unwrap(), SentCopy::Usual);
        let mut d = serde_json::Deserializer::from_str("[1,2]");
        assert!(SendOptions::lenient(&mut d).unwrap().is_plain());
    }
}
