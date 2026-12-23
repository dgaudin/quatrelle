// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Threads: a message and what answers it, apart from the rest of the conversation. The same for a
//! Talk conversation and, later, a Teams channel: what a message says of its thread
//! ([`ThreadMark`]), and what a list shows of one ([`ThreadSummary`]). Pure: no clock and no I/O.
//!
//! What is hostile here: all of it is the service's, or a stranger's (a title). A message is put in a
//! thread only when that thread is known ([`ChatMessage::in_thread`]): a mark alone never takes it
//! away from the conversation's list, since a service may write one on an answer that is in no
//! thread.

use serde::{Deserialize, Serialize};

use super::{ChatMessage, MAX_ID, NotifyLevel, Sender, short_line};

/// The most characters kept of a thread's title, and of the line of its last message.
pub const THREAD_NAME: usize = 200;

/// What a message says of the thread it is in, or begins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMark {
    /// The thread, which its first message names: that message's id.
    pub root: String,
    /// Its title, when the message says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How many messages answer the first, when the service says of this message that it is in a
    /// thread; none: it only names `root`, which may be no thread at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replies: Option<u32>,
}

impl ThreadMark {
    /// Whether this mark is enough to know that there is a thread.
    pub fn sure(&self) -> bool {
        self.title.is_some() || self.replies.is_some()
    }
}

impl ChatMessage {
    /// The thread this message begins, which a mark that is [`sure`](ThreadMark::sure) says.
    pub fn begins_thread(&self) -> Option<&ThreadMark> {
        self.thread.as_ref().filter(|t| t.root == self.id && t.sure())
    }

    /// The thread this message answers in, among those `known`; none for the first of one, for a
    /// message in no thread, and for one whose thread isn't known: all of them stay in the
    /// conversation's list.
    pub fn in_thread(&self, known: impl Fn(&str) -> bool) -> Option<&str> {
        let root = self.thread.as_ref().map(|t| t.root.as_str())?;
        (root != self.id && !root.is_empty() && known(root)).then_some(root)
    }
}

/// Whether a thread has replies the user hasn't seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fresh {
    #[default]
    No,
    /// Some, how many isn't known (Talk).
    Some,
    Count(u32),
}

impl Fresh {
    pub fn any(self) -> bool {
        !matches!(self, Fresh::No | Fresh::Count(0))
    }
}

/// A thread as a list shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadSummary {
    /// The id of its first message, which names it.
    pub root: String,
    /// None where threads have no title.
    pub title: Option<String>,
    pub replies: u32,
    /// When something last came in it, in milliseconds since 1970.
    pub last_at: i64,
    pub last_from: Sender,
    /// Its last message on one line; empty when it has no reply.
    pub last_line: String,
    pub fresh: Fresh,
    /// The user wrote its first message.
    pub own: bool,
    /// How it tells of its replies; by default as its conversation does.
    pub level: NotifyLevel,
    /// The user follows it: the service says so.
    pub followed: bool,
}

impl ThreadSummary {
    /// Its words within their bounds, on one line; none without a usable root.
    pub fn bounded(mut self) -> Option<ThreadSummary> {
        if self.root.is_empty() || self.root.len() > MAX_ID || self.root.chars().any(char::is_control) {
            return None;
        }
        self.title = self.title.map(|t| short_line(&t, THREAD_NAME)).filter(|t| !t.is_empty());
        self.last_line = short_line(&self.last_line, THREAD_NAME);
        Some(self)
    }
}

/// `threads` as they are kept and listed: each once (the first of two wins), at most `most` of them,
/// those followed or with something new going last when there are too many; the most recently
/// active first.
pub fn listed_threads(threads: Vec<ThreadSummary>, most: usize) -> Vec<ThreadSummary> {
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<ThreadSummary> = threads.into_iter().filter_map(ThreadSummary::bounded).filter(|t| seen.insert(t.root.clone())).collect();
    let recent = |t: &ThreadSummary| (std::cmp::Reverse(t.last_at), t.root.clone());
    if kept.len() > most {
        kept.sort_by_cached_key(|t| (!(t.followed || t.fresh.any()), recent(t)));
        kept.truncate(most);
    }
    kept.sort_by_cached_key(recent);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, thread: Option<ThreadMark>) -> ChatMessage {
        ChatMessage { id: id.into(), thread, ..ChatMessage::default() }
    }

    fn mark(root: &str, title: Option<&str>, replies: Option<u32>) -> Option<ThreadMark> {
        Some(ThreadMark { root: root.into(), title: title.map(Into::into), replies })
    }

    /// An answer that quotes a message can name it as a thread that isn't one: it stays in the list.
    #[test]
    fn a_message_goes_in_a_thread_only_when_that_thread_is_known() {
        let known = |root: &str| root == "5";
        assert_eq!(message("9", mark("5", None, None)).in_thread(known), Some("5"));
        assert_eq!(message("9", mark("7", None, None)).in_thread(known), None, "a thread nobody knows of");
        assert_eq!(message("9", mark("7", Some("Roof"), Some(3))).in_thread(known), None, "nor one the message alone names");
        assert_eq!(message("5", mark("5", Some("Roof"), Some(1))).in_thread(known), None, "its first message is the conversation's too");
        assert_eq!(message("9", None).in_thread(known), None);
        assert_eq!(message("9", mark("", None, None)).in_thread(|_| true), None);
    }

    /// An edit or a deletion says the message as it is now, sometimes without its thread: a reply
    /// doesn't come back in the conversation for that.
    #[test]
    fn a_message_said_again_stays_in_its_thread() {
        let before = ChatMessage { expires: Some(9), ..message("9", mark("5", None, Some(2))) };
        let again = message("9", None).in_place_of(&before);
        assert_eq!((again.expires, &again.thread), (Some(9), &before.thread));
        let more = message("9", mark("5", Some("Roof"), Some(3))).in_place_of(&before);
        assert_eq!(more.thread, mark("5", Some("Roof"), Some(3)));
    }

    #[test]
    fn a_thread_begins_where_the_service_says_it_does() {
        assert!(message("5", mark("5", Some("Roof"), None)).begins_thread().is_some());
        assert!(message("5", mark("5", None, Some(0))).begins_thread().is_some());
        assert!(message("5", mark("5", None, None)).begins_thread().is_none(), "a message quoted once may name itself");
        assert!(message("9", mark("5", Some("Roof"), Some(2))).begins_thread().is_none());
    }

    #[test]
    fn too_many_threads_leave_those_that_matter() {
        let of = |root: &str, last_at: i64| ThreadSummary { root: root.into(), last_at, ..ThreadSummary::default() };
        let old = ThreadSummary { followed: true, ..of("1", 1) };
        let new = ThreadSummary { fresh: Fresh::Some, ..of("2", 2) };
        let all = vec![of("5", 50), old.clone(), of("6", 60), new.clone(), ThreadSummary { replies: 9, ..of("5", 99) }];
        let roots = |l: &[ThreadSummary]| l.iter().map(|t| t.root.clone()).collect::<Vec<_>>();
        assert_eq!(roots(&listed_threads(all.clone(), 200)), ["6", "5", "2", "1"], "each once, the most recent first");
        assert_eq!(roots(&listed_threads(all, 3)), ["6", "2", "1"]);
        assert!(!Fresh::No.any() && !Fresh::Count(0).any() && Fresh::Some.any() && Fresh::Count(2).any());
    }

    #[test]
    fn a_strangers_title_is_one_line_within_its_bounds() {
        let odd =
            ThreadSummary { root: "5".into(), title: Some("Ro\u{202E}of\nand\u{0} walls".into()), last_line: "é".repeat(900), ..Default::default() };
        let kept = odd.bounded().unwrap();
        assert_eq!((kept.title.as_deref(), kept.last_line.chars().count()), (Some("Roof and walls"), THREAD_NAME));
        assert_eq!(ThreadSummary { root: "5".into(), title: Some(" \u{200B}".into()), ..Default::default() }.bounded().unwrap().title, None);
        for root in ["".to_string(), "5\n".into(), "5".repeat(MAX_ID + 1)] {
            assert_eq!(ThreadSummary { root, ..Default::default() }.bounded(), None);
        }
        // What was kept with less said reads back.
        let old: ThreadSummary = serde_json::from_str(r#"{"root":"5","replies":3}"#).unwrap();
        assert_eq!(old, ThreadSummary { root: "5".into(), replies: 3, ..ThreadSummary::default() });
    }
}
