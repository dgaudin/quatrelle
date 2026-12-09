// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a subject change put on its server before its answer came (issue #392): noted before its
//! copy is put, so a try after takes for that copy only one this change put, never a message
//! alike that was there before (two copies of one message, one changed after the other, would
//! otherwise be taken for each other, and one deleted). Kept with the account, bounded, and read
//! as the hostile file it may be: what can't be a try is left out.

use super::*;
use quatrelle_model::organize::edited_subjects::{MESSAGE_BYTES, SUBJECT_CHARS};

/// The account's document the tries are kept in.
pub const SUBJECT_TRIES: &str = "subject-tries.json";

/// The most tries kept: the oldest go first (a change refused leaves its own, harmlessly).
const TRIES_MAX: usize = 64;

/// The most bytes the document is read in.
const TRIES_BYTES: u64 = 1 << 20;

/// Why a subject change is refused when its try can't be noted (a Message-ID past what's kept).
pub const NOT_NOTED: &str = "this message's Message-ID is too long for a copy of it to be found again, so its subject wasn't changed";

/// The longest id a JMAP server's message is kept by here.
const ID_BYTES: usize = 256;

/// A subject change's try: message `key` given `subject`, its copy found by `message_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectTry {
    pub key: MessageKey,
    pub subject: String,
    pub message_id: String,
    /// IMAP: the folder's next UID before the copy was put; the copy's is that or after.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since: u32,
    /// JMAP: the messages with the Message-ID in the mailbox before the copy was imported; the
    /// copy isn't one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl SubjectTry {
    /// Whether it can be one: nothing over the bounds a try written here keeps to. One that
    /// isn't is never read back, so a change that would note it is refused before its copy is
    /// put ([`NOT_NOTED`]): a try after couldn't find that copy, and would put another.
    pub fn sound(&self) -> bool {
        !self.message_id.is_empty()
            && self.message_id.len() <= MESSAGE_BYTES
            && self.subject.chars().count() <= SUBJECT_CHARS
            && self.key.folder.len() <= MESSAGE_BYTES
            && self.before.len() <= COPIES_MAX
            && self.before.iter().all(|b| b.len() <= ID_BYTES)
    }
}

/// `account`'s tries; none when they can't be read (a damaged or overlong document is set aside).
fn tries(store: &Store, account: &str) -> Vec<SubjectTry> {
    match store.load_account_doc_within::<Vec<SubjectTry>>(account, SUBJECT_TRIES, TRIES_BYTES) {
        Ok(list) => list.into_iter().filter(SubjectTry::sound).take(TRIES_MAX).collect(),
        Err(e) => {
            log::warn!("{SUBJECT_TRIES}: {e}");
            Vec::new()
        }
    }
}

/// The try noted of message `key` given `subject`, if one is.
pub fn subject_try(store: &Store, key: &MessageKey, subject: &str) -> Option<SubjectTry> {
    tries(store, &key.account).into_iter().find(|t| t.key == *key && t.subject == subject)
}

/// A try noted, before its copy is put, over one of the same message and subject; the oldest
/// make room, so the document is read back whole. Not written (a disk error): said in the log,
/// and the copy put all the same; a try after puts one more, and never takes another message for
/// it.
pub fn note_subject_try(store: &Store, noted: SubjectTry) {
    let account = noted.key.account.clone();
    let mut list = tries(store, &account);
    list.retain(|t| !(t.key == noted.key && t.subject == noted.subject));
    list.push(noted);
    let excess = list.len().saturating_sub(TRIES_MAX);
    list.drain(..excess);
    // Each as written, with the comma after it; the brackets around.
    let sizes: Vec<u64> = list.iter().map(|t| serde_json::to_vec(t).map_or(u64::MAX, |v| u64::try_from(v.len()).unwrap_or(u64::MAX))).collect();
    let mut total = sizes.iter().fold(2u64, |n, s| n.saturating_add(s.saturating_add(1)));
    let mut oldest = 0;
    while total > TRIES_BYTES && oldest + 1 < list.len() {
        total = total.saturating_sub(sizes.get(oldest).map_or(0, |s| s.saturating_add(1)));
        oldest += 1;
    }
    list.drain(..oldest);
    if let Err(e) = store.save_account_doc(&account, SUBJECT_TRIES, &list) {
        log::warn!("{SUBJECT_TRIES}: {e}");
    }
}

/// The try of message `key` given `subject` done with: the change made, or nothing to make.
pub fn forget_subject_try(store: &Store, key: &MessageKey, subject: &str) {
    let mut list = tries(store, &key.account);
    let was = list.len();
    list.retain(|t| !(t.key == *key && t.subject == subject));
    if list.len() == was {
        return;
    }
    let done = if list.is_empty() {
        store.remove_account_doc(&key.account, SUBJECT_TRIES)
    } else {
        store.save_account_doc(&key.account, SUBJECT_TRIES, &list)
    };
    if let Err(e) = done {
        log::warn!("{SUBJECT_TRIES}: {e}");
    }
}
