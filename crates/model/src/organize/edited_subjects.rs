// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The subjects changed here, by message (`edited-subjects.json`, an account's document): a
//! message whose header fields are protected (RFC 9788) shows the subject inside, so one changed
//! here is remembered to be shown over it while the subject outside is still the one given.
//!
//! What's hostile in it: the file is on the disk, where anything may have written it. It's read
//! no further than [`EDITED_BYTES`] (longer, it's set aside unread, as a damaged one is), at
//! most [`EDITED_MAX`] entries are kept (the newest), each message once, each subject on one line
//! without control characters and no longer than [`SUBJECT_CHARS`], each message named in
//! [`MESSAGE_BYTES`] at most. What's kept only changes what's shown: never a header written.

use serde::{Deserialize, Serialize};

/// The account's document they're kept in.
pub const EDITED_SUBJECTS: &str = "edited-subjects.json";
/// How many are kept: the oldest go first.
pub const EDITED_MAX: usize = 2000;
/// The longest file read, in bytes; what's written is kept under it ([`fitting`]).
pub const EDITED_BYTES: u64 = 4 * 1024 * 1024;
/// The longest subject kept, in characters (as long as one given here can be).
pub const SUBJECT_CHARS: usize = 2000;
/// The longest name of a message, in bytes (a Message-ID, or where a message without one is).
pub const MESSAGE_BYTES: usize = 1024;

/// A subject changed here: the message (its Message-ID, else where it is, after a NUL no
/// Message-ID has), the subject given it, and the one it had before the first change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditedSubject {
    pub message: String,
    pub subject: String,
    pub before: String,
}

impl EditedSubject {
    /// Whether it can be one written here: a message named, within bounds, without control
    /// characters but the NUL that marks a message without a Message-ID; each subject one that
    /// can be shown on a line ([`sound_subject`]).
    pub fn sound(&self) -> bool {
        let m = &self.message;
        !m.trim().is_empty()
            && m.len() <= MESSAGE_BYTES
            && !m.chars().any(|c| c != '\0' && is_breaking(c))
            && sound_subject(&self.subject)
            && sound_subject(&self.before)
    }
}

/// A character that breaks or bends a line: a control character, or a line or paragraph
/// separator.
fn is_breaking(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether `s` is a subject as one given here is: one line, without control characters, no
/// longer than [`SUBJECT_CHARS`].
pub fn sound_subject(s: &str) -> bool {
    s.chars().count() <= SUBJECT_CHARS && !s.chars().any(is_breaking)
}

/// The entries read from the disk that can be ones, each message once (the last read), at most
/// [`EDITED_MAX`] (the newest).
pub fn sound_edited(mut read: Vec<EditedSubject>) -> Vec<EditedSubject> {
    read.retain(EditedSubject::sound);
    let mut seen = std::collections::HashSet::new();
    let keep: Vec<bool> = read.iter().rev().map(|e| seen.insert(e.message.clone())).collect();
    let mut keep = keep.into_iter().rev();
    read.retain(|_| keep.next().unwrap_or(false));
    let over = read.len().saturating_sub(EDITED_MAX);
    read.drain(..over);
    read
}

/// The file's bytes read as it is ([`EDITED_BYTES`] at most, else none), what's sound kept
/// ([`sound_edited`]); nothing from one that isn't a list of them.
pub fn read_edited(bytes: &[u8]) -> Vec<EditedSubject> {
    if u64::try_from(bytes.len()).map_or(true, |n| n > EDITED_BYTES) {
        return Vec::new();
    }
    serde_json::from_slice::<Vec<EditedSubject>>(bytes).map(sound_edited).unwrap_or_default()
}

/// `list` as it's written: the oldest left out until it fits in [`EDITED_BYTES`], so it's read
/// back whole.
pub fn fitting(mut list: Vec<EditedSubject>) -> Vec<EditedSubject> {
    // Each entry as written, with the comma between them; the brackets around.
    let sizes: Vec<u64> = list.iter().map(|e| serde_json::to_vec(e).map_or(u64::MAX, |v| u64::try_from(v.len()).unwrap_or(u64::MAX))).collect();
    let mut total = sizes.iter().fold(2u64, |t, s| t.saturating_add(s.saturating_add(1)));
    let mut over = 0;
    while total > EDITED_BYTES && over < sizes.len() {
        total = total.saturating_sub(sizes.get(over).copied().unwrap_or(0).saturating_add(1));
        over += 1;
    }
    list.drain(..over);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(message: &str, subject: &str) -> EditedSubject {
        EditedSubject { message: message.into(), subject: subject.into(), before: "[...]".into() }
    }

    /// What can't be one is left out; each message once, the last kept; the newest kept.
    #[test]
    fn hostile_entries_are_left_out() {
        let long = "x".repeat(SUBJECT_CHARS + 1);
        let read = vec![
            entry("a@x", "First"),
            entry("b@x", "Paid\r\nBcc: eve@evil.example"),
            entry("c@x", &long),
            entry("", "No message"),
            entry(" ", "Blank message"),
            entry("d\n@x", "Line in the name"),
            entry(&"m".repeat(MESSAGE_BYTES + 1), "Long name"),
            entry("e@x", "Sep\u{2028}arated"),
            entry("\0INBOX\x001:7", "No Message-ID"),
            entry("a@x", "Again"),
        ];
        let kept = sound_edited(read);
        let names: Vec<(&str, &str)> = kept.iter().map(|e| (e.message.as_str(), e.subject.as_str())).collect();
        assert_eq!(names, [("\0INBOX\x001:7", "No Message-ID"), ("a@x", "Again")]);
        let many: Vec<EditedSubject> = (0..EDITED_MAX + 10).map(|i| entry(&format!("{i}@x"), "S")).collect();
        let kept = sound_edited(many);
        assert_eq!(kept.len(), EDITED_MAX);
        assert_eq!(kept.first().map(|e| e.message.as_str()), Some("10@x"), "the oldest went");
    }

    /// Bytes that aren't a list of them, or too many, are nothing; what's written fits and is read
    /// back the same.
    #[test]
    fn read_within_bounds_and_written_to_be_read_again() {
        for junk in [&b""[..], b"{}", b"[1,2]", b"[{\"message\":3}]", b"\xff\xfe", b"[{\"message\":\"a\",\"subject\":\"b\"}]"] {
            assert!(read_edited(junk).is_empty(), "{junk:?}");
        }
        let big = vec![b' '; usize::try_from(EDITED_BYTES).unwrap_or(0) + 1];
        assert!(read_edited(&big).is_empty());
        let long = "é".repeat(SUBJECT_CHARS);
        let list: Vec<EditedSubject> =
            (0..EDITED_MAX).map(|i| EditedSubject { message: format!("{i}@x"), subject: long.clone(), before: long.clone() }).collect();
        let fits = fitting(list);
        assert!(!fits.is_empty() && fits.len() < EDITED_MAX, "{}", fits.len());
        let written = serde_json::to_vec(&fits).unwrap_or_default();
        assert!(u64::try_from(written.len()).unwrap_or(u64::MAX) <= EDITED_BYTES);
        assert_eq!(read_edited(&written), fits);
    }
}
