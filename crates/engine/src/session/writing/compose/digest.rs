// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message being written, digested as Send would build it (adapted from upstream 9d94ce4f,
//! GHSA-j6hp-9m89-5m2c): an AI agent's Send is allowed for the message the user was asked
//! about, and no other. Its files and pictures go in by their bytes, never written out as JSON;
//! all of it by SHA-256, where a 64-bit hash could be matched on purpose. The window digests on
//! a lane, from a copy: [`Compose::sends_as`] tells it that copy is still the message.

use super::*;
use sha2::Digest as _;

/// SHA-256 of what's hashed into it.
#[derive(Default)]
struct Digesting(sha2::Sha256);

impl std::hash::Hasher for Digesting {
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(&self) -> u64 {
        0
    }
}

/// What Send builds from a message: its words (which message, who from and to, what, when,
/// how), then its files and its pictures, each by its parts and its bytes.
#[derive(PartialEq)]
struct Goes<'a> {
    words: Vec<u8>,
    files: Vec<[&'a [u8]; 4]>,
    pictures: Vec<[&'a [u8]; 4]>,
}

impl Compose {
    /// What Send would build from it: which message it is, who it goes from and to, where
    /// replies go, when, the subject, the text and the original under it, its files and
    /// pictures by their bytes, and how it's signed and encrypted. What only the window keeps
    /// (where it's shown, when it was saved) isn't in it.
    fn goes(&self) -> Goes<'_> {
        let words = serde_json::json!({
            "id": self.id,
            "account": self.account,
            "from": self.from,
            "signature": [&self.signature, &self.signature_html, &self.signature_tag],
            "tables": self.tables,
            "size": self.size,
            "html": self.html,
            "plain": self.plain,
            "styles": self.styles,
            "to": self.to,
            "cc": self.cc,
            "bcc": self.bcc,
            "replyTo": self.reply_to,
            "subject": self.subject,
            "body": self.body,
            "inReplyTo": self.in_reply_to,
            "references": self.references,
            "mode": self.mode,
            "source": self.source,
            "importance": self.importance,
            "readReceipt": self.read_receipt,
            "voting": self.voting,
            "options": self.options,
            "sendAfter": self.send_after,
            "followUp": self.follow_up,
            "sign": self.sign,
            "encrypt": self.encrypt,
            "scheme": self.scheme,
            "quote": self.quote,
            "links": self.links,
        });
        Goes {
            words: serde_json::to_vec(&words).unwrap_or_default(),
            files: self.attachments.iter().map(|a| [a.name.as_bytes(), a.mime.as_bytes(), a.content_id.as_bytes(), a.data.as_slice()]).collect(),
            pictures: self.inline.iter().map(|p| [p.cid.as_bytes(), p.name.as_bytes(), p.mime.as_bytes(), p.data.as_slice()]).collect(),
        }
    }

    /// What Send would build from it ([`Compose::goes`]), digested (hex). Its files' and
    /// pictures' bytes all go through SHA-256: the window has it made on a lane.
    pub fn send_digest(&self) -> String {
        use std::hash::Hash;
        let goes = self.goes();
        let mut h = Digesting::default();
        goes.words.hash(&mut h);
        // Counted, each list: a file can't pass for a picture.
        goes.files.hash(&mut h);
        goes.pictures.hash(&mut h);
        h.0.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Whether Send would build the same message from `other` as from it: what
    /// [`Compose::send_digest`] digests, compared as it is (no more work than copying it).
    pub fn sends_as(&self, other: &Compose) -> bool {
        self.goes() == other.goes()
    }
}
