// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message being written, digested as Send would build it (adapted from upstream 9d94ce4f,
//! GHSA-j6hp-9m89-5m2c): an AI agent's Send is allowed for the message the user was asked
//! about, and no other. Its files and pictures go in by their bytes, never written out as JSON;
//! all of it by SHA-256, where a 64-bit hash could be matched on purpose.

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

impl Compose {
    /// What Send would build from it, digested (hex): which message it is, who it goes from and
    /// to, where replies go, when, the subject, the text and the original under it, its files
    /// and pictures by their bytes, and how it's signed and encrypted. What only the window
    /// keeps (where it's shown, when it was saved) isn't in it.
    pub fn send_digest(&self) -> String {
        use std::hash::Hash;
        let mut h = Digesting::default();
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
            "sendAfter": self.send_after,
            "followUp": self.follow_up,
            "sign": self.sign,
            "encrypt": self.encrypt,
            "scheme": self.scheme,
            "quote": self.quote,
            "links": self.links,
        });
        serde_json::to_vec(&words).unwrap_or_default().hash(&mut h);
        for a in &self.attachments {
            (&a.name, &a.mime, &a.content_id, &a.data).hash(&mut h);
        }
        for p in &self.inline {
            (&p.cid, &p.name, &p.mime, &p.data).hash(&mut h);
        }
        h.0.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}
