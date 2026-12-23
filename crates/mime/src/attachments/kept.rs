// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a copy of a message that a server made again (Exchange, Microsoft 365) has every file
//! of the original: as many of them, and as big. The source itself is never the same there.

use std::collections::HashMap;
use std::hash::Hash;

use mail_parser::MessageParser;

use super::{attached, sent_bytes};

/// A message's files, each by what tells it from another: how big it is ([`file_sizes`]), or what
/// its bytes come to ([`files_by`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files<K> {
    /// Each file; and without its line ends when it's a text, which may be sent with others.
    files: Vec<(K, Option<K>)>,
    /// The messages attached: written anew by the server, their size says nothing.
    messages: usize,
}

pub type FileSizes = Files<usize>;

/// The size of each file of a message ([`files_by`]).
pub fn file_sizes(raw: &[u8]) -> FileSizes {
    files_by(raw, <[u8]>::len)
}

/// Each file of a message, by what `of` makes of its bytes. A text without a name shown in the message, or a meeting's
/// calendar part, isn't one: a server puts it in the body, or in the meeting.
pub fn files_by<K>(raw: &[u8], of: impl Fn(&[u8]) -> K) -> Files<K> {
    let mut out = Files { files: Vec::new(), messages: 0 };
    let Some(m) = MessageParser::default().parse(raw) else { return out };
    for a in attached(&m).0 {
        if a.info.mime == "message/rfc822" {
            out.messages = out.messages.saturating_add(1);
            continue;
        }
        let text = a.info.mime.starts_with("text/");
        let shown = a.part.as_ref().is_some_and(|p| {
            let filed = p.content_disposition().is_some_and(|d| d.is_attachment());
            p.content_type().is_some_and(|c| c.has_attribute("method")) || (p.attachment_name().is_none() && !filed)
        });
        if text && shown {
            continue;
        }
        let bytes = a.part.and_then(sent_bytes).map_or(a.data, std::borrow::Cow::Owned);
        let bare = text.then(|| of(&bytes.iter().copied().filter(|b| !matches!(b, b'\r' | b'\n')).collect::<Vec<u8>>()));
        out.files.push((of(&bytes), bare));
    }
    out
}

impl<K: Copy + Eq + Hash> Files<K> {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.messages == 0
    }

    /// Whether `copy` has every one of these files. One more there (a text of the message made a
    /// file) loses nothing.
    pub fn all_in(&self, copy: &Files<K>) -> bool {
        let mut left: HashMap<K, Vec<Option<K>>> = HashMap::new();
        for (bytes, bare) in &copy.files {
            left.entry(*bytes).or_default().push(*bare);
        }
        let missing: Vec<Option<K>> =
            self.files.iter().filter(|(bytes, _)| left.get_mut(bytes).and_then(Vec::pop).is_none()).map(|(_, bare)| *bare).collect();
        // Texts, their line ends aside.
        let mut texts: HashMap<K, usize> = HashMap::new();
        for bare in left.values().flatten().flatten() {
            let n = texts.entry(*bare).or_default();
            *n = n.saturating_add(1);
        }
        let unfound = missing.into_iter().filter(|bare| match bare.and_then(|b| texts.get_mut(&b)) {
            Some(n) if *n > 0 => {
                *n = n.saturating_sub(1);
                false
            }
            _ => true,
        });
        // A message attached as a mere file here may be one of the messages there.
        let as_messages = unfound.count();
        self.messages.saturating_add(as_messages) <= copy.messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(files: &[(usize, Option<usize>)], messages: usize) -> FileSizes {
        FileSizes { files: files.to_vec(), messages }
    }

    #[test]
    fn every_file_is_looked_for_once() {
        let two = sizes(&[(10, None), (10, None)], 0);
        assert!(two.all_in(&two));
        assert!(!two.all_in(&sizes(&[(10, None)], 0)), "one is missing");
        assert!(!two.all_in(&sizes(&[(10, None), (9, None)], 0)), "one was cut short");
        assert!(two.all_in(&sizes(&[(10, None), (4, Some(3)), (10, None)], 0)), "one more loses nothing");
    }

    #[test]
    fn a_text_may_come_back_with_other_line_ends_and_nothing_less() {
        let text = sizes(&[(12, Some(10))], 0);
        assert!(text.all_in(&sizes(&[(11, Some(10))], 0)));
        assert!(!text.all_in(&sizes(&[(11, Some(9))], 0)));
        assert!(!sizes(&[(12, None)], 0).all_in(&sizes(&[(11, Some(10))], 0)), "only a text's");
    }

    #[test]
    fn messages_attached_are_counted() {
        assert!(!sizes(&[], 2).all_in(&sizes(&[(10, None)], 1)));
        assert!(sizes(&[], 1).all_in(&sizes(&[], 1)));
        assert!(sizes(&[(10, None)], 0).all_in(&sizes(&[], 1)), "given as a file, kept as a message");
    }

    /// By what they hold, two files as big aren't the same one.
    #[test]
    fn files_as_big_are_told_apart_by_their_bytes() {
        let with = |files: [&str; 2]| {
            let part = |f: &str| format!("--b\r\nContent-Type: application/pdf; name=\"a.pdf\"\r\n\r\n{f}\r\n");
            let parts = files.map(part).concat();
            format!("MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n{parts}--b--\r\n").into_bytes()
        };
        let (sent, wrong) = (with(["one", "two"]), with(["one", "one"]));
        assert!(file_sizes(&sent).all_in(&file_sizes(&wrong)));
        let by = |raw: &[u8]| files_by(raw, |b| b.first().copied());
        assert!(!by(&sent).all_in(&by(&wrong)) && by(&sent).all_in(&by(&with(["two", "one"]))));
    }

    #[test]
    fn a_footer_without_a_name_and_a_meeting_are_no_files() {
        let raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nHello.\r\n\
            --b\r\nContent-Type: text/calendar; method=REQUEST\r\n\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n\
            --b\r\nContent-Type: text/plain\r\n\r\nThe list's footer.\r\n--b--\r\n";
        assert!(file_sizes(raw).is_empty(), "{:?}", file_sizes(raw));
        assert!(file_sizes(b"").is_empty());
    }
}
