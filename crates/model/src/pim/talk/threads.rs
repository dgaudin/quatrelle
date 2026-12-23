// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of Talk's conversations: how many are kept and asked for, the title of one to begin,
//! what a thread open shows ([`ThreadPage`]), and what is said when something isn't done. What a
//! message and a list say of a thread is common with Teams ([`super::super::teams::ThreadMark`],
//! [`super::super::teams::ThreadSummary`]). Pure, so it builds for wasm.
//!
//! What is hostile here: the lists are the server's, the titles anyone's; the bounds below hold
//! whatever it sends.

use serde::{Deserialize, Serialize};

use super::super::teams::{ChatMessage, ThreadSummary, short_line};
use super::{PLACE_TITLE, split_row_id};

/// The most characters of a thread's title: Talk's own.
pub const THREAD_TITLE: usize = PLACE_TITLE;
/// The threads asked of a conversation (as many as Talk gives), and the most kept of one.
pub const THREADS_ASKED: usize = 50;
pub const THREADS_KEPT: usize = 200;
/// The threads followed, in all conversations: a page of them (as many as Talk gives), and the most
/// kept.
pub const FOLLOWED_PAGE: usize = 100;
pub const FOLLOWED_MAX: usize = 500;
/// The most bytes a list of threads is read for.
pub const THREADS_BODY: usize = 8 << 20;
/// The least seconds between two readings of a conversation's threads: when something says one was
/// begun or renamed, and when the conversation is only opened again.
pub const THREADS_BETWEEN: u64 = 3;
pub const THREADS_OPENED: u64 = 60;

/// The thread is no longer on the server.
pub const THREAD_GONE: &str = "This thread is no longer there";
/// Only who began it, or a moderator, renames it.
pub const THREAD_NOT_YOURS: &str = "Only its author or a moderator can rename this thread";
/// The conversation's server doesn't rename threads (one bridged to another network).
pub const THREAD_NO_RENAME: &str = "Threads can't be renamed in this conversation";
/// Asked now or never: nothing of it waits for the network.
pub const THREAD_OFFLINE: &str = "This needs the network";
/// What an open thread shows without the network.
pub const THREAD_KEPT_ONLY: &str = "Offline: only the replies kept on this computer are shown";
/// A thread to begin has no title, or too long a one.
pub const THREAD_UNTITLED: &str = "Give the thread a title";
pub const THREAD_LONG_TITLE: &str = "A thread title is at most 200 characters";

/// Every sentence said of a thread, for the interface to translate.
pub const THREAD_SAID: [&str; 7] =
    [THREAD_GONE, THREAD_NOT_YOURS, THREAD_NO_RENAME, THREAD_OFFLINE, THREAD_KEPT_ONLY, THREAD_UNTITLED, THREAD_LONG_TITLE];

/// The title typed for a thread, as it is sent: on one line, whole; or why it can't be one.
pub fn thread_title(typed: &str) -> Result<String, &'static str> {
    let title = short_line(typed, typed.chars().count());
    match title.chars().count() {
        0 => Err(THREAD_UNTITLED),
        1..=THREAD_TITLE => Ok(title),
        _ => Err(THREAD_LONG_TITLE),
    }
}

/// The name of what is kept for the thread `thread` of the conversation `row` (a row id): its draft,
/// the news of it held. The thread goes first: what follows a row's token is an account's id, which
/// may hold anything.
pub fn place_key(row: &str, thread: i64) -> String {
    format!("{thread}#{row}")
}

/// The conversation and the thread a [`place_key`] names; none for another name, a conversation's own
/// among them.
pub fn split_place_key(key: &str) -> Option<(&str, i64)> {
    let (thread, row) = key.split_once('#')?;
    let number = thread.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == thread)?;
    split_row_id(row)?;
    Some((row, number))
}

/// What a thread open shows: its messages, or the page before those.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadPage {
    pub summary: ThreadSummary,
    /// Its first message; none once it is no longer there (expired), and when it isn't known yet.
    pub head: Option<ChatMessage>,
    /// Its replies, oldest first, without the first message.
    pub messages: Vec<ChatMessage>,
    /// The message it was opened at (its id), when it is one of them.
    pub at: Option<String>,
    /// They come before those shown.
    pub older: bool,
    /// There are earlier ones.
    pub more_before: bool,
    /// There are later ones, left out: it was opened at an earlier one.
    pub newer_left: bool,
}

/// What of the threads is written, part by part: each turns its own on as its last gesture. Replies
/// leave the conversation's list only once all are ([`threads_written`]): with one missing they would
/// be read nowhere.
pub mod written {
    /// The worker reads them: a conversation's, one, those followed; and keeps them apart.
    pub const READ: bool = false;

    /// The worker sends in them, renames them, sets how they tell of their replies.
    pub const SENT: bool = false;

    /// The engine opens, closes and begins them.
    pub const OPENED: bool = false;

    /// The engine sorts their news, says what is new in them, and announces it.
    pub const TOLD: bool = false;

    /// The window draws them: the thread, its line, the band, the list.
    pub const DRAWN: bool = false;

    /// The window offers them in Talk: the bar, the menus, those followed.
    pub const OFFERED: bool = false;
}

/// Whether everything of [`written`] is: until then a server that has threads is as one that hasn't.
pub const fn threads_written() -> bool {
    written::READ && written::SENT && written::OPENED && written::TOLD && written::DRAWN && written::OFFERED
}

#[cfg(test)]
mod tests {
    use super::super::row_id;
    use super::*;

    #[test]
    fn a_title_goes_whole_or_not_at_all() {
        assert_eq!(thread_title("  Ro\u{202E}of\n and walls ").as_deref(), Ok("Roof and walls"));
        assert_eq!(thread_title(&"é".repeat(THREAD_TITLE)).unwrap().chars().count(), THREAD_TITLE);
        assert_eq!(thread_title(&"é".repeat(THREAD_TITLE + 1)), Err(THREAD_LONG_TITLE), "never cut in silence");
        for empty in ["", "  \n", "\u{200B}\u{202E}", "\u{0}"] {
            assert_eq!(thread_title(empty), Err(THREAD_UNTITLED), "{empty:?}");
        }
    }

    #[test]
    fn a_threads_key_reads_back_and_no_other_does() {
        // Neither an account's id nor a token can read as another thread's, or as a conversation's.
        for row in [row_id("ana#12@studio.example", "k9z"), row_id("a", "123")] {
            let key = place_key(&row, 812);
            assert_eq!(split_place_key(&key), Some((row.as_str(), 812)));
            assert_eq!(split_place_key(&row), None, "{row}");
        }
        for other in ["0#k9z@a", "-3#k9z@a", "07#k9z@a", "#k9z@a", "12#", "12#a/b@a", "12#k9z", "99999999999999999999#k9z@a"] {
            assert_eq!(split_place_key(other), None, "{other}");
        }
    }

    #[test]
    fn every_sentence_is_said_once() {
        let mut said = THREAD_SAID.to_vec();
        said.sort_unstable();
        said.dedup();
        assert_eq!(said.len(), THREAD_SAID.len());
    }
}
