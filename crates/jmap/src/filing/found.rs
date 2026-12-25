// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message this computer lost the server's id of, looked for by its Message-ID. That isn't enough to know it:
//! a mailing list sends a message back under the one it had, a sender uses one again, and the message may have
//! left its folder meanwhile. So what is found is it when it came at the same time too (sent at the same time,
//! when nothing here says when it came) and has the same size, or the same subject where a server doesn't keep
//! messages byte for byte. Anything else is another message: nothing is done with it.

use quatrelle_model::Summary;

/// A message found by its Message-ID, as the server describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    /// When it came, and when it was sent (Unix seconds; 0: not said).
    pub received: i64,
    pub sent: i64,
    /// Its size (0: not said).
    pub size: u64,
    /// Its subject, for a server whose size may have changed since, or isn't said; `None`: the size says it all.
    pub subject: Option<String>,
}

/// The message looked for, as this computer has it.
#[derive(Clone, Debug, Default)]
pub struct LookedFor {
    pub message_id: String,
    received: i64,
    sent: i64,
    size: u64,
    subjects: Vec<String>,
}

impl LookedFor {
    /// By its row in its folder's list.
    pub fn listed(m: &Summary) -> LookedFor {
        LookedFor {
            message_id: m.message_id.clone(),
            received: m.received,
            sent: m.date,
            size: u64::from(m.size),
            subjects: vec![one_line(&m.subject)],
        }
    }

    /// By its source, all there is of one that left its folder's list here.
    pub fn kept(raw: &[u8]) -> LookedFor {
        let size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
        LookedFor::listed(&quatrelle_mime::summary_from_header(raw, Default::default(), Default::default(), size, 0))
    }

    /// The server may still have it under this subject: a change of it waits.
    pub fn or_subject(&mut self, was: &str) {
        self.subjects.push(one_line(was));
    }

    /// Whether what the server has is this message.
    pub fn is(&self, there: &Found) -> bool {
        let known = self.received > 0 && there.received > 0;
        let dated = if known { self.received == there.received } else { self.sent == there.sent };
        dated && ((there.size > 0 && there.size == self.size) || there.subject.as_ref().is_some_and(|s| self.subjects.contains(&one_line(s))))
    }
}

/// A subject as it's compared: its words, as many as Exchange keeps of it.
fn one_line(subject: &str) -> String {
    subject.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SUBJECT_COMPARED).collect()
}

/// The first characters of a subject that are compared (Exchange keeps 255).
const SUBJECT_COMPARED: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_told_from_another_with_its_message_id() {
        let row = Summary { message_id: "m@x".into(), subject: "Plans  for May".into(), date: 90, received: 100, size: 500, ..Default::default() };
        let row = LookedFor::listed(&row);
        let there =
            |received, sent, size, subject: Option<&str>| Found { id: "1".into(), received, sent, size, subject: subject.map(str::to_string) };
        assert!(row.is(&there(100, 90, 500, None)), "as it was");
        assert!(!row.is(&there(100, 90, 501, None)), "another size, on a server that keeps them");
        assert!(!row.is(&there(160, 90, 500, Some("Plans for May"))), "sent back by a list a minute later");
        assert!(row.is(&there(100, 0, 620, Some("Plans for\r\n May"))), "flagged since, over Exchange");
        assert!(row.is(&there(100, 0, 0, Some("Plans for May"))), "no size over Graph");
        assert!(!row.is(&there(100, 0, 0, Some("Other"))));
        assert!(!row.is(&there(100, 90, 0, None)), "nothing said of it");
    }

    #[test]
    fn a_source_alone_goes_by_when_it_was_sent() {
        let raw = b"Date: Mon, 06 May 2024 11:00:00 +0200\r\nSubject: =?UTF-8?Q?Caf=C3=A9?=\r\nMessage-ID: <m@x>\r\n\r\nx\r\n";
        let mut kept = LookedFor::kept(raw);
        assert_eq!(kept.message_id, "m@x");
        let sent = crate::utc_date("2024-05-06T09:00:00Z").unwrap();
        let size = raw.len() as u64;
        let there = |sent, size, subject: &str| Found { id: "1".into(), received: 7, sent, size, subject: Some(subject.into()) };
        assert!(kept.is(&there(sent, size, "")) && kept.is(&there(sent, 0, "Café")));
        assert!(!kept.is(&there(sent + 1, size, "Café")) && !kept.is(&there(sent, 0, "Tea")));
        kept.or_subject("Tea");
        assert!(kept.is(&there(sent, 0, "Tea")));
    }
}
