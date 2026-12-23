// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Threads as the conversations' screen shows them, whatever the service: under the first message of
//! one, how many answered it and the way in (`threads/line.rs`); over the messages, those with
//! something new (`threads/band.rs`); beside them, one open (`threads/pane.rs`: its first message,
//! its replies and a box of its own, drawn by the conversation's own parts), or their list
//! (`threads/list.rs`); over the box, the title of one being begun (`threads/title.rs`). What is
//! drawn is what a [`ChatView`] has of them, and asks for by the service's commands (`openThread`…):
//! a service that has none, as Teams' chats, draws nothing of it.
//!
//! The thread open is drawn with a [`Reading`] of its own, put in the conversation's place meanwhile:
//! its place ([`place`]) names its scroll, its box and its draft ([`draft_key`]), so neither takes the
//! other's.
//!
//! What is hostile here: a title is a stranger's, and may read like a person's name or the program's:
//! it is on one line, cut, always after the threads' icon, beside who wrote.

use std::borrow::Cow;

use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{ChatMessage, ThreadSummary};

use super::Reading;
use super::view::ChatView;
use crate::i18n;

mod band;
mod line;
mod list;
mod pane;
pub(super) mod title;

pub(super) use band::band;
pub(super) use line::{line, titled};
pub(crate) use list::list;
pub(super) use pane::beginning;
pub(crate) use pane::pane;

/// What the window keeps of the threads.
#[derive(Clone, Debug, Default)]
pub(crate) struct ThreadsUi {
    /// What the open thread keeps between frames, as its conversation does.
    pub(crate) reading: Reading,
    /// The conversation whose threads are listed beside it (its id); one open takes the list's place.
    pub(crate) listed: Option<String>,
}

/// Where the thread `root` is drawn ([`Reading::place`]): no other has it in a frame.
pub(crate) fn place(root: &str) -> String {
    format!("thread {root}")
}

/// The key of the draft of the thread `root` of `chat` ([`Reading::key`]).
pub(crate) fn draft_key(chat: &str, root: &str) -> String {
    Reading { place: place(root), ..Reading::default() }.key(chat)
}

/// How many replies: "4 replies".
pub(super) fn replies(n: u32) -> String {
    if n == 1 { tl!("1 reply").to_string() } else { tf!("{n} replies", n = n) }
}

/// When something last came in a thread, as the list of conversations says it.
fn when(at: i64, clock: &dates::Clock) -> String {
    i18n::date(&dates::list_time(at.div_euclid(1000), clock))
}

/// The thread `m` begins in the conversation `view` shows: as the service listed it, else as the
/// message says it. None for another message, in a thread, or where there are none.
pub(super) fn begun<'a>(view: &ChatView<'a>, m: &ChatMessage) -> Option<Cow<'a, ThreadSummary>> {
    if !view.can.threads || view.thread.is_some() {
        return None;
    }
    if let Some(known) = view.threads.iter().find(|t| t.root == m.id) {
        return Some(Cow::Borrowed(known));
    }
    let mark = m.begins_thread()?;
    let said =
        ThreadSummary { root: m.id.clone(), title: mark.title.clone(), replies: mark.replies.unwrap_or(0), last_at: m.created, ..Default::default() };
    said.bounded().map(Cow::Owned)
}
