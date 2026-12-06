// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Following up mail sent (adapted from upstream d2f0df6, issue #297): a message flagged while
//! it's written, as Outlook's Follow Up in a message window flags one for its sender, is flagged
//! in Sent once its copy is there, and a reply to it marks it complete.
//!
//! What's kept between launches, in Quatrelle's data folder: the messages sent and watched for
//! a reply ([`REPLY_WATCHES`]) and the follow-up of each draft ([`DRAFT_FOLLOW_UPS`]), by
//! Message-ID. Both are read as the hostile files they may be: what can't be a follow-up is left
//! out ([`sound_watches`], [`sound_drafts`]), and never more than [`WATCHES_MAX`] entries.
//! Pure data: the engine finds the copies and the replies.

use serde::{Deserialize, Serialize};

use crate::dates::days_from_civil;
use crate::thread::norm_id;

/// The messages sent with a follow-up flag, waiting for their copy in Sent, then for a reply.
pub const REPLY_WATCHES: &str = "reply-watches.json";
/// The follow-up flag each draft goes with (a draft's copy carries nothing of it).
pub const DRAFT_FOLLOW_UPS: &str = "draft-follow-ups.json";
/// Entries kept in either file at most; past it, the oldest are let go.
pub const WATCHES_MAX: usize = 1000;
/// The most bytes either file is read to: past it, it's set aside as a damaged one is.
pub const FOLLOW_UPS_FILE_MAX: u64 = 2 * 1024 * 1024;
/// Days after it went (or was due) a watched message is let go: its copy never came (it was
/// never sent, or kept nowhere), or no reply came to it.
pub const LET_GO_DAYS: i64 = 60;
/// The ids a message's `References` gives that are looked at, the last ones (the nearest).
pub const REFERENCES_READ: usize = 100;

/// The follow-up flag a message being written goes with: the local day it's due (`None`: no
/// date) and when it reminds (Unix seconds), set on its copy in Sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentFollowUp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<i64>,
}

impl SentFollowUp {
    /// Whether its day and its reminder are ones a follow-up may have (years 1601 to 9999).
    pub fn sound(&self) -> bool {
        self.due.is_none_or(sound_day) && self.reminder.is_none_or(sound_time)
    }
}

/// A message sent with a follow-up flag, waiting for its copy in Sent, then for a reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyWatch {
    pub account: String,
    /// Its Message-ID, without its angle brackets ([`norm_id`]).
    pub message_id: String,
    #[serde(default)]
    pub follow_up: SentFollowUp,
    /// Its copy was found and flagged.
    #[serde(default)]
    pub flagged: bool,
    /// When it went, or is to go (Delay Delivery), in Unix seconds.
    pub since: i64,
}

impl ReplyWatch {
    /// Whether what was read can be one: an account, a Message-ID as one is kept, a follow-up
    /// that can be one, and a time it went.
    pub fn sound(&self) -> bool {
        !self.account.trim().is_empty()
            && self.account.len() <= 256
            && !self.account.chars().any(char::is_control)
            && sound_id(&self.message_id)
            && self.follow_up.sound()
            && sound_time(self.since)
    }

    /// When it's let go, a reply or not: [`LET_GO_DAYS`] after it went, or after its due day.
    pub fn let_go_at(&self) -> i64 {
        let from = self.follow_up.due.map_or(self.since, |d| self.since.max(d.saturating_mul(86_400)));
        from.saturating_add(LET_GO_DAYS * 86_400)
    }
}

/// A draft's follow-up flag, kept by the Message-ID its copies share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftFollowUp {
    pub message_id: String,
    pub follow_up: SentFollowUp,
}

impl DraftFollowUp {
    pub fn sound(&self) -> bool {
        sound_id(&self.message_id) && self.follow_up.sound()
    }
}

/// Whether `id` is a Message-ID as one is kept: not empty, without its brackets, whitespace or
/// control characters, 998 characters at most ([`norm_id`] gives it back as it is).
pub fn sound_id(id: &str) -> bool {
    !id.is_empty() && norm_id(id) == id
}

fn sound_day(day: i64) -> bool {
    (days_from_civil(1601, 1, 1)..=days_from_civil(9999, 12, 31)).contains(&day)
}

fn sound_time(t: i64) -> bool {
    (0..=days_from_civil(9999, 12, 31).saturating_mul(86_400)).contains(&t)
}

/// The watches read from the disk that can be ones, each Message-ID once (the last read), at
/// most [`WATCHES_MAX`] (the newest).
pub fn sound_watches(mut read: Vec<ReplyWatch>) -> Vec<ReplyWatch> {
    read.retain(ReplyWatch::sound);
    once_each(&mut read, |w| w.message_id.as_str());
    let over = read.len().saturating_sub(WATCHES_MAX);
    read.drain(..over);
    read
}

/// The drafts' follow-ups read from the disk that can be ones, as [`sound_watches`].
pub fn sound_drafts(mut read: Vec<DraftFollowUp>) -> Vec<DraftFollowUp> {
    read.retain(DraftFollowUp::sound);
    once_each(&mut read, |d| d.message_id.as_str());
    let over = read.len().saturating_sub(WATCHES_MAX);
    read.drain(..over);
    read
}

/// Each id once in `list`, the last entry with it kept where it stood.
fn once_each<T>(list: &mut Vec<T>, id: impl Fn(&T) -> &str) {
    let mut seen = std::collections::HashSet::new();
    let mut keep: Vec<bool> = list.iter().rev().map(|x| seen.insert(id(x).to_string())).collect();
    keep.reverse();
    let mut it = keep.into_iter();
    list.retain(|_| it.next().unwrap_or(false));
}

/// The ids a message names as the ones it answers: its `In-Reply-To`, then the last
/// [`REFERENCES_READ`] of its `References`, as they're kept ([`norm_id`]).
pub fn answered_ids<'a>(in_reply_to: &'a str, references: &'a [String]) -> impl Iterator<Item = &'a str> {
    let from = references.len().saturating_sub(REFERENCES_READ);
    std::iter::once(in_reply_to).chain(references.get(from..).unwrap_or_default().iter().map(String::as_str)).filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests;
