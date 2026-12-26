// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Junk Email's levels of protection: what else than blocked senders' mail Quatrelle files in Junk
//! as it arrives in the Inbox, as Outlook's (none, low, high, safe lists only). It goes by what the
//! list knows of a message (its sender, whom it's written to, how it was sent), never by its
//! words, and asks nobody. The server's own filter is left as it is.
//!
//! * **Never taken for junk, at any level:** mail from safe senders, from the people known (the
//!   contacts, the organisation, whoever was written to), to safe recipients, and the reports on
//!   mail sent (one lost would let the user think it arrived).
//! * **When who is known can't be told yet** (the address book is still being read as the app
//!   starts), nothing is filed: the mail waits in the Inbox and is looked at once it can.
//! * **Nor mail someone looked at already** (read on another device before it came here), **nor mail
//!   that was in Junk once** and was taken out of it ([`super::once`]).
//! * **Only mail of the day:** a mailbox read again after a long time isn't sorted anew.

use quatrelle_model::MessageKind;
use quatrelle_model::lookalike::{SenderWarning, is_external};

use super::*;

/// How much Quatrelle files in Junk by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JunkLevel {
    /// Blocked senders' mail only.
    #[default]
    None,
    /// The plainest junk too: what the server marked as junk and left there, and senders whose
    /// domain imitates one the user deals with.
    Low,
    /// Also strangers' mail sent in bulk or not addressed to the user, and any sender whose name
    /// doesn't go with their address.
    High,
    /// All but the mail of the people known and of the safe lists.
    Lists,
}

impl JunkLevel {
    pub const EVERY: [JunkLevel; 4] = [JunkLevel::None, JunkLevel::Low, JunkLevel::High, JunkLevel::Lists];

    pub fn code(self) -> &'static str {
        match self {
            JunkLevel::None => "none",
            JunkLevel::Low => "low",
            JunkLevel::High => "high",
            JunkLevel::Lists => "lists",
        }
    }

    pub fn from_code(code: &str) -> Option<JunkLevel> {
        JunkLevel::EVERY.into_iter().find(|l| l.code() == code)
    }

    pub fn is_default(&self) -> bool {
        *self == JunkLevel::default()
    }
}

/// A level this version doesn't know, or none at all, files nothing more than blocked senders'.
pub(in crate::session) fn lenient_level<'de, D: serde::Deserializer<'de>>(d: D) -> Result<JunkLevel, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str().and_then(JunkLevel::from_code).unwrap_or_default())
}

/// The most messages waiting for the address book; more than a day's mail of a busy Inbox.
const WAITING_MAX: usize = 2000;

impl Session {
    /// Whether the level files anything, and who the user knows can be told now. Not yet, the mail
    /// just arrived waits for it ([`Session::file_junk_waiting`]). (Gathered once is enough: the
    /// folder that changed is always being read into the book as its mail arrives.)
    pub(super) fn junk_level_ready(&mut self, arrived: &[Summary]) -> bool {
        if self.prefs.junk_level.is_default() {
            return false;
        }
        self.keep_senders_quietly();
        if self.senders.is_some() {
            return true;
        }
        let room = WAITING_MAX.saturating_sub(self.junk_arriving.waiting.len());
        self.junk_arriving.waiting.extend(arrived.iter().take(room).map(|m| m.key.clone()));
        false
    }

    /// Who the user knows can be told: what arrived before is looked at, where it still is.
    pub(in crate::session) fn file_junk_waiting(&mut self) {
        for key in std::mem::take(&mut self.junk_arriving.waiting) {
            let folder = self.folder_state(&key.account, &key.folder);
            let Some(m) = folder.messages.iter().find(|m| m.key == key).cloned() else { continue };
            if self.junk_by_level(&m) && self.file_in_junk(&m) {
                self.note_junk(&key.account, [&*m]);
                self.new_mail.retain(|n| n.key != key);
            }
        }
    }

    /// Moves a message to its account's Junk; false when it has none, or is there.
    pub(super) fn file_in_junk(&mut self, m: &Summary) -> bool {
        let a = m.key.account.clone();
        let Some(junk) = self.account(&a).and_then(|x| x.folder(FolderRole::Junk)).map(|f| f.path.clone()).filter(|j| *j != m.key.folder) else {
            return false;
        };
        self.apply_op(&a, Op::Move { keys: vec![m.key.clone()], to: junk });
        true
    }

    /// Whether the level takes a message just arrived for junk.
    pub(super) fn junk_by_level(&mut self, m: &Summary) -> bool {
        self.looks_junk(m) && !self.was_junk(m)
    }

    fn looks_junk(&self, m: &Summary) -> bool {
        use MessageKind as K;
        let level = self.prefs.junk_level;
        let Some(senders) = self.senders.as_ref() else { return false };
        let email = m.from.email.trim();
        let day = self.clock.now.saturating_sub(86_400);
        let known = senders.check.knows(email) || (!senders.org.is_empty() && !is_external(email, &senders.org));
        let report = matches!(m.kind, K::NotDelivered | K::Delayed | K::Delivered | K::ReadReceipt | K::NotRead | K::RecallDone | K::RecallFailed);
        if level == JunkLevel::None
            || m.flags.seen
            || !self.knows_whom_it_writes_to(&m.key.account)
            || known
            || report
            || m.received_at() < day
            || self.sender_safe(email)
            || self.sent_to_safe(m)
        {
            return false;
        }
        let plain = || m.marked_junk || matches!(senders.check.check(&m.from), Some(SenderWarning::Lookalike { .. }));
        let doubtful = || {
            let own = self.own_addresses_of(&m.key.account);
            let to_me = m.to.iter().chain(&m.cc).take(RECIPIENTS_READ).any(|a| {
                let to = a.email.trim();
                senders.check.is_own(to) || own.iter().any(|o| o.eq_ignore_ascii_case(to))
            });
            m.bulk || !to_me || senders.check.check(&m.from).is_some()
        };
        match level {
            JunkLevel::None => false,
            JunkLevel::Low => plain(),
            JunkLevel::High => plain() || doubtful(),
            JunkLevel::Lists => true,
        }
    }
}
